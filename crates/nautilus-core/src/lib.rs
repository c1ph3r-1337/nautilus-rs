pub mod archive;
pub mod entry;
pub mod git;
pub mod locker;
pub mod ops;
pub mod scanner;
pub mod search;
pub mod trash;
pub mod watch;

pub use archive::{
    ArchiveFormat, create_archive, create_archive_with_password, extract_archive,
    list_archive_entries,
};
pub use entry::{
    DirSnapshot, EntryFlags, FileEntry, MimeCategory, SortColumn, SortSpec, format_bytes, nat_cmp,
};
pub use git::{GitRepoInfo, inspect_git_repo, is_git_repo};
pub use locker::{VAULT_FILE_NAME, is_folder_locked, lock_folder, unlock_folder};
pub use ops::{
    ConflictAction, ConflictPrompt, JobKind, JobProgress, UndoAction, UndoStack,
    compute_total_size, copy_or_move_items, create_folder, delete_permanently, rename_entry,
    trash_paths, unique_copy_path,
};
pub use scanner::{
    ProcessIdentity, ScanProgress, build_entry_from_path, scan_directory, scan_directory_streaming,
};
pub use search::{SearchEvent, SearchMatch, filter_snapshot, search_recursive};
pub use trash::{
    TrashDirs, TrashMetadata, delete_from_trash, empty_trash, list_trash, move_to_trash,
    restore_from_trash,
};
pub use watch::{DirWatcher, WatchEvent};
