use anyhow::Result;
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
            if let Ok(event) = res
                && let Some(path) = event.paths.into_iter().next()
            {
                let target = path.parent().map(Path::to_path_buf).unwrap_or(path);
                let _ = tx.try_send(WatchEvent::DirChanged(target));
            }
        })?;

        Ok(Self {
            watcher,
            watched_dir: None,
        })
    }

    pub fn watch_dir(&mut self, dir: &Path) -> Result<()> {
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
