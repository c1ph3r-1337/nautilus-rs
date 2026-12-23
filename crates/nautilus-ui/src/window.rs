use crate::actions::*;
use crate::assets::XdgIconAssets;
use crate::state::*;
use crate::text_input::TextInput;
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, CursorStyle, Entity, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, Pixels, Point, SharedString, Window, div, prelude::*, px, rgb,
};
use nautilus_core::{
    ArchiveFormat, ConflictAction, ConflictResponse, DirSnapshot, DirWatcher, FileEntry,
    GitFileChange, GitFolderSummary, JobKind, JobProgress, ScanProgress, SearchEvent, SortColumn,
    TrashDirs, UndoAction, UndoStack, WatchEvent, copy_or_move_items, create_archive_with_password,
    create_folder, delete_from_trash, delete_permanently, empty_trash, extract_archive,
    filter_snapshot, git_backup_dir_for, git_checkout_branch, git_commit,
    git_create_archive_backup, git_create_branch, git_create_bundle_backup, git_create_tag,
    git_delete_branch, git_diff_file, git_discard_path, git_fetch, git_init, git_merge_branch,
    git_pull, git_push, git_revert_commit, git_set_remote, git_show_commit, git_stage_all,
    git_stage_path, git_stash_apply, git_stash_drop, git_stash_pop, git_stash_push, git_sync,
    git_unstage_all, git_unstage_path, inspect_git_repo, inspect_git_status_full,
    inspect_git_summary, is_folder_locked, list_archive_entries, list_trash, load_git_dashboard,
    lock_folder, rename_entry, restore_from_trash, scan_directory_streaming, search_recursive,
    trash_paths, unlock_folder,
};
use nautilus_thumbs::{ThumbKey, ThumbnailManager};
use nautilus_xdg::{
    Bookmark, DesktopRegistry, FileManagerRequest, IconIndex, PortalChooserKind, StarredStore,
    ThemePalette, UserDirs, VolumeInfo, eject_drive, launch_with_app, list_volumes,
    load_gtk_bookmarks, load_recent_entries, mount_volume, open_default, open_in_terminal,
    save_gtk_bookmarks, unmount_volume,
};
use parking_lot::RwLock;
use std::cell::Cell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use zeroize::Zeroizing;

pub struct NautilusWindow {
    pub focus_handle: FocusHandle,
    pub theme: ThemePalette,
    pub user_dirs: UserDirs,
    pub icon_index: Arc<RwLock<IconIndex>>,
    pub assets: Arc<XdgIconAssets>,
    desktop_registry: OnceLock<Arc<DesktopRegistry>>,
    pub bookmarks: Vec<Bookmark>,
    pub starred: StarredStore,
    pub volumes: Vec<VolumeInfo>,
    pub thumbs: ThumbnailManager,
    pub trash_dirs: TrashDirs,

    pub tabs: Vec<TabState>,
    pub active_tab: usize,
    pub next_tab_id: u64,

    pub prefs: PreferencesState,
    pub clipboard: ClipboardState,
    pub undo_stack: UndoStack,

    pub editing_path: bool,
    pub path_input: Entity<TextInput>,
    pub search_input: Entity<TextInput>,
    pub modal_input: Entity<TextInput>,
    pub modal_password_input: Entity<TextInput>,
    pub modal_confirm_input: Entity<TextInput>,
    pub chooser_name_input: Entity<TextInput>,
    pub git_commit_input: Entity<TextInput>,
    pub git_branch_input: Entity<TextInput>,
    pub git_stash_input: Entity<TextInput>,
    pub show_password: bool,
    pub show_confirm_password: bool,

    pub chooser: Option<ChooserConfig>,
    pub active_popover: Option<ActivePopover>,
    pub active_modal: Option<ActiveModal>,
    pub toast: Option<ToastNotice>,
    pub jobs: Vec<JobProgress>,
    pub job_cancels: HashMap<u64, Arc<AtomicBool>>,
    pub next_job_id: u64,
    pub drag_select: Option<DragSelectState>,
    pub pending_click_narrow: Option<usize>,
    pub last_grid_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub compress_format: ArchiveFormat,
    pub hovered_sidebar: Option<String>,
    pub session_vaults: HashMap<PathBuf, VaultSession>,
    pub git_summaries: HashMap<PathBuf, GitFolderSummary>,
    pub active_git_summary: Option<GitFolderSummary>,
    pub active_git_changes: HashMap<PathBuf, GitFileChange>,

    watcher: Option<DirWatcher>,
    watch_rx: async_channel::Receiver<WatchEvent>,
    dbus_rx: Option<async_channel::Receiver<FileManagerRequest>>,
}

impl NautilusWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        initial_paths: Vec<PathBuf>,
        theme: ThemePalette,
        icon_index: Arc<RwLock<IconIndex>>,
        assets: Arc<XdgIconAssets>,
        dbus_rx: Option<async_channel::Receiver<FileManagerRequest>>,
        chooser: Option<(ChooserConfig, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let user_dirs = UserDirs::load();
        let bookmarks = load_gtk_bookmarks();
        let starred = StarredStore::load();
        let trash_dirs = TrashDirs::home_default().unwrap_or_else(|_| {
            TrashDirs::from_root(user_dirs.home.join(".local/share/Trash"))
        });
        // Memory optimization: 32 MiB bounded thumbnail LRU cache
        let thumbs = ThumbnailManager::new(32 * 1024 * 1024);

        let (watch_tx, watch_rx) = async_channel::unbounded();
        let watcher = DirWatcher::new(watch_tx).ok();

        let path_input = cx.new(|cx| TextInput::new(cx, "Enter a location..."));
        let search_input = cx.new(|cx| TextInput::new(cx, "Search files and folders..."));
        let modal_input = cx.new(|cx| TextInput::new(cx, "Name"));
        let modal_password_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx, "Password");
            ti.masked = true;
            ti
        });
        let modal_confirm_input = cx.new(|cx| {
            let mut ti = TextInput::new(cx, "Confirm Password");
            ti.masked = true;
            ti
        });
        let chooser_name_input = cx.new(|cx| TextInput::new(cx, "File name"));
        let git_commit_input = cx.new(|cx| TextInput::new(cx, "Commit message..."));
        let git_branch_input = cx.new(|cx| TextInput::new(cx, "New branch, tag, or remote URL..."));
        let git_stash_input = cx.new(|cx| TextInput::new(cx, "Stash message (optional)..."));

        let (chooser_cfg, chooser_init_name) = match chooser {
            Some((cfg, name)) => (Some(cfg), name),
            None => (None, String::new()),
        };

        if !chooser_init_name.is_empty() {
            let t_fg = theme.window_fg;
            let t_muted = theme.muted_fg;
            let t_acc = theme.accent;
            chooser_name_input.update(cx, |inp, cx| {
                inp.set_colors(t_fg, t_muted, t_acc);
                inp.set_text(chooser_init_name, true, cx);
            });
        }

        let mut tabs = Vec::new();
        let mut next_tab_id = 1u64;
        if initial_paths.is_empty() {
            tabs.push(TabState::new(next_tab_id, Location::Path(user_dirs.home.clone())));
            next_tab_id += 1;
        } else {
            for p in initial_paths {
                let loc = if p.is_dir() {
                    Location::Path(p)
                } else if let Some(parent) = p.parent() {
                    Location::Path(parent.to_path_buf())
                } else {
                    Location::Path(user_dirs.home.clone())
                };
                tabs.push(TabState::new(next_tab_id, loc));
                next_tab_id += 1;
            }
        }

        let mut win = Self {
            focus_handle: cx.focus_handle(),
            theme,
            user_dirs,
            icon_index,
            assets,
            desktop_registry: OnceLock::new(),
            bookmarks,
            starred,
            volumes: Vec::new(),
            thumbs,
            trash_dirs,
            tabs,
            active_tab: 0,
            next_tab_id,
            prefs: PreferencesState::default(),
            clipboard: ClipboardState::default(),
            undo_stack: UndoStack::default(),
            editing_path: false,
            path_input,
            search_input,
            modal_input,
            modal_password_input,
            modal_confirm_input,
            chooser_name_input,
            git_commit_input,
            git_branch_input,
            git_stash_input,
            show_password: false,
            show_confirm_password: false,
            chooser: chooser_cfg,
            active_popover: None,
            active_modal: None,
            toast: None,
            jobs: Vec::new(),
            job_cancels: HashMap::new(),
            next_job_id: 1,
            drag_select: None,
            pending_click_narrow: None,
            last_grid_bounds: Rc::new(Cell::new(None)),
            compress_format: ArchiveFormat::Zip,
            hovered_sidebar: None,
            session_vaults: HashMap::new(),
            git_summaries: HashMap::new(),
            active_git_summary: None,
            active_git_changes: HashMap::new(),
            watcher,
            watch_rx,
            dbus_rx,
        };

        let entity_close = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_window, cx| {
            let _ = entity_close.update(cx, |win, _| {
                win.relock_all_session_vaults_sync();
            });
            true
        });

        win.setup_input_callbacks(cx);
        win.load_active_tab(cx);
        win.refresh_volumes(cx);
        win.start_background_listeners(cx);
        win.focus_handle.focus(window, cx);
        win
    }

    pub fn desktop_registry(&self) -> &DesktopRegistry {
        self.desktop_registry
            .get_or_init(|| Arc::new(DesktopRegistry::load()))
            .as_ref()
    }

    pub fn effective_folder_color(&self) -> u32 {
        self.prefs.custom_folder_color.unwrap_or(self.theme.folder_color)
    }

    fn setup_input_callbacks(&mut self, cx: &mut Context<Self>) {
        let weak_path = cx.entity().downgrade();
        let weak_path_esc = weak_path.clone();
        self.path_input.update(cx, |input, _| {
            input.set_callbacks(
                Some(Rc::new(move |text, window, cx| {
                    let text = text.trim().to_string();
                    let _ = weak_path.update(cx, |this, cx| {
                        this.submit_path_text(&text, window, cx);
                    });
                })),
                None,
                Some(Rc::new(move |window, cx| {
                    let _ = weak_path_esc.update(cx, |this, cx| {
                        this.editing_path = false;
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    });
                })),
            );
        });

        let weak_search = cx.entity().downgrade();
        let weak_search_esc = weak_search.clone();
        self.search_input.update(cx, |input, _| {
            input.set_callbacks(
                None,
                Some(Rc::new(move |text, _window, cx| {
                    let q = text.to_string();
                    let _ = weak_search.update(cx, |this, cx| {
                        this.update_search_query(q, cx);
                    });
                })),
                Some(Rc::new(move |window, cx| {
                    let _ = weak_search_esc.update(cx, |this, cx| {
                        this.close_search(window, cx);
                    });
                })),
            );
        });

        let weak_modal = cx.entity().downgrade();
        let weak_modal_esc = weak_modal.clone();
        self.modal_input.update(cx, |input, _| {
            input.set_callbacks(
                Some(Rc::new(move |text, window, cx| {
                    let val = text.to_string();
                    let _ = weak_modal.update(cx, |this, cx| {
                        this.submit_modal_input(&val, window, cx);
                    });
                })),
                None,
                Some(Rc::new(move |window, cx| {
                    let _ = weak_modal_esc.update(cx, |this, cx| {
                        this.active_modal = None;
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    });
                })),
            );
        });

        let weak_pw = cx.entity().downgrade();
        let weak_pw_esc = weak_pw.clone();
        self.modal_password_input.update(cx, |input, _| {
            input.set_callbacks(
                Some(Rc::new(move |_, window, cx| {
                    let _ = weak_pw.update(cx, |this, cx| {
                        let val = this.modal_input.read(cx).content.to_string();
                        this.submit_modal_input(&val, window, cx);
                    });
                })),
                None,
                Some(Rc::new(move |window, cx| {
                    let _ = weak_pw_esc.update(cx, |this, cx| {
                        this.active_modal = None;
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    });
                })),
            );
        });

        let weak_pw2 = cx.entity().downgrade();
        let weak_pw2_esc = weak_pw2.clone();
        self.modal_confirm_input.update(cx, |input, _| {
            input.set_callbacks(
                Some(Rc::new(move |_, window, cx| {
                    let _ = weak_pw2.update(cx, |this, cx| {
                        let val = this.modal_input.read(cx).content.to_string();
                        this.submit_modal_input(&val, window, cx);
                    });
                })),
                None,
                Some(Rc::new(move |window, cx| {
                    let _ = weak_pw2_esc.update(cx, |this, cx| {
                        this.active_modal = None;
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    });
                })),
            );
        });

        let weak_chooser = cx.entity().downgrade();
        self.chooser_name_input.update(cx, |input, _| {
            input.set_callbacks(
                Some(Rc::new(move |_, window, cx| {
                    let _ = weak_chooser.update(cx, |this, cx| {
                        this.confirm_chooser(window, cx);
                    });
                })),
                None,
                None,
            );
        });
    }

    fn start_background_listeners(&mut self, cx: &mut Context<Self>) {
        let watch_rx = self.watch_rx.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(WatchEvent::DirChanged(changed_dir)) = watch_rx.recv().await {
                smol::Timer::after(std::time::Duration::from_millis(150)).await;
                while watch_rx.try_recv().is_ok() {}
                let Ok(keep_going) = this.update(cx, |win, cx| {
                    if let Some(tab) = win.tabs.get(win.active_tab)
                        && tab.location.as_path() == Some(&changed_dir)
                        && !tab.is_loading
                    {
                        win.load_active_tab(cx);
                    }
                    true
                }) else {
                    break;
                };
                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        let thumb_rx = self.thumbs.ready_rx.clone();
        cx.spawn(async move |this, cx| {
            while thumb_rx.recv().await.is_ok() {
                while thumb_rx.try_recv().is_ok() {}
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();

        if let Some(css_path) = ThemePalette::gtk4_css_path()
            && let Some(parent) = css_path.parent().map(Path::to_path_buf)
        {
            let (tx, rx) = async_channel::unbounded();
            cx.background_executor()
                .spawn(async move {
                    let Ok(mut w) = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                        if let Ok(ev) = res
                            && ev.paths.iter().any(|p| p.ends_with("gtk.css") || p.ends_with("settings.ini"))
                        {
                            let _ = tx.try_send(());
                        }
                    }) else {
                        return;
                    };
                    use notify::{RecursiveMode, Watcher};
                    if w.watch(&parent, RecursiveMode::NonRecursive).is_ok() {
                        std::future::pending::<()>().await;
                    }
                })
                .detach();

            cx.spawn(async move |this, cx| {
                while rx.recv().await.is_ok() {
                    smol::Timer::after(std::time::Duration::from_millis(80)).await;
                    while rx.try_recv().is_ok() {}
                    let new_theme = ThemePalette::load_from_xdg();
                    let new_idx = IconIndex::build(new_theme.icon_theme.as_str());
                    if this
                        .update(cx, |win, cx| {
                            win.theme = new_theme;
                            *win.icon_index.write() = new_idx.clone();
                            win.assets.update_index(new_idx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }

        if let Some(dbus_rx) = self.dbus_rx.clone() {
            cx.spawn(async move |this, cx| {
                while let Ok(req) = dbus_rx.recv().await {
                    let _ = this.update(cx, |win, cx| match req {
                        FileManagerRequest::ShowFolders(paths)
                        | FileManagerRequest::ShowItems(paths) => {
                            if let Some(p) = paths.into_iter().next() {
                                let dir = if p.is_dir() {
                                    p
                                } else {
                                    p.parent().unwrap_or(Path::new("/")).to_path_buf()
                                };
                                win.navigate_to(Location::Path(dir), cx);
                            }
                        }
                        FileManagerRequest::ShowItemProperties(paths) => {
                            if let Some(p) = paths.into_iter().next() {
                                win.open_properties_for_path(p, cx);
                            }
                        }
                    });
                }
            })
            .detach();
        }
    }

    pub fn tab(&self) -> &TabState {
        &self.tabs[self.active_tab]
    }

    pub fn tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab]
    }

    pub fn refresh_volumes(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let vols = cx
                .background_executor()
                .spawn(async move { smol::block_on(list_volumes()) })
                .await;
            let _ = this.update(cx, |win, cx| {
                win.volumes = vols;
                cx.notify();
            });
        })
        .detach();
    }

    fn save_current_history_view(&mut self) {
        let sel_paths = self.selected_paths();
        let tab = self.tab_mut();
        let scroll_y = f32::from(tab.scroll_handle.0.borrow().base_handle.offset().y);
        let idx = tab.history_idx;
        if idx < tab.history_scroll.len() {
            tab.history_scroll[idx] = scroll_y;
        }
        if idx < tab.history_selection.len() {
            tab.history_selection[idx] = sel_paths;
        }
    }

    pub fn navigate_to(&mut self, loc: Location, cx: &mut Context<Self>) {
        self.active_popover = None;
        self.editing_path = false;
        if self.tab().location == loc {
            self.load_active_tab(cx);
            return;
        }
        self.save_current_history_view();
        let tab = self.tab_mut();
        tab.history.truncate(tab.history_idx + 1);
        tab.history_scroll.truncate(tab.history_idx + 1);
        tab.history_selection.truncate(tab.history_idx + 1);
        tab.history.push(loc.clone());
        tab.history_scroll.push(0.0);
        tab.history_selection.push(Vec::new());
        tab.history_idx = tab.history.len() - 1;
        tab.location = loc;
        tab.search_active = false;
        tab.search_mode = SearchMode::HeaderBar;
        tab.is_searching = false;
        tab.search_query.clear();
        tab.search_results.clear();
        self.thumbs.bump_generation();
        self.load_active_tab(cx);
        self.mark_entered_session_vaults();
        self.relock_unvisited_vaults(cx);
    }

    pub fn load_active_tab(&mut self, cx: &mut Context<Self>) {
        self.load_active_tab_with_restore(None, cx);
    }

    fn load_active_tab_with_restore(
        &mut self,
        restore: Option<(f32, Vec<PathBuf>)>,
        cx: &mut Context<Self>,
    ) {
        let tab_idx = self.active_tab;
        let tab_id = self.tabs[tab_idx].id;
        if let Some(prev) = self.tabs[tab_idx].scan_cancel.take() {
            prev.store(true, Ordering::Relaxed);
        }

        let cancel = Arc::new(AtomicBool::new(false));
        self.tabs[tab_idx].scan_cancel = Some(cancel.clone());
        self.tabs[tab_idx].is_loading = true;
        self.tabs[tab_idx].error = None;

        let loc = self.tabs[tab_idx].location.clone();
        if let Location::Path(ref p) = loc
            && let Some(ref mut w) = self.watcher
        {
            let _ = w.watch_dir(p);
        }

        if let Location::Path(dir) = loc {
            let starred_ref = self.starred.clone();
            let (batch_tx, batch_rx) = async_channel::unbounded::<ScanProgress>();
            let cancel_bg = cancel.clone();
            let dir_bg = dir.clone();
            let is_refresh = self.tabs[tab_idx].snapshot.dir.as_ref() == &dir
                && !self.tabs[tab_idx].snapshot.entries.is_empty();
            let effective_restore = restore.or_else(|| {
                if is_refresh {
                    let sel = self.selected_paths();
                    let sy = f32::from(self.tabs[tab_idx].scroll_handle.0.borrow().base_handle.offset().y);
                    Some((sy, sel))
                } else {
                    None
                }
            });

            let (done_tx, done_rx) =
                async_channel::bounded::<(Result<(), String>, Option<nautilus_core::GitRepoInfo>)>(1);

            cx.background_executor()
                .spawn(async move {
                    let git = inspect_git_repo(&dir_bg);
                    let res = scan_directory_streaming(dir_bg, cancel_bg, batch_tx)
                        .map_err(|e| e.to_string());
                    let _ = done_tx.send_blocking((res, git));
                })
                .detach();

            cx.spawn(async move |this, cx| {
                // On refresh of the same directory, keep the current snapshot visible and
                // swap atomically on completion to prevent blank-screen flickering.
                let mut staged_entries: Vec<FileEntry> = Vec::new();
                let mut staged_dirs = 0usize;
                let mut staged_files = 0usize;
                let mut staged_bytes = 0u64;
                let mut first_batch = true;

                while let Ok(progress) = batch_rx.recv().await {
                    match progress {
                        ScanProgress::Batch {
                            mut entries,
                            dir_count,
                            file_count,
                            total_bytes,
                        } => {
                            if cancel.load(Ordering::Relaxed) {
                                return;
                            }
                            for e in &mut entries {
                                let p = e.resolve_path(&dir);
                                if starred_ref.is_starred(&p) {
                                    e.flags.insert(nautilus_core::EntryFlags::IS_STARRED);
                                }
                            }
                            if is_refresh {
                                staged_entries.extend(entries);
                                staged_dirs += dir_count;
                                staged_files += file_count;
                                staged_bytes = staged_bytes.saturating_add(total_bytes);
                            } else {
                                let _ = this.update(cx, |win, cx| {
                                    let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id) else {
                                        return;
                                    };
                                    if first_batch {
                                        tab.snapshot = DirSnapshot::empty(dir.clone());
                                        tab.sorted_indices.clear();
                                        tab.selected.clear();
                                        first_batch = false;
                                    }
                                    tab.snapshot.entries.extend(entries);
                                    tab.snapshot.dir_count += dir_count;
                                    tab.snapshot.file_count += file_count;
                                    tab.snapshot.total_bytes =
                                        tab.snapshot.total_bytes.saturating_add(total_bytes);
                                    tab.recompute_sort(win.prefs.sort, win.prefs.show_hidden);
                                    cx.notify();
                                });
                            }
                        }
                        ScanProgress::Finished => break,
                    }
                }
                let Ok((res, git_info)) = done_rx.recv().await else {
                    return;
                };
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let _ = this.update(cx, |win, cx| {
                    let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id) else {
                        return;
                    };
                    tab.is_loading = false;
                    tab.git_info = git_info;
                    match res {
                        Ok(()) => {
                            if is_refresh || first_batch {
                                tab.snapshot = DirSnapshot {
                                    dir: Arc::new(dir.clone()),
                                    entries: staged_entries,
                                    total_bytes: staged_bytes,
                                    dir_count: staged_dirs,
                                    file_count: staged_files,
                                };
                                tab.recompute_sort(win.prefs.sort, win.prefs.show_hidden);
                            }
                            tab.error = None;
                            if let Some((scroll_y, sel_paths)) = effective_restore {
                                if !sel_paths.is_empty() {
                                    let parent_dir = tab.snapshot.dir.as_ref();
                                    for (didx, &raw_idx) in tab.sorted_indices.iter().enumerate() {
                                        if let Some(e) = tab.snapshot.entries.get(raw_idx) {
                                            let p = e.resolve_path(parent_dir);
                                            if sel_paths.contains(&p) {
                                                tab.selected.insert(didx);
                                            }
                                        }
                                    }
                                }
                                let cur = tab.scroll_handle.0.borrow().base_handle.offset();
                                tab.scroll_handle
                                    .0
                                    .borrow()
                                    .base_handle
                                    .set_offset(gpui::point(cur.x, px(scroll_y)));
                            }
                            win.refresh_git_statuses_for_active_tab(cx);
                        }
                        Err(msg) => {
                            tab.snapshot = DirSnapshot::empty(PathBuf::new());
                            tab.sorted_indices.clear();
                            tab.error = Some(msg.clone());
                            win.show_error_alert("Unable to open folder", msg, cx);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }

        let trash_dirs = self.trash_dirs.clone();
        let starred_entries = if matches!(loc, Location::Starred) {
            Some(self.starred.entries())
        } else {
            None
        };

        cx.spawn(async move |this, cx| {
            let result: Result<DirSnapshot, String> = cx
                .background_executor()
                .spawn(async move {
                    match loc {
                        Location::Path(_) => unreachable!(),
                        Location::Recent => {
                            let entries = load_recent_entries(150);
                            let mut snap = DirSnapshot::empty(PathBuf::from("recent:///"));
                            snap.file_count = entries.len();
                            snap.entries = entries;
                            Ok(snap)
                        }
                        Location::Starred => {
                            let entries = starred_entries.unwrap_or_default();
                            let mut snap = DirSnapshot::empty(PathBuf::from("starred:///"));
                            snap.file_count = entries.len();
                            snap.entries = entries;
                            Ok(snap)
                        }
                        Location::Network => {
                            Ok(DirSnapshot::empty(PathBuf::from("network:///")))
                        }
                        Location::Trash => match list_trash(&trash_dirs) {
                            Ok(items) => {
                                let entries: Vec<FileEntry> =
                                    items.into_iter().map(|(_, fe)| fe).collect();
                                let mut snap = DirSnapshot::empty(trash_dirs.files);
                                snap.file_count = entries.len();
                                snap.entries = entries;
                                Ok(snap)
                            }
                            Err(e) => Err(e.to_string()),
                        },
                    }
                })
                .await;

            let _ = this.update(cx, |win, cx| {
                let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id) else {
                    return;
                };
                tab.is_loading = false;
                tab.git_info = None;
                match result {
                    Ok(snap) => {
                        tab.snapshot = snap;
                        tab.error = None;
                        tab.recompute_sort(win.prefs.sort, win.prefs.show_hidden);
                        if let Some((scroll_y, _)) = restore {
                            let cur = tab.scroll_handle.0.borrow().base_handle.offset();
                            tab.scroll_handle
                                .0
                                .borrow()
                                .base_handle
                                .set_offset(gpui::point(cur.x, px(scroll_y)));
                        }
                    }
                    Err(msg) => {
                        tab.snapshot = DirSnapshot::empty(PathBuf::new());
                        tab.sorted_indices.clear();
                        tab.error = Some(msg.clone());
                        win.show_error_alert("Unable to open location", msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn show_error_alert(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = Some(ActiveModal::Alert {
            title: title.into(),
            message: message.into(),
        });
        cx.notify();
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.tab().history_idx > 0 {
            self.save_current_history_view();
            let tab = self.tab_mut();
            tab.history_idx -= 1;
            let idx = tab.history_idx;
            tab.location = tab.history[idx].clone();
            let restore = (
                tab.history_scroll.get(idx).copied().unwrap_or(0.0),
                tab.history_selection.get(idx).cloned().unwrap_or_default(),
            );
            tab.search_active = false;
            tab.search_mode = SearchMode::HeaderBar;
            tab.is_searching = false;
            self.load_active_tab_with_restore(Some(restore), cx);
            self.mark_entered_session_vaults();
            self.relock_unvisited_vaults(cx);
        }
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        if self.tab().history_idx + 1 < self.tab().history.len() {
            self.save_current_history_view();
            let tab = self.tab_mut();
            tab.history_idx += 1;
            let idx = tab.history_idx;
            tab.location = tab.history[idx].clone();
            let restore = (
                tab.history_scroll.get(idx).copied().unwrap_or(0.0),
                tab.history_selection.get(idx).cloned().unwrap_or_default(),
            );
            tab.search_active = false;
            tab.search_mode = SearchMode::HeaderBar;
            tab.is_searching = false;
            self.load_active_tab_with_restore(Some(restore), cx);
            self.mark_entered_session_vaults();
            self.relock_unvisited_vaults(cx);
        }
    }

    pub fn go_up(&mut self, cx: &mut Context<Self>) {
        if let Location::Path(p) = &self.tab().location
            && let Some(parent) = p.parent()
        {
            self.navigate_to(Location::Path(parent.to_path_buf()), cx);
        }
    }

    pub fn start_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = match &self.tab().location {
            Location::Path(p) => p.to_string_lossy().into_owned(),
            Location::Recent => "recent:///".to_string(),
            Location::Starred => "starred:///".to_string(),
            Location::Network => "network:///".to_string(),
            Location::Trash => "trash:///".to_string(),
        };
        self.editing_path = true;
        self.active_popover = None;
        let theme = &self.theme;
        self.path_input.update(cx, |input, cx| {
            input.masked = false;
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text(current, false, cx);
        });
        let handle = self.path_input.read(cx).focus_handle.clone();
        handle.focus(window, cx);
        cx.notify();
    }

    fn submit_path_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_path = false;
        self.focus_handle.focus(window, cx);
        let trimmed = text.trim();
        let target = if trimmed.eq_ignore_ascii_case("trash:///") {
            Location::Trash
        } else if trimmed.eq_ignore_ascii_case("recent:///") {
            Location::Recent
        } else if trimmed.eq_ignore_ascii_case("starred:///") {
            Location::Starred
        } else if trimmed == "~" || trimmed.starts_with("~/") {
            let expanded = if trimmed == "~" {
                self.user_dirs.home.clone()
            } else {
                self.user_dirs.home.join(&trimmed[2..])
            };
            Location::Path(expanded)
        } else {
            Location::Path(PathBuf::from(trimmed))
        };
        self.navigate_to(target, cx);
    }

    pub fn toggle_search_with_scope(
        &mut self,
        scope: SearchScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_scope_active = self.tab().search_active
            && self.tab().search_mode == SearchMode::HeaderBar
            && self.tab().search_scope == scope;
        if same_scope_active {
            self.close_search(window, cx);
        } else {
            let existing = if self.tab().search_active {
                self.tab().search_query.clone()
            } else {
                String::new()
            };
            self.activate_search(scope, &existing, window, cx);
        }
    }

    pub fn activate_search(
        &mut self,
        scope: SearchScope,
        initial_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab_mut().search_active = true;
        self.tab_mut().search_mode = SearchMode::HeaderBar;
        self.tab_mut().search_scope = scope;
        let theme = &self.theme;
        self.search_input.update(cx, |input, cx| {
            input.masked = false;
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text_cursor_end(initial_text.to_string(), cx);
        });
        let handle = self.search_input.read(cx).focus_handle.clone();
        handle.focus(window, cx);
        if !initial_text.is_empty() {
            self.update_search_query(initial_text.to_string(), cx);
        }
        cx.notify();
    }

    pub fn activate_type_ahead(&mut self, query: String, cx: &mut Context<Self>) {
        self.active_popover = None;
        let tab = self.tab_mut();
        tab.search_active = true;
        tab.search_mode = SearchMode::TypeAhead;
        self.update_search_query(query, cx);
    }

    pub fn stop_active_search(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        if let Some(c) = tab.search_cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        tab.is_searching = false;
        cx.notify();
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tab_mut();
        if let Some(c) = tab.search_cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        tab.search_active = false;
        tab.search_mode = SearchMode::HeaderBar;
        tab.is_searching = false;
        tab.search_query.clear();
        tab.search_results.clear();
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn update_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        let tab_id = self.tab().id;
        let scope = self.tab().search_scope;
        let show_hidden = self.prefs.show_hidden;
        let include_hidden = show_hidden || scope == SearchScope::Everywhere;
        let root_opt = match scope {
            SearchScope::Everywhere => Some(self.user_dirs.home.clone()),
            SearchScope::CurrentFolder => self.tab().location.as_path().cloned(),
        };

        let tab = self.tab_mut();
        if let Some(c) = tab.search_cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        tab.search_query = query.clone();
        tab.selected.clear();

        if query.trim().is_empty() {
            tab.search_results.clear();
            tab.is_searching = false;
            cx.notify();
            return;
        }

        if scope == SearchScope::CurrentFolder {
            let local_matches = filter_snapshot(&tab.snapshot, &query, show_hidden);
            tab.search_results = local_matches
                .into_iter()
                .filter_map(|(raw_idx, score)| {
                    tab.snapshot
                        .entries
                        .get(raw_idx)
                        .cloned()
                        .map(|entry| nautilus_core::SearchMatch { entry, score })
                })
                .collect();
        } else {
            tab.search_results.clear();
        }

        if let Some(root) = root_opt {
            let cancel = Arc::new(AtomicBool::new(false));
            self.tab_mut().search_cancel = Some(cancel.clone());
            self.tab_mut().is_searching = true;
            let (tx, rx) = async_channel::unbounded();
            cx.background_executor()
                .spawn(async move {
                    search_recursive(root, query, include_hidden, None, 500, cancel, tx);
                })
                .detach();

            cx.spawn(async move |this, cx| {
                while let Ok(ev) = rx.recv().await {
                    let ok = this.update(cx, |win, cx| {
                        let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id) else {
                            return false;
                        };
                        if !tab.search_active {
                            return false;
                        }
                        match ev {
                            SearchEvent::Batch(chunk) => {
                                for m in chunk {
                                    let exists = tab.search_results.iter().any(|r| {
                                        r.entry.full_path_override == m.entry.full_path_override
                                            && r.entry.name == m.entry.name
                                    });
                                    if !exists {
                                        tab.search_results.push(m);
                                    }
                                }
                                tab.search_results
                                    .sort_unstable_by_key(|a| std::cmp::Reverse(a.score));
                            }
                            SearchEvent::Finished => {
                                tab.is_searching = false;
                            }
                        }
                        cx.notify();
                        true
                    });
                    if !matches!(ok, Ok(true)) {
                        break;
                    }
                }
            })
            .detach();
        } else {
            self.tab_mut().is_searching = false;
        }
        cx.notify();
    }

    pub fn open_entry_at(
        &mut self,
        display_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.tab().entry_at_display(display_idx).cloned() else {
            return;
        };
        let parent = self.tab().snapshot.dir.as_ref();
        let target_path = entry.resolve_path(parent);
        if entry.is_dir() {
            if entry.is_locked() || is_folder_locked(&target_path) {
                self.open_unlock_folder_modal(
                    target_path,
                    entry.name.to_string(),
                    true,
                    window,
                    cx,
                );
            } else {
                self.navigate_to(Location::Path(target_path), cx);
            }
        } else if let Some(ref cfg) = self.chooser {
            if cfg.kind == PortalChooserKind::SaveFile {
                let fname = entry.name.to_string();
                self.chooser_name_input.update(cx, |inp, cx| {
                    inp.set_text(fname, true, cx);
                });
            }
            self.confirm_chooser(window, cx);
        } else {
            let _ = open_default(&target_path);
        }
    }

    pub fn open_preview_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(idx) = self.tab().selected.iter().min().copied() {
            self.open_preview_at(idx, cx);
        }
    }

    pub fn open_preview_at(&mut self, display_idx: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.tab().entry_at_display(display_idx).cloned() else {
            return;
        };
        if entry.is_dir() {
            return;
        }
        let path = entry.resolve_path(&self.tab().snapshot.dir);
        let name = entry.name.to_string();
        let size = entry.size;
        let modified_secs = entry.modified_secs;
        let mime = nautilus_xdg::detect_mime(&path, false).to_string();

        let is_svg = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"));

        let content = if nautilus_thumbs::ThumbnailManager::is_supported_image(&path) || is_svg {
            PreviewContent::Image(path.clone())
        } else if ArchiveFormat::detect(&path).is_some() {
            let entries = list_archive_entries(&path, 200).unwrap_or_default();
            PreviewContent::Archive { entries }
        } else if mime.starts_with("text/")
            || mime.contains("json")
            || mime.contains("xml")
            || mime.contains("toml")
            || mime.contains("yaml")
            || mime.contains("shellscript")
        {
            if let Ok(mut f) = std::fs::File::open(&path) {
                let mut buf = vec![0u8; 128 * 1024];
                let n = f.read(&mut buf).unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                let lines: Vec<String> = text.lines().take(500).map(str::to_string).collect();
                PreviewContent::Text {
                    lines,
                    truncated: n == 128 * 1024,
                }
            } else {
                PreviewContent::Binary { mime }
            }
        } else {
            PreviewContent::Binary { mime }
        };

        self.active_modal = Some(ActiveModal::Preview {
            display_idx,
            path,
            name,
            size,
            modified_secs,
            content,
            zoom_actual: false,
        });
        cx.notify();
    }

    pub fn handle_drop_paths(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        force_copy: bool,
        cx: &mut Context<Self>,
    ) {
        if sources.is_empty() || !dest_dir.is_dir() {
            return;
        }
        let dst_canon = std::fs::canonicalize(&dest_dir).unwrap_or_else(|_| dest_dir.clone());
        let mut skipped_ancestor = false;
        let filtered: Vec<PathBuf> = sources
            .into_iter()
            .filter(|s| {
                let s_canon = std::fs::canonicalize(s).unwrap_or_else(|_| s.clone());
                let is_dir = std::fs::symlink_metadata(s).map(|m| m.is_dir()).unwrap_or(false);
                if is_dir && dst_canon.starts_with(&s_canon) {
                    skipped_ancestor = true;
                    return false;
                }
                s != &dest_dir && s.parent() != Some(dest_dir.as_path())
            })
            .collect();
        if filtered.is_empty() {
            if skipped_ancestor {
                self.show_toast("Cannot drop a folder into itself or a subfolder", false, cx);
            }
            return;
        }
        // Cross-mount drops default to Copy; same-mount drops default to Move.
        let is_copy = if force_copy {
            true
        } else {
            use std::os::unix::fs::MetadataExt;
            let dst_dev = std::fs::metadata(&dest_dir).ok().map(|m| m.dev());
            filtered.iter().any(|s| {
                let src_dev = std::fs::symlink_metadata(s).ok().map(|m| m.dev());
                dst_dev.is_some() && src_dev.is_some() && src_dev != dst_dev
            })
        };
        self.run_copy_or_move(filtered, dest_dir, !is_copy, cx);
    }

    pub fn confirm_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cfg) = self.chooser.take() else {
            return;
        };
        let cur_dir = self
            .tab()
            .location
            .as_path()
            .cloned()
            .unwrap_or_else(|| self.user_dirs.home.clone());

        let result_paths = match cfg.kind {
            PortalChooserKind::SaveFile => {
                let fname = self.chooser_name_input.read(cx).content.trim().to_string();
                if fname.is_empty() || fname.contains('/') || fname == "." || fname == ".." {
                    self.chooser = Some(cfg);
                    self.show_toast("Invalid filename", false, cx);
                    return;
                }
                vec![cur_dir.join(fname)]
            }
            PortalChooserKind::SelectFolder => {
                let sel = self.selected_paths();
                if sel.is_empty() {
                    vec![cur_dir]
                } else {
                    sel.into_iter().filter(|p| p.is_dir()).collect()
                }
            }
            PortalChooserKind::OpenFile | PortalChooserKind::OpenFiles => {
                let sel = self.selected_paths();
                if sel.is_empty() {
                    self.chooser = Some(cfg);
                    return;
                }
                sel
            }
        };

        if cfg.print_stdout_on_done {
            for p in &result_paths {
                println!("{}", p.display());
            }
        }
        if let Some(tx) = cfg.response_tx {
            let _ = tx.try_send(Some(result_paths));
        }
        window.remove_window();
    }

    pub fn cancel_chooser(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        if let Some(cfg) = self.chooser.take()
            && let Some(tx) = cfg.response_tx
        {
            let _ = tx.try_send(None);
        }
        window.remove_window();
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        let tab = self.tab();
        let parent = tab.snapshot.dir.as_ref();
        let mut indices: Vec<usize> = tab.selected.iter().copied().collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .filter_map(|di| tab.entry_at_display(di).map(|e| e.resolve_path(parent)))
            .collect()
    }

    pub fn selected_paths_arc(&self) -> Arc<[PathBuf]> {
        Arc::from(self.selected_paths())
    }

    pub fn open_context_menu(
        &mut self,
        position: Point<Pixels>,
        target_display_idx: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let target_path = target_display_idx.and_then(|i| {
            let tab = self.tab();
            tab.entry_at_display(i)
                .map(|e| e.resolve_path(&tab.snapshot.dir))
        });
        let open_with_apps: Vec<(usize, String)> = target_path
            .as_ref()
            .map(|p| {
                self.desktop_registry()
                    .apps_for_path(p, p.is_dir())
                    .into_iter()
                    .take(3)
                    .enumerate()
                    .map(|(i, a)| (i, a.name.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        self.drag_select = None;
        self.active_popover = Some(ActivePopover::ContextMenu {
            position,
            target_display_idx,
            open_with_apps,
        });
        cx.notify();
    }

    pub fn selected_entries(&self) -> Vec<FileEntry> {
        let tab = self.tab();
        let mut indices: Vec<usize> = tab.selected.iter().copied().collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .filter_map(|di| tab.entry_at_display(di).cloned())
            .collect()
    }

    pub fn select_display_index(
        &mut self,
        idx: usize,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let is_save_file = self
            .chooser
            .as_ref()
            .is_some_and(|c| c.kind == PortalChooserKind::SaveFile);
        let picked_name = if is_save_file {
            self.tab()
                .entry_at_display(idx)
                .filter(|e| !e.is_dir())
                .map(|e| e.name.to_string())
        } else {
            None
        };

        let tab = self.tab_mut();
        if shift {
            let anchor = tab.anchor_idx.unwrap_or(idx);
            let (lo, hi) = if anchor <= idx {
                (anchor, idx)
            } else {
                (idx, anchor)
            };
            if !ctrl {
                tab.selected.clear();
            }
            for i in lo..=hi {
                tab.selected.insert(i);
            }
            tab.focused_idx = Some(idx);
        } else if ctrl {
            if !tab.selected.remove(&idx) {
                tab.selected.insert(idx);
            }
            tab.anchor_idx = Some(idx);
            tab.focused_idx = Some(idx);
        } else {
            tab.selected.clear();
            tab.selected.insert(idx);
            tab.anchor_idx = Some(idx);
            tab.focused_idx = Some(idx);
        }

        if let Some(name) = picked_name {
            self.chooser_name_input.update(cx, |inp, cx| {
                inp.set_text(name, true, cx);
            });
        }
        cx.notify();
    }

    pub fn copy_selected(&mut self, is_cut: bool, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let uris: Vec<String> = paths
            .iter()
            .map(|p| encode_file_uri_bytes(p))
            .collect();
        cx.write_to_clipboard(ClipboardItem::new_string(uris.join("\n")));
        self.clipboard = ClipboardState { paths, is_cut };
        let verb = if is_cut { "Cut" } else { "Copied" };
        self.show_toast(
            format!("{verb} {} item(s)", self.clipboard.paths.len()),
            false,
            cx,
        );
    }

    pub fn clear_clipboard(&mut self, cx: &mut Context<Self>) {
        if !self.clipboard.paths.is_empty() {
            self.clipboard.paths.clear();
            self.clipboard.is_cut = false;
            cx.notify();
        }
    }

    pub fn paste_into_current(&mut self, cx: &mut Context<Self>) {
        let Some(dest_dir) = self.tab().location.as_path().cloned() else {
            return;
        };
        if self.clipboard.paths.is_empty() {
            return;
        }
        let sources = self.clipboard.paths.clone();
        let is_move = self.clipboard.is_cut;
        self.run_copy_or_move_internal(sources, dest_dir, is_move, is_move, cx);
    }

    pub fn cancel_job(&mut self, job_id: u64, cx: &mut Context<Self>) {
        if let Some(flag) = self.job_cancels.get(&job_id) {
            flag.store(true, Ordering::Relaxed);
            self.show_toast("Cancelling operation…", false, cx);
        }
    }

    pub fn run_copy_or_move(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        is_move: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_copy_or_move_internal(sources, dest_dir, is_move, false, cx);
    }

    fn run_copy_or_move_internal(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        is_move: bool,
        clear_cut_clipboard: bool,
        cx: &mut Context<Self>,
    ) {
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let label = if is_move { "Moving" } else { "Copying" };
        self.jobs.push(JobProgress {
            job_id,
            kind: if is_move { JobKind::Move } else { JobKind::Copy },
            label: compact_str::format_compact!("{label} {} item(s)", sources.len()),
            current_item: Default::default(),
            items_done: 0,
            items_total: sources.len(),
            bytes_done: 0,
            bytes_total: 0,
            finished: false,
            error: None,
        });

        let (prog_tx, prog_rx) = async_channel::unbounded::<(usize, usize, u64, u64, String)>();
        let (conflict_tx, conflict_rx) =
            async_channel::unbounded::<(nautilus_core::ConflictPrompt, async_channel::Sender<ConflictResponse>)>();
        let (done_tx, done_rx) =
            async_channel::bounded::<anyhow::Result<Vec<(PathBuf, PathBuf)>>>(1);
        let cancel = Arc::new(AtomicBool::new(false));
        self.job_cancels.insert(job_id, cancel.clone());
        let cancel_bg = cancel.clone();

        cx.background_executor()
            .spawn(async move {
                let res = copy_or_move_items(
                    &sources,
                    &dest_dir,
                    is_move,
                    &cancel_bg,
                    |items_done, items_total, bytes_done, bytes_total, item| {
                        let _ = prog_tx.try_send((
                            items_done,
                            items_total,
                            bytes_done,
                            bytes_total,
                            item.to_string(),
                        ));
                    },
                    |prompt| {
                        let (resp_tx, resp_rx) = async_channel::bounded(1);
                        if conflict_tx.send_blocking((prompt, resp_tx)).is_err() {
                            return ConflictResponse {
                                action: ConflictAction::Cancel,
                                apply_to_all: false,
                            };
                        }
                        resp_rx.recv_blocking().unwrap_or(ConflictResponse {
                            action: ConflictAction::Cancel,
                            apply_to_all: false,
                        })
                    },
                );
                drop(prog_tx);
                let _ = done_tx.send_blocking(res);
            })
            .detach();

        cx.spawn(async move |this, cx| {
            while let Ok((id, it, bd, bt, name)) = prog_rx.recv().await {
                let _ = this.update(cx, |win, cx| {
                    if let Some(job) = win.jobs.iter_mut().find(|j| j.job_id == job_id) {
                        job.items_done = id;
                        job.items_total = it;
                        job.bytes_done = bd;
                        job.bytes_total = bt;
                        job.current_item = compact_str::CompactString::from(name);
                        cx.notify();
                    }
                });
            }
            let final_res = done_rx.recv().await.ok();
            let _ = this.update(cx, |win, cx| {
                win.jobs.retain(|j| j.job_id != job_id);
                win.job_cancels.remove(&job_id);
                win.load_active_tab(cx);
                match final_res {
                    Some(Ok(pairs)) if !pairs.is_empty() => {
                        if clear_cut_clipboard {
                            win.clipboard.paths.clear();
                            win.clipboard.is_cut = false;
                        }
                        let count = pairs.len();
                        if is_move {
                            win.undo_stack.push(UndoAction::Move { pairs });
                            win.show_toast(format!("Moved {count} item(s)"), true, cx);
                        } else {
                            let created = pairs.into_iter().map(|(_, dst)| dst).collect();
                            win.undo_stack.push(UndoAction::Copy { created });
                            win.show_toast(format!("Copied {count} item(s)"), true, cx);
                        }
                    }
                    Some(Err(e)) if !e.to_string().contains("cancelled") => {
                        win.show_error_alert("Operation Failed", format!("{e}"), cx);
                    }
                    Some(Ok(_)) | Some(Err(_)) | None => {}
                }
            });
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Ok((prompt, responder)) = conflict_rx.recv().await {
                let _ = this.update(cx, |win, cx| {
                    win.active_modal = Some(ActiveModal::Conflict {
                        prompt,
                        responder,
                        apply_to_all: false,
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn trash_selected(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        if matches!(self.tab().location, Location::Trash) {
            self.active_modal = Some(ActiveModal::ConfirmDelete { paths });
            cx.notify();
            return;
        }
        let trash = self.trash_dirs.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { trash_paths(&paths, &trash) })
                .await;
            let _ = this.update(cx, |win, cx| {
                match res {
                    Ok(ids) => {
                        let count = ids.len();
                        win.undo_stack.push(UndoAction::Trash { trashed_ids: ids });
                        win.load_active_tab(cx);
                        win.show_toast(format!("Moved {count} item(s) to Trash"), true, cx);
                    }
                    Err(e) => win.show_error_alert("Oops! Something went wrong.", format!("{e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn restore_selected_from_trash(&mut self, cx: &mut Context<Self>) {
        let entries = self.selected_entries();
        let trash = self.trash_dirs.clone();
        let ids: Vec<String> = entries
            .into_iter()
            .filter_map(|e| e.trash_id.map(|s| s.to_string()))
            .collect();
        if ids.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let count = ids.len();
            let res: anyhow::Result<()> = cx
                .background_executor()
                .spawn(async move {
                    for id in ids {
                        restore_from_trash(&id, &trash)?;
                    }
                    Ok(())
                })
                .await;
            let _ = this.update(cx, |win, cx| match res {
                Ok(()) => {
                    win.load_active_tab(cx);
                    win.show_toast(format!("Restored {count} item(s)"), false, cx);
                }
                Err(e) => win.show_error_alert("Restore Failed", format!("{e}"), cx),
            });
        })
        .detach();
    }

    pub fn empty_trash_now(&mut self, cx: &mut Context<Self>) {
        let trash = self.trash_dirs.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { empty_trash(&trash) })
                .await;
            let _ = this.update(cx, |win, cx| match res {
                Ok(()) => {
                    win.load_active_tab(cx);
                    win.show_toast("Trash emptied", false, cx);
                }
                Err(e) => win.show_error_alert("Empty Trash Failed", format!("{e}"), cx),
            });
        })
        .detach();
    }

    pub fn open_new_folder_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().location.as_path().is_none() {
            return;
        }
        self.active_popover = None;
        self.active_modal = Some(ActiveModal::NewFolder);
        let theme = &self.theme;
        self.modal_input.update(cx, |input, cx| {
            input.masked = false;
            input.placeholder = "New Folder".into();
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text("", false, cx);
        });
        let h = self.modal_input.read(cx).focus_handle.clone();
        h.focus(window, cx);
        cx.notify();
    }

    pub fn open_rename_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first_idx) = self.tab().selected.iter().min().copied() else {
            return;
        };
        let Some(entry) = self.tab().entry_at_display(first_idx).cloned() else {
            return;
        };
        let path = entry.resolve_path(&self.tab().snapshot.dir);
        let name = entry.name.to_string();
        self.active_popover = None;
        self.active_modal = Some(ActiveModal::Rename {
            path,
            original_name: name.clone(),
        });
        let theme = &self.theme;
        self.modal_input.update(cx, |input, cx| {
            input.masked = false;
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text(name, !entry.is_dir(), cx);
        });
        let h = self.modal_input.read(cx).focus_handle.clone();
        h.focus(window, cx);
        cx.notify();
    }

    pub fn open_compress_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sources = self.selected_paths();
        if sources.is_empty() {
            return;
        }
        let default_name = if sources.len() == 1 {
            sources[0]
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "archive".to_string())
        } else {
            "Archive".to_string()
        };
        self.active_popover = None;
        self.show_password = false;
        self.show_confirm_password = false;
        self.active_modal = Some(ActiveModal::Compress { sources });
        let theme = &self.theme;
        self.modal_input.update(cx, |input, cx| {
            input.masked = false;
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text(default_name, false, cx);
        });
        self.modal_password_input.update(cx, |input, cx| {
            input.masked = true;
            input.placeholder = "Password".into();
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text("", false, cx);
        });
        self.modal_confirm_input.update(cx, |input, cx| {
            input.masked = true;
            input.placeholder = "Confirm Password".into();
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text("", false, cx);
        });
        let h = self.modal_input.read(cx).focus_handle.clone();
        h.focus(window, cx);
        cx.notify();
    }

    pub fn open_lock_folder_modal(
        &mut self,
        path: PathBuf,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_popover = None;
        self.show_password = false;
        self.show_confirm_password = false;
        self.active_modal = Some(ActiveModal::LockFolder { path, name });
        let theme = &self.theme;
        self.modal_password_input.update(cx, |input, cx| {
            input.masked = true;
            input.placeholder = "Password".into();
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text("", false, cx);
        });
        self.modal_confirm_input.update(cx, |input, cx| {
            input.masked = true;
            input.placeholder = "Confirm Password".into();
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text("", false, cx);
        });
        let h = self.modal_password_input.read(cx).focus_handle.clone();
        h.focus(window, cx);
        cx.notify();
    }

    pub fn canon_vault_key(path: &Path) -> PathBuf {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    }

    pub fn is_session_vault_dir(&self, path: &Path) -> bool {
        let key = Self::canon_vault_key(path);
        self.session_vaults.contains_key(&key)
    }

    pub fn find_session_vault_for_dir(&self, dir: &Path) -> Option<(PathBuf, &VaultSession)> {
        let canon = Self::canon_vault_key(dir);
        self.session_vaults
            .iter()
            .find(|(root, _)| canon.starts_with(root))
            .map(|(root, sess)| (root.clone(), sess))
    }

    fn mark_entered_session_vaults(&mut self) {
        let tab_dirs: Vec<PathBuf> = self
            .tabs
            .iter()
            .filter_map(|t| t.location.as_path().map(|p| Self::canon_vault_key(p)))
            .collect();
        for (root, sess) in self.session_vaults.iter_mut() {
            if tab_dirs.iter().any(|d| d.starts_with(root)) {
                sess.entered = true;
            }
        }
    }

    pub fn relock_unvisited_vaults(&mut self, cx: &mut Context<Self>) {
        let tab_dirs: Vec<PathBuf> = self
            .tabs
            .iter()
            .filter_map(|t| t.location.as_path().map(|p| Self::canon_vault_key(p)))
            .collect();
        let to_lock: Vec<PathBuf> = self
            .session_vaults
            .iter()
            .filter(|(root, sess)| sess.entered && !tab_dirs.iter().any(|d| d.starts_with(*root)))
            .map(|(root, _)| root.clone())
            .collect();
        for root in to_lock {
            self.spawn_relock_vault(root, true, cx);
        }
    }

    pub fn relock_vault_now(&mut self, vault_root: PathBuf, cx: &mut Context<Self>) {
        let canon = Self::canon_vault_key(&vault_root);
        let fallback_parent = canon
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.user_dirs.home.clone());

        let mut moved_active = false;
        for (idx, tab) in self.tabs.iter_mut().enumerate() {
            if let Location::Path(p) = &tab.location
                && Self::canon_vault_key(p).starts_with(&canon)
            {
                tab.location = Location::Path(fallback_parent.clone());
                tab.history.push(tab.location.clone());
                tab.history_idx = tab.history.len() - 1;
                if idx == self.active_tab {
                    moved_active = true;
                }
            }
        }
        if moved_active {
            self.load_active_tab(cx);
        }
        self.spawn_relock_vault(canon, false, cx);
    }

    fn spawn_relock_vault(&mut self, canon: PathBuf, is_auto: bool, cx: &mut Context<Self>) {
        let Some(sess) = self.session_vaults.remove(&canon) else {
            return;
        };
        let name = sess.name.clone();
        let pw = sess.password.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { lock_folder(&canon, &pw) })
                .await;
            let _ = this.update(cx, |win, cx| match res {
                Ok(()) => {
                    win.load_active_tab(cx);
                    let verb = if is_auto { "Auto-locked" } else { "Locked" };
                    win.show_toast(format!("{verb} \"{name}\""), false, cx);
                }
                Err(e) => win.show_error_alert("Unable to Re-lock Folder", format!("{e}"), cx),
            });
        })
        .detach();
    }

    pub fn remove_vault_protection(&mut self, vault_root: &Path, cx: &mut Context<Self>) {
        let canon = Self::canon_vault_key(vault_root);
        if self.session_vaults.remove(&canon).is_some() {
            self.show_toast("Password lock removed — folder stays unlocked", false, cx);
            cx.notify();
        }
    }

    pub fn relock_all_session_vaults_sync(&mut self) {
        for (root, sess) in self.session_vaults.drain() {
            let _ = lock_folder(&root, &sess.password);
        }
    }

    pub fn open_unlock_folder_modal(
        &mut self,
        path: PathBuf,
        name: String,
        open_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_popover = None;
        self.show_password = false;
        self.active_modal = Some(ActiveModal::UnlockFolder {
            path,
            name,
            open_after,
            auto_relock: true,
            unlocking: false,
            error: None,
        });
        let theme = &self.theme;
        self.modal_password_input.update(cx, |input, cx| {
            input.masked = true;
            input.placeholder = "Password".into();
            input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            input.set_text("", false, cx);
        });
        let h = self.modal_password_input.read(cx).focus_handle.clone();
        h.focus(window, cx);
        cx.notify();
    }

    pub fn submit_modal_input(&mut self, val: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.active_modal.take() else {
            return;
        };
        let pw1 = self.modal_password_input.read(cx).content.to_string();
        let pw2 = self.modal_confirm_input.read(cx).content.to_string();
        self.focus_handle.focus(window, cx);

        match modal {
            ActiveModal::NewFolder => {
                if let Some(dir) = self.tab().location.as_path().cloned() {
                    match create_folder(&dir, val) {
                        Ok(created) => {
                            self.undo_stack.push(UndoAction::Mkdir { created });
                            self.load_active_tab(cx);
                            self.show_toast(format!("Created folder \"{}\"", val.trim()), true, cx);
                        }
                        Err(e) => self.show_error_alert("Oops! Something went wrong.", format!("{e}"), cx),
                    }
                }
            }
            ActiveModal::Rename { path, .. } => match rename_entry(&path, val) {
                Ok(new_path) => {
                    self.undo_stack.push(UndoAction::Rename {
                        from: path,
                        to: new_path,
                    });
                    self.load_active_tab(cx);
                    self.show_toast(format!("Renamed to \"{}\"", val.trim()), true, cx);
                }
                Err(e) => self.show_error_alert("Rename Failed", format!("{e}"), cx),
            },
            ActiveModal::Compress { sources } => {
                if !pw1.is_empty() && pw1 != pw2 {
                    self.active_modal = Some(ActiveModal::Compress { sources });
                    self.show_toast("Passwords do not match", false, cx);
                    return;
                }
                if let Some(dir) = self.tab().location.as_path().cloned() {
                    let ext = match self.compress_format {
                        ArchiveFormat::Zip => "zip",
                        ArchiveFormat::TarGz => "tar.gz",
                        _ => "tar",
                    };
                    let trimmed = val.trim();
                    let dest = dir.join(format!("{trimmed}.{ext}"));
                    let fmt = self.compress_format;
                    let pw_opt = if pw1.is_empty() { None } else { Some(pw1) };
                    self.show_toast(format!("Compressing \"{trimmed}.{ext}\"..."), false, cx);
                    cx.spawn(async move |this, cx| {
                        let cancel = AtomicBool::new(false);
                        let res = cx
                            .background_executor()
                            .spawn(async move {
                                create_archive_with_password(
                                    &sources,
                                    &dest,
                                    fmt,
                                    pw_opt.as_deref(),
                                    &cancel,
                                )
                            })
                            .await;
                        let _ = this.update(cx, |win, cx| match res {
                            Ok(()) => {
                                win.load_active_tab(cx);
                                win.show_toast("Archive created", false, cx);
                            }
                            Err(e) => win.show_error_alert("Compression Failed", format!("{e}"), cx),
                        });
                    })
                    .detach();
                }
            }
            ActiveModal::LockFolder { path, name } => {
                if pw1.is_empty() || pw1 != pw2 {
                    self.active_modal = Some(ActiveModal::LockFolder { path, name });
                    self.show_toast("Enter matching non-empty passwords", false, cx);
                    return;
                }
                self.show_toast(format!("Encrypting \"{name}\"..."), false, cx);
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { lock_folder(&path, &pw1) })
                        .await;
                    let _ = this.update(cx, |win, cx| match res {
                        Ok(()) => {
                            win.load_active_tab(cx);
                            win.show_toast(format!("Locked \"{name}\" with password"), false, cx);
                        }
                        Err(e) => win.show_error_alert("Unable to Lock Folder", format!("{e}"), cx),
                    });
                })
                .detach();
            }
            ActiveModal::UnlockFolder {
                path,
                name,
                open_after,
                auto_relock,
                unlocking,
                ..
            } => {
                if unlocking {
                    self.active_modal = Some(ActiveModal::UnlockFolder {
                        path,
                        name,
                        open_after,
                        auto_relock,
                        unlocking: true,
                        error: None,
                    });
                    return;
                }
                if pw1.is_empty() {
                    self.active_modal = Some(ActiveModal::UnlockFolder {
                        path,
                        name,
                        open_after,
                        auto_relock,
                        unlocking: false,
                        error: Some("Please enter your password.".to_string()),
                    });
                    let h = self.modal_password_input.read(cx).focus_handle.clone();
                    h.focus(window, cx);
                    cx.notify();
                    return;
                }
                self.active_modal = Some(ActiveModal::UnlockFolder {
                    path: path.clone(),
                    name: name.clone(),
                    open_after,
                    auto_relock,
                    unlocking: true,
                    error: None,
                });
                let canon = Self::canon_vault_key(&path);
                let pw_mem = Zeroizing::new(pw1.clone());
                let target_open = path.clone();
                let window_handle = window.window_handle();
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move { unlock_folder(&path, &pw1) })
                        .await;
                    let _ = this.update(cx, |win, cx| match res {
                        Ok(()) => {
                            win.active_modal = None;
                            if auto_relock {
                                win.session_vaults.insert(
                                    canon,
                                    VaultSession {
                                        password: pw_mem,
                                        name: name.clone(),
                                        entered: open_after,
                                    },
                                );
                            }
                            let _ = window_handle.update(cx, |_, window, cx| {
                                win.focus_handle.focus(window, cx);
                            });
                            if open_after {
                                win.navigate_to(Location::Path(target_open), cx);
                            } else {
                                win.load_active_tab(cx);
                            }
                            let msg = if auto_relock {
                                format!("Unlocked \"{name}\" (auto re-locks on exit)")
                            } else {
                                format!("Unlocked \"{name}\" permanently")
                            };
                            win.show_toast(msg, false, cx);
                        }
                        Err(e) => {
                            win.active_modal = Some(ActiveModal::UnlockFolder {
                                path: target_open,
                                name,
                                open_after,
                                auto_relock,
                                unlocking: false,
                                error: Some(e.to_string()),
                            });
                            win.modal_password_input.update(cx, |inp, cx| {
                                inp.set_text("", false, cx);
                            });
                            let h = win.modal_password_input.read(cx).focus_handle.clone();
                            let _ = window_handle.update(cx, |_, window, cx| {
                                h.focus(window, cx);
                            });
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            other => {
                self.active_modal = Some(other);
            }
        }
        cx.notify();
    }

    pub fn open_properties_selected(&mut self, cx: &mut Context<Self>) {
        let Some(first_idx) = self.tab().selected.iter().min().copied() else {
            if let Location::Path(dir) = &self.tab().location {
                self.open_properties_for_path(dir.clone(), cx);
            }
            return;
        };
        if let Some(entry) = self.tab().entry_at_display(first_idx) {
            let p = entry.resolve_path(&self.tab().snapshot.dir);
            self.open_properties_for_path(p, cx);
        }
    }

    pub fn open_properties_for_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let id = nautilus_core::ProcessIdentity::current();
        let Some(entry) = nautilus_core::build_entry_from_path(&path, id) else {
            return;
        };
        let mime = nautilus_xdg::detect_mime(&path, entry.is_dir()).to_string();
        let is_dir = entry.is_dir();
        let is_locked = entry.is_locked();
        let initial_size = if is_dir { None } else { Some(entry.size) };

        let free_bytes = rustix::fs::statvfs(&path)
            .ok()
            .or_else(|| path.parent().and_then(|p| rustix::fs::statvfs(p).ok()))
            .map(|st| st.f_bavail.saturating_mul(st.f_frsize));

        let git_info = if is_dir && !is_locked {
            inspect_git_repo(&path)
        } else {
            None
        };

        self.active_popover = None;
        self.active_modal = Some(ActiveModal::Properties {
            path: path.clone(),
            name: entry.name.to_string(),
            mime,
            is_dir,
            is_locked,
            size_bytes: initial_size,
            free_bytes,
            item_count: if is_dir { None } else { Some(1) },
            mode: entry.mode,
            modified_secs: entry.modified_secs,
            created_secs: entry.created_secs,
            git_info,
            show_permissions: false,
        });

        if is_dir && !is_locked {
            let target = path.clone();
            cx.spawn(async move |this, cx| {
                let (bytes, count) = cx
                    .background_executor()
                    .spawn(async move {
                        let cancel = AtomicBool::new(false);
                        nautilus_core::compute_total_size(std::slice::from_ref(&target), &cancel)
                    })
                    .await;
                let _ = this.update(cx, |win, cx| {
                    if let Some(ActiveModal::Properties {
                        path: modal_path,
                        size_bytes,
                        item_count,
                        ..
                    }) = &mut win.active_modal
                        && *modal_path == path
                    {
                        *size_bytes = Some(bytes);
                        *item_count = Some(count.saturating_sub(1));
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub fn extract_selected_archive(&mut self, cx: &mut Context<Self>) {
        let Some(first_idx) = self.tab().selected.iter().min().copied() else {
            return;
        };
        let Some(entry) = self.tab().entry_at_display(first_idx).cloned() else {
            return;
        };
        let archive_path = entry.resolve_path(&self.tab().snapshot.dir);
        let dest_parent = self.tab().snapshot.dir.as_ref().clone();
        cx.spawn(async move |this, cx| {
            let cancel = AtomicBool::new(false);
            let res = cx
                .background_executor()
                .spawn(async move { extract_archive(&archive_path, &dest_parent, &cancel) })
                .await;
            let _ = this.update(cx, |win, cx| match res {
                Ok(_) => {
                    win.load_active_tab(cx);
                    win.show_toast("Extracted archive", false, cx);
                }
                Err(e) => win.show_error_alert("Extract Failed", format!("{e}"), cx),
            });
        })
        .detach();
    }

    pub fn toggle_bookmark(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(pos) = self.bookmarks.iter().position(|b| b.path == path) {
            self.bookmarks.remove(pos);
        } else {
            let label = path
                .file_name()
                .map(|s| compact_str::CompactString::from(s.to_string_lossy().as_ref()))
                .unwrap_or_else(|| compact_str::CompactString::from("/"));
            self.bookmarks.push(Bookmark { path, label });
        }
        let _ = save_gtk_bookmarks(&self.bookmarks);
        cx.notify();
    }

    pub fn toggle_star_selected(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        for p in paths {
            self.starred.toggle(p);
        }
        self.load_active_tab(cx);
    }

    pub fn set_sort(&mut self, col: SortColumn, cx: &mut Context<Self>) {
        if self.prefs.sort.column == col {
            self.prefs.sort.ascending = !self.prefs.sort.ascending;
        } else {
            self.prefs.sort.column = col;
            self.prefs.sort.ascending = true;
        }
        let sort = self.prefs.sort;
        let show_hidden = self.prefs.show_hidden;
        self.tab_mut().recompute_sort(sort, show_hidden);
        cx.notify();
    }

    pub fn open_new_tab(&mut self, loc: Location, cx: &mut Context<Self>) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(TabState::new(id, loc));
        self.active_tab = self.tabs.len() - 1;
        self.load_active_tab(cx);
    }

    pub fn switch_to_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        self.active_tab = idx;
        if let Location::Path(ref p) = self.tabs[idx].location
            && let Some(ref mut w) = self.watcher
        {
            let _ = w.watch_dir(p);
        }
        cx.notify();
    }

    pub fn close_tab_at(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            return;
        }
        self.tabs.remove(idx);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
        if let Location::Path(ref p) = self.tabs[self.active_tab].location
            && let Some(ref mut w) = self.watcher
        {
            let _ = w.watch_dir(p);
        }
        self.relock_unvisited_vaults(cx);
        cx.notify();
    }

    pub fn show_toast(&mut self, message: impl Into<String>, can_undo: bool, cx: &mut Context<Self>) {
        let msg = message.into();
        self.toast = Some(ToastNotice {
            message: msg.clone(),
            can_undo,
        });
        cx.spawn(async move |this, cx| {
            smol::Timer::after(std::time::Duration::from_secs(4)).await;
            let _ = this.update(cx, |win, cx| {
                if win.toast.as_ref().is_some_and(|t| t.message == msg) {
                    win.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn handle_undo(&mut self, cx: &mut Context<Self>) {
        let trash = self.trash_dirs.clone();
        match self.undo_stack.undo(&trash) {
            Ok(Some(msg)) => {
                self.load_active_tab(cx);
                self.show_toast(msg, false, cx);
            }
            Ok(None) => self.show_toast("Nothing to undo", false, cx),
            Err(e) => self.show_error_alert("Undo Failed", format!("{e}"), cx),
        }
    }

    pub fn handle_redo(&mut self, cx: &mut Context<Self>) {
        let trash = self.trash_dirs.clone();
        match self.undo_stack.redo(&trash) {
            Ok(Some(msg)) => {
                self.load_active_tab(cx);
                self.show_toast(msg, false, cx);
            }
            Ok(None) => self.show_toast("Nothing to redo", false, cx),
            Err(e) => self.show_error_alert("Redo Failed", format!("{e}"), cx),
        }
    }

    pub fn delete_selected_permanently(&mut self, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        self.active_popover = None;
        self.active_modal = Some(ActiveModal::ConfirmDelete { paths });
        cx.notify();
    }

    pub fn confirm_permanent_delete(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let is_trash_view = matches!(self.tab().location, Location::Trash);
        let trash_ids: Vec<String> = if is_trash_view {
            self.selected_entries()
                .into_iter()
                .filter_map(|e| e.trash_id.map(|s| s.to_string()))
                .collect()
        } else {
            Vec::new()
        };
        let trash = self.trash_dirs.clone();

        cx.spawn(async move |this, cx| {
            let res: anyhow::Result<()> = cx
                .background_executor()
                .spawn(async move {
                    if is_trash_view && !trash_ids.is_empty() {
                        for id in trash_ids {
                            delete_from_trash(&id, &trash)?;
                        }
                    } else {
                        for p in paths {
                            delete_permanently(&p)?;
                        }
                    }
                    Ok(())
                })
                .await;
            let _ = this.update(cx, |win, cx| match res {
                Ok(()) => {
                    win.load_active_tab(cx);
                    win.show_toast("Deleted permanently", false, cx);
                }
                Err(e) => win.show_error_alert("Delete Failed", format!("{e}"), cx),
            });
        })
        .detach();
    }

    pub fn activate_volume(&mut self, vol: VolumeInfo, cx: &mut Context<Self>) {
        if let Some(mp) = vol.mount_point {
            self.navigate_to(Location::Path(mp), cx);
            return;
        }
        let obj = vol.object_path.to_string();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { smol::block_on(mount_volume(&obj)) })
                .await;
            let _ = this.update(cx, |win, cx| match res {
                Ok(mp) => {
                    win.refresh_volumes(cx);
                    win.navigate_to(Location::Path(mp), cx);
                }
                Err(e) => win.show_error_alert("Mount Failed", format!("{e}"), cx),
            });
        })
        .detach();
    }

    pub fn unmount_or_eject_volume(&mut self, vol: VolumeInfo, cx: &mut Context<Self>) {
        let obj = vol.object_path.to_string();
        let drive = vol.drive_path.map(|d| d.to_string());
        let eject = vol.is_ejectable;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    smol::block_on(async {
                        if !obj.is_empty() {
                            unmount_volume(&obj).await?;
                        }
                        if eject && let Some(dp) = drive {
                            let _ = eject_drive(&dp).await;
                        }
                        anyhow::Ok(())
                    })
                })
                .await;
            let _ = this.update(cx, |win, cx| match res {
                Ok(()) => {
                    win.refresh_volumes(cx);
                    win.show_toast("Volume safely removed", false, cx);
                }
                Err(e) => win.show_error_alert("Unmount Failed", format!("{e}"), cx),
            });
        })
        .detach();
    }

    pub fn open_with_app(&mut self, app_idx: usize, path: PathBuf, cx: &mut Context<Self>) {
        let apps = self.desktop_registry().apps_for_path(&path, path.is_dir());
        if let Some(app) = apps.get(app_idx)
            && let Err(e) = launch_with_app(app, &[path])
        {
            self.show_error_alert("Launch Failed", format!("{e}"), cx);
        }
        self.active_popover = None;
        cx.notify();
    }

    pub fn open_terminal_at(&mut self, target: &Path, cx: &mut Context<Self>) {
        if let Err(e) = open_in_terminal(target) {
            self.show_error_alert("Terminal Launch Failed", format!("{e}"), cx);
        }
        self.active_popover = None;
        cx.notify();
    }

    pub fn refresh_git_statuses_for_active_tab(&mut self, cx: &mut Context<Self>) {
        let tab = self.tab();
        let tab_id = tab.id;
        let cur_dir = tab.location.as_path().cloned();
        let is_inside_git = tab.git_info.is_some();
        let parent = tab.snapshot.dir.as_ref();
        let sub_repos: Vec<PathBuf> = tab
            .snapshot
            .entries
            .iter()
            .filter(|e| e.is_dir() && e.is_git_repo())
            .take(32)
            .map(|e| e.resolve_path(parent))
            .collect();

        if cur_dir.is_none() || (!is_inside_git && sub_repos.is_empty()) {
            self.active_git_summary = None;
            self.active_git_changes.clear();
            cx.notify();
            return;
        }

        cx.spawn(async move |this, cx| {
            let (active_sum, active_changes, sub_sums) = cx
                .background_executor()
                .spawn(async move {
                    let active = if is_inside_git
                        && let Some(ref d) = cur_dir
                    {
                        inspect_git_status_full(d)
                    } else {
                        None
                    };
                    let mut sub_map = Vec::with_capacity(sub_repos.len());
                    for r in sub_repos {
                        if let Some(s) = inspect_git_summary(&r) {
                            sub_map.push((r, s));
                        }
                    }
                    match active {
                        Some((s, ch)) => (Some(s), ch, sub_map),
                        None => (None, Vec::new(), sub_map),
                    }
                })
                .await;

            let _ = this.update(cx, |win, cx| {
                if win.tab().id != tab_id {
                    return;
                }
                win.active_git_summary = active_sum.clone();
                win.active_git_changes.clear();
                if let Some(ref sum) = active_sum {
                    win.git_summaries.insert(sum.repo_root.clone(), sum.clone());
                    for ch in active_changes {
                        win.active_git_changes
                            .insert(sum.repo_root.join(&ch.path), ch);
                    }
                }
                for (p, s) in sub_sums {
                    win.git_summaries.insert(p, s);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_git_manager(
        &mut self,
        repo_dir: PathBuf,
        tab: GitModalTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_popover = None;
        let theme = &self.theme;
        self.git_commit_input.update(cx, |inp, cx| {
            inp.masked = false;
            inp.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            inp.set_text("", false, cx);
        });
        self.git_branch_input.update(cx, |inp, cx| {
            inp.masked = false;
            inp.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            inp.set_text("", false, cx);
        });
        self.git_stash_input.update(cx, |inp, cx| {
            inp.masked = false;
            inp.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
            inp.set_text("", false, cx);
        });

        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let dash_opt = cx
                .background_executor()
                .spawn(async move {
                    let dash = load_git_dashboard(&repo_dir);
                    (repo_dir, dash)
                })
                .await;

            let _ = this.update(cx, |win, cx| {
                let (repo_dir, Some(dash)) = dash_opt else {
                    win.show_error_alert("Git Error", "Selected folder is not a Git repository.", cx);
                    return;
                };
                win.git_summaries
                    .insert(dash.repo_root.clone(), dash.summary.clone());
                win.active_modal = Some(ActiveModal::GitManager(Box::new(GitManagerState {
                    repo_dir,
                    active_tab: tab,
                    dashboard: dash,
                    busy: false,
                    last_output: None,
                    selected_diff_title: None,
                    selected_diff: None,
                })));
                let h = win.git_commit_input.read(cx).focus_handle.clone();
                let _ = window_handle.update(cx, |_, window, cx| {
                    if tab == GitModalTab::Changes {
                        h.focus(window, cx);
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_git_op<F>(
        &mut self,
        repo_dir: PathBuf,
        status_label: impl Into<String>,
        op: F,
        cx: &mut Context<Self>,
    ) where
        F: FnOnce(&Path) -> anyhow::Result<String> + Send + 'static,
    {
        let label = status_label.into();
        self.active_popover = None;
        if let Some(ActiveModal::GitManager(ref mut gm)) = self.active_modal {
            gm.busy = true;
            gm.last_output = Some(format!("{label}..."));
        } else {
            self.show_toast(format!("{label}..."), false, cx);
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (res, fresh_dash) = cx
                .background_executor()
                .spawn(async move {
                    let res = op(&repo_dir);
                    let dash = load_git_dashboard(&repo_dir);
                    (res, dash)
                })
                .await;

            let _ = this.update(cx, |win, cx| {
                win.load_active_tab(cx);
                if let Some(ref d) = fresh_dash {
                    win.git_summaries
                        .insert(d.repo_root.clone(), d.summary.clone());
                }
                if let Some(ActiveModal::GitManager(ref mut gm)) = win.active_modal {
                    gm.busy = false;
                    if let Some(d) = fresh_dash {
                        gm.dashboard = d;
                    }
                    match res {
                        Ok(out) => {
                            gm.last_output = Some(if out.trim().is_empty() {
                                format!("{label}: OK")
                            } else {
                                out
                            });
                            win.show_toast(format!("{label} succeeded"), false, cx);
                        }
                        Err(e) => {
                            gm.last_output = Some(format!("Error: {e}"));
                            win.show_toast(format!("{label} failed"), false, cx);
                        }
                    }
                } else {
                    match res {
                        Ok(out) => {
                            let summary_line = out.lines().next().unwrap_or("Done");
                            win.show_toast(format!("{label}: {summary_line}"), false, cx);
                        }
                        Err(e) => {
                            win.show_error_alert(format!("{label} Failed"), format!("{e}"), cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn git_load_file_diff(
        &mut self,
        repo_dir: PathBuf,
        rel_path: String,
        staged: bool,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let title = format!(
                "{} ({})",
                rel_path,
                if staged { "staged" } else { "working tree" }
            );
            let res = cx
                .background_executor()
                .spawn(async move { git_diff_file(&repo_dir, &rel_path, staged) })
                .await;
            let _ = this.update(cx, |win, cx| {
                if let Some(ActiveModal::GitManager(ref mut gm)) = win.active_modal {
                    gm.selected_diff_title = Some(title);
                    gm.selected_diff = Some(match res {
                        Ok(d) if !d.trim().is_empty() => d,
                        Ok(_) => "(No diff lines — untracked or binary file)".to_string(),
                        Err(e) => format!("Failed to read diff: {e}"),
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn git_load_commit_show(
        &mut self,
        repo_dir: PathBuf,
        sha: String,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let short = sha[..sha.len().min(7)].to_string();
            let res = cx
                .background_executor()
                .spawn(async move { git_show_commit(&repo_dir, &sha) })
                .await;
            let _ = this.update(cx, |win, cx| {
                if let Some(ActiveModal::GitManager(ref mut gm)) = win.active_modal {
                    gm.selected_diff_title = Some(format!("Commit {short}"));
                    gm.selected_diff = Some(res.unwrap_or_else(|e| format!("Error: {e}")));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn git_action_init(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Initialize Git", git_init, cx);
    }

    pub fn git_action_fetch(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Git Fetch", git_fetch, cx);
    }

    pub fn git_action_pull(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Git Pull", git_pull, cx);
    }

    pub fn git_action_push(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Git Push", git_push, cx);
    }

    pub fn git_action_sync(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Git Sync", git_sync, cx);
    }

    pub fn git_action_bundle_backup(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(
            dir,
            "Git Bundle Backup",
            |d| {
                let p = git_create_bundle_backup(d)?;
                Ok(format!("Saved bundle: {}", p.display()))
            },
            cx,
        );
    }

    pub fn git_action_archive_backup(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(
            dir,
            "Git Archive Snapshot",
            |d| {
                let p = git_create_archive_backup(d)?;
                Ok(format!("Saved archive: {}", p.display()))
            },
            cx,
        );
    }

    pub fn git_open_backup_folder(&mut self, repo_root: &Path, cx: &mut Context<Self>) {
        let dir = git_backup_dir_for(repo_root);
        let _ = std::fs::create_dir_all(&dir);
        self.active_modal = None;
        self.navigate_to(Location::Path(dir), cx);
    }

    pub fn git_action_commit(&mut self, dir: PathBuf, and_push: bool, cx: &mut Context<Self>) {
        let msg = self.git_commit_input.read(cx).content.to_string();
        if msg.trim().is_empty() {
            if let Some(ActiveModal::GitManager(ref mut gm)) = self.active_modal {
                gm.last_output = Some("Enter a commit message first.".to_string());
                cx.notify();
            }
            return;
        }
        self.git_commit_input.update(cx, |inp, cx| inp.set_text("", false, cx));
        let label = if and_push { "Commit & Push" } else { "Git Commit" };
        self.run_git_op(
            dir,
            label,
            move |d| {
                let out = git_commit(d, &msg)?;
                if and_push {
                    let push_out = git_push(d)?;
                    Ok(format!("{out}\n{push_out}"))
                } else {
                    Ok(out)
                }
            },
            cx,
        );
    }

    pub fn git_action_stage_all(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Stage All", git_stage_all, cx);
    }

    pub fn git_action_unstage_all(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Unstage All", git_unstage_all, cx);
    }

    pub fn git_action_stage(&mut self, dir: PathBuf, path: String, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Stage File", move |d| git_stage_path(d, &path), cx);
    }

    pub fn git_action_unstage(&mut self, dir: PathBuf, path: String, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Unstage File", move |d| git_unstage_path(d, &path), cx);
    }

    pub fn git_action_discard(
        &mut self,
        dir: PathBuf,
        path: String,
        untracked: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_git_op(
            dir,
            "Discard Changes",
            move |d| git_discard_path(d, &path, untracked),
            cx,
        );
    }

    pub fn git_action_checkout(&mut self, dir: PathBuf, branch: String, cx: &mut Context<Self>) {
        self.run_git_op(
            dir,
            format!("Checkout {branch}"),
            move |d| git_checkout_branch(d, &branch),
            cx,
        );
    }

    pub fn git_action_create_branch(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let name = self.git_branch_input.read(cx).content.to_string();
        if name.trim().is_empty() {
            return;
        }
        self.git_branch_input.update(cx, |inp, cx| inp.set_text("", false, cx));
        self.run_git_op(
            dir,
            format!("Create Branch {name}"),
            move |d| git_create_branch(d, &name),
            cx,
        );
    }

    pub fn git_action_merge_branch(&mut self, dir: PathBuf, branch: String, cx: &mut Context<Self>) {
        self.run_git_op(
            dir,
            format!("Merge {branch}"),
            move |d| git_merge_branch(d, &branch),
            cx,
        );
    }

    pub fn git_action_delete_branch(&mut self, dir: PathBuf, branch: String, cx: &mut Context<Self>) {
        self.run_git_op(
            dir,
            format!("Delete Branch {branch}"),
            move |d| git_delete_branch(d, &branch),
            cx,
        );
    }

    pub fn git_action_create_tag(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let tag = self.git_branch_input.read(cx).content.to_string();
        if tag.trim().is_empty() {
            return;
        }
        self.git_branch_input.update(cx, |inp, cx| inp.set_text("", false, cx));
        self.run_git_op(dir, format!("Create Tag {tag}"), move |d| git_create_tag(d, &tag), cx);
    }

    pub fn git_action_set_remote(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let url = self.git_branch_input.read(cx).content.to_string();
        if url.trim().is_empty() {
            return;
        }
        self.git_branch_input.update(cx, |inp, cx| inp.set_text("", false, cx));
        self.run_git_op(dir, "Set Origin URL", move |d| git_set_remote(d, &url), cx);
    }

    pub fn git_action_revert_commit(&mut self, dir: PathBuf, sha: String, cx: &mut Context<Self>) {
        self.run_git_op(dir, "Revert Commit", move |d| git_revert_commit(d, &sha), cx);
    }

    pub fn git_action_stash_push(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let msg = self.git_stash_input.read(cx).content.to_string();
        self.git_stash_input.update(cx, |inp, cx| inp.set_text("", false, cx));
        self.run_git_op(dir, "Stash Changes", move |d| git_stash_push(d, &msg), cx);
    }

    pub fn git_action_stash_apply(&mut self, dir: PathBuf, r: String, cx: &mut Context<Self>) {
        self.run_git_op(dir, format!("Apply {r}"), move |d| git_stash_apply(d, &r), cx);
    }

    pub fn git_action_stash_pop(&mut self, dir: PathBuf, r: String, cx: &mut Context<Self>) {
        self.run_git_op(dir, format!("Pop {r}"), move |d| git_stash_pop(d, &r), cx);
    }

    pub fn git_action_stash_drop(&mut self, dir: PathBuf, r: String, cx: &mut Context<Self>) {
        self.run_git_op(dir, format!("Drop {r}"), move |d| git_stash_drop(d, &r), cx);
    }

    pub fn move_keyboard_selection(
        &mut self,
        dx: isize,
        dy: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.tab().visible_count();
        if count == 0 {
            return;
        }
        let cols = match self.prefs.view_mode {
            ViewMode::Grid => {
                let width = self
                    .last_grid_bounds
                    .get()
                    .map(|b| b.size.width)
                    .unwrap_or_else(|| window.viewport_size().width - px(220.0));
                viewport_cols(width, self.prefs.grid_zoom.cell_size().0) as isize
            }
            ViewMode::List => 1,
        };
        let cur = self.tab().focused_idx.unwrap_or(0) as isize;
        let next = (cur + dx + dy * cols).clamp(0, (count - 1) as isize) as usize;
        self.select_display_index(next, false, false, cx);
        let row = match self.prefs.view_mode {
            ViewMode::Grid => next / (cols as usize).max(1),
            ViewMode::List => next,
        };
        self.tab()
            .scroll_handle
            .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
    }

    pub fn entry_icon_or_thumb(&self, entry: &FileEntry, parent_dir: &Path) -> Option<PathBuf> {
        let idx = self.icon_index.read();
        idx.resolve_entry_icon(entry, parent_dir, &self.user_dirs)
            .cloned()
    }

    pub fn request_thumbnail_for(
        &self,
        entry: &FileEntry,
        parent_dir: &Path,
    ) -> Option<Arc<gpui::RenderImage>> {
        if entry.is_dir() {
            return None;
        }
        let full = entry.resolve_path(parent_dir);
        self.thumbs.get_or_request(ThumbKey {
            path: full,
            modified_secs: entry.modified_secs,
        })
    }
}

impl Focusable for NautilusWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for NautilusWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = rgb(self.theme.window_bg);
        let fg = rgb(self.theme.window_fg);
        let font_family = SharedString::from(self.theme.font_family.as_str());

        let show_tabs = self.tabs.len() > 1 && self.chooser.is_none();

        div()
            .id("nautilus-root")
            .size_full()
            .rounded(px(12.0))
            .overflow_hidden()
            .cursor(CursorStyle::Arrow)
            .flex()
            .flex_col()
            .bg(bg)
            .text_color(fg)
            .font_family(font_family)
            .text_size(px(self.theme.font_size))
            .key_context("Nautilus")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.active_modal.is_some() || this.editing_path {
                    return;
                }
                let in_header_search = this.tab().search_active
                    && this.tab().search_mode == SearchMode::HeaderBar;
                if in_header_search {
                    return;
                }
                let mods = &ev.keystroke.modifiers;
                if mods.control || mods.alt || mods.platform || mods.function {
                    return;
                }
                if ev.keystroke.key == "backspace"
                    && this.tab().search_active
                    && this.tab().search_mode == SearchMode::TypeAhead
                {
                    let mut q = this.tab().search_query.clone();
                    q.pop();
                    if q.is_empty() {
                        this.close_search(window, cx);
                    } else {
                        this.activate_type_ahead(q, cx);
                    }
                    return;
                }
                if let Some(ch_str) = ev.keystroke.key_char.as_deref()
                    && !ch_str.is_empty()
                    && ch_str.chars().all(|c| !c.is_control())
                {
                    // Ignore bare spacebar at start so Space continues to trigger Preview
                    if !this.tab().search_active && ch_str == " " {
                        return;
                    }
                    let mut q = if this.tab().search_active {
                        this.tab().search_query.clone()
                    } else {
                        String::new()
                    };
                    q.push_str(ch_str);
                    this.activate_type_ahead(q, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NavigateBack, _, cx| this.go_back(cx)))
            .on_action(cx.listener(|this, _: &NavigateForward, _, cx| this.go_forward(cx)))
            .on_action(cx.listener(|this, _: &NavigateUp, _, cx| this.go_up(cx)))
            .on_action(cx.listener(|this, _: &FocusPathbar, window, cx| this.start_path_edit(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSearch, window, cx| {
                this.toggle_search_with_scope(SearchScope::CurrentFolder, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleHidden, _, cx| {
                this.prefs.show_hidden = !this.prefs.show_hidden;
                let sort = this.prefs.sort;
                let sh = this.prefs.show_hidden;
                this.tab_mut().recompute_sort(sort, sh);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleViewMode, _, cx| {
                this.prefs.view_mode = match this.prefs.view_mode {
                    ViewMode::Grid => ViewMode::List,
                    ViewMode::List => ViewMode::Grid,
                };
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SetListView, _, cx| {
                this.prefs.view_mode = ViewMode::List;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SetGridView, _, cx| {
                this.prefs.view_mode = ViewMode::Grid;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.prefs.sidebar_visible = !this.prefs.sidebar_visible;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewTab, _, cx| {
                if this.chooser.is_none() {
                    let loc = this.tab().location.clone();
                    this.open_new_tab(loc, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if this.chooser.is_some() {
                    this.cancel_chooser(window, cx);
                } else {
                    this.close_tab_at(this.active_tab, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewFolder, window, cx| this.open_new_folder_modal(window, cx)))
            .on_action(cx.listener(|this, _: &RenameSelected, window, cx| this.open_rename_modal(window, cx)))
            .on_action(cx.listener(|this, _: &TrashSelected, _, cx| this.trash_selected(cx)))
            .on_action(cx.listener(|this, _: &DeletePermanently, _, cx| this.delete_selected_permanently(cx)))
            .on_action(cx.listener(|this, _: &SelectAllItems, _, cx| {
                let n = this.tab().visible_count();
                let tab = this.tab_mut();
                tab.selected = (0..n).collect();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CopyItems, _, cx| this.copy_selected(false, cx)))
            .on_action(cx.listener(|this, _: &CutItems, _, cx| this.copy_selected(true, cx)))
            .on_action(cx.listener(|this, _: &PasteItems, _, cx| this.paste_into_current(cx)))
            .on_action(cx.listener(|this, _: &UndoActionCmd, _, cx| this.handle_undo(cx)))
            .on_action(cx.listener(|this, _: &RedoActionCmd, _, cx| this.handle_redo(cx)))
            .on_action(cx.listener(|this, _: &RefreshDir, _, cx| this.load_active_tab(cx)))
            .on_action(cx.listener(|this, _: &ShowProperties, _, cx| this.open_properties_selected(cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.prefs.grid_zoom = this.prefs.grid_zoom.zoom_in();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.prefs.grid_zoom = this.prefs.grid_zoom.zoom_out();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| {
                this.prefs.grid_zoom = GridZoom::Medium;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenSelected, window, cx| {
                if let Some(idx) = this.tab().selected.iter().min().copied() {
                    this.open_entry_at(idx, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PreviewSelected, _, cx| {
                this.open_preview_selected(cx);
            }))
            .on_action(cx.listener(|this, _: &MoveLeft, window, cx| this.move_keyboard_selection(-1, 0, window, cx)))
            .on_action(cx.listener(|this, _: &MoveRight, window, cx| this.move_keyboard_selection(1, 0, window, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, window, cx| this.move_keyboard_selection(0, -1, window, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, window, cx| this.move_keyboard_selection(0, 1, window, cx)))
            .on_action(cx.listener(|this, _: &DismissOverlay, window, cx| {
                if this.active_modal.is_some() {
                    this.active_modal = None;
                } else if this.active_popover.is_some() {
                    this.active_popover = None;
                } else if this.editing_path {
                    this.editing_path = false;
                } else if this.tab().search_active {
                    this.close_search(window, cx);
                    return;
                } else if this.chooser.is_some() {
                    this.cancel_chooser(window, cx);
                    return;
                } else {
                    this.tab_mut().selected.clear();
                }
                this.focus_handle.focus(window, cx);
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.active_popover.is_some() {
                    this.active_popover = None;
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.drag_select.take().is_some() {
                    cx.notify();
                }
            }))
            .child(self.render_split_headerbar(window, cx))
            .when(show_tabs, |el| el.child(self.render_tab_bar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .when(self.prefs.sidebar_visible, |el| el.child(self.render_sidebar(cx)))
                    .child(self.render_main_content(window, cx)),
            )
            .children(self.render_overlays(window, cx))
    }
}

fn encode_file_uri_bytes(path: &Path) -> String {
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

pub fn render_symbolic_icon(name: &str, size_px: f32, color: u32) -> AnyElement {
    gpui::svg()
        .path(format!("symbolic/{name}.svg"))
        .size(px(size_px))
        .text_color(rgb(color))
        .into_any_element()
}
