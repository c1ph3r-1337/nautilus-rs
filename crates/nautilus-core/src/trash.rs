use crate::entry::{EntryFlags, FileEntry, MimeCategory};
use crate::scanner::ProcessIdentity;
use anyhow::{Context, Result};
use chrono::Local;
use compact_str::CompactString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug)]
pub struct TrashDirs {
    pub root: PathBuf,
    pub files: PathBuf,
    pub info: PathBuf,
}

impl TrashDirs {
    pub fn home_default() -> Result<Self> {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .context("Cannot resolve XDG_DATA_HOME or HOME")?;
        Ok(Self::from_root(data_home.join("Trash")))
    }

    pub fn from_root(root: PathBuf) -> Self {
        Self {
            files: root.join("files"),
            info: root.join("info"),
            root,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        fs::create_dir_all(&self.files)?;
        fs::create_dir_all(&self.info)?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct TrashMetadata {
    pub id: CompactString,
    pub original_path: PathBuf,
    pub deletion_date: CompactString,
    pub file_path: PathBuf,
    pub info_path: PathBuf,
}

pub fn move_to_trash(path: &Path, trash: &TrashDirs) -> Result<TrashMetadata> {
    trash.ensure()?;
    let abs_path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let file_name = abs_path
        .file_name()
        .context("Cannot trash path without filename")?
        .to_string_lossy();

    let stem = Path::new(file_name.as_ref())
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name.as_ref());
    let ext = Path::new(file_name.as_ref())
        .extension()
        .and_then(|s| s.to_str());

    let encoded_path = encode_trash_path(&abs_path);
    let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();

    let mut attempt = 0usize;
    let (trash_id, info_path, mut info_file) = loop {
        let candidate_id = if attempt == 0 {
            file_name.to_string()
        } else if let Some(ext) = ext {
            format!("{stem}.{attempt}.{ext}")
        } else {
            format!("{stem}.{attempt}")
        };
        let info_candidate = trash.info.join(format!("{candidate_id}.trashinfo"));
        let file_candidate = trash.files.join(&candidate_id);

        if !file_candidate.exists() {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&info_candidate)
            {
                Ok(f) => break (candidate_id, info_candidate, f),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        attempt += 1;
    };

    if let Err(err) = writeln!(
        info_file,
        "[Trash Info]\nPath={encoded_path}\nDeletionDate={now}"
    ) {
        let _ = fs::remove_file(&info_path);
        return Err(err.into());
    }
    drop(info_file);

    let dest_file = trash.files.join(&trash_id);
    if let Err(err) = move_path_cross_fs(&abs_path, &dest_file) {
        let _ = fs::remove_file(&info_path);
        return Err(err);
    }

    Ok(TrashMetadata {
        id: CompactString::from(trash_id),
        original_path: abs_path,
        deletion_date: CompactString::from(now),
        file_path: dest_file,
        info_path,
    })
}

pub fn list_trash(trash: &TrashDirs) -> Result<Vec<(TrashMetadata, FileEntry)>> {
    if !trash.info.exists() {
        return Ok(Vec::new());
    }
    let id = ProcessIdentity::current();
    let mut items = Vec::new();

    for entry in fs::read_dir(&trash.info)? {
        let Ok(entry) = entry else { continue };
        let info_path = entry.path();
        if info_path.extension().and_then(|s| s.to_str()) != Some("trashinfo") {
            continue;
        }
        let Some(trash_id) = info_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(CompactString::from)
        else {
            continue;
        };
        let file_path = trash.files.join(trash_id.as_str());
        if !file_path.exists() && fs::symlink_metadata(&file_path).is_err() {
            continue;
        }
        let Ok(content) = fs::read_to_string(&info_path) else {
            continue;
        };
        let Some((original_path, deletion_date)) = parse_trashinfo(&content) else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(&file_path) else {
            continue;
        };
        let is_dir = meta.is_dir();
        let mode = meta.permissions().mode();
        let mut flags = EntryFlags::empty();
        if is_dir {
            flags.insert(EntryFlags::IS_DIR);
        }
        if meta.file_type().is_symlink() {
            flags.insert(EntryFlags::IS_SYMLINK);
        }
        if id.is_readonly(mode, meta.uid(), meta.gid()) {
            flags.insert(EntryFlags::IS_READONLY);
        }
        let modified_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let display_name = original_path
            .file_name()
            .map(|n| CompactString::from(n.to_string_lossy().as_ref()))
            .unwrap_or_else(|| trash_id.clone());

        let category = if is_dir {
            MimeCategory::Folder
        } else {
            Path::new(display_name.as_str())
                .extension()
                .and_then(|e| e.to_str())
                .map(MimeCategory::from_extension)
                .unwrap_or(MimeCategory::Unknown)
        };

        let fe = FileEntry {
            name: display_name,
            mime_type: None,
            size: if is_dir { 0 } else { meta.len() },
            modified_secs,
            created_secs: modified_secs,
            mode,
            uid: meta.uid(),
            gid: meta.gid(),
            flags,
            category,
            full_path_override: Some(Box::new(file_path.clone())),
            symlink_target: None,
            trash_id: Some(trash_id.clone()),
        };

        items.push((
            TrashMetadata {
                id: trash_id,
                original_path,
                deletion_date,
                file_path,
                info_path,
            },
            fe,
        ));
    }

    Ok(items)
}

pub fn restore_from_trash(trash_id: &str, trash: &TrashDirs) -> Result<PathBuf> {
    let info_path = trash.info.join(format!("{trash_id}.trashinfo"));
    let src_path = trash.files.join(trash_id);
    let content = fs::read_to_string(&info_path)
        .with_context(|| format!("Missing trashinfo for {trash_id}"))?;
    let (original_path, _) = parse_trashinfo(&content).context("Malformed .trashinfo")?;

    if let Some(parent) = original_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let dest = if original_path.exists() {
        crate::ops::unique_copy_path(&original_path)
    } else {
        original_path
    };

    move_path_cross_fs(&src_path, &dest)?;
    let _ = fs::remove_file(&info_path);
    Ok(dest)
}

pub fn delete_from_trash(trash_id: &str, trash: &TrashDirs) -> Result<()> {
    let info_path = trash.info.join(format!("{trash_id}.trashinfo"));
    let file_path = trash.files.join(trash_id);
    if let Ok(meta) = fs::symlink_metadata(&file_path) {
        if meta.is_dir() {
            fs::remove_dir_all(&file_path)?;
        } else {
            fs::remove_file(&file_path)?;
        }
    }
    if info_path.exists() {
        fs::remove_file(&info_path)?;
    }
    Ok(())
}

pub fn empty_trash(trash: &TrashDirs) -> Result<()> {
    for (meta, _) in list_trash(trash)? {
        delete_from_trash(meta.id.as_str(), trash)?;
    }
    Ok(())
}

fn encode_trash_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::with_capacity(s.len());
    for seg in s.split('/') {
        if !out.is_empty() || s.starts_with('/') {
            if out.is_empty() && seg.is_empty() {
                continue;
            }
            out.push('/');
        }
        out.push_str(&urlencoding::encode(seg));
    }
    if out.is_empty() {
        "/".to_string()
    } else {
        out
    }
}

fn parse_trashinfo(content: &str) -> Option<(PathBuf, CompactString)> {
    let mut path = None;
    let mut date = None;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("Path=") {
            let decoded = urlencoding::decode(rest.trim()).ok()?;
            path = Some(PathBuf::from(decoded.into_owned()));
        } else if let Some(rest) = line.strip_prefix("DeletionDate=") {
            date = Some(CompactString::from(rest.trim()));
        }
    }
    Some((path?, date.unwrap_or_default()))
}

pub(crate) fn move_path_cross_fs(src: &Path, dst: &Path) -> Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err) if err.raw_os_error() == Some(18) /* EXDEV */ => {
            copy_recursive_simple(src, dst)?;
            let meta = fs::symlink_metadata(src)?;
            if meta.is_dir() {
                fs::remove_dir_all(src)?;
            } else {
                fs::remove_file(src)?;
            }
            Ok(())
        }
        Err(err) => Err(err.into()),
    }
}

fn copy_recursive_simple(src: &Path, dst: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src)?;
        std::os::unix::fs::symlink(target, dst)?;
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive_simple(&entry.path(), &dst.join(entry.file_name()))?;
        }
        let _ = fs::set_permissions(dst, meta.permissions());
    } else {
        fs::copy(src, dst)?;
        let _ = fs::set_permissions(dst, meta.permissions());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_roundtrip_and_collision_handling() {
        let tmp = tempfile::tempdir().unwrap();
        let trash = TrashDirs::from_root(tmp.path().join("Trash"));
        let work = tmp.path().join("work");
        fs::create_dir_all(&work).unwrap();

        let f1 = work.join("notes.txt");
        fs::write(&f1, "hello v1").unwrap();
        let m1 = move_to_trash(&f1, &trash).unwrap();
        assert!(!f1.exists());

        fs::write(&f1, "hello v2").unwrap();
        let m2 = move_to_trash(&f1, &trash).unwrap();
        assert_ne!(m1.id, m2.id);

        let listed = list_trash(&trash).unwrap();
        assert_eq!(listed.len(), 2);

        let restored = restore_from_trash(m1.id.as_str(), &trash).unwrap();
        assert_eq!(fs::read_to_string(restored).unwrap(), "hello v1");

        empty_trash(&trash).unwrap();
        assert!(list_trash(&trash).unwrap().is_empty());
    }
}
