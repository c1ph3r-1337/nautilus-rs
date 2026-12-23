use crate::entry::{DirSnapshot, EntryFlags, FileEntry, MimeCategory};
use anyhow::{Context, Result};
use compact_str::CompactString;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, Debug)]
pub struct ProcessIdentity {
    pub euid: u32,
    pub egid: u32,
}

impl ProcessIdentity {
    pub fn current() -> Self {
        Self {
            euid: rustix::process::geteuid().as_raw(),
            egid: rustix::process::getegid().as_raw(),
        }
    }

    pub fn is_readonly(&self, mode: u32, uid: u32, gid: u32) -> bool {
        if self.euid == 0 {
            return false;
        }
        if uid == self.euid {
            return (mode & 0o200) == 0;
        }
        if gid == self.egid {
            return (mode & 0o020) == 0;
        }
        (mode & 0o002) == 0
    }
}

#[derive(Clone, Debug)]
pub enum ScanProgress {
    Batch {
        entries: Vec<FileEntry>,
        dir_count: usize,
        file_count: usize,
        total_bytes: u64,
    },
    Finished,
}

pub fn scan_directory(path: &Path, cancel: &AtomicBool) -> Result<DirSnapshot> {
    let dir = path.to_path_buf();
    let rd = fs::read_dir(&dir).with_context(|| format!("Failed to read directory {:?}", dir))?;
    let id = ProcessIdentity::current();

    let mut entries = Vec::with_capacity(128);
    let mut total_bytes = 0u64;
    let mut dir_count = 0usize;
    let mut file_count = 0usize;

    for item in rd {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Directory scan cancelled");
        }
        let Ok(de) = item else { continue };
        let Some(entry) = build_entry_from_direntry(&de, id) else {
            continue;
        };
        if entry.is_dir() {
            dir_count += 1;
        } else {
            file_count += 1;
            total_bytes = total_bytes.saturating_add(entry.size);
        }
        entries.push(entry);
    }

    Ok(DirSnapshot {
        dir: Arc::new(dir),
        entries,
        total_bytes,
        dir_count,
        file_count,
    })
}

pub fn scan_directory_streaming(
    path: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: async_channel::Sender<ScanProgress>,
) -> Result<()> {
    let rd = fs::read_dir(&path).with_context(|| format!("Failed to read directory {:?}", path))?;
    let id = ProcessIdentity::current();

    let mut batch = Vec::with_capacity(512);
    let mut dir_count = 0usize;
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;

    for item in rd {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Ok(de) = item else { continue };
        let Some(entry) = build_entry_from_direntry(&de, id) else {
            continue;
        };
        if entry.is_dir() {
            dir_count += 1;
        } else {
            file_count += 1;
            total_bytes = total_bytes.saturating_add(entry.size);
        }
        batch.push(entry);

        if batch.len() >= 512 {
            let chunk = std::mem::replace(&mut batch, Vec::with_capacity(512));
            let _ = tx.send_blocking(ScanProgress::Batch {
                entries: chunk,
                dir_count,
                file_count,
                total_bytes,
            });
            dir_count = 0;
            file_count = 0;
            total_bytes = 0;
        }
    }

    if !batch.is_empty() && !cancel.load(Ordering::Relaxed) {
        let _ = tx.send_blocking(ScanProgress::Batch {
            entries: batch,
            dir_count,
            file_count,
            total_bytes,
        });
    }
    let _ = tx.send_blocking(ScanProgress::Finished);
    Ok(())
}

pub fn build_entry_from_path(path: &Path, id: ProcessIdentity) -> Option<FileEntry> {
    let name_os = path.file_name()?;
    let is_non_utf8 = name_os.to_str().is_none();
    let name = CompactString::from(name_os.to_string_lossy().as_ref());
    let lmeta = fs::symlink_metadata(path).ok()?;
    let mut entry = build_entry_inner(name, path, lmeta, id);
    if is_non_utf8 {
        entry.full_path_override = Some(Box::new(path.to_path_buf()));
    }
    Some(entry)
}

fn build_entry_from_direntry(de: &fs::DirEntry, id: ProcessIdentity) -> Option<FileEntry> {
    let name_os = de.file_name();
    let is_non_utf8 = name_os.to_str().is_none();
    let name = CompactString::from(name_os.to_string_lossy().as_ref());
    let path = de.path();
    let lmeta = fs::symlink_metadata(&path).ok()?;
    let mut entry = build_entry_inner(name, &path, lmeta, id);
    if is_non_utf8 {
        entry.full_path_override = Some(Box::new(path));
    }
    Some(entry)
}

fn build_entry_inner(
    name: CompactString,
    path: &Path,
    lmeta: fs::Metadata,
    id: ProcessIdentity,
) -> FileEntry {
    let mut flags = EntryFlags::empty();
    if name.starts_with('.') {
        flags.insert(EntryFlags::IS_HIDDEN);
    }

    let is_symlink = lmeta.file_type().is_symlink();
    let mut symlink_target = None;
    let effective_meta = if is_symlink {
        flags.insert(EntryFlags::IS_SYMLINK);
        if let Ok(target) = fs::read_link(path) {
            symlink_target = Some(Box::new(target));
        }
        match fs::metadata(path) {
            Ok(target_meta) => target_meta,
            Err(_) => {
                flags.insert(EntryFlags::IS_BROKEN_LINK);
                lmeta
            }
        }
    } else {
        lmeta
    };

    let is_dir = effective_meta.is_dir();
    if is_dir {
        flags.insert(EntryFlags::IS_DIR);
        if crate::locker::is_folder_locked(path) {
            flags.insert(EntryFlags::IS_LOCKED);
        } else if crate::git::is_git_repo(path) {
            flags.insert(EntryFlags::IS_GIT_REPO);
        }
    }

    let mode = effective_meta.permissions().mode();
    let uid = effective_meta.uid();
    let gid = effective_meta.gid();

    if !is_dir && (mode & 0o111) != 0 {
        flags.insert(EntryFlags::IS_EXECUTABLE);
    }
    if id.is_readonly(mode, uid, gid) {
        flags.insert(EntryFlags::IS_READONLY);
    }

    let modified_secs = effective_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let created_secs = effective_meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(modified_secs);

    let category = if is_dir {
        MimeCategory::Folder
    } else {
        let ext = name
            .rfind('.')
            .filter(|&dot| dot > 0 && dot + 1 < name.len())
            .map(|dot| &name[dot + 1..]);
        match ext {
            Some(ext) => {
                let cat = MimeCategory::from_extension(ext);
                if cat == MimeCategory::Unknown && flags.contains(EntryFlags::IS_EXECUTABLE) {
                    MimeCategory::Executable
                } else {
                    cat
                }
            }
            None => {
                if flags.contains(EntryFlags::IS_EXECUTABLE) {
                    MimeCategory::Executable
                } else {
                    MimeCategory::Unknown
                }
            }
        }
    };

    FileEntry {
        name,
        mime_type: None,
        size: if is_dir { 0 } else { effective_meta.len() },
        modified_secs,
        created_secs,
        mode,
        uid,
        gid,
        flags,
        category,
        full_path_override: None,
        symlink_target,
        trash_id: None,
    }
}
