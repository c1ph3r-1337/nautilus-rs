use crate::theme::{xdg_config_dir, xdg_data_home};
use anyhow::Result;
use chrono::{DateTime, Utc};
use compact_str::CompactString;
use nautilus_core::{EntryFlags, FileEntry, MimeCategory, ProcessIdentity, build_entry_from_path};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub path: PathBuf,
    pub label: CompactString,
}

#[derive(Clone, Debug, Default)]
pub struct UserDirs {
    pub home: PathBuf,
    pub desktop: Option<PathBuf>,
    pub documents: Option<PathBuf>,
    pub downloads: Option<PathBuf>,
    pub music: Option<PathBuf>,
    pub pictures: Option<PathBuf>,
    pub public_share: Option<PathBuf>,
    pub templates: Option<PathBuf>,
    pub videos: Option<PathBuf>,
}

impl UserDirs {
    pub fn load() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let mut dirs = Self {
            home: home.clone(),
            desktop: Some(home.join("Desktop")),
            documents: Some(home.join("Documents")),
            downloads: Some(home.join("Downloads")),
            music: Some(home.join("Music")),
            pictures: Some(home.join("Pictures")),
            public_share: Some(home.join("Public")),
            templates: Some(home.join("Templates")),
            videos: Some(home.join("Videos")),
        };

        if let Some(cfg) = xdg_config_dir()
            && let Ok(content) = fs::read_to_string(cfg.join("user-dirs.dirs"))
        {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let raw = v.trim().trim_matches('"');
                    let expanded = if let Some(rest) = raw.strip_prefix("$HOME/") {
                        home.join(rest)
                    } else if raw == "$HOME" {
                        home.clone()
                    } else {
                        PathBuf::from(raw)
                    };
                    match k.trim() {
                        "XDG_DESKTOP_DIR" => dirs.desktop = Some(expanded),
                        "XDG_DOCUMENTS_DIR" => dirs.documents = Some(expanded),
                        "XDG_DOWNLOAD_DIR" => dirs.downloads = Some(expanded),
                        "XDG_MUSIC_DIR" => dirs.music = Some(expanded),
                        "XDG_PICTURES_DIR" => dirs.pictures = Some(expanded),
                        "XDG_PUBLICSHARE_DIR" => dirs.public_share = Some(expanded),
                        "XDG_TEMPLATES_DIR" => dirs.templates = Some(expanded),
                        "XDG_VIDEOS_DIR" => dirs.videos = Some(expanded),
                        _ => {}
                    }
                }
            }
        }
        dirs
    }

    pub fn special_folder_icon(&self, path: &Path) -> Option<&'static str> {
        if path == self.home {
            Some("user-home")
        } else if self.desktop.as_deref() == Some(path) {
            Some("user-desktop")
        } else if self.documents.as_deref() == Some(path) {
            Some("folder-documents")
        } else if self.downloads.as_deref() == Some(path) {
            Some("folder-download")
        } else if self.music.as_deref() == Some(path) {
            Some("folder-music")
        } else if self.pictures.as_deref() == Some(path) {
            Some("folder-pictures")
        } else if self.public_share.as_deref() == Some(path) {
            Some("folder-publicshare")
        } else if self.templates.as_deref() == Some(path) {
            Some("folder-templates")
        } else if self.videos.as_deref() == Some(path) {
            Some("folder-videos")
        } else {
            None
        }
    }
}

pub fn load_gtk_bookmarks() -> Vec<Bookmark> {
    let Some(cfg) = xdg_config_dir() else {
        return Vec::new();
    };
    let path = cfg.join("gtk-3.0/bookmarks");
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (uri, label_opt) = match line.split_once(' ') {
            Some((u, l)) => (u, Some(l.trim())),
            None => (line, None),
        };
        let Some(raw_path) = uri.strip_prefix("file://") else {
            continue;
        };
        let Ok(decoded) = urlencoding::decode(raw_path) else {
            continue;
        };
        let pb = PathBuf::from(decoded.into_owned());
        let label = match label_opt {
            Some(l) if !l.is_empty() => CompactString::from(l),
            _ => pb
                .file_name()
                .map(|s| CompactString::from(s.to_string_lossy().as_ref()))
                .unwrap_or_else(|| CompactString::from(pb.to_string_lossy().as_ref())),
        };
        out.push(Bookmark { path: pb, label });
    }
    out
}

pub fn save_gtk_bookmarks(bookmarks: &[Bookmark]) -> Result<()> {
    let Some(cfg) = xdg_config_dir() else {
        anyhow::bail!("No XDG_CONFIG_HOME");
    };
    let dir = cfg.join("gtk-3.0");
    fs::create_dir_all(&dir)?;
    let target = dir.join("bookmarks");
    // Preserve non-file:// bookmarks (e.g. sftp://, smb://) instead of silently dropping them
    let preserved_remote: Vec<String> = fs::read_to_string(&target)
        .map(|raw| {
            raw.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with("file://"))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut out = String::new();
    for b in bookmarks {
        let encoded = encode_file_uri_path(&b.path);
        if b.label.is_empty() {
            out.push_str(&format!("{encoded}\n"));
        } else {
            out.push_str(&format!("{encoded} {}\n", b.label));
        }
    }
    for line in preserved_remote {
        out.push_str(&format!("{line}\n"));
    }
    let tmp = dir.join("bookmarks.tmp");
    fs::write(&tmp, out)?;
    fs::rename(&tmp, &target)?;
    Ok(())
}

fn encode_file_uri_path(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::from("file://");
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() || bytes == b"/" {
        out.push('/');
        return out;
    }
    for &b in bytes {
        if b == b'/' || b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

pub fn load_recent_entries(limit: usize) -> Vec<FileEntry> {
    let Some(data_home) = xdg_data_home() else {
        return Vec::new();
    };
    let xbel_path = data_home.join("recently-used.xbel");
    let Ok(xml) = fs::read_to_string(xbel_path) else {
        return Vec::new();
    };

    let mut reader = Reader::from_str(&xml);
    let mut items: Vec<(i64, PathBuf)> = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.name().as_ref() == b"bookmark" => {
                let mut href = None;
                let mut visited = None;
                let mut modified = None;
                for attr in e.attributes().flatten() {
                    let key = attr.key.as_ref();
                    let val = attr.unescape_value().unwrap_or_default().into_owned();
                    match key {
                        b"href" => href = Some(val),
                        b"visited" => visited = Some(val),
                        b"modified" => modified = Some(val),
                        _ => {}
                    }
                }
                if let Some(uri) = href.and_then(|h| h.strip_prefix("file://").map(str::to_string))
                    && let Ok(decoded) = urlencoding::decode(&uri)
                {
                    let ts_str = visited.or(modified).unwrap_or_default();
                    let ts = DateTime::parse_from_rfc3339(&ts_str)
                        .map(|dt| dt.with_timezone(&Utc).timestamp())
                        .unwrap_or(0);
                    items.push((ts, PathBuf::from(decoded.into_owned())));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    items.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
    let id = ProcessIdentity::current();
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    for (_, path) in items {
        if entries.len() >= limit {
            break;
        }
        if !seen.insert(path.clone()) || fs::symlink_metadata(&path).is_err() {
            continue;
        }
        if let Some(mut entry) = build_entry_from_path(&path, id) {
            entry.full_path_override = Some(Box::new(path));
            entries.push(entry);
        }
    }

    entries
}

#[derive(Clone, Debug, Default)]
pub struct StarredStore {
    paths: HashSet<PathBuf>,
}

impl StarredStore {
    fn store_path() -> Option<PathBuf> {
        xdg_data_home().map(|d| d.join("nautilus-rs/starred.json"))
    }

    pub fn load() -> Self {
        let Some(p) = Self::store_path() else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(p) else {
            return Self::default();
        };
        let paths: Vec<PathBuf> = serde_json::from_str(&raw).unwrap_or_default();
        Self {
            paths: paths.into_iter().collect(),
        }
    }

    pub fn save(&self) -> Result<()> {
        let Some(p) = Self::store_path() else {
            return Ok(());
        };
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut list: Vec<&PathBuf> = self.paths.iter().collect();
        list.sort();
        fs::write(p, serde_json::to_string_pretty(&list)?)?;
        Ok(())
    }

    pub fn is_starred(&self, path: &Path) -> bool {
        self.paths.contains(path)
    }

    pub fn toggle(&mut self, path: PathBuf) -> bool {
        let starred = if self.paths.remove(&path) {
            false
        } else {
            self.paths.insert(path);
            true
        };
        let _ = self.save();
        starred
    }

    pub fn entries(&self) -> Vec<FileEntry> {
        let id = ProcessIdentity::current();
        let mut out = Vec::new();
        for p in &self.paths {
            if let Some(mut entry) = build_entry_from_path(p, id) {
                entry.flags.insert(EntryFlags::IS_STARRED);
                entry.full_path_override = Some(Box::new(p.clone()));
                out.push(entry);
            } else if let Some(name) = p.file_name() {
                out.push(FileEntry {
                    name: CompactString::from(name.to_string_lossy().as_ref()),
                    mime_type: None,
                    size: 0,
                    modified_secs: 0,
                    created_secs: 0,
                    mode: 0,
                    uid: 0,
                    gid: 0,
                    flags: EntryFlags::IS_STARRED | EntryFlags::IS_BROKEN_LINK,
                    category: MimeCategory::Unknown,
                    full_path_override: Some(Box::new(p.clone())),
                    symlink_target: None,
                    trash_id: None,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_bookmarks_and_user_dirs() {
        let dirs = UserDirs::load();
        assert!(dirs.home.exists());
        let _ = load_gtk_bookmarks();
        let _ = load_recent_entries(20);
    }
}
