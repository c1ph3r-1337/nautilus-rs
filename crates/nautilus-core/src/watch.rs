use anyhow::Result;
use notify::event::{EventKind, ModifyKind};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub enum WatchEvent {
    DirChanged(PathBuf),
}

pub struct DirWatcher {
    watcher: RecommendedWatcher,
    watched_dir: Option<PathBuf>,
}

impl DirWatcher {
    pub fn new(tx: async_channel::Sender<WatchEvent>) -> Result<Self> {
        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            // Ignore read/open/close-nowrite access events so our own directory scans
            // and git/thumbnail reads never trigger an infinite reload/flicker loop.
            let is_mutation = matches!(
                event.kind,
                EventKind::Create(_)
                    | EventKind::Remove(_)
                    | EventKind::Modify(
                        ModifyKind::Name(_)
                            | ModifyKind::Data(_)
                            | ModifyKind::Metadata(_)
                            | ModifyKind::Any
                    )
            );
            if !is_mutation {
                return;
            }
            if let Some(path) = event.paths.into_iter().next() {
                let target = if path.is_dir() && path.parent().is_none() {
                    path
                } else {
                    path.parent().map(Path::to_path_buf).unwrap_or(path)
                };
                let _ = tx.try_send(WatchEvent::DirChanged(target));
            }
        })?;

        Ok(Self {
            watcher,
            watched_dir: None,
        })
    }

    pub fn watch_dir(&mut self, dir: &Path) -> Result<()> {
        if self.watched_dir.as_deref() == Some(dir) {
            return Ok(());
        }
        if let Some(prev) = self.watched_dir.take() {
            let _ = self.watcher.unwatch(&prev);
        }
        if dir.exists() {
            self.watcher.watch(dir, RecursiveMode::NonRecursive)?;
            self.watched_dir = Some(dir.to_path_buf());
        }
        Ok(())
    }
}
