use crate::state::{
    ActiveModal, ActivePopover, GitModalTab, GridZoom, Location, PreviewContent, SearchMode,
};
use crate::views::format_timestamp;
use crate::window::{NautilusWindow, render_symbolic_icon};
use gpui::{
    AnyElement, Context, CursorStyle, MouseButton, SharedString, Window, div, img, prelude::*, px,
    rgb, rgba,
};
use nautilus_core::{ArchiveFormat, ConflictAction, ConflictResponse, SortColumn, format_bytes};
use nautilus_xdg::{FolderKind, folder_asset_path};
use std::os::unix::fs::PermissionsExt;

impl NautilusWindow {
    pub fn render_overlays(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();

        if let Some(ref pop) = self.active_popover {
            out.push(self.render_popover(pop, window, cx));
        }
        if let Some(ref modal) = self.active_modal {
            out.push(self.render_modal(modal, window, cx));
        }
        if !self.jobs.is_empty() || self.toast.is_some() {
            out.push(self.render_bottom_right_status(cx));
        }
        out
    }

    fn render_popover(&self, pop: &ActivePopover, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let bg = rgb(self.theme.popover_bg);
        let fg = self.theme.window_fg;
        let muted = self.theme.muted_fg;
        let hover = rgba((fg << 8) | 0x10);
        let sep = rgba((fg << 8) | 0x12);
        let accent = self.theme.accent;

        let menu_box = || {
            div()
                .w(px(244.0))
                .py(px(6.0))
                .px(px(6.0))
                .rounded(px(12.0))
                .bg(bg)
                .shadow_lg()
                .occlude()
                .cursor(CursorStyle::Arrow)
                .flex()
                .flex_col()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        };

        let item_row = |id: (&'static str, usize), label: &str, shortcut: &'static str| {
            div()
                .id(id)
                .w_full()
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(7.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(div().text_size(px(13.0)).text_color(rgb(fg)).child(label.to_string()))
                .when(!shortcut.is_empty(), |r| {
                    r.child(div().text_size(px(11.0)).text_color(rgb(muted)).child(shortcut))
                })
        };

        let paste_label: String = if self.clipboard.paths.is_empty() {
            "Paste".to_string()
        } else if self.clipboard.is_cut {
            format!("Move Here ({})", self.clipboard.paths.len())
        } else {
            format!("Paste ({})", self.clipboard.paths.len())
        };

        let popover_node = match pop {
            ActivePopover::MainMenu => div()
                .absolute()
                .left(px(12.0))
                .top(px(48.0))
                .child(
                    menu_box()
                        .child(
                            item_row(("mm", 0), "New Tab", "Ctrl+T").on_click(cx.listener(|this, _, _, cx| {
                                this.active_popover = None;
                                let loc = this.tab().location.clone();
                                this.open_new_tab(loc, cx);
                            })),
                        )
                        .child(
                            item_row(
                                ("mm", 1),
                                if self.prefs.show_hidden {
                                    "✓ Show Hidden Files"
                                } else {
                                    "Show Hidden Files"
                                },
                                "Ctrl+H",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prefs.show_hidden = !this.prefs.show_hidden;
                                let sort = this.prefs.sort;
                                let sh = this.prefs.show_hidden;
                                this.tab_mut().recompute_sort(sort, sh);
                                this.active_popover = None;
                                cx.notify();
                            })),
                        )
                        .child(
                            item_row(
                                ("mm", 2),
                                if self.prefs.sidebar_visible {
                                    "Hide Sidebar"
                                } else {
                                    "Show Sidebar"
                                },
                                "F9",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prefs.sidebar_visible = !this.prefs.sidebar_visible;
                                this.active_popover = None;
                                cx.notify();
                            })),
                        )
                        .child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
                        .child(
                            item_row(("mm", 3), "Preferences", "").on_click(cx.listener(|this, _, _, cx| {
                                this.active_popover = None;
                                this.active_modal = Some(ActiveModal::Preferences);
                                cx.notify();
                            })),
                        )
                        .child(
                            item_row(("mm", 4), "Keyboard Shortcuts", "").on_click(cx.listener(|this, _, _, cx| {
                                this.active_popover = None;
                                this.active_modal = Some(ActiveModal::Shortcuts);
                                cx.notify();
                            })),
                        )
                        .child(
                            item_row(("mm", 5), "About Files (nautilus-rs)", "").on_click(cx.listener(|this, _, _, cx| {
                                this.active_popover = None;
                                this.active_modal = Some(ActiveModal::About);
                                cx.notify();
                            })),
                        ),
                )
                .into_any_element(),

            ActivePopover::FolderMenu => {
                let cur_dir = self.tab().location.as_path().cloned();
                let is_bookmarked = cur_dir
                    .as_ref()
                    .is_some_and(|d| self.bookmarks.iter().any(|b| &b.path == d));
                div()
                    .absolute()
                    .right(px(95.0))
                    .top(px(48.0))
                    .child(
                        menu_box()
                            .child(
                                item_row(("fm", 0), "New Folder...", "Ctrl+Shift+N").on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.open_new_folder_modal(window, cx);
                                    },
                                )),
                            )
                            .child(
                                item_row(("fm", 1), &paste_label, "Ctrl+V").on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.active_popover = None;
                                        this.focus_handle.focus(window, cx);
                                        this.paste_into_current(cx);
                                    },
                                )),
                            )
                            .child(
                                item_row(("fm", 2), "Select All", "Ctrl+A").on_click(cx.listener(|this, _, _, cx| {
                                    let n = this.tab().visible_count();
                                    this.tab_mut().selected = (0..n).collect();
                                    this.active_popover = None;
                                    cx.notify();
                                })),
                            )
                            .when_some(cur_dir, |box_el, d| {
                                let d_bm = d.clone();
                                let d_term = d.clone();
                                box_el
                                    .child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
                                    .child(
                                        item_row(
                                            ("fm", 3),
                                            if is_bookmarked {
                                                "Remove Bookmark"
                                            } else {
                                                "Add to Bookmarks"
                                            },
                                            "",
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.active_popover = None;
                                            this.toggle_bookmark(d_bm.clone(), cx);
                                        })),
                                    )
                                    .child(
                                        item_row(("fm", 4), "Open in Terminal", "").on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.open_terminal_at(&d_term, cx);
                                            },
                                        )),
                                    )
                                    .child(
                                        item_row(("fm", 5), "Properties", "Alt+Enter").on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.open_properties_for_path(d.clone(), cx);
                                            },
                                        )),
                                    )
                            }),
                    )
                    .into_any_element()
            }

            ActivePopover::GitDetails(git) => {
                let sum_opt = self.active_git_summary.clone();
                let repo_dir = sum_opt
                    .as_ref()
                    .map(|s| s.repo_root.clone())
                    .or_else(|| self.tab().location.as_path().cloned())
                    .unwrap_or_else(|| self.user_dirs.home.clone());
                let git_ahead_green = 0x8ff0a4u32;
                let git_behind_pink = 0xff8fa3u32;
                let sync_status = match &sum_opt {
                    Some(s) if s.ahead > 0 && s.behind > 0 => {
                        format!("+{} ahead, -{} behind remote", s.ahead, s.behind)
                    }
                    Some(s) if s.ahead > 0 => format!("+{} commit(s) ahead (unpushed)", s.ahead),
                    Some(s) if !s.has_upstream && s.has_commits => {
                        "Local commits not pushed yet (no upstream)".to_string()
                    }
                    Some(s) if s.behind > 0 => format!("-{} commit(s) behind remote", s.behind),
                    Some(s) if !s.has_commits => "Empty repository (no commits yet)".to_string(),
                    Some(_) => "Up to date with remote".to_string(),
                    None => "Checking remote status…".to_string(),
                };
                let sync_tint = match &sum_opt {
                    Some(s) if s.behind > 0 => Some(git_behind_pink),
                    Some(s) if s.ahead > 0 || (!s.has_upstream && s.has_commits) => Some(git_ahead_green),
                    _ => None,
                };
                let dirty_line = sum_opt.as_ref().map(|s| {
                    format!(
                        "{} staged · {} modified · {} untracked",
                        s.staged, s.modified, s.untracked
                    )
                });

                let d_sync = repo_dir.clone();
                let d_push = repo_dir.clone();
                let d_pull = repo_dir.clone();
                let d_fetch = repo_dir.clone();
                let d_backup = repo_dir.clone();
                let d_center = repo_dir;

                let quick_btn = |id: &'static str, lbl: &'static str, is_primary: bool| {
                    div()
                        .id(id)
                        .flex_1()
                        .h(px(30.0))
                        .rounded(px(7.0))
                        .bg(if is_primary {
                            rgb(accent)
                        } else {
                            rgba((fg << 8) | 0x10)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(if is_primary { self.theme.accent_fg } else { fg }))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.86))
                        .child(lbl)
                };

                div()
                    .absolute()
                    .right(px(110.0))
                    .top(px(48.0))
                    .child(
                        div()
                            .w(px(360.0))
                            .p(px(14.0))
                            .rounded(px(12.0))
                            .bg(bg)
                            .shadow_lg()
                            .occlude()
                            .cursor(CursorStyle::Arrow)
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(render_symbolic_icon("git-branch-symbolic", 15.0, accent))
                                            .child(
                                                div()
                                                    .text_size(px(14.0))
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(rgb(fg))
                                                    .child(format!("Git ({})", git.branch)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(muted))
                                            .child(git.head_sha.to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded(px(8.0))
                                    .bg(rgba((sync_tint.unwrap_or(accent) << 8) | 0x1a))
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(sync_tint.unwrap_or(fg)))
                                    .child(sync_status),
                            )
                            .when_some(dirty_line, |c, dl| {
                                c.child(div().text_size(px(12.0)).text_color(rgb(muted)).child(dl))
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .when(!git.last_commit_msg.is_empty(), |c| {
                                        c.child(git_detail_row(
                                            "Last Message",
                                            git.last_commit_msg.to_string(),
                                            muted,
                                            fg,
                                        ))
                                    })
                                    .when_some(git.remote_url.clone(), |c, u| {
                                        c.child(git_detail_row("Remote (origin)", u.to_string(), muted, fg))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(quick_btn("gp-sync", "Sync", true).on_click(cx.listener(
                                        move |this, _, _, cx| this.git_action_sync(d_sync.clone(), cx),
                                    )))
                                    .child(quick_btn("gp-push", "Push", false).on_click(cx.listener(
                                        move |this, _, _, cx| this.git_action_push(d_push.clone(), cx),
                                    )))
                                    .child(quick_btn("gp-pull", "Pull", false).on_click(cx.listener(
                                        move |this, _, _, cx| this.git_action_pull(d_pull.clone(), cx),
                                    )))
                                    .child(quick_btn("gp-fetch", "Fetch", false).on_click(cx.listener(
                                        move |this, _, _, cx| this.git_action_fetch(d_fetch.clone(), cx),
                                    ))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(quick_btn("gp-backup", "Backup (.bundle)", false).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.git_action_bundle_backup(d_backup.clone(), cx);
                                        }),
                                    ))
                                    .child(quick_btn("gp-center", "Git Center...", false).on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            this.open_git_manager(
                                                d_center.clone(),
                                                GitModalTab::Changes,
                                                window,
                                                cx,
                                            );
                                        }),
                                    )),
                            ),
                    )
                    .into_any_element()
            }

            ActivePopover::SortMenu => {
                let zoom = self.prefs.grid_zoom;
                let sort = self.prefs.sort;
                let sort_row = |id: usize, label: &'static str, col: SortColumn| {
                    let active = sort.column == col;
                    let arrow = if active {
                        if sort.ascending { " ↑" } else { " ↓" }
                    } else {
                        ""
                    };
                    div()
                        .id(("sm-sort", id))
                        .w_full()
                        .h(px(30.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_sort(col, cx);
                        }))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(rgb(if active { accent } else { fg }))
                                .child(format!("{label}{arrow}")),
                        )
                };

                div()
                    .absolute()
                    .right(px(12.0))
                    .top(px(48.0))
                    .child(
                        menu_box()
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .text_size(px(11.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(muted))
                                    .child("Icon Size"),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .flex()
                                    .flex_row()
                                    .gap(px(4.0))
                                    .children([
                                        ("S", GridZoom::Small),
                                        ("M", GridZoom::Medium),
                                        ("L", GridZoom::Large),
                                        ("XL", GridZoom::ExtraLarge),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (lbl, z))| {
                                        let active = zoom == z;
                                        div()
                                            .id(("zoom", i))
                                            .flex_1()
                                            .h(px(26.0))
                                            .rounded(px(6.0))
                                            .bg(if active {
                                                rgba((fg << 8) | 0x1a)
                                            } else {
                                                rgba((fg << 8) | 0x08)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(12.0))
                                            .text_color(rgb(if active { accent } else { fg }))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.prefs.grid_zoom = z;
                                                cx.notify();
                                            }))
                                            .child(lbl)
                                    })),
                            )
                            .child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .text_size(px(11.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(muted))
                                    .child("Sort By"),
                            )
                            .child(sort_row(0, "A-Z", SortColumn::Name))
                            .child(sort_row(1, "Size", SortColumn::Size))
                            .child(sort_row(2, "Type", SortColumn::Type))
                            .child(sort_row(3, "Last Modified", SortColumn::Modified))
                            .child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
                            .child(
                                item_row(
                                    ("sm-ff", 0),
                                    if sort.folders_first {
                                        "✓ Folders First"
                                    } else {
                                        "Folders First"
                                    },
                                    "",
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.prefs.sort.folders_first = !this.prefs.sort.folders_first;
                                    let s = this.prefs.sort;
                                    let sh = this.prefs.show_hidden;
                                    this.tab_mut().recompute_sort(s, sh);
                                    cx.notify();
                                })),
                            ),
                    )
                    .into_any_element()
            }

            ActivePopover::SidebarMenu {
                position,
                path,
                location,
                is_bookmark,
            } => {
                let mut rows = 1usize;
                let mut seps = 0usize;
                if path.is_some() {
                    rows += 2;
                    seps += 1;
                }
                if *is_bookmark && path.is_some() {
                    rows += 1;
                }
                let est_h = px((rows * 34 + seps * 9 + 16) as f32);
                let vp = window.viewport_size();
                let x = if position.x + px(252.0) <= vp.width {
                    position.x.max(px(8.0))
                } else {
                    (vp.width - px(252.0)).max(px(8.0))
                };
                let y = if position.y + est_h + px(8.0) <= vp.height {
                    position.y.max(px(8.0))
                } else if position.y - est_h >= px(8.0) {
                    position.y - est_h
                } else {
                    (vp.height - est_h - px(8.0)).max(px(8.0))
                };
                let loc_tab = location.clone();
                let path_term = path.clone();
                let path_bm = path.clone();
                let path_prop = path.clone();

                div()
                    .absolute()
                    .left(x)
                    .top(y)
                    .child(
                        menu_box()
                            .child(
                                item_row(("sb-m", 0), "Open in New Tab", "").on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.active_popover = None;
                                        this.open_new_tab(loc_tab.clone(), cx);
                                    },
                                )),
                            )
                            .when_some(path_term, |m, p| {
                                m.child(
                                    item_row(("sb-m", 1), "Open in Terminal", "").on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.open_terminal_at(&p, cx);
                                        },
                                    )),
                                )
                            })
                            .when(*is_bookmark, |m| {
                                m.when_some(path_bm, |m, p| {
                                    m.child(
                                        item_row(("sb-m", 2), "Remove Bookmark", "").on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.active_popover = None;
                                                this.toggle_bookmark(p.clone(), cx);
                                                this.show_toast("Bookmark removed", false, cx);
                                            },
                                        )),
                                    )
                                })
                            })
                            .when_some(path_prop, |m, p| {
                                m.child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep)).child(
                                    item_row(("sb-m", 3), "Properties", "").on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.active_popover = None;
                                            this.open_properties_for_path(p.clone(), cx);
                                        },
                                    )),
                                )
                            }),
                    )
                    .into_any_element()
            }

            ActivePopover::ContextMenu {
                position,
                target_display_idx,
                open_with_apps,
            } => {
                let target_entry = target_display_idx.and_then(|i| self.tab().entry_at_display(i).cloned());
                let target_path = target_entry
                    .as_ref()
                    .map(|e| e.resolve_path(&self.tab().snapshot.dir));
                let target_is_dir = target_entry.as_ref().is_some_and(|e| e.is_dir());
                let target_is_locked = target_entry.as_ref().is_some_and(|e| e.is_locked());
                let target_is_git = target_entry.as_ref().is_some_and(|e| e.is_git_repo());
                let target_name = target_entry
                    .as_ref()
                    .map(|e| e.name.to_string())
                    .unwrap_or_default();
                let is_archive = target_path
                    .as_ref()
                    .and_then(|p| ArchiveFormat::detect(p))
                    .is_some();
                let open_with_apps = open_with_apps.clone();
                let is_trash = matches!(self.tab().location, Location::Trash);
                let target_is_session_vault = target_is_dir
                    && !target_is_locked
                    && target_path
                        .as_ref()
                        .is_some_and(|p| self.is_session_vault_dir(p));
                let git_ctx_dir = if target_is_git && !target_is_locked {
                    target_path.clone()
                } else if target_display_idx.is_none() && self.tab().git_info.is_some() {
                    self.tab().location.as_path().cloned()
                } else {
                    None
                };
                let can_git_init = target_is_dir && !target_is_locked && !target_is_git && !is_trash;
                let git_ctx_sum = git_ctx_dir
                    .as_ref()
                    .and_then(|d| self.git_summaries.get(d))
                    .cloned();

                let mut row_count = 2usize; // Open in Terminal + Properties
                let mut sep_count = 1usize; // Divider before Properties
                if git_ctx_dir.is_some() {
                    sep_count += 1;
                    row_count += 5; // Git Center, Sync, Push, Pull, Bundle Backup
                } else if can_git_init {
                    row_count += 1;
                }
                if target_display_idx.is_some() {
                    row_count += 1; // Open
                    if !target_is_dir {
                        row_count += 1; // Preview
                    }
                    if target_is_dir && !target_is_locked {
                        row_count += 1; // Open in New Tab
                    }
                    row_count += open_with_apps.len();
                    sep_count += 2; // Dividers around actions & trash/delete
                    row_count += 6; // Cut, Copy, Rename, Star, Compress, Trash/Delete
                    if is_archive {
                        row_count += 1;
                    }
                    if target_is_dir && !is_trash {
                        row_count += if target_is_session_vault { 2 } else { 1 };
                    }
                    if is_trash {
                        row_count += 1;
                    }
                } else {
                    sep_count += 1;
                    row_count += 3; // New Folder, Paste, Select All
                }

                let est_h = px((row_count * 34 + sep_count * 9 + 16) as f32);
                let vp = window.viewport_size();
                let menu_w = px(244.0);
                let x = if position.x + menu_w + px(8.0) <= vp.width {
                    position.x.max(px(8.0))
                } else if position.x - menu_w >= px(8.0) {
                    position.x - menu_w
                } else {
                    (vp.width - menu_w - px(8.0)).max(px(8.0))
                };
                let y = if position.y + est_h + px(8.0) <= vp.height {
                    position.y.max(px(8.0))
                } else if position.y - est_h >= px(8.0) {
                    position.y - est_h
                } else {
                    (vp.height - est_h - px(8.0)).max(px(8.0))
                };

                let term_target = target_path
                    .clone()
                    .or_else(|| self.tab().location.as_path().cloned())
                    .unwrap_or_else(|| self.user_dirs.home.clone());

                div()
                    .absolute()
                    .left(x)
                    .top(y)
                    .child(
                        menu_box()
                            .when_some(*target_display_idx, |m, idx| {
                                let p_tab = target_path.clone();
                                m.child(
                                    item_row(("cm", 0), "Open", "Enter").on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.active_popover = None;
                                            this.open_entry_at(idx, window, cx);
                                        },
                                    )),
                                )
                                .when(!target_is_dir, |m| {
                                    m.child(
                                        item_row(("cm", 24), "Preview", "Space").on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.active_popover = None;
                                                this.open_preview_at(idx, cx);
                                            },
                                        )),
                                    )
                                })
                                .when(target_is_dir && !target_is_locked, |m| {
                                    m.when_some(p_tab, |m, p| {
                                        m.child(
                                            item_row(("cm", 20), "Open in New Tab", "").on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.active_popover = None;
                                                    this.open_new_tab(Location::Path(p.clone()), cx);
                                                }),
                                            ),
                                        )
                                    })
                                })
                            })
                            .when_some(target_path.clone(), |m, p| {
                                let mut m = m;
                                for (app_idx, app_name) in open_with_apps {
                                    let p_app = p.clone();
                                    m = m.child(
                                        div()
                                            .id(("cm-ow", app_idx))
                                            .w_full()
                                            .h(px(30.0))
                                            .px(px(10.0))
                                            .rounded(px(7.0))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hover))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_with_app(app_idx, p_app.clone(), cx);
                                            }))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(rgb(muted))
                                                    .child(format!("Open With {app_name}")),
                                            ),
                                    );
                                }
                                m
                            })
                            .child({
                                let term_p = term_target.clone();
                                item_row(("cm", 21), "Open in Terminal", "").on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.open_terminal_at(&term_p, cx);
                                    },
                                ))
                            })
                            .when(target_display_idx.is_some(), |m| {
                                let p_lock = target_path.clone();
                                let n_lock = target_name.clone();
                                m.child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
                                    .child(
                                        item_row(("cm", 1), "Cut", "Ctrl+X").on_click(cx.listener(
                                            |this, _, window, cx| {
                                                this.active_popover = None;
                                                this.focus_handle.focus(window, cx);
                                                this.copy_selected(true, cx);
                                            },
                                        )),
                                    )
                                    .child(
                                        item_row(("cm", 2), "Copy", "Ctrl+C").on_click(cx.listener(
                                            |this, _, window, cx| {
                                                this.active_popover = None;
                                                this.focus_handle.focus(window, cx);
                                                this.copy_selected(false, cx);
                                            },
                                        )),
                                    )
                                    .child(
                                        item_row(("cm", 3), "Rename...", "F2").on_click(cx.listener(
                                            |this, _, window, cx| {
                                                this.open_rename_modal(window, cx);
                                            },
                                        )),
                                    )
                                    .child(
                                        item_row(("cm", 4), "Star / Unstar", "").on_click(cx.listener(
                                            |this, _, _, cx| {
                                                this.active_popover = None;
                                                this.toggle_star_selected(cx);
                                            },
                                        )),
                                    )
                                    .child(
                                        item_row(("cm", 5), "Compress...", "").on_click(cx.listener(
                                            |this, _, window, cx| {
                                                this.open_compress_modal(window, cx);
                                            },
                                        )),
                                    )
                                    .when(is_archive, |m| {
                                        m.child(
                                            item_row(("cm", 6), "Extract Here", "").on_click(cx.listener(
                                                |this, _, _, cx| {
                                                    this.active_popover = None;
                                                    this.extract_selected_archive(cx);
                                                },
                                            )),
                                        )
                                    })
                                    .when(target_is_dir && !is_trash, |m| {
                                        m.when_some(p_lock, |m, p| {
                                            let n = n_lock.clone();
                                            if target_is_locked {
                                                m.child(
                                                    item_row(("cm", 22), "Unlock Folder...", "").on_click(
                                                        cx.listener(move |this, _, window, cx| {
                                                            this.open_unlock_folder_modal(
                                                                p.clone(),
                                                                n.clone(),
                                                                false,
                                                                window,
                                                                cx,
                                                            );
                                                        }),
                                                    ),
                                                )
                                            } else if target_is_session_vault {
                                                let p_relock = p.clone();
                                                let p_rem = p.clone();
                                                m.child(
                                                    item_row(("cm", 22), "Lock Folder Now", "").on_click(
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.active_popover = None;
                                                            this.relock_vault_now(p_relock.clone(), cx);
                                                        }),
                                                    ),
                                                )
                                                .child(
                                                    item_row(("cm", 25), "Remove Password Lock", "")
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.active_popover = None;
                                                            this.remove_vault_protection(&p_rem, cx);
                                                        })),
                                                )
                                            } else {
                                                m.child(
                                                    item_row(("cm", 23), "Lock Folder with Password...", "")
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            this.open_lock_folder_modal(
                                                                p.clone(),
                                                                n.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        })),
                                                )
                                            }
                                        })
                                    })
                                    .child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
                                    .when(is_trash, |m| {
                                        m.child(
                                            item_row(("cm", 7), "Restore", "").on_click(cx.listener(
                                                |this, _, _, cx| {
                                                    this.active_popover = None;
                                                    this.restore_selected_from_trash(cx);
                                                },
                                            )),
                                        )
                                    })
                                    .child(
                                        item_row(
                                            ("cm", 8),
                                            if is_trash {
                                                "Delete Permanently"
                                            } else {
                                                "Move to Trash"
                                            },
                                            "Del",
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.active_popover = None;
                                            this.focus_handle.focus(window, cx);
                                            this.trash_selected(cx);
                                        })),
                                    )
                            })
                            .when_some(git_ctx_dir, |m, gd| {
                                let gd_center = gd.clone();
                                let gd_sync = gd.clone();
                                let gd_push = gd.clone();
                                let gd_pull = gd.clone();
                                let gd_backup = gd;
                                let push_lbl = match git_ctx_sum {
                                    Some(ref s) if s.ahead > 0 => format!("Git Push (+{})", s.ahead),
                                    Some(ref s) if !s.has_upstream && s.has_commits => {
                                        "Git Push (Not pushed)".to_string()
                                    }
                                    _ => "Git Push".to_string(),
                                };
                                m.child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
                                    .child(
                                        item_row(("cm", 30), "Git Center (History & Commit)...", "").on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.open_git_manager(
                                                    gd_center.clone(),
                                                    GitModalTab::Changes,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                    .child(
                                        item_row(("cm", 31), "Git Sync (Pull & Push)", "").on_click(cx.listener(
                                            move |this, _, _, cx| this.git_action_sync(gd_sync.clone(), cx),
                                        )),
                                    )
                                    .child(
                                        item_row(("cm", 32), &push_lbl, "").on_click(cx.listener(
                                            move |this, _, _, cx| this.git_action_push(gd_push.clone(), cx),
                                        )),
                                    )
                                    .child(
                                        item_row(("cm", 33), "Git Pull", "").on_click(cx.listener(
                                            move |this, _, _, cx| this.git_action_pull(gd_pull.clone(), cx),
                                        )),
                                    )
                                    .child(
                                        item_row(("cm", 34), "Git Backup (.bundle)", "").on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.git_action_bundle_backup(gd_backup.clone(), cx);
                                            },
                                        )),
                                    )
                            })
                            .when(can_git_init, |m| {
                                m.when_some(target_path.clone(), |m, p| {
                                    m.child(
                                        item_row(("cm", 35), "Initialize Git Repository", "").on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.git_action_init(p.clone(), cx);
                                            }),
                                        ),
                                    )
                                })
                            })
                            .when(target_display_idx.is_none(), |m| {
                                m.child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
                                    .child(
                                        item_row(("cm", 10), "New Folder...", "Ctrl+Shift+N").on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.open_new_folder_modal(window, cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        item_row(("cm", 11), &paste_label, "Ctrl+V").on_click(cx.listener(
                                            |this, _, window, cx| {
                                                this.active_popover = None;
                                                this.focus_handle.focus(window, cx);
                                                this.paste_into_current(cx);
                                            },
                                        )),
                                    )
                                    .child(
                                        item_row(("cm", 12), "Select All", "Ctrl+A").on_click(cx.listener(
                                            |this, _, window, cx| {
                                                let n = this.tab().visible_count();
                                                this.tab_mut().selected = (0..n).collect();
                                                this.active_popover = None;
                                                this.focus_handle.focus(window, cx);
                                                cx.notify();
                                            },
                                        )),
                                    )
                            })
            .child(div().my(px(4.0)).mx(px(6.0)).h(px(1.0)).bg(sep))
            .child(
                item_row(("cm", 13), "Properties", "Alt+Enter").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.active_popover = None;
                        this.open_properties_selected(cx);
                    },
                )),
            ),
            )
            .into_any_element()
            }
        };

        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("popover-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor(CursorStyle::Arrow)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.active_popover = None;
                        cx.notify();
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.active_popover = None;
                        cx.notify();
                    })),
            )
            .child(popover_node)
            .into_any_element()
    }

    fn render_modal(&self, modal: &ActiveModal, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let dialog_bg = rgb(self.theme.sidebar_bg);
        let box_bg = rgb(self.theme.card_bg);
        let input_bg = rgb(self.theme.window_bg);
        let fg = self.theme.window_fg;
        let muted = self.theme.muted_fg;
        let accent = self.theme.accent;
        let accent_fg = self.theme.accent_fg;
        let destructive = self.theme.destructive;
        let hover = rgba((fg << 8) | 0x10);
        let row_sep = rgba((fg << 8) | 0x10);

        let modal_shell = |title: &str, width: f32, body: AnyElement| {
            div()
                .id("modal-backdrop")
                .absolute()
                .inset_0()
                .bg(rgba(0x00000080))
                .occlude()
                .cursor(CursorStyle::Arrow)
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.active_modal = None;
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .id("modal-card")
                        .w(px(width))
                        .p(px(20.0))
                        .rounded(px(16.0))
                        .bg(dialog_bg)
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                        .when(!title.is_empty(), |card| {
                            card.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(rgb(fg))
                                            .child(title.to_string()),
                                    )
                                    .child(
                                        div()
                                            .id("modal-close")
                                            .size(px(28.0))
                                            .rounded_full()
                                            .bg(rgba((fg << 8) | 0x0c))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.active_modal = None;
                                                this.focus_handle.focus(window, cx);
                                                cx.notify();
                                            }))
                                            .child(render_symbolic_icon("window-close-symbolic", 13.0, fg)),
                                    ),
                            )
                        })
                        .child(body),
                )
                .into_any_element()
        };

        match modal {
            // Reference Image 0 / 1: New Folder & Rename (centered title + circular × + outlined accent labeled entry + centered pill Create)
            ActiveModal::NewFolder | ActiveModal::Rename { .. } => {
                let is_new = matches!(modal, ActiveModal::NewFolder);
                let title = if is_new { "New Folder" } else { "Rename" };
                let field_label = if is_new { "Folder Name" } else { "Name" };
                let btn_label = if is_new { "Create" } else { "Rename" };
                let has_text = !self.modal_input.read(cx).content.trim().is_empty();

                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .text_size(px(15.5))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(fg))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id("nf-close")
                                    .absolute()
                                    .right(px(0.0))
                                    .size(px(28.0))
                                    .rounded_full()
                                    .bg(rgba((fg << 8) | 0x10))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.active_modal = None;
                                        this.focus_handle.focus(window, cx);
                                        cx.notify();
                                    }))
                                    .child(render_symbolic_icon("window-close-symbolic", 12.0, fg)),
                            ),
                    )
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .bg(input_bg)
                            .border(px(1.5))
                            .border_color(rgb(accent))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(div().text_size(px(11.0)).text_color(rgb(muted)).child(field_label))
                            .child(self.modal_input.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .id("nf-submit")
                                    .h(px(38.0))
                                    .px(px(34.0))
                                    .rounded_full()
                                    .bg(if has_text { rgb(accent) } else { rgb(0x2f5a67) })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(14.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(accent_fg))
                                    .when(has_text, |b| b.cursor_pointer())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if has_text {
                                            let txt = this.modal_input.read(cx).content.to_string();
                                            this.submit_modal_input(&txt, window, cx);
                                        }
                                    }))
                                    .child(btn_label),
                            ),
                    )
                    .into_any_element();

                modal_shell("", 440.0, body)
            }

            // Reference Image 1 ("Oops! Something went wrong.")
            ActiveModal::Alert { title, message } => {
                let body = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .pt(px(4.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_center()
                            .text_color(rgb(fg))
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_center()
                            .text_color(rgb(fg))
                            .child(message.clone()),
                    )
                    .child(
                        div()
                            .id("alert-ok")
                            .mt(px(6.0))
                            .w_full()
                            .h(px(40.0))
                            .rounded(px(10.0))
                            .bg(rgba((fg << 8) | 0x12))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(14.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(fg))
                            .cursor_pointer()
                            .hover(|s| s.bg(hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.active_modal = None;
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                            }))
                            .child("OK"),
                    )
                    .into_any_element();
                modal_shell("", 410.0, body)
            }

            // Reference Image 4: Compress & Lock/Unlock Folder Password Dialog
            ActiveModal::Compress { .. }
            | ActiveModal::LockFolder { .. }
            | ActiveModal::UnlockFolder { .. } => {
                let is_unlock_modal = matches!(modal, ActiveModal::UnlockFolder { .. });
                let (is_unlocking, auto_relock, unlock_error) = match modal {
                    ActiveModal::UnlockFolder {
                        auto_relock,
                        unlocking,
                        error,
                        ..
                    } => (*unlocking, *auto_relock, error.clone()),
                    _ => (false, false, None),
                };

                let (title, action_label, show_name_box, show_method, show_confirm, enc_desc) =
                    match modal {
                        ActiveModal::Compress { .. } => (
                            "Compress Files and Folders",
                            "Compress",
                            true,
                            true,
                            true,
                            "Encrypt contents of the archive with a password when the compression method supports password-protection.",
                        ),
                        ActiveModal::LockFolder { name, .. } => (
                            "Lock Folder with Password",
                            "Lock",
                            false,
                            false,
                            true,
                            &*format!(
                                "Encrypt \"{name}\" with Argon2id + XChaCha20-Poly1305 and lock terminal & filesystem access."
                            ),
                        ),
                        ActiveModal::UnlockFolder { name, .. } => (
                            "Unlock Folder",
                            if is_unlocking { "Unlocking…" } else { "Unlock" },
                            false,
                            false,
                            false,
                            &*format!("Enter the password to decrypt and unlock \"{name}\"."),
                        ),
                        _ => unreachable!(),
                    };

                let fmt = self.compress_format;
                let show_pw = self.show_password;
                let show_pw2 = self.show_confirm_password;
                let method_label = match fmt {
                    ArchiveFormat::Zip => "ZIP (.zip)",
                    ArchiveFormat::TarGz => "TAR.GZ (.tar.gz)",
                    _ => "TAR (.tar)",
                };

                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    // Header: Cancel | Title | Primary Action
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .id("pw-cancel")
                                    .h(px(34.0))
                                    .px(px(16.0))
                                    .rounded(px(8.0))
                                    .bg(rgba((fg << 8) | 0x10))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(13.5))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.active_modal = None;
                                        this.focus_handle.focus(window, cx);
                                        cx.notify();
                                    }))
                                    .child("Cancel"),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(fg))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .id("pw-submit")
                                    .h(px(34.0))
                                    .px(px(18.0))
                                    .rounded(px(8.0))
                                    .bg(rgb(accent))
                                    .when(is_unlocking, |b| b.opacity(0.65))
                                    .when(!is_unlocking, |b| b.cursor_pointer().hover(|s| s.opacity(0.88)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(13.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(accent_fg))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if !is_unlocking {
                                            let txt = this.modal_input.read(cx).content.to_string();
                                            this.submit_modal_input(&txt, window, cx);
                                        }
                                    }))
                                    .child(action_label),
                            ),
                    )
                    // Archive Name outlined box
                    .when(show_name_box, |col| {
                        col.child(
                            div()
                                .px(px(14.0))
                                .py(px(8.0))
                                .rounded(px(12.0))
                                .bg(input_bg)
                                .border(px(1.5))
                                .border_color(rgb(accent))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(div().text_size(px(11.0)).text_color(rgb(muted)).child("Archive Name"))
                                .child(self.modal_input.clone()),
                        )
                    })
                    // Compression Method row
                    .when(show_method, |col| {
                        col.child(
                            div()
                                .id("comp-method-row")
                                .px(px(14.0))
                                .py(px(12.0))
                                .rounded(px(12.0))
                                .bg(box_bg)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|s| s.bg(hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.compress_format = match this.compress_format {
                                        ArchiveFormat::Zip => ArchiveFormat::TarGz,
                                        _ => ArchiveFormat::Zip,
                                    };
                                    cx.notify();
                                }))
                                .child(div().text_size(px(13.5)).text_color(rgb(fg)).child("Compression Method"))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(div().text_size(px(13.0)).text_color(rgb(fg)).child(method_label))
                                        .child(render_symbolic_icon("pan-down-symbolic", 12.0, fg)),
                                ),
                        )
                    })
                    // Encryption Section Header + Subtitle
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(fg))
                                    .child("Encryption"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(muted))
                                    .child(enc_desc.to_string()),
                            ),
                    )
                    // Grouped 2-row Password + Confirm Password Box
                    .child(
                        div()
                            .rounded(px(12.0))
                            .bg(box_bg)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.modal_password_input.clone()),
                                    )
                                    .child(render_symbolic_icon("document-edit-symbolic", 13.0, muted))
                                    .child(
                                        div()
                                            .id("pw-eye-1")
                                            .size(px(24.0))
                                            .rounded(px(5.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.show_password = !this.show_password;
                                                let masked = !this.show_password;
                                                this.modal_password_input.update(cx, |inp, cx| {
                                                    inp.masked = masked;
                                                    cx.notify();
                                                });
                                            }))
                                            .child(render_symbolic_icon(
                                                if show_pw { "eye-open-symbolic" } else { "eye-closed-symbolic" },
                                                14.0,
                                                muted,
                                            )),
                                    ),
                            )
                            .when(show_confirm, |col| {
                                col.child(div().h(px(1.0)).bg(row_sep)).child(
                                    div()
                                        .px(px(14.0))
                                        .py(px(10.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(self.modal_confirm_input.clone()),
                                        )
                                        .child(render_symbolic_icon("document-edit-symbolic", 13.0, muted))
                                        .child(
                                            div()
                                                .id("pw-eye-2")
                                                .size(px(24.0))
                                                .rounded(px(5.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(hover))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.show_confirm_password = !this.show_confirm_password;
                                                    let masked = !this.show_confirm_password;
                                                    this.modal_confirm_input.update(cx, |inp, cx| {
                                                        inp.masked = masked;
                                                        cx.notify();
                                                    });
                                                }))
                                                .child(render_symbolic_icon(
                                                    if show_pw2 {
                                                        "eye-open-symbolic"
                                                    } else {
                                                        "eye-closed-symbolic"
                                                    },
                                                    14.0,
                                                    muted,
                                                )),
                                        ),
                                )
                            }),
                    )
                    .when(is_unlock_modal, |col| {
                        col.child(
                            div()
                                .id("unlock-auto-relock")
                                .px(px(14.0))
                                .py(px(10.0))
                                .rounded(px(12.0))
                                .bg(box_bg)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(|s| s.bg(hover))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(ActiveModal::UnlockFolder { auto_relock, .. }) =
                                        &mut this.active_modal
                                    {
                                        *auto_relock = !*auto_relock;
                                        cx.notify();
                                    }
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .text_color(rgb(fg))
                                                .child("Auto re-lock when leaving or closing Files"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(rgb(muted))
                                                .child("Re-encrypts automatically without re-entering password"),
                                        ),
                                )
                                .child(
                                    div()
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded_full()
                                        .bg(if auto_relock {
                                            rgb(accent)
                                        } else {
                                            rgba((fg << 8) | 0x12)
                                        })
                                        .text_size(px(11.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(if auto_relock { accent_fg } else { muted }))
                                        .child(if auto_relock { "On" } else { "Off" }),
                                ),
                        )
                    })
                    .when_some(unlock_error, |col, err_msg| {
                        col.child(
                            div()
                                .px(px(4.0))
                                .text_size(px(12.5))
                                .text_color(rgb(destructive))
                                .child(err_msg),
                        )
                    })
                    .into_any_element();

                modal_shell("", 470.0, body)
            }

            // Preview Window Modal
            ActiveModal::Preview {
                display_idx,
                path,
                name,
                size,
                modified_secs,
                content,
                zoom_actual,
            } => {
                let idx_prev = display_idx.saturating_sub(1);
                let idx_next = *display_idx + 1;
                let total = self.tab().visible_count();
                let path_open = path.clone();
                let is_img = matches!(content, PreviewContent::Image(_));

                let preview_body = match content {
                    PreviewContent::Image(p) => div()
                        .flex_1()
                        .w_full()
                        .h(px(420.0))
                        .rounded(px(10.0))
                        .bg(input_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .child(if *zoom_actual {
                            img(p.clone())
                                .max_w_full()
                                .max_h_full()
                                .object_fit(gpui::ObjectFit::None)
                                .into_any_element()
                        } else {
                            img(p.clone())
                                .size_full()
                                .object_fit(gpui::ObjectFit::Contain)
                                .into_any_element()
                        })
                        .into_any_element(),

                    PreviewContent::Text { lines, truncated } => div()
                        .id("preview-text-scroll")
                        .w_full()
                        .h(px(420.0))
                        .rounded(px(10.0))
                        .bg(input_bg)
                        .p(px(12.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(lines.iter().enumerate().map(|(ln, text)| {
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(12.0))
                                .text_size(px(12.0))
                                .child(
                                    div()
                                        .w(px(36.0))
                                        .text_right()
                                        .text_color(rgb(muted))
                                        .child(format!("{}", ln + 1)),
                                )
                                .child(div().flex_1().text_color(rgb(fg)).child(text.clone()))
                        }))
                        .when(*truncated, |el| {
                            el.child(
                                div()
                                    .pt(px(8.0))
                                    .text_size(px(12.0))
                                    .text_color(rgb(muted))
                                    .child("… preview truncated at 128 KB …"),
                            )
                        })
                        .into_any_element(),

                    PreviewContent::Archive { entries } => div()
                        .id("preview-archive-scroll")
                        .w_full()
                        .h(px(420.0))
                        .rounded(px(10.0))
                        .bg(input_bg)
                        .p(px(12.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(muted))
                                .child(format!("Archive Contents ({} items shown)", entries.len())),
                        )
                        .children(entries.iter().map(|(ename, esize)| {
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .py(px(3.0))
                                .text_size(px(12.5))
                                .child(div().text_color(rgb(fg)).child(ename.clone()))
                                .child(
                                    div()
                                        .text_color(rgb(muted))
                                        .child(format_bytes(*esize).to_string()),
                                )
                        }))
                        .into_any_element(),

                    PreviewContent::Binary { mime } => div()
                        .w_full()
                        .h(px(300.0))
                        .rounded(px(10.0))
                        .bg(input_bg)
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .child(render_symbolic_icon("text-x-generic-symbolic", 56.0, muted))
                        .child(div().text_size(px(14.0)).text_color(rgb(fg)).child(mime.clone()))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(rgb(muted))
                                .child(format!(
                                    "{} · Modified {}",
                                    format_bytes(*size),
                                    format_timestamp(*modified_secs)
                                )),
                        )
                        .into_any_element(),
                };

                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("pv-prev")
                                            .size(px(28.0))
                                            .rounded(px(6.0))
                                            .bg(rgba((fg << 8) | 0x0c))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(*display_idx > 0, |b| {
                                                b.cursor_pointer().hover(|s| s.bg(hover)).on_click(cx.listener(
                                                    move |this, _, _, cx| this.open_preview_at(idx_prev, cx),
                                                ))
                                            })
                                            .child(render_symbolic_icon("go-previous-symbolic", 13.0, fg)),
                                    )
                                    .child(
                                        div()
                                            .id("pv-next")
                                            .size(px(28.0))
                                            .rounded(px(6.0))
                                            .bg(rgba((fg << 8) | 0x0c))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(idx_next < total, |b| {
                                                b.cursor_pointer().hover(|s| s.bg(hover)).on_click(cx.listener(
                                                    move |this, _, _, cx| this.open_preview_at(idx_next, cx),
                                                ))
                                            })
                                            .child(render_symbolic_icon("go-next-symbolic", 13.0, fg)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_size(px(14.5))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(rgb(fg))
                                            .child(name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(muted))
                                            .child(format_bytes(*size).to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .when(is_img, |row| {
                                        row.child(
                                            div()
                                                .id("pv-zoom")
                                                .px(px(10.0))
                                                .py(px(5.0))
                                                .rounded(px(6.0))
                                                .bg(rgba((fg << 8) | 0x10))
                                                .text_size(px(12.0))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(ActiveModal::Preview { zoom_actual, .. }) =
                                                        &mut this.active_modal
                                                    {
                                                        *zoom_actual = !*zoom_actual;
                                                        cx.notify();
                                                    }
                                                }))
                                                .child(if *zoom_actual { "Fit" } else { "100%" }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("pv-open")
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .bg(rgb(accent))
                                            .text_size(px(12.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(accent_fg))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |_, _, _, _| {
                                                let _ = nautilus_xdg::open_default(&path_open);
                                            }))
                                            .child("Open"),
                                    )
                                    .child(
                                        div()
                                            .id("pv-close")
                                            .size(px(28.0))
                                            .rounded_full()
                                            .bg(rgba((fg << 8) | 0x10))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.active_modal = None;
                                                this.focus_handle.focus(window, cx);
                                                cx.notify();
                                            }))
                                            .child(render_symbolic_icon("window-close-symbolic", 12.0, fg)),
                                    ),
                            ),
                    )
                    .child(preview_body)
                    .into_any_element();

                modal_shell("", 760.0, body)
            }

            ActiveModal::ConfirmDelete { paths } => {
                let paths_ok = paths.clone();
                let count = paths.len();
                let body = div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(17.5))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(fg))
                            .child("Delete Permanently?"),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_center()
                            .text_color(rgb(muted))
                            .child(format!(
                                "Permanently delete {count} item(s)? This cannot be undone."
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .mt(px(4.0))
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("del-cancel")
                                    .flex_1()
                                    .h(px(38.0))
                                    .rounded(px(10.0))
                                    .bg(rgba((fg << 8) | 0x12))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_modal = None;
                                        cx.notify();
                                    }))
                                    .child("Cancel"),
                            )
                            .child(
                                div()
                                    .id("del-confirm")
                                    .flex_1()
                                    .h(px(38.0))
                                    .rounded(px(10.0))
                                    .bg(rgb(destructive))
                                    .text_color(rgb(accent_fg))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.active_modal = None;
                                        this.confirm_permanent_delete(paths_ok.clone(), cx);
                                    }))
                                    .child("Delete"),
                            ),
                    )
                    .into_any_element();
                modal_shell("", 400.0, body)
            }

            ActiveModal::Properties {
                path,
                name,
                mime,
                is_dir,
                is_locked,
                size_bytes,
                free_bytes,
                item_count,
                mode,
                modified_secs,
                created_secs,
                git_info,
                show_permissions,
            } => {
                let current_mode = *mode;
                let parent_str = path
                    .parent()
                    .map(|p| format!("{}/", p.to_string_lossy().trim_end_matches('/')))
                    .unwrap_or_else(|| "/".to_string());
                let parent_path = path.parent().map(std::path::Path::to_path_buf);

                if *show_permissions {
                    let path_perm = path.clone();
                    let is_exec = (current_mode & 0o100) != 0;
                    let owner_bits = (current_mode >> 6) & 7;
                    let group_bits = (current_mode >> 3) & 7;
                    let other_bits = current_mode & 7;

                    let perm_label = |bits: u32| -> &'static str {
                        if (bits & 0o6) == 0o6 {
                            "Read and write"
                        } else if (bits & 0o4) != 0 {
                            "Read-only"
                        } else {
                            "None"
                        }
                    };

                    let cycle_perm = move |shift: u32, current: u32| -> u32 {
                        let bits = (current >> shift) & 7;
                        let next_bits = if (bits & 0o6) == 0o6 {
                            0o4
                        } else if (bits & 0o4) != 0 {
                            0o0
                        } else {
                            0o7
                        };
                        (current & !(7 << shift)) | (next_bits << shift)
                    };

                    let perm_row = |id: &'static str, role: &'static str, val: &'static str, shift: u32| {
                        let p = path_perm.clone();
                        div()
                            .id(id)
                            .px(px(14.0))
                            .py(px(11.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let new_mode = cycle_perm(shift, current_mode);
                                if std::fs::set_permissions(&p, std::fs::Permissions::from_mode(new_mode)).is_ok() {
                                    if let Some(ActiveModal::Properties { mode, .. }) = &mut this.active_modal {
                                        *mode = new_mode;
                                    }
                                    this.load_active_tab(cx);
                                    cx.notify();
                                }
                            }))
                            .child(div().text_size(px(13.5)).text_color(rgb(fg)).child(role))
                            .child(div().text_size(px(13.0)).text_color(rgb(muted)).child(val))
                    };

                    let body = div()
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .id("perm-back")
                                        .size(px(28.0))
                                        .rounded_full()
                                        .bg(rgba((fg << 8) | 0x0c))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(ActiveModal::Properties { show_permissions, .. }) =
                                                &mut this.active_modal
                                            {
                                                *show_permissions = false;
                                                cx.notify();
                                            }
                                        }))
                                        .child(render_symbolic_icon("go-previous-symbolic", 13.0, fg)),
                                )
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .child("Permissions"),
                                )
                                .child(
                                    div()
                                        .id("perm-close")
                                        .size(px(28.0))
                                        .rounded_full()
                                        .bg(rgba((fg << 8) | 0x0c))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.active_modal = None;
                                            this.focus_handle.focus(window, cx);
                                            cx.notify();
                                        }))
                                        .child(render_symbolic_icon("window-close-symbolic", 13.0, fg)),
                                ),
                        )
                        .child(
                            div()
                                .rounded(px(12.0))
                                .bg(box_bg)
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(perm_row("perm-owner", "Owner Access", perm_label(owner_bits), 6))
                                .child(div().h(px(1.0)).bg(row_sep))
                                .child(perm_row("perm-group", "Group Access", perm_label(group_bits), 3))
                                .child(div().h(px(1.0)).bg(row_sep))
                                .child(perm_row("perm-other", "Others Access", perm_label(other_bits), 0)),
                        )
                        .when(!*is_dir, |el| {
                            let p_ex = path.clone();
                            el.child(
                                div()
                                    .id("perm-exec")
                                    .px(px(14.0))
                                    .py(px(11.0))
                                    .rounded(px(12.0))
                                    .bg(box_bg)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let new_mode = if (current_mode & 0o100) != 0 {
                                            current_mode & !0o111
                                        } else {
                                            current_mode | 0o100
                                        };
                                        if std::fs::set_permissions(&p_ex, std::fs::Permissions::from_mode(new_mode)).is_ok() {
                                            if let Some(ActiveModal::Properties { mode, .. }) = &mut this.active_modal {
                                                *mode = new_mode;
                                            }
                                            this.load_active_tab(cx);
                                            cx.notify();
                                        }
                                    }))
                                    .child(div().text_size(px(13.5)).child("Executable as Program"))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(if is_exec { accent } else { muted }))
                                            .child(if is_exec { "Enabled" } else { "Off" }),
                                    ),
                            )
                        })
                        .into_any_element();

                    return modal_shell("", 400.0, body);
                }

                let folder_color = self.effective_folder_color();
                let icon_el = if *is_dir {
                    let kind = if *is_locked {
                        FolderKind::Locked
                    } else if git_info.is_some() {
                        FolderKind::Git
                    } else if path == &self.user_dirs.home {
                        FolderKind::Home
                    } else {
                        match self.user_dirs.special_folder_icon(path) {
                            Some("folder-download") => FolderKind::Downloads,
                            Some("folder-documents") => FolderKind::Documents,
                            Some("folder-pictures") => FolderKind::Pictures,
                            Some("folder-music") => FolderKind::Music,
                            Some("folder-videos") => FolderKind::Videos,
                            _ => FolderKind::Normal,
                        }
                    };
                    img(SharedString::from(folder_asset_path(kind, folder_color).as_str()))
                        .size(px(64.0))
                        .object_fit(gpui::ObjectFit::Contain)
                        .into_any_element()
                } else {
                    render_symbolic_icon("text-x-generic-symbolic", 52.0, fg)
                };

                let size_line = match (item_count, size_bytes) {
                    (Some(c), Some(b)) if *is_dir => format!("{c} items, totalling {}", format_bytes(*b)),
                    (_, Some(b)) => format_bytes(*b).to_string(),
                    _ => "Calculating…".to_string(),
                };
                let free_line = free_bytes
                    .map(|f| format!("{} Free", format_bytes(f)))
                    .unwrap_or_default();

                let perm_summary = if *is_locked {
                    "Locked with Password"
                } else if (current_mode & 0o200) != 0 {
                    if *is_dir {
                        "Create and Delete Files"
                    } else {
                        "Read and Write"
                    }
                } else {
                    "Read-only"
                };

                let path_open = path.clone();
                let path_rename = path.clone();
                let name_rename = name.clone();
                let dir_flag = *is_dir;

                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap(px(8.0))
                            .when(dir_flag && !*is_locked, |row| {
                                row.child(
                                    div()
                                        .id("prop-open-tab")
                                        .size(px(28.0))
                                        .rounded(px(7.0))
                                        .bg(rgba((fg << 8) | 0x0c))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.active_modal = None;
                                            this.open_new_tab(Location::Path(path_open.clone()), cx);
                                        }))
                                        .child(render_symbolic_icon("tab-new-symbolic", 13.0, fg)),
                                )
                            })
                            .child(
                                div()
                                    .id("prop-close")
                                    .size(px(28.0))
                                    .rounded_full()
                                    .bg(rgba((fg << 8) | 0x10))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.active_modal = None;
                                        this.focus_handle.focus(window, cx);
                                        cx.notify();
                                    }))
                                    .child(render_symbolic_icon("window-close-symbolic", 13.0, fg)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .size(px(84.0))
                                    .rounded(px(12.0))
                                    .bg(box_bg)
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_el)
                                    .child(
                                        div()
                                            .id("prop-rename-btn")
                                            .absolute()
                                            .right(px(-6.0))
                                            .bottom(px(-6.0))
                                            .size(px(28.0))
                                            .rounded_full()
                                            .bg(rgba((fg << 8) | 0x18))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.active_modal = Some(ActiveModal::Rename {
                                                    path: path_rename.clone(),
                                                    original_name: name_rename.clone(),
                                                });
                                                let theme = &this.theme;
                                                this.modal_input.update(cx, |input, cx| {
                                                    input.masked = false;
                                                    input.set_colors(theme.window_fg, theme.muted_fg, theme.accent);
                                                    input.set_text(name_rename.clone(), !dir_flag, cx);
                                                });
                                                let h = this.modal_input.read(cx).focus_handle.clone();
                                                h.focus(window, cx);
                                                cx.notify();
                                            }))
                                            .child(render_symbolic_icon("document-edit-symbolic", 12.0, fg)),
                                    ),
                            )
                            .child(
                                div()
                                    .mt(px(4.0))
                                    .text_size(px(18.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(fg))
                                    .child(name.clone()),
                            )
                            .child(div().text_size(px(13.0)).text_color(rgb(fg)).child(size_line))
                            .when(!free_line.is_empty(), |el| {
                                el.child(div().text_size(px(11.5)).text_color(rgb(muted)).child(free_line))
                            }),
                    )
                    // Card 1: Parent Folder
                    .child(
                        div()
                            .rounded(px(12.0))
                            .bg(box_bg)
                            .px(px(14.0))
                            .py(px(10.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(div().text_size(px(11.5)).text_color(rgb(muted)).child("Parent Folder"))
                                    .child(div().text_size(px(13.5)).text_color(rgb(fg)).child(parent_str)),
                            )
                            .when_some(parent_path, |row, pp| {
                                row.child(
                                    div()
                                        .id("prop-parent-open")
                                        .size(px(28.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.active_modal = None;
                                            this.navigate_to(Location::Path(pp.clone()), cx);
                                        }))
                                        .child(render_symbolic_icon("folder-symbolic", 15.0, fg)),
                                )
                            }),
                    )
                    // Card 2: Modified & Created (+ Type for files)
                    .child(
                        div()
                            .rounded(px(12.0))
                            .bg(box_bg)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .when(!dir_flag, |card| {
                                card.child(
                                    div()
                                        .px(px(14.0))
                                        .py(px(9.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(div().text_size(px(11.5)).text_color(rgb(muted)).child("Type"))
                                        .child(div().text_size(px(13.0)).text_color(rgb(fg)).child(mime.clone())),
                                )
                                .child(div().h(px(1.0)).bg(row_sep))
                            })
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(9.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(div().text_size(px(11.5)).text_color(rgb(muted)).child("Modified"))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(rgb(fg))
                                            .child(format_timestamp(*modified_secs)),
                                    ),
                            )
                            .child(div().h(px(1.0)).bg(row_sep))
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(9.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(div().text_size(px(11.5)).text_color(rgb(muted)).child("Created"))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(rgb(fg))
                                            .child(format_timestamp(*created_secs)),
                                    ),
                            ),
                    )
                    // Card 3: Git Repository Details (when folder is a Git repo)
                    .when_some(git_info.clone(), |col, git| {
                        col.child(
                            div()
                                .rounded(px(12.0))
                                .bg(box_bg)
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .px(px(14.0))
                                        .py(px(9.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(render_symbolic_icon("git-branch-symbolic", 13.0, accent))
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(rgb(fg))
                                                        .child(format!("Git: {}", git.branch)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(rgb(muted))
                                                .child(format!("{} · {} tracked", git.head_sha, git.tracked_files)),
                                        ),
                                )
                                .when(!git.last_commit_msg.is_empty(), |card| {
                                    card.child(div().h(px(1.0)).bg(row_sep)).child(
                                        div()
                                            .px(px(14.0))
                                            .py(px(9.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(div().text_size(px(11.5)).text_color(rgb(muted)).child("Last Commit"))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(rgb(fg))
                                                    .child(git.last_commit_msg.to_string()),
                                            ),
                                    )
                                })
                                .when_some(git.remote_url.clone(), |card, url| {
                                    card.child(div().h(px(1.0)).bg(row_sep)).child(
                                        div()
                                            .px(px(14.0))
                                            .py(px(9.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(div().text_size(px(11.5)).text_color(rgb(muted)).child("Remote"))
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(rgb(fg))
                                                    .child(url.to_string()),
                                            ),
                                    )
                                }),
                        )
                    })
                    // Card 4: Permissions row
                    .child(
                        div()
                            .id("prop-perms-open")
                            .rounded(px(12.0))
                            .bg(box_bg)
                            .px(px(14.0))
                            .py(px(11.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ActiveModal::Properties { show_permissions, .. }) =
                                    &mut this.active_modal
                                {
                                    *show_permissions = true;
                                    cx.notify();
                                }
                            }))
                            .child(div().text_size(px(13.5)).text_color(rgb(fg)).child("Permissions"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().text_size(px(13.0)).text_color(rgb(muted)).child(perm_summary))
                                    .child(render_symbolic_icon("go-next-symbolic", 13.0, muted)),
                            ),
                    )
                    .into_any_element();

                modal_shell("", 410.0, body)
            }

            ActiveModal::Conflict { prompt, responder, apply_to_all } => {
                let apply_now = *apply_to_all;
                let send_choice = |id: &'static str,
                                   label: &'static str,
                                   act: ConflictAction,
                                   resp: async_channel::Sender<ConflictResponse>,
                                   primary: bool| {
                    div()
                        .id(id)
                        .px(px(12.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(rgb(if primary { accent } else { self.theme.window_bg }))
                        .text_color(rgb(if primary { accent_fg } else { fg }))
                        .text_size(px(13.0))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = resp.try_send(ConflictResponse {
                                action: act,
                                apply_to_all: apply_now,
                            });
                            this.active_modal = None;
                            cx.notify();
                        }))
                        .child(label)
                };
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(div().text_size(px(13.5)).text_color(rgb(muted)).child(format!(
                        "Destination already has {:?}. Source: {}, Existing: {}.",
                        prompt.destination.file_name().unwrap_or_default(),
                        format_bytes(prompt.src_size),
                        format_bytes(prompt.dst_size)
                    )))
                    .child(
                        div()
                            .id("cf-apply-all")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ActiveModal::Conflict { apply_to_all, .. }) =
                                    this.active_modal.as_mut()
                                {
                                    *apply_to_all = !*apply_to_all;
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .size(px(16.0))
                                    .rounded(px(4.0))
                                    .border(px(1.5))
                                    .border_color(rgb(if apply_now { accent } else { muted }))
                                    .bg(rgb(if apply_now { accent } else { self.theme.window_bg }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(apply_now, |b| {
                                        b.child(render_symbolic_icon("object-select-symbolic", 11.0, accent_fg))
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgb(fg))
                                    .child("Apply this action to all remaining conflicts"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap(px(8.0))
                            .child(send_choice("cf-skip", "Skip", ConflictAction::Skip, responder.clone(), false))
                            .child(send_choice("cf-ren", "Keep Both", ConflictAction::RenameAuto, responder.clone(), false))
                            .child(send_choice("cf-ow", "Replace", ConflictAction::Overwrite, responder.clone(), true)),
                    )
                    .into_any_element();
                modal_shell("File Conflict", 450.0, body)
            }

            ActiveModal::GitManager(gm) => self.render_git_manager_modal(gm, _window, cx),

            ActiveModal::Preferences => {
                let row = |id: &'static str, label: &'static str, enabled: bool| {
                    div()
                        .id(id)
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded(px(8.0))
                        .bg(box_bg)
                        .flex()
                        .flex_row()
                        .justify_between()
                        .cursor_pointer()
                        .child(div().text_size(px(13.0)).child(label))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(rgb(if enabled { accent } else { muted }))
                                .child(if enabled { "On" } else { "Off" }),
                        )
                };
                let cur_fc = self.effective_folder_color();
                let swatches: [(&'static str, Option<u32>); 6] = [
                    ("Palette", None),
                    ("Blue", Some(0x5677fc)),
                    ("Cyan", Some(0x5bb9d6)),
                    ("Mint", Some(0x56c896)),
                    ("Violet", Some(0x8b7cf6)),
                    ("Coral", Some(0xee6c81)),
                ];
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        row("pref-hidden", "Show Hidden Files", self.prefs.show_hidden).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.prefs.show_hidden = !this.prefs.show_hidden;
                                let s = this.prefs.sort;
                                let sh = this.prefs.show_hidden;
                                this.tab_mut().recompute_sort(s, sh);
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        row("pref-folders", "Sort Folders Before Files", self.prefs.sort.folders_first)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.prefs.sort.folders_first = !this.prefs.sort.folders_first;
                                let s = this.prefs.sort;
                                let sh = this.prefs.show_hidden;
                                this.tab_mut().recompute_sort(s, sh);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(box_bg)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(div().text_size(px(13.0)).child("Folder Color (Fixed Rounded Style)"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .children(swatches.into_iter().enumerate().map(|(i, (lbl, col_opt))| {
                                        let preview_rgb = col_opt.unwrap_or(self.theme.folder_color);
                                        let active = self.prefs.custom_folder_color == col_opt
                                            || (col_opt.is_none()
                                                && cur_fc == self.theme.folder_color
                                                && self.prefs.custom_folder_color.is_none());
                                        div()
                                            .id(("fc", i))
                                            .flex_1()
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .bg(if active { rgba((fg << 8) | 0x1a) } else { input_bg })
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(px(3.0))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.prefs.custom_folder_color = col_opt;
                                                cx.notify();
                                            }))
                                            .child(div().size(px(14.0)).rounded_full().bg(rgb(preview_rgb)))
                                            .child(div().text_size(px(10.5)).text_color(rgb(fg)).child(lbl))
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(8.0))
                            .bg(box_bg)
                            .flex()
                            .flex_row()
                            .justify_between()
                            .child(div().text_size(px(13.0)).child("File Icon Theme"))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgb(muted))
                                    .child(SharedString::from(self.theme.icon_theme.as_str())),
                            ),
                    )
                    .into_any_element();
                modal_shell("Preferences", 430.0, body)
            }

            ActiveModal::Shortcuts => {
                let pairs = [
                    ("New Tab / Close Tab", "Ctrl+T / Ctrl+W"),
                    ("Edit Path / Search", "Ctrl+L / Ctrl+F"),
                    ("Type-to-Search / Preview", "Type / Space"),
                    ("New Folder / Rename", "Ctrl+Shift+N / F2"),
                    ("Toggle Hidden / Sidebar", "Ctrl+H / F9"),
                    ("Copy / Cut / Paste / Undo / Redo", "Ctrl+C / X / V / Z / Shift+Z"),
                    ("Trash / Permanent Delete", "Del / Shift+Del"),
                    ("Properties / Refresh", "Alt+Enter / F5"),
                    ("Zoom In / Out / Reset", "Ctrl++ / Ctrl+- / Ctrl+0"),
                ];
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(pairs.into_iter().map(|(k, v)| {
                        div()
                            .flex()
                            .flex_row()
                            .justify_between()
                            .py(px(5.0))
                            .child(div().text_size(px(13.0)).child(k))
                            .child(div().text_size(px(12.0)).text_color(rgb(accent)).child(v))
                    }))
                    .into_any_element();
                modal_shell("Keyboard Shortcuts", 420.0, body)
            }

            ActiveModal::About => {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Files (nautilus-rs) 0.3.0"),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(rgb(muted))
                            .child("Pure-Rust file manager core powered by Zed GPUI, Argon2id + XChaCha20-Poly1305 folder locking, AES-256 ZIP encryption, pure-Rust Git inspection, and XDG FileChooser portal integration."),
                    )
                    .into_any_element();
                modal_shell("About Files", 400.0, body)
            }
        }
    }

    fn render_bottom_right_status(&self, cx: &mut Context<Self>) -> AnyElement {
        let bg = rgb(self.theme.card_bg);
        let fg = self.theme.window_fg;
        let accent = self.theme.accent;
        let tab = self.tab();
        let search_box_visible = (tab.search_active && tab.search_mode == SearchMode::TypeAhead)
            || tab.is_searching;
        let mut bottom_offset = if search_box_visible { 68.0 } else { 14.0 };
        if self.chooser.is_some() {
            bottom_offset += 58.0;
        }

        div()
            .absolute()
            .right(px(16.0))
            .bottom(px(bottom_offset))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(self.jobs.iter().map(|job| {
                let job_id = job.job_id;
                let pct = if job.bytes_total > 0 {
                    (job.bytes_done as f32 / job.bytes_total as f32).clamp(0.0, 1.0)
                } else if job.items_total > 0 {
                    (job.items_done as f32 / job.items_total as f32).clamp(0.0, 1.0)
                } else {
                    0.2
                };
                div()
                    .w(px(280.0))
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(bg)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(fg))
                                    .child(SharedString::from(job.label.as_str())),
                            )
                            .child(
                                div()
                                    .id(("job-cancel", job_id as usize))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .bg(rgba((fg << 8) | 0x12))
                                    .text_size(px(11.0))
                                    .text_color(rgb(self.theme.muted_fg))
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(rgb(self.theme.destructive)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.cancel_job(job_id, cx);
                                    }))
                                    .child("Cancel"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded(px(2.0))
                            .bg(rgb(self.theme.window_bg))
                            .child(div().h_full().w(gpui::relative(pct)).rounded(px(2.0)).bg(rgb(accent))),
                    )
            }))
            .children(self.toast.as_ref().map(|t| {
                div()
                    .px(px(14.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .bg(bg)
                    .shadow_lg()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(div().text_size(px(13.0)).text_color(rgb(fg)).child(t.message.clone()))
                    .when(t.can_undo, |el| {
                        el.child(
                            div()
                                .id("toast-undo")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(rgba((fg << 8) | 0x16))
                                .text_size(px(12.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(accent))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toast = None;
                                    this.focus_handle.focus(window, cx);
                                    this.handle_undo(cx);
                                }))
                                .child("Undo"),
                        )
                    })
            }))
            .into_any_element()
    }
}

fn git_detail_row(label: &'static str, value: String, muted: u32, fg: u32) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(div().text_size(px(11.0)).text_color(rgb(muted)).child(label))
        .child(div().text_size(px(12.5)).text_color(rgb(fg)).child(value))
        .into_any_element()
}
