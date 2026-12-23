use crate::state::{ActivePopover, DraggedEntries, Location, SearchMode, SearchScope, ViewMode};
use crate::window::{NautilusWindow, render_symbolic_icon};
use gpui::{Context, MouseButton, MouseDownEvent, SharedString, Window, div, prelude::*, px, rgb, rgba};
use std::path::PathBuf;

impl NautilusWindow {
    pub fn render_split_headerbar(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar_bg = rgb(self.theme.sidebar_bg);
        let content_bg = rgb(self.theme.window_bg);
        let pill_bg = rgb(self.theme.card_bg);
        let fg = self.theme.window_fg;
        let muted = self.theme.muted_fg;
        let hover = rgba((fg << 8) | 0x12);
        let accent = self.theme.accent;

        let can_back = self.tab().can_go_back();
        let can_fwd = self.tab().can_go_forward();
        let search_active =
            self.tab().search_active && self.tab().search_mode == SearchMode::HeaderBar;
        let search_scope = self.tab().search_scope;
        let view_mode = self.prefs.view_mode;
        let sidebar_title = if self.chooser.is_some() {
            "All Files"
        } else {
            "Files"
        };

        div()
            .id("split-headerbar")
            .w_full()
            .h(px(46.0))
            .flex()
            .flex_row()
            .items_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, ev: &MouseDownEvent, window, _| {
                if ev.click_count == 1 {
                    window.start_window_move();
                }
            }))
            .when(self.prefs.sidebar_visible, |el| {
                el.child(
                    div()
                        .w(px(220.0))
                        .h_full()
                        .bg(sidebar_bg)
                        .px(px(10.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .id("hdr-search-btn")
                                .size(px(30.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .when(search_active && search_scope == SearchScope::CurrentFolder, |b| {
                                    b.bg(rgba((fg << 8) | 0x1a))
                                })
                                .hover(|s| s.bg(hover))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_search_with_scope(SearchScope::CurrentFolder, window, cx);
                                }))
                                .child(render_symbolic_icon(
                                    "system-search-symbolic",
                                    15.0,
                                    if search_active && search_scope == SearchScope::CurrentFolder {
                                        accent
                                    } else {
                                        fg
                                    },
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(fg))
                                .child(sidebar_title),
                        )
                        .child(if self.chooser.is_none() {
                            div()
                                .id("hdr-main-menu-btn")
                                .size(px(30.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(hover))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_popover = match this.active_popover {
                                        Some(ActivePopover::MainMenu) => None,
                                        _ => Some(ActivePopover::MainMenu),
                                    };
                                    cx.notify();
                                }))
                                .child(render_symbolic_icon("open-menu-symbolic", 15.0, fg))
                                .into_any_element()
                        } else {
                            div().size(px(30.0)).into_any_element()
                        }),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(content_bg)
                    .px(px(12.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    // Back & Forward buttons
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id("hdr-back-btn")
                                    .size(px(30.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(can_back, |b| b.cursor_pointer().hover(|s| s.bg(hover)))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)))
                                    .child(render_symbolic_icon(
                                        "go-previous-symbolic",
                                        14.0,
                                        if can_back { fg } else { muted },
                                    )),
                            )
                            .child(
                                div()
                                    .id("hdr-fwd-btn")
                                    .size(px(30.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(can_fwd, |b| b.cursor_pointer().hover(|s| s.bg(hover)))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|this, _, _, cx| this.go_forward(cx)))
                                    .child(render_symbolic_icon(
                                        "go-next-symbolic",
                                        14.0,
                                        if can_fwd { fg } else { muted },
                                    )),
                            ),
                    )
                    // Centered Pill Pathbar (flat, no border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .id("pathbar-pill")
                                    .w_full()
                                    .max_w(px(760.0))
                                    .h(px(32.0))
                                    .bg(pill_bg)
                                    .rounded(px(8.0))
                                    .px(px(10.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if !this.editing_path {
                                            this.start_path_edit(window, cx);
                                        }
                                    }))
                                    .child(if self.editing_path {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(self.path_input.clone())
                                            .into_any_element()
                                    } else {
                                        self.render_breadcrumbs(cx).into_any_element()
                                    })
                                    .when_some(self.tab().git_info.clone(), |bar, git| {
                                        let branch_lbl = git.branch.clone();
                                        let sum_opt = self.active_git_summary.clone();
                                        let ahead = sum_opt.as_ref().map_or(0, |s| s.ahead);
                                        let behind = sum_opt.as_ref().map_or(0, |s| s.behind);
                                        let dirty_count = sum_opt.as_ref().map_or(0, |s| s.dirty_total());
                                        let git_ahead_green = 0x8ff0a4u32;
                                        let git_behind_pink = 0xff8fa3u32;
                                        let pill_tint = if behind > 0 {
                                            git_behind_pink
                                        } else if ahead > 0 {
                                            git_ahead_green
                                        } else {
                                            accent
                                        };

                                        bar.child(
                                            div()
                                                .id("pathbar-git-pill")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(6.0))
                                                .bg(rgba((pill_tint << 8) | 0x1c))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(5.0))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgba((pill_tint << 8) | 0x30)))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.active_popover = match &this.active_popover {
                                                        Some(ActivePopover::GitDetails(_)) => None,
                                                        _ => Some(ActivePopover::GitDetails(git.clone())),
                                                    };
                                                    cx.notify();
                                                }))
                                                .child(render_symbolic_icon("git-branch-symbolic", 11.0, pill_tint))
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(rgb(pill_tint))
                                                        .child(SharedString::from(branch_lbl.as_str())),
                                                )
                                                .when(ahead > 0, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .text_color(rgb(git_ahead_green))
                                                            .child(format!("+{ahead}")),
                                                    )
                                                })
                                                .when(behind > 0, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .text_color(rgb(git_behind_pink))
                                                            .child(format!("-{behind}")),
                                                    )
                                                })
                                                .when(dirty_count > 0, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(rgb(muted))
                                                            .child(format!("•{dirty_count}")),
                                                    )
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("pathbar-folder-menu")
                                            .size(px(24.0))
                                            .rounded(px(5.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_popover = match this.active_popover {
                                                    Some(ActivePopover::FolderMenu) => None,
                                                    _ => Some(ActivePopover::FolderMenu),
                                                };
                                                cx.notify();
                                            }))
                                            .child(render_symbolic_icon("open-menu-symbolic", 13.0, fg)),
                                    ),
                            ),
                    )
                    // Right Toolbar: Global Search Everywhere + New Folder (in chooser) + View Mode Split Toggle
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .id("hdr-global-search-btn")
                                    .size(px(30.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .when(search_active && search_scope == SearchScope::Everywhere, |b| {
                                        b.bg(rgba((fg << 8) | 0x1a))
                                    })
                                    .hover(|s| s.bg(hover))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_search_with_scope(SearchScope::Everywhere, window, cx);
                                    }))
                                    .child(render_symbolic_icon(
                                        "edit-find-symbolic",
                                        15.0,
                                        if search_active && search_scope == SearchScope::Everywhere {
                                            accent
                                        } else {
                                            fg
                                        },
                                    )),
                            )
                            .when(self.chooser.is_some(), |el| {
                                el.child(
                                    div()
                                        .id("hdr-chooser-new-folder")
                                        .size(px(30.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_new_folder_modal(window, cx);
                                        }))
                                        .child(render_symbolic_icon("folder-new-symbolic", 15.0, fg)),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .rounded(px(6.0))
                                    .child(
                                        div()
                                            .id("hdr-view-toggle")
                                            .h(px(30.0))
                                            .px(px(7.0))
                                            .rounded_l(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.prefs.view_mode = match this.prefs.view_mode {
                                                    ViewMode::Grid => ViewMode::List,
                                                    ViewMode::List => ViewMode::Grid,
                                                };
                                                cx.notify();
                                            }))
                                            .child(render_symbolic_icon(
                                                if view_mode == ViewMode::Grid {
                                                    "view-list-symbolic"
                                                } else {
                                                    "view-grid-symbolic"
                                                },
                                                15.0,
                                                fg,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("hdr-sort-menu")
                                            .h(px(30.0))
                                            .px(px(5.0))
                                            .rounded_r(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_popover = match this.active_popover {
                                                    Some(ActivePopover::SortMenu) => None,
                                                    _ => Some(ActivePopover::SortMenu),
                                                };
                                                cx.notify();
                                            }))
                                            .child(render_symbolic_icon("pan-down-symbolic", 12.0, fg)),
                                    ),
                            ),
                    ),
            )
    }

    fn render_breadcrumbs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let fg = self.theme.window_fg;
        let muted = self.theme.muted_fg;
        let accent = self.theme.accent;
        let hover = rgba((fg << 8) | 0x10);
        let drop_tint = rgba((accent << 8) | 0x26);

        let loc = &self.tab().location;
        let mut segments: Vec<(String, PathBuf, Option<&'static str>)> = Vec::new();

        match loc {
            Location::Path(path) => {
                if let Ok(rel) = path.strip_prefix(&self.user_dirs.home) {
                    segments.push((
                        "Home".to_string(),
                        self.user_dirs.home.clone(),
                        Some("user-home-symbolic"),
                    ));
                    let mut acc = self.user_dirs.home.clone();
                    for comp in rel.components() {
                        let s = comp.as_os_str().to_string_lossy().into_owned();
                        acc.push(&s);
                        segments.push((s, acc.clone(), None));
                    }
                } else {
                    segments.push((
                        "/".to_string(),
                        PathBuf::from("/"),
                        Some("drive-harddisk-symbolic"),
                    ));
                    let mut acc = PathBuf::from("/");
                    for comp in path.components() {
                        if matches!(comp, std::path::Component::RootDir) {
                            continue;
                        }
                        let s = comp.as_os_str().to_string_lossy().into_owned();
                        acc.push(&s);
                        segments.push((s, acc.clone(), None));
                    }
                }
            }
            Location::Recent => segments.push((
                "Recent".to_string(),
                PathBuf::new(),
                Some("document-open-recent-symbolic"),
            )),
            Location::Starred => segments.push((
                "Starred".to_string(),
                PathBuf::new(),
                Some("starred-symbolic"),
            )),
            Location::Network => segments.push((
                "Network".to_string(),
                PathBuf::new(),
                Some("network-workgroup-symbolic"),
            )),
            Location::Trash => segments.push((
                "Trash".to_string(),
                PathBuf::new(),
                Some("user-trash-symbolic"),
            )),
        }

        let skip = segments.len().saturating_sub(4);
        let last_idx = segments.len().saturating_sub(1);

        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .overflow_hidden()
            .when(skip > 0, |el| {
                el.child(div().text_color(rgb(muted)).text_size(px(12.0)).child("… /"))
            })
            .children(segments.into_iter().enumerate().skip(skip).map(|(i, (label, path, icon))| {
                let is_last = i == last_idx;
                let clickable = !path.as_os_str().is_empty();
                let drop_path = path.clone();
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id(("crumb", i))
                            .px(px(6.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .when(clickable, |b| b.cursor_pointer().hover(|s| s.bg(hover)))
                            .when(clickable, |b| {
                                let dp2 = drop_path.clone();
                                b.drag_over::<DraggedEntries>(move |s, _, _, _| s.bg(drop_tint))
                                    .on_drop(cx.listener(move |this, dragged: &DraggedEntries, _, cx| {
                                        this.handle_drop_paths(dragged.paths.to_vec(), dp2.clone(), false, cx);
                                    }))
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if clickable {
                                    this.navigate_to(Location::Path(path.clone()), cx);
                                }
                            }))
                            .children(icon.map(|ic| render_symbolic_icon(ic, 14.0, if is_last { fg } else { muted })))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(if is_last {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .text_color(rgb(if is_last { fg } else { muted }))
                                    .child(label),
                            ),
                    )
                    .when(!is_last, |el| {
                        el.child(div().text_color(rgb(muted)).text_size(px(12.0)).child("/"))
                    })
            }))
    }

    pub fn render_tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bar_bg = rgb(self.theme.sidebar_bg);
        let active_bg = rgb(self.theme.window_bg);
        let fg = self.theme.window_fg;
        let muted = self.theme.muted_fg;
        let hover = rgba((fg << 8) | 0x0e);

        div()
            .w_full()
            .h(px(34.0))
            .bg(bar_bg)
            .px(px(8.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .children(self.tabs.iter().enumerate().map(|(idx, tab)| {
                let is_active = idx == self.active_tab;
                let title = tab.location.title(&self.user_dirs.home);
                let tab_drop_dir = tab.location.as_path().cloned();
                let tab_drop_ext = tab_drop_dir.clone();
                let drop_tint = rgba((self.theme.accent << 8) | 0x26);
                div()
                    .id(("tab", tab.id as usize))
                    .flex_1()
                    .max_w(px(220.0))
                    .h(px(26.0))
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .when(is_active, |b| b.bg(active_bg))
                    .when(!is_active, |b| b.hover(|s| s.bg(hover)))
                    .when_some(tab_drop_dir, |b, dp| {
                        b.drag_over::<DraggedEntries>(move |s, _, _, _| s.bg(drop_tint))
                            .on_drop(cx.listener(move |this, dragged: &DraggedEntries, _, cx| {
                                this.handle_drop_paths(dragged.paths.to_vec(), dp.clone(), false, cx);
                            }))
                    })
                    .when_some(tab_drop_ext, |b, dp| {
                        b.on_drop(cx.listener(move |this, ext: &gpui::ExternalPaths, _, cx| {
                            this.handle_drop_paths(ext.paths().to_vec(), dp.clone(), true, cx);
                        }))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.switch_to_tab(idx, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_size(px(12.5))
                            .text_color(rgb(if is_active { fg } else { muted }))
                            .child(SharedString::from(title.as_str())),
                    )
                    .child(
                        div()
                            .id(("tab-close", tab.id as usize))
                            .size(px(18.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_tab_at(idx, cx);
                            }))
                            .child(render_symbolic_icon("window-close-symbolic", 11.0, muted)),
                    )
            }))
            .child(
                div()
                    .id("tab-add-btn")
                    .size(px(26.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let loc = this.tab().location.clone();
                        this.open_new_tab(loc, cx);
                    }))
                    .child(render_symbolic_icon("tab-new-symbolic", 13.0, fg)),
            )
    }
}
