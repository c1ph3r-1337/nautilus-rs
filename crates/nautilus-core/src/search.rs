use crate::entry::{DirSnapshot, FileEntry};
use crate::scanner::{ProcessIdentity, build_entry_from_path};
use ignore::{WalkBuilder, WalkState};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Clone, Debug)]
pub struct SearchMatch {
    pub entry: FileEntry,
    pub score: u32,
}

#[derive(Clone, Debug)]
pub enum SearchEvent {
    Batch(Vec<SearchMatch>),
    Finished,
}

/// Instant <1ms fuzzy match over the already-loaded directory snapshot.
pub fn filter_snapshot(snapshot: &DirSnapshot, query: &str, show_hidden: bool) -> Vec<(usize, u32)> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(trimmed, CaseMatching::Smart, Normalization::Smart);
    let mut buf = Vec::new();
    let mut matches = Vec::new();

    for (idx, entry) in snapshot.entries.iter().enumerate() {
        if !show_hidden && entry.is_hidden() {
            continue;
        }
        let haystack = Utf32Str::new(entry.name.as_str(), &mut buf);
        if let Some(score) = pattern.score(haystack, &mut matcher) {
            matches.push((idx, score));
        }
    }

    matches.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    matches
}

/// Multi-threaded parallel recursive search with instant cancellation and live batch streaming.
pub fn search_recursive(
    root: PathBuf,
    query: String,
    include_hidden: bool,
    max_depth: Option<usize>,
    max_results: usize,
    cancel: Arc<AtomicBool>,
    tx: async_channel::Sender<SearchEvent>,
) {
    let trimmed = query.trim().to_string();
    if trimmed.is_empty() {
        let _ = tx.send_blocking(SearchEvent::Finished);
        return;
    }

    let id = ProcessIdentity::current();
    let total_sent = Arc::new(AtomicUsize::new(0));
    let pattern = Arc::new(Pattern::parse(
        &trimmed,
        CaseMatching::Smart,
        Normalization::Smart,
    ));

    let mut builder = WalkBuilder::new(&root);
    builder
        .hidden(!include_hidden)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .ignore(false)
        .parents(false)
        .follow_links(false)
        .threads(num_cpus_bounded());

    if let Some(d) = max_depth {
        builder.max_depth(Some(d));
    }

    builder.build_parallel().run(|| {
        struct BatchFlusher {
            batch: Vec<SearchMatch>,
            tx: async_channel::Sender<SearchEvent>,
        }
        impl Drop for BatchFlusher {
            fn drop(&mut self) {
                if !self.batch.is_empty() {
                    let chunk = std::mem::take(&mut self.batch);
                    let _ = self.tx.send_blocking(SearchEvent::Batch(chunk));
                }
            }
        }

        let cancel = cancel.clone();
        let tx = tx.clone();
        let total_sent = total_sent.clone();
        let pattern = pattern.clone();
        let mut matcher = Matcher::new(Config::DEFAULT);
        let mut buf = Vec::new();
        let mut flusher = BatchFlusher {
            batch: Vec::with_capacity(24),
            tx: tx.clone(),
        };

        Box::new(move |result| {
            if cancel.load(Ordering::Relaxed) || total_sent.load(Ordering::Relaxed) >= max_results {
                return WalkState::Quit;
            }
            let Ok(dent) = result else {
                return WalkState::Continue;
            };
            if dent.depth() == 0 {
                return WalkState::Continue;
            }
            let path = dent.path();
            let Some(name_os) = path.file_name() else {
                return WalkState::Continue;
            };
            let name_lossy = name_os.to_string_lossy();
            let haystack = Utf32Str::new(name_lossy.as_ref(), &mut buf);
            let Some(score) = pattern.score(haystack, &mut matcher) else {
                return WalkState::Continue;
            };

            if let Some(mut entry) = build_entry_from_path(path, id) {
                entry.full_path_override = Some(Box::new(path.to_path_buf()));
                flusher.batch.push(SearchMatch { entry, score });
                if total_sent.fetch_add(1, Ordering::Relaxed) >= max_results {
                    let chunk = std::mem::take(&mut flusher.batch);
                    if !chunk.is_empty() {
                        let _ = tx.send_blocking(SearchEvent::Batch(chunk));
                    }
                    return WalkState::Quit;
                }
                if flusher.batch.len() >= 16 {
                    let chunk = std::mem::replace(&mut flusher.batch, Vec::with_capacity(24));
                    if tx.send_blocking(SearchEvent::Batch(chunk)).is_err() {
                        return WalkState::Quit;
                    }
                }
            }
            WalkState::Continue
        })
    });

    let _ = tx.send_blocking(SearchEvent::Finished);
}

fn num_cpus_bounded() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8))
        .unwrap_or(4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::scan_directory;
    use std::fs;

    #[test]
    fn recursive_search_finds_nested_files() {
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("nested/deep");
        fs::create_dir_all(&sub).unwrap();
        fs::write(tmp.path().join("readme.md"), "top").unwrap();
        fs::write(sub.join("target_report.txt"), "found").unwrap();

        let snap = scan_directory(tmp.path(), &AtomicBool::new(false)).unwrap();
        let local = filter_snapshot(&snap, "read", false);
        assert_eq!(local.len(), 1);

        let (tx, rx) = async_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        search_recursive(
            tmp.path().to_path_buf(),
            "target_rep".into(),
            false,
            None,
            100,
            cancel,
            tx,
        );
        let mut found = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let SearchEvent::Batch(b) = ev {
                found.extend(b);
            }
        }
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].entry.name.as_str(), "target_report.txt");
    }
}
