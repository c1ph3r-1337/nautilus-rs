use anyhow::Result;
use std::collections::HashMap;
use std::path::PathBuf;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, interface};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalChooserKind {
    OpenFile,
    OpenFiles,
    SelectFolder,
    SaveFile,
}

#[derive(Clone, Debug)]
pub struct PortalFilter {
    pub label: String,
    pub patterns: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct PortalChooserRequest {
    pub kind: PortalChooserKind,
    pub title: String,
    pub current_dir: Option<PathBuf>,
    pub current_name: String,
    pub accept_label: String,
    pub filters: Vec<PortalFilter>,
    pub response_tx: async_channel::Sender<Option<Vec<PathBuf>>>,
}

struct PortalFileChooser {
    tx: async_channel::Sender<PortalChooserRequest>,
}

#[interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl PortalFileChooser {
    async fn open_file(
        &self,
        _handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let multiple = prop_bool(&options, "multiple").unwrap_or(false);
        let directory = prop_bool(&options, "directory").unwrap_or(false);
        let kind = if directory {
            PortalChooserKind::SelectFolder
        } else if multiple {
            PortalChooserKind::OpenFiles
        } else {
            PortalChooserKind::OpenFile
        };
        let accept_label = prop_str(&options, "accept_label")
            .unwrap_or_else(|| if directory { "Select" } else { "Open" }.to_string());
        let current_dir = prop_byte_path(&options, "current_folder");
        let filters = parse_filters(&options);

        self.dispatch_chooser(PortalChooserRequest {
            kind,
            title: if title.is_empty() {
                "Open".to_string()
            } else {
                title
            },
            current_dir,
            current_name: String::new(),
            accept_label,
            filters,
            response_tx: async_channel::bounded(1).0,
        })
        .await
    }

    async fn save_file(
        &self,
        _handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let accept_label =
            prop_str(&options, "accept_label").unwrap_or_else(|| "Save".to_string());
        let current_dir = prop_byte_path(&options, "current_folder");
        let current_name = prop_str(&options, "current_name").unwrap_or_default();
        let filters = parse_filters(&options);

        self.dispatch_chooser(PortalChooserRequest {
            kind: PortalChooserKind::SaveFile,
            title: if title.is_empty() {
                "Save File".to_string()
            } else {
                title
            },
            current_dir,
            current_name,
            accept_label,
            filters,
            response_tx: async_channel::bounded(1).0,
        })
        .await
    }

    async fn save_files(
        &self,
        _handle: OwnedObjectPath,
        _app_id: String,
        _parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let accept_label =
            prop_str(&options, "accept_label").unwrap_or_else(|| "Save".to_string());
        let current_dir = prop_byte_path(&options, "current_folder");
        self.dispatch_chooser(PortalChooserRequest {
            kind: PortalChooserKind::SelectFolder,
            title: if title.is_empty() {
                "Save Files".to_string()
            } else {
                title
            },
            current_dir,
            current_name: String::new(),
            accept_label,
            filters: Vec::new(),
            response_tx: async_channel::bounded(1).0,
        })
        .await
    }
}

impl PortalFileChooser {
    async fn dispatch_chooser(
        &self,
        mut req: PortalChooserRequest,
    ) -> (u32, HashMap<String, OwnedValue>) {
        let (resp_tx, resp_rx) = async_channel::bounded(1);
        req.response_tx = resp_tx;
        if self.tx.send(req).await.is_err() {
            return (2, HashMap::new());
        }
        match resp_rx.recv().await {
            Ok(Some(paths)) if !paths.is_empty() => {
                let uris: Vec<String> = paths
                    .into_iter()
                    .map(|p| encode_file_uri(&p.to_string_lossy()))
                    .collect();
                let mut res = HashMap::new();
                if let Ok(ov) = Value::from(uris).try_to_owned() {
                    res.insert("uris".to_string(), ov);
                }
                (0, res)
            }
            _ => (1, HashMap::new()),
        }
    }
}

pub async fn start_portal_file_chooser_service(
    tx: async_channel::Sender<PortalChooserRequest>,
) -> Result<Connection> {
    let conn = Connection::session().await?;
    conn.object_server()
        .at("/org/freedesktop/portal/desktop", PortalFileChooser { tx })
        .await?;
    let _ = conn
        .request_name("org.freedesktop.impl.portal.desktop.nautilusrs")
        .await;
    Ok(conn)
}

fn encode_file_uri(path: &str) -> String {
    let mut out = String::from("file://");
    if path == "/" {
        out.push('/');
        return out;
    }
    for seg in path.split('/') {
        if seg.is_empty() {
            continue;
        }
        out.push('/');
        out.push_str(&urlencoding::encode(seg));
    }
    out
}

fn prop_bool(map: &HashMap<String, OwnedValue>, key: &str) -> Option<bool> {
    bool::try_from(map.get(key)?.clone()).ok()
}

fn prop_str(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    String::try_from(map.get(key)?.clone()).ok()
}

fn prop_byte_path(map: &HashMap<String, OwnedValue>, key: &str) -> Option<PathBuf> {
    let bytes = Vec::<u8>::try_from(map.get(key)?.clone()).ok()?;
    let trimmed = bytes.split(|&b| b == 0).next().unwrap_or(&bytes);
    let s = String::from_utf8_lossy(trimmed).into_owned();
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

fn parse_filters(map: &HashMap<String, OwnedValue>) -> Vec<PortalFilter> {
    type RawFilter = (String, Vec<(u32, String)>);
    let Ok(raw) = Vec::<RawFilter>::try_from(
        map.get("filters")
            .cloned()
            .unwrap_or_else(|| OwnedValue::from(0u8)),
    ) else {
        return Vec::new();
    };
    raw.into_iter()
        .map(|(label, rules)| PortalFilter {
            label,
            patterns: rules
                .into_iter()
                .filter_map(|(kind, pat)| if kind == 0 { Some(pat) } else { None })
                .collect(),
        })
        .collect()
}
