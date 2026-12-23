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
    extract_archive_with_password, list_archive_entries,
};
pub use entry::{
    DirSnapshot, EntryFlags, FileEntry, MimeCategory, SortColumn, SortSpec, format_bytes, nat_cmp,
};
pub use git::{
    GitBackupFile, GitCommitEntry, GitDashboardData, GitFileChange, GitFolderSummary, GitRepoInfo,
    GitStashEntry, find_git_root, git_backup_dir_for, git_checkout_branch, git_commit,
    git_create_archive_backup, git_create_branch, git_create_bundle_backup, git_create_tag,
    git_delete_branch, git_diff_file, git_discard_path, git_fetch, git_init, git_merge_branch,
    git_pull, git_push, git_revert_commit, git_set_remote, git_show_commit, git_stage_all,
    git_stage_path, git_stash_apply, git_stash_drop, git_stash_pop, git_stash_push, git_sync,
    git_unstage_all, git_unstage_path, inspect_git_repo, inspect_git_status_full,
    inspect_git_summary, is_git_repo, list_git_backups, load_git_dashboard,
};
pub use locker::{VAULT_FILE_NAME, is_folder_locked, lock_folder, unlock_folder};
pub use ops::{
    ConflictAction, ConflictPrompt, ConflictResponse, JobKind, JobProgress, UndoAction, UndoStack,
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
