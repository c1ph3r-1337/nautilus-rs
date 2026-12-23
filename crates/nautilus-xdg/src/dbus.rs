use anyhow::Result;
use compact_str::CompactString;
use nautilus_core::format_bytes;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, interface};

#[derive(Clone, Debug)]
pub struct VolumeInfo {
    pub object_path: CompactString,
    pub drive_path: Option<CompactString>,
    pub label: CompactString,
    pub device: CompactString,
    pub mount_point: Option<PathBuf>,
    pub size_bytes: u64,
    pub is_mounted: bool,
    pub is_ejectable: bool,
    pub is_internal: bool,
}

/// Pure-Rust `zbus` UDisks2 volume discovery, falling back to `/proc/mounts` if UDisks2 is unavailable.
pub async fn list_volumes() -> Vec<VolumeInfo> {
    match list_volumes_udisks2().await {
        Ok(vols) if !vols.is_empty() => vols,
        _ => list_volumes_proc_mounts(),
    }
}

async fn list_volumes_udisks2() -> Result<Vec<VolumeInfo>> {
    let conn = Connection::system().await?;
    let proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        "/org/freedesktop/UDisks2",
        "org.freedesktop.DBus.ObjectManager",
    )
    .await?;

    type ManagedObjects =
        HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

    let objects: ManagedObjects = proxy.call("GetManagedObjects", &()).await?;
    let mut drives: HashMap<String, (bool, bool)> = HashMap::new();

    for (path, ifaces) in &objects {
        if let Some(drive) = ifaces.get("org.freedesktop.UDisks2.Drive") {
            let ejectable = prop_bool(drive, "Ejectable").unwrap_or(false);
            let removable = prop_bool(drive, "Removable").unwrap_or(false);
            drives.insert(path.to_string(), (ejectable, removable));
        }
    }

    let mut volumes = Vec::new();
    for (path, ifaces) in &objects {
        let Some(block) = ifaces.get("org.freedesktop.UDisks2.Block") else {
            continue;
        };
        let Some(fs_iface) = ifaces.get("org.freedesktop.UDisks2.Filesystem") else {
            continue;
        };

        if prop_bool(block, "HintIgnore").unwrap_or(false) {
            continue;
        }
        let usage = prop_str(block, "IdUsage").unwrap_or_default();
        if usage != "filesystem" {
            continue;
        }

        let mount_points = prop_byte_arrays(fs_iface, "MountPoints");
        let mount_point = mount_points.into_iter().next().map(PathBuf::from);
        if matches!(
            mount_point.as_deref().and_then(|p| p.to_str()),
            Some("/" | "/boot" | "/boot/efi" | "/home" | "/var" | "/tmp")
        ) {
            continue;
        }

        let size_bytes = prop_u64(block, "Size").unwrap_or(0);
        let id_label = prop_str(block, "IdLabel").unwrap_or_default();
        let hint_name = prop_str(block, "HintName").unwrap_or_default();
        let drive_path = prop_obj_path(block, "Drive").filter(|p| p != "/");

        let (is_ejectable, is_removable) = drive_path
            .as_deref()
            .and_then(|dp| drives.get(dp).copied())
            .unwrap_or((false, false));

        let label = if !hint_name.is_empty() {
            CompactString::from(hint_name)
        } else if !id_label.is_empty() {
            CompactString::from(id_label)
        } else if size_bytes > 0 {
            compact_str::format_compact!("{} Volume", format_bytes(size_bytes))
        } else {
            CompactString::const_new("Volume")
        };

        let dev_bytes = prop_byte_array(block, "Device").unwrap_or_default();
        let device = CompactString::from(dev_bytes);

        volumes.push(VolumeInfo {
            object_path: CompactString::from(path.as_str()),
            drive_path: drive_path.map(CompactString::from),
            label,
            device,
            is_mounted: mount_point.is_some(),
            mount_point,
            size_bytes,
            is_ejectable: is_ejectable || is_removable,
            is_internal: !is_removable,
        });
    }

    volumes.sort_by(|a, b| a.size_bytes.cmp(&b.size_bytes).then_with(|| a.label.cmp(&b.label)));
    Ok(volumes)
}

pub async fn mount_volume(object_path: &str) -> Result<PathBuf> {
    let conn = Connection::system().await?;
    let proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        object_path,
        "org.freedesktop.UDisks2.Filesystem",
    )
    .await?;
    let opts: HashMap<&str, Value<'_>> = HashMap::new();
    let mount_path: String = proxy.call("Mount", &(opts,)).await?;
    Ok(PathBuf::from(mount_path))
}

pub async fn unmount_volume(object_path: &str) -> Result<()> {
    let conn = Connection::system().await?;
    let proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        object_path,
        "org.freedesktop.UDisks2.Filesystem",
    )
    .await?;
    let opts: HashMap<&str, Value<'_>> = HashMap::new();
    let _: () = proxy.call("Unmount", &(opts,)).await?;
    Ok(())
}

pub async fn eject_drive(drive_path: &str) -> Result<()> {
    let conn = Connection::system().await?;
    let proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        drive_path,
        "org.freedesktop.UDisks2.Drive",
    )
    .await?;
    let opts: HashMap<&str, Value<'_>> = HashMap::new();
    let _: () = proxy.call("Eject", &(opts,)).await?;
    Ok(())
}

fn list_volumes_proc_mounts() -> Vec<VolumeInfo> {
    let Ok(mounts) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in mounts.lines() {
        let mut cols = line.split_whitespace();
        let Some(dev) = cols.next() else { continue };
        let Some(mp_raw) = cols.next() else { continue };
        let mp = unescape_mount_path(mp_raw);
        if !dev.starts_with("/dev/") || matches!(mp.as_str(), "/" | "/boot" | "/boot/efi" | "/home") {
            continue;
        }
        let path = Path::new(&mp);
        let size_bytes = rustix::fs::statvfs(path)
            .map(|st| st.f_blocks.saturating_mul(st.f_frsize))
            .unwrap_or(0);
        let label = path
            .file_name()
            .map(|n| CompactString::from(n.to_string_lossy().as_ref()))
            .unwrap_or_else(|| CompactString::from(mp.as_str()));
        out.push(VolumeInfo {
            object_path: CompactString::default(),
            drive_path: None,
            label,
            device: CompactString::from(dev),
            mount_point: Some(path.to_path_buf()),
            size_bytes,
            is_mounted: true,
            is_ejectable: false,
            is_internal: true,
        });
    }
    out
}

fn unescape_mount_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && let Ok(oct) = std::str::from_utf8(&bytes[i + 1..i + 4])
            && let Ok(val) = u8::from_str_radix(oct, 8)
        {
            out.push(val as char);
            i += 4;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn prop_bool(map: &HashMap<String, OwnedValue>, key: &str) -> Option<bool> {
    bool::try_from(map.get(key)?.clone()).ok()
}

fn prop_u64(map: &HashMap<String, OwnedValue>, key: &str) -> Option<u64> {
    u64::try_from(map.get(key)?.clone()).ok()
}

fn prop_str(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    String::try_from(map.get(key)?.clone()).ok()
}

fn prop_obj_path(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    OwnedObjectPath::try_from(map.get(key)?.clone())
        .ok()
        .map(|p| p.to_string())
}

fn prop_byte_array(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let bytes = Vec::<u8>::try_from(map.get(key)?.clone()).ok()?;
    let trimmed = bytes.split(|&b| b == 0).next().unwrap_or(&bytes);
    Some(String::from_utf8_lossy(trimmed).into_owned())
}

fn prop_byte_arrays(map: &HashMap<String, OwnedValue>, key: &str) -> Vec<String> {
    let Ok(list) = Vec::<Vec<u8>>::try_from(map.get(key).cloned().unwrap_or_else(|| OwnedValue::from(0u8))) else {
        return Vec::new();
    };
    list.into_iter()
        .map(|bytes| {
            let trimmed = bytes.split(|&b| b == 0).next().unwrap_or(&bytes);
            String::from_utf8_lossy(trimmed).into_owned()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

#[derive(Clone, Debug)]
pub enum FileManagerRequest {
    ShowFolders(Vec<PathBuf>),
    ShowItems(Vec<PathBuf>),
    ShowItemProperties(Vec<PathBuf>),
}

struct FileManager1Service {
    tx: async_channel::Sender<FileManagerRequest>,
}

#[interface(name = "org.freedesktop.FileManager1")]
impl FileManager1Service {
    async fn show_folders(&self, uris: Vec<String>, _startup_id: String) {
        let paths = decode_uris(&uris);
        let _ = self.tx.send(FileManagerRequest::ShowFolders(paths)).await;
    }

    async fn show_items(&self, uris: Vec<String>, _startup_id: String) {
        let paths = decode_uris(&uris);
        let _ = self.tx.send(FileManagerRequest::ShowItems(paths)).await;
    }

    async fn show_item_properties(&self, uris: Vec<String>, _startup_id: String) {
        let paths = decode_uris(&uris);
        let _ = self
            .tx
            .send(FileManagerRequest::ShowItemProperties(paths))
            .await;
    }
}

fn decode_uris(uris: &[String]) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    uris.iter()
        .map(|u| {
            let stripped = u
                .strip_prefix("file://localhost")
                .or_else(|| u.strip_prefix("file://"))
                .unwrap_or(u.as_str());
            let bytes = stripped.as_bytes();
            let mut out = Vec::with_capacity(bytes.len());
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'%'
                    && i + 2 < bytes.len()
                    && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                    && let Ok(val) = u8::from_str_radix(hex, 16)
                {
                    out.push(val);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            PathBuf::from(std::ffi::OsString::from_vec(out))
        })
        .collect()
}

pub async fn start_file_manager1_service(
    tx: async_channel::Sender<FileManagerRequest>,
) -> Result<Connection> {
    let conn = Connection::session().await?;
    conn.object_server()
        .at("/org/freedesktop/FileManager1", FileManager1Service { tx })
        .await?;
    if let Err(err) = conn.request_name("org.freedesktop.FileManager1").await {
        log::warn!("Could not claim org.freedesktop.FileManager1: {err}");
    }
    Ok(conn)
}
