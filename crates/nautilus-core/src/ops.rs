use crate::trash::{TrashDirs, move_path_cross_fs, move_to_trash, restore_from_trash};
use anyhow::{Context, Result};
use compact_str::CompactString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictAction {
    Overwrite,
    Skip,
    RenameAuto,
    Cancel,
}

#[derive(Clone, Debug)]
pub struct ConflictPrompt {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub src_size: u64,
    pub dst_size: u64,
}

#[derive(Clone, Debug)]
pub enum JobKind {
    Copy,
    Move,
    Trash,
    Restore,
    Delete,
    Compress,
    Extract,
}

#[derive(Clone, Debug)]
pub struct JobProgress {
    pub job_id: u64,
    pub kind: JobKind,
    pub label: CompactString,
    pub current_item: CompactString,
    pub items_done: usize,
    pub items_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub finished: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum UndoAction {
    Rename { from: PathBuf, to: PathBuf },
    Mkdir { created: PathBuf },
    MkdirRestore { path: PathBuf },
    Move { pairs: Vec<(PathBuf, PathBuf)> },
    Copy { created: Vec<PathBuf> },
    CopyTrashed { trashed_ids: Vec<CompactString> },
    Trash { trashed_ids: Vec<CompactString> },
    Restore { paths: Vec<PathBuf> },
}

#[derive(Default, Debug)]
pub struct UndoStack {
    undo: Vec<UndoAction>,
    redo: Vec<UndoAction>,
}

impl UndoStack {
    pub fn push(&mut self, action: UndoAction) {
        self.undo.push(action);
        self.redo.clear();
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, trash: &TrashDirs) -> Result<Option<String>> {
        let Some(action) = self.undo.pop() else {
            return Ok(None);
        };
        let (inverse, msg) = Self::apply_action(action, trash, false)?;
        self.redo.push(inverse);
        Ok(Some(msg))
    }

    pub fn redo(&mut self, trash: &TrashDirs) -> Result<Option<String>> {
        let Some(action) = self.redo.pop() else {
            return Ok(None);
        };
        let (inverse, msg) = Self::apply_action(action, trash, true)?;
        self.undo.push(inverse);
        Ok(Some(msg))
    }

    fn apply_action(
        action: UndoAction,
        trash: &TrashDirs,
        is_redo: bool,
    ) -> Result<(UndoAction, String)> {
        let prefix = if is_redo { "Redid" } else { "Undid" };
        match action {
            UndoAction::Rename { from, to } => {
                fs::rename(&to, &from)?;
                Ok((
                    UndoAction::Rename { from: to, to: from },
                    format!("{prefix} rename"),
                ))
            }
            UndoAction::Mkdir { created } => {
                if fs::remove_dir(&created).is_ok() {
                    Ok((
                        UndoAction::MkdirRestore { path: created },
                        format!("{prefix} folder creation"),
                    ))
                } else {
                    let ids = trash_paths(std::slice::from_ref(&created), trash)?;
                    Ok((
                        UndoAction::Trash { trashed_ids: ids },
                        format!("{prefix} folder creation (moved to Trash)"),
                    ))
                }
            }
            UndoAction::MkdirRestore { path } => {
                fs::create_dir_all(&path)?;
                Ok((
                    UndoAction::Mkdir { created: path },
                    format!("{prefix} folder creation"),
                ))
            }
            UndoAction::Move { pairs } => {
                let mut reverse = Vec::with_capacity(pairs.len());
                for (src, dst) in pairs {
                    move_path_cross_fs(&dst, &src)?;
                    reverse.push((dst, src));
                }
                Ok((UndoAction::Move { pairs: reverse }, format!("{prefix} move")))
            }
            UndoAction::Copy { created } => {
                let ids = trash_paths(&created, trash)?;
                Ok((
                    UndoAction::CopyTrashed { trashed_ids: ids },
                    format!("{prefix} copy"),
                ))
            }
            UndoAction::CopyTrashed { trashed_ids } => {
                let mut restored = Vec::with_capacity(trashed_ids.len());
                for id in trashed_ids {
                    restored.push(restore_from_trash(id.as_str(), trash)?);
                }
                Ok((UndoAction::Copy { created: restored }, format!("{prefix} copy")))
            }
            UndoAction::Trash { trashed_ids } => {
                let mut restored_paths = Vec::with_capacity(trashed_ids.len());
                for id in trashed_ids {
                    restored_paths.push(restore_from_trash(id.as_str(), trash)?);
                }
                Ok((
                    UndoAction::Restore {
                        paths: restored_paths,
                    },
                    if is_redo {
                        "Redid Trash restore".to_string()
                    } else {
                        "Restored from Trash".to_string()
                    },
                ))
            }
            UndoAction::Restore { paths } => {
                let ids = trash_paths(&paths, trash)?;
                Ok((
                    UndoAction::Trash { trashed_ids: ids },
                    if is_redo {
                        "Moved back to Trash".to_string()
                    } else {
                        "Undid Trash restore".to_string()
                    },
                ))
            }
        }
    }
}

pub fn unique_copy_path(dest: &Path) -> PathBuf {
    if !dest.exists() && fs::symlink_metadata(dest).is_err() {
        return dest.to_path_buf();
    }
    let parent = dest.parent().unwrap_or_else(|| Path::new("/"));
    let file_name = dest
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".to_string());

    let (stem, ext) = match file_name.rfind('.') {
        Some(dot) if dot > 0 => (&file_name[..dot], Some(&file_name[dot..])),
        _ => (file_name.as_str(), None),
    };

    for i in 1..10_000 {
        let candidate_name = match (i, ext) {
            (1, Some(ext)) => format!("{stem} (copy){ext}"),
            (1, None) => format!("{stem} (copy)"),
            (n, Some(ext)) => format!("{stem} (copy {n}){ext}"),
            (n, None) => format!("{stem} (copy {n})"),
        };
        let candidate = parent.join(candidate_name);
        if !candidate.exists() && fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    dest.to_path_buf()
}

pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    let trimmed = name.trim();
    anyhow::ensure!(!trimmed.is_empty() && !trimmed.contains('/'), "Invalid folder name");
    let target = parent.join(trimmed);
    fs::create_dir(&target).with_context(|| format!("Failed to create {:?}", target))?;
    Ok(target)
}

pub fn rename_entry(path: &Path, new_name: &str) -> Result<PathBuf> {
    let trimmed = new_name.trim();
    anyhow::ensure!(!trimmed.is_empty() && !trimmed.contains('/'), "Invalid filename");
    let parent = path.parent().context("Path has no parent")?;
    let target = parent.join(trimmed);
    anyhow::ensure!(
        !target.exists() && fs::symlink_metadata(&target).is_err(),
        "Destination already exists"
    );
    fs::rename(path, &target)?;
    Ok(target)
}

pub fn delete_permanently(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn trash_paths(paths: &[PathBuf], trash: &TrashDirs) -> Result<Vec<CompactString>> {
    let mut ids = Vec::with_capacity(paths.len());
    for path in paths {
        let meta = move_to_trash(path, trash)?;
        ids.push(meta.id);
    }
    Ok(ids)
}

pub fn compute_total_size(paths: &[PathBuf], cancel: &AtomicBool) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut count = 0usize;
    let mut stack = paths.to_vec();
    while let Some(p) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        count += 1;
        if meta.is_dir() {
            if let Ok(rd) = fs::read_dir(&p) {
                for entry in rd.flatten() {
                    stack.push(entry.path());
                }
            }
        } else {
            bytes = bytes.saturating_add(meta.len());
        }
    }
    (bytes, count)
}

pub fn copy_or_move_items<F, C>(
    sources: &[PathBuf],
    dest_dir: &Path,
    is_move: bool,
    cancel: &Arc<AtomicBool>,
    mut on_progress: F,
    mut on_conflict: C,
) -> Result<Vec<(PathBuf, PathBuf)>>
where
    F: FnMut(usize, usize, u64, u64, &str),
    C: FnMut(ConflictPrompt) -> ConflictAction,
{
    let (bytes_total, items_total) = compute_total_size(sources, cancel);
    let mut bytes_done = 0u64;
    let mut items_done = 0usize;
    let mut moved_pairs = Vec::new();
    let mut global_action: Option<ConflictAction> = None;

    for src in sources {
        if cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Operation cancelled");
        }
        let Some(name) = src.file_name() else {
            continue;
        };
        let mut dst = dest_dir.join(name);

        if dst == *src {
            if is_move {
                continue;
            }
            dst = unique_copy_path(&dst);
        } else if dst.exists() || fs::symlink_metadata(&dst).is_ok() {
            let action = if let Some(cached) = global_action {
                cached
            } else {
                let src_size = fs::symlink_metadata(src).map(|m| m.len()).unwrap_or(0);
                let dst_size = fs::symlink_metadata(&dst).map(|m| m.len()).unwrap_or(0);
                let chosen = on_conflict(ConflictPrompt {
                    source: src.clone(),
                    destination: dst.clone(),
                    src_size,
                    dst_size,
                });
                if matches!(chosen, ConflictAction::Cancel) {
                    anyhow::bail!("Operation cancelled");
                }
                if chosen != ConflictAction::RenameAuto {
                    global_action = Some(chosen);
                }
                chosen
            };

            match action {
                ConflictAction::Skip => {
                    items_done += 1;
                    continue;
                }
                ConflictAction::RenameAuto => {
                    dst = unique_copy_path(&dst);
                }
                ConflictAction::Overwrite => {}
                ConflictAction::Cancel => anyhow::bail!("Operation cancelled"),
            }
        }

        if is_move
            && !dst.exists()
            && fs::rename(src, &dst).is_ok()
        {
            items_done += 1;
            moved_pairs.push((src.clone(), dst));
            on_progress(
                items_done,
                items_total,
                bytes_done,
                bytes_total,
                &name.to_string_lossy(),
            );
            continue;
        }

        copy_node(
            src,
            &dst,
            cancel,
            &mut items_done,
            items_total,
            &mut bytes_done,
            bytes_total,
            &mut on_progress,
        )?;

        if is_move {
            delete_permanently(src)?;
        }
        moved_pairs.push((src.clone(), dst));
    }

    Ok(moved_pairs)
}

#[allow(clippy::too_many_arguments)]
fn copy_node<F>(
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    items_done: &mut usize,
    items_total: usize,
    bytes_done: &mut u64,
    bytes_total: u64,
    on_progress: &mut F,
) -> Result<()>
where
    F: FnMut(usize, usize, u64, u64, &str),
{
    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("Operation cancelled");
    }
    let meta = fs::symlink_metadata(src)?;
    let label = src
        .file_name()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    if meta.file_type().is_symlink() {
        if dst.exists() || fs::symlink_metadata(dst).is_ok() {
            let _ = fs::remove_file(dst);
        }
        let target = fs::read_link(src)?;
        std::os::unix::fs::symlink(target, dst)?;
        *items_done += 1;
        on_progress(*items_done, items_total, *bytes_done, bytes_total, &label);
        return Ok(());
    }

    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        *items_done += 1;
        on_progress(*items_done, items_total, *bytes_done, bytes_total, &label);
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_node(
                &entry.path(),
                &dst.join(entry.file_name()),
                cancel,
                items_done,
                items_total,
                bytes_done,
                bytes_total,
                on_progress,
            )?;
        }
        let _ = fs::set_permissions(dst, meta.permissions());
    } else {
        let mut reader = fs::File::open(src)?;
        let mut writer = fs::File::create(dst)?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = fs::remove_file(dst);
                anyhow::bail!("Operation cancelled");
            }
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
            *bytes_done = bytes_done.saturating_add(n as u64);
            on_progress(*items_done, items_total, *bytes_done, bytes_total, &label);
        }
        let _ = fs::set_permissions(dst, meta.permissions());
        *items_done += 1;
        on_progress(*items_done, items_total, *bytes_done, bytes_total, &label);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_conflict_rename_and_undo_rename() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src");
        let dst_dir = tmp.path().join("dst");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();

        let src_file = src_dir.join("report.md");
        fs::write(&src_file, "new").unwrap();
        fs::write(dst_dir.join("report.md"), "old").unwrap();

        let cancel = Arc::new(AtomicBool::new(false));
        copy_or_move_items(
            &[src_file],
            &dst_dir,
            false,
            &cancel,
            |_, _, _, _, _| {},
            |_| ConflictAction::RenameAuto,
        )
        .unwrap();

        assert!(dst_dir.join("report (copy).md").exists());
        let renamed = rename_entry(&dst_dir.join("report (copy).md"), "final.md").unwrap();
        assert!(renamed.ends_with("final.md"));
    }

    #[test]
    fn undo_and_redo_copy_move_trash_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src");
        let dst_dir = tmp.path().join("dst");
        let trash = TrashDirs::from_root(tmp.path().join("Trash"));
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();

        let file_a = src_dir.join("a.txt");
        fs::write(&file_a, "alpha").unwrap();

        let cancel = Arc::new(AtomicBool::new(false));
        let copied = copy_or_move_items(
            std::slice::from_ref(&file_a),
            &dst_dir,
            false,
            &cancel,
            |_, _, _, _, _| {},
            |_| ConflictAction::Overwrite,
        )
        .unwrap();
        assert_eq!(copied.len(), 1);
        let dst_a = copied[0].1.clone();
        assert!(dst_a.exists());

        let mut stack = UndoStack::default();
        stack.push(UndoAction::Copy {
            created: vec![dst_a.clone()],
        });
        assert!(stack.undo(&trash).unwrap().is_some());
        assert!(!dst_a.exists());
        assert!(stack.redo(&trash).unwrap().is_some());
        assert!(dst_a.exists());

        let moved = copy_or_move_items(
            std::slice::from_ref(&file_a),
            &dst_dir,
            true,
            &cancel,
            |_, _, _, _, _| {},
            |_| ConflictAction::RenameAuto,
        )
        .unwrap();
        assert!(!file_a.exists());
        stack.push(UndoAction::Move { pairs: moved });
        assert!(stack.undo(&trash).unwrap().is_some());
        assert!(file_a.exists());
        assert!(stack.redo(&trash).unwrap().is_some());
        assert!(!file_a.exists());
    }
}
