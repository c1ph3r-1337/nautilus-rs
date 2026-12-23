use crate::state::{
    DragChip, DragSelectState, DraggedEntries, Location, SearchMode, SearchScope, ViewMode,
    row_height_for, viewport_cols,
};
use crate::window::{NautilusWindow, render_symbolic_icon};
use chrono::{DateTime, Local};
use gpui::{
    AnyElement, Context, CursorStyle, ExternalPaths, MouseButton, MouseDownEvent, MouseMoveEvent,
    SharedString, Window, canvas, div, img, prelude::*, px, rgb, rgba, uniform_list,
};
use nautilus_core::{FileEntry, SortColumn, format_bytes};
use nautilus_xdg::{IconIndex, PortalChooserKind, folder_asset_path};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

impl NautilusWindow {
    pub fn render_main_content(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tab();
        let bg = rgb(self.theme.window_bg);
        let card = rgb(self.theme.card_bg);
        let fg = self.theme.window_fg;
        let muted = self.theme.muted_fg;
        let accent = self.theme.accent;
        let hover = rgba((fg << 8) | 0x0e);

        let is_trash = matches!(tab.location, Location::Trash);
        let is_network = matches!(tab.location, Location::Network);
        let is_starred = matches!(tab.location, Location::Starred);
        let count = tab.visible_count();
        let cur_dir_drop = tab.location.as_path().cloned();
        let cur_dir_drop_int = cur_dir_drop.clone();
        let active_vault_root = tab
            .location
            .as_path()
            .and_then(|d| self.find_session_vault_for_dir(d))
            .map(|(root, _)| root);

        div()
            .id("main-content-pane")
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(bg)
            .flex()
            .flex_col()
            .relative()
            .when_some(cur_dir_drop_int, |pane, dir| {
                pane.on_drop(cx.listener(move |this, dragged: &DraggedEntries, _, cx| {
                    this.handle_drop_paths(dragged.paths.to_vec(), dir.clone(), false, cx);
                }))
            })
            .when_some(cur_dir_drop, |pane, dir| {
                pane.on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
                    this.handle_drop_paths(ext.paths().to_vec(), dir.clone(), true, cx);
                }))
            })
            // Borderless Search Bar when explicitly opened via Headerbar / Ctrl+F
            .when(tab.search_active && tab.search_mode == SearchMode::HeaderBar, |el| {
                let is_everywhere = tab.search_scope == SearchScope::Everywhere;
                el.child(
                    div()
                        .w_full()
                        .h(px(44.0))
                        .px(px(16.0))
                        .bg(bg)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex_1()
                                .h(px(32.0))
                                .px(px(12.0))
                                .rounded(px(8.0))
                                .bg(card)
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(render_symbolic_icon("system-search-symbolic", 14.0, accent))
                                .child(self.search_input.clone())
                                .child(
                                    div()
                                        .id("search-scope-pill")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(rgba((fg << 8) | 0x10))
                                        .text_size(px(11.5))
                                        .text_color(rgb(if is_everywhere { accent } else { muted }))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.tab_mut().search_scope = match this.tab().search_scope {
                                                SearchScope::CurrentFolder => SearchScope::Everywhere,
                                                SearchScope::Everywhere => SearchScope::CurrentFolder,
                                            };
                                            let q = this.tab().search_query.clone();
                                            this.update_search_query(q, cx);
                                        }))
                                        .child(if is_everywhere { "Everywhere" } else { "Current Folder" }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(muted))
                                .child(format!("{count} results")),
                        )
                        .child(
                            div()
                                .id("close-search-btn")
                                .size(px(26.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(hover))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_search(window, cx);
                                }))
                                .child(render_symbolic_icon("window-close-symbolic", 12.0, fg)),
                        ),
                )
            })
            // Trash action bar
            .when(is_trash && count > 0, |el| {
                el.child(
                    div()
                        .w_full()
                        .h(px(40.0))
                        .px(px(16.0))
                        .bg(rgb(self.theme.sidebar_bg))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(rgb(muted))
                                .child("Items in Trash"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(8.0))
                                .when(!tab.selected.is_empty(), |b| {
                                    b.child(
                                        div()
                                            .id("trash-restore-btn")
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .bg(card)
                                            .text_size(px(12.5))
                                            .text_color(rgb(fg))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hover))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.restore_selected_from_trash(cx);
                                            }))
                                            .child("Restore"),
                                    )
                                })
                                .child(
                                    div()
                                        .id("trash-empty-btn")
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(rgb(self.theme.destructive))
                                        .text_size(px(12.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.theme.accent_fg))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.empty_trash_now(cx);
                                        }))
                                        .child("Empty Trash"),
                                ),
                        ),
                )
            })
            // Protected Folder Session Banner (auto re-locks when leaving or closing Files)
            .when_some(active_vault_root, |el, vault_root| {
                let lock_p = vault_root.clone();
                let rem_p = vault_root;
                el.child(
                    div()
                        .w_full()
                        .h(px(40.0))
                        .px(px(16.0))
                        .bg(rgb(self.theme.sidebar_bg))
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
                                .child(render_symbolic_icon("changes-allow-symbolic", 14.0, accent))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(rgb(fg))
                                        .child("Session unlocked · Auto re-locks when you leave or close Files"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("vault-remove-lock")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(card)
                                        .text_size(px(12.0))
                                        .text_color(rgb(muted))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_vault_protection(&rem_p, cx);
                                        }))
                                        .child("Remove Lock"),
                                )
                                .child(
                                    div()
                                        .id("vault-lock-now")
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(rgb(accent))
                                        .text_size(px(12.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.theme.accent_fg))
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.88))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.relock_vault_now(lock_p.clone(), cx);
                                        }))
                                        .child("Lock Now"),
                                ),
                        ),
                )
            })
            // Main Viewport
            .child(if let Some(ref err) = tab.error {
                self.render_empty_state("changes-prevent-symbolic", "Unable to open folder", err)
            } else if is_network {
                self.render_empty_state(
                    "network-workgroup-symbolic",
                    "Network Locations",
                    "Remote SFTP/SMB browsing is scheduled for Phase 2. Local drives & bookmarks are active.",
                )
            } else if count == 0 && !tab.is_loading && !tab.is_searching {
                self.render_empty_state(
                    if is_trash {
                        "user-trash-symbolic"
                    } else if is_starred {
                        "starred-symbolic"
                    } else {
                        "folder-symbolic"
                    },
                    if is_trash {
                        "Trash is Empty"
                    } else if is_starred {
                        "No Starred Files"
                    } else if tab.search_active {
                        "No Results Found"
                    } else {
                        "Folder is Empty"
                    },
                    if tab.search_active {
                        "Try another keyword or switch to Everywhere search."
                    } else if is_starred {
                        ""
                    } else {
                        "Drop files here or create a new folder with Ctrl+Shift+N."
                    },
                )
            } else {
                match self.prefs.view_mode {
                    ViewMode::Grid => self.render_grid_view(window, cx).into_any_element(),
                    ViewMode::List => self.render_list_view(cx).into_any_element(),
                }
            })
            // Selection Status Pill (borderless, bottom-left)
            .when(!tab.selected.is_empty() && self.chooser.is_none(), |el| {
                let sel_count = tab.selected.len();
                let total_sel_bytes: u64 = tab
                    .selected
                    .iter()
                    .filter_map(|&idx| tab.entry_at_display(idx))
                    .filter(|e| !e.is_dir())
                    .map(|e| e.size)
                    .sum();
                let status = if total_sel_bytes > 0 {
                    format!("{sel_count} selected ({})", format_bytes(total_sel_bytes))
                } else {
                    format!("{sel_count} selected")
                };
                el.child(
                    div()
                        .absolute()
                        .left(px(14.0))
                        .bottom(px(12.0))
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded(px(8.0))
                        .bg(rgba((self.theme.card_bg << 8) | 0xf0))
                        .text_size(px(12.0))
                        .text_color(rgb(fg))
                        .child(status),
                )
            })
            // Clipboard Status Pill (shows active Cut/Copy queue + 1-click Paste / Clear)
            .when(!self.clipboard.paths.is_empty() && self.chooser.is_none(), |el| {
                let n = self.clipboard.paths.len();
                let is_cut = self.clipboard.is_cut;
                let bottom_px = if tab.selected.is_empty() { 14.0 } else { 46.0 };
                let icon_name = if is_cut {
                    "edit-cut-symbolic"
                } else {
                    "edit-copy-symbolic"
                };
                let label = if is_cut {
                    format!("{n} cut — Ctrl+V to move here")
                } else {
                    format!("{n} copied — Ctrl+V to paste")
                };
                let action_btn_label = if is_cut { "Move Here" } else { "Paste Here" };

                el.child(
                    div()
                        .id("clipboard-status-pill")
                        .absolute()
                        .left(px(14.0))
                        .bottom(px(bottom_px))
                        .h(px(36.0))
                        .px(px(12.0))
                        .rounded(px(10.0))
                        .bg(rgb(self.theme.card_bg))
                        .shadow_lg()
                        .occlude()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(render_symbolic_icon(icon_name, 13.0, accent))
                        .child(div().text_size(px(12.0)).text_color(rgb(fg)).child(label))
                        .when(tab.location.as_path().is_some(), |b| {
                            b.child(
                                div()
                                    .id("clip-paste-btn")
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(accent))
                                    .text_size(px(11.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(self.theme.accent_fg))
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.88))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window, cx);
                                        this.paste_into_current(cx);
                                    }))
                                    .child(action_btn_label),
                            )
                        })
                        .child(
                            div()
                                .id("clip-clear-btn")
                                .size(px(20.0))
                                .rounded_full()
                                .bg(rgba((fg << 8) | 0x12))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(hover))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.focus_handle.focus(window, cx);
                                    this.clear_clipboard(cx);
                                }))
                                .child(render_symbolic_icon("window-close-symbolic", 10.0, fg)),
                        ),
                )
            })
            // Bottom-right Type-to-Search / Search Status Box (shown on direct typing without top search bar)
            .when(
                (tab.search_active && tab.search_mode == SearchMode::TypeAhead)
                    || tab.is_searching,
                |el| {
                    let bottom_px = if self.chooser.is_some() { 68.0 } else { 14.0 };
                    let is_type_ahead =
                        tab.search_active && tab.search_mode == SearchMode::TypeAhead;
                    let is_everywhere = tab.search_scope == SearchScope::Everywhere;
                    let query_text = tab.search_query.trim();
                    let status_text = if tab.is_searching {
                        if query_text.is_empty() {
                            "Searching…".to_string()
                        } else {
                            format!("Searching \"{query_text}\"…")
                        }
                    } else if query_text.is_empty() {
                        "Search".to_string()
                    } else {
                        format!("Searched \"{query_text}\"")
                    };
                    let count_text = if count == 1 {
                        "1 result".to_string()
                    } else {
                        format!("{count} results")
                    };

                    el.child(
                        div()
                            .id("bottom-search-box")
                            .absolute()
                            .right(px(16.0))
                            .bottom(px(bottom_px))
                            .h(px(40.0))
                            .px(px(12.0))
                            .rounded(px(12.0))
                            .bg(rgb(self.theme.card_bg))
                            .shadow_lg()
                            .occlude()
                            .cursor(CursorStyle::Arrow)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                            .child(render_symbolic_icon("system-search-symbolic", 14.0, accent))
                            .child(
                                div()
                                    .max_w(px(220.0))
                                    .overflow_hidden()
                                    .text_size(px(12.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(fg))
                                    .child(status_text),
                            )
                            .when(is_type_ahead, |b| {
                                b.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(3.0))
                                        .p(px(2.0))
                                        .rounded(px(7.0))
                                        .bg(rgba((fg << 8) | 0x0a))
                                        .child(
                                            div()
                                                .id("ts-scope-current")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .when(!is_everywhere, |p| {
                                                    p.bg(rgb(accent)).text_color(rgb(self.theme.accent_fg))
                                                })
                                                .when(is_everywhere, |p| {
                                                    p.text_color(rgb(muted)).hover(|s| s.bg(hover))
                                                })
                                                .text_size(px(11.5))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if this.tab().search_scope != SearchScope::CurrentFolder {
                                                        this.tab_mut().search_scope = SearchScope::CurrentFolder;
                                                        let q = this.tab().search_query.clone();
                                                        this.update_search_query(q, cx);
                                                    }
                                                }))
                                                .child("Current"),
                                        )
                                        .child(
                                            div()
                                                .id("ts-scope-everywhere")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .when(is_everywhere, |p| {
                                                    p.bg(rgb(accent)).text_color(rgb(self.theme.accent_fg))
                                                })
                                                .when(!is_everywhere, |p| {
                                                    p.text_color(rgb(muted)).hover(|s| s.bg(hover))
                                                })
                                                .text_size(px(11.5))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if this.tab().search_scope != SearchScope::Everywhere {
                                                        this.tab_mut().search_scope = SearchScope::Everywhere;
                                                        let q = this.tab().search_query.clone();
                                                        this.update_search_query(q, cx);
                                                    }
                                                }))
                                                .child("Everywhere"),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(rgb(muted))
                                    .child(count_text),
                            )
                            .child(
                                div()
                                    .id("stop-search-pill")
                                    .size(px(22.0))
                                    .rounded_full()
                                    .bg(rgba((fg << 8) | 0x12))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if is_type_ahead {
                                            this.close_search(window, cx);
                                        } else {
                                            this.stop_active_search(cx);
                                        }
                                    }))
                                    .child(render_symbolic_icon("window-close-symbolic", 11.0, fg)),
                            ),
                    )
                },
            )
            // Chooser / Saver Bottom Action Bar (matching reference image 3)
            .when_some(self.chooser.as_ref(), |el, cfg| {
                let filter_label = cfg
                    .filters
                    .get(cfg.active_filter_idx)
                    .map(|f| f.label.clone())
                    .unwrap_or_else(|| "All Files".to_string());
                let is_save = cfg.kind == PortalChooserKind::SaveFile;
                let can_accept = if is_save {
                    !self.chooser_name_input.read(cx).content.trim().is_empty()
                } else {
                    !tab.selected.is_empty() || cfg.kind == PortalChooserKind::SelectFolder
                };

                el.child(
                    div()
                        .w_full()
                        .h(px(58.0))
                        .px(px(14.0))
                        .bg(bg)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .id("chooser-filter-btn")
                                .h(px(36.0))
                                .px(px(12.0))
                                .rounded(px(8.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(ref mut c) = this.chooser
                                        && !c.filters.is_empty()
                                    {
                                        c.active_filter_idx =
                                            (c.active_filter_idx + 1) % c.filters.len();
                                        cx.notify();
                                    }
                                }))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(rgb(fg))
                                        .child(filter_label),
                                )
                                .child(render_symbolic_icon("pan-down-symbolic", 12.0, muted)),
                        )
                        .when(is_save, |bar| {
                            bar.child(
                                div()
                                    .flex_1()
                                    .h(px(36.0))
                                    .px(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(card)
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(self.chooser_name_input.clone())
                                    .child(render_symbolic_icon("document-edit-symbolic", 13.0, muted)),
                            )
                        })
                        .when(!is_save, |bar| bar.child(div().flex_1()))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("chooser-cancel")
                                        .h(px(36.0))
                                        .px(px(18.0))
                                        .rounded_full()
                                        .bg(card)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(13.5))
                                        .text_color(rgb(fg))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(hover))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.cancel_chooser(window, cx);
                                        }))
                                        .child("Cancel"),
                                )
                                .child(
                                    div()
                                        .id("chooser-accept")
                                        .h(px(36.0))
                                        .px(px(24.0))
                                        .rounded_full()
                                        .bg(if can_accept {
                                            rgb(accent)
                                        } else {
                                            rgb(0x2a4f5a)
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(13.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.theme.accent_fg))
                                        .when(can_accept, |b| b.cursor_pointer())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if can_accept {
                                                this.confirm_chooser(window, cx);
                                            }
                                        }))
                                        .child(cfg.accept_label.clone()),
                                ),
                        ),
                )
            })
    }

    fn render_empty_state(&self, icon: &str, title: &str, subtitle: &str) -> AnyElement {
        div()
            .flex_1()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(render_symbolic_icon(icon, 72.0, self.theme.muted_fg))
            .child(
                div()
                    .text_size(px(20.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(self.theme.window_fg))
                    .child(title.to_string()),
            )
            .when(!subtitle.is_empty(), |el| {
                el.child(
                    div()
                        .max_w(px(360.0))
                        .text_center()
                        .text_size(px(13.0))
                        .text_color(rgb(self.theme.muted_fg))
                        .child(subtitle.to_string()),
                )
            })
            .into_any_element()
    }

    fn render_grid_view(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = self.prefs.grid_zoom;
        let (cell_w, cell_h) = zoom.cell_size();
        let icon_px = zoom.icon_px();

        let est_width = self
            .last_grid_bounds
            .get()
            .map(|b| b.size.width)
            .unwrap_or_else(|| {
                let sidebar_w = if self.prefs.sidebar_visible { 220.0 } else { 0.0 };
                (window.viewport_size().width - px(sidebar_w)).max(px(300.0))
            });

        let cols = viewport_cols(est_width, cell_w);
        let count = self.tab().visible_count();
        let rows = count.div_ceil(cols);
        let row_h = row_height_for(zoom);

        let fg = self.theme.window_fg;
        let sel_bg = rgba((fg << 8) | 0x1d);
        let hover_bg = rgba((fg << 8) | 0x0c);
        let drop_bg = rgba((self.theme.accent << 8) | 0x26);
        let badge_bg = rgb(self.theme.card_bg);
        let folder_color = self.effective_folder_color();
        let accent = self.theme.accent;
        let accent_fg = self.theme.accent_fg;
        let chip_bg = self.theme.card_bg;

        let scroll_handle = self.tab().scroll_handle.clone();
        let drag_rect = self.drag_select.as_ref().map(|ds| {
            let x1 = ds.origin.x.min(ds.current.x);
            let y1 = ds.origin.y.min(ds.current.y);
            let x2 = ds.origin.x.max(ds.current.x);
            let y2 = ds.origin.y.max(ds.current.y);
            (x1, y1, (x2 - x1).max(px(1.0)), (y2 - y1).max(px(1.0)))
        });
        let grid_origin = self.last_grid_bounds.get().map(|b| b.origin).unwrap_or_default();
        let grid_bounds_cell = self.last_grid_bounds.clone();

        div()
            .id("grid-container")
            .flex_1()
            .min_h_0()
            .size_full()
            .relative()
            .px(px(12.0))
            .py(px(6.0))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                this.focus_handle.focus(window, cx);
                this.active_popover = None;
                if !ev.modifiers.control && !ev.modifiers.shift {
                    this.tab_mut().selected.clear();
                }
                this.drag_select = Some(DragSelectState {
                    origin: ev.position,
                    current: ev.position,
                });
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.drag_select.is_some() {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        this.drag_select = None;
                        cx.notify();
                        return;
                    }
                    if let Some(ref mut ds) = this.drag_select {
                        ds.current = ev.position;
                    }
                    this.update_marquee_selection(cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.drag_select.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_context_menu(ev.position, None, cx);
            }))
            // Bounds probe canvas (uses Cell to avoid entity mutation during paint)
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, _, _| {
                        grid_bounds_cell.set(Some(bounds));
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                uniform_list(
                    "grid-rows",
                    rows,
                    cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                        let mut out = Vec::with_capacity(range.len());
                        let tab = &this.tabs[this.active_tab];
                        let parent_dir = tab.snapshot.dir.as_ref();
                        let selected_drag_paths: Option<Arc<[PathBuf]>> =
                            (!tab.selected.is_empty()).then(|| this.selected_paths_arc());
                        let clip_set: HashSet<&PathBuf> = this.clipboard.paths.iter().collect();
                        let clip_is_cut = this.clipboard.is_cut;
                        let icon_idx = this.icon_index.read();

                        for row_idx in range {
                            let start = row_idx * cols;
                            let end = (start + cols).min(count);
                            let mut cells = Vec::with_capacity(cols);

                            for display_idx in start..end {
                                let Some(entry) = tab.entry_at_display(display_idx) else {
                                    continue;
                                };
                                let is_selected = tab.selected.contains(&display_idx);
                                let entry_path = entry.resolve_path(parent_dir);
                                let in_clipboard = clip_set.contains(&entry_path);
                                let is_cut_item = in_clipboard && clip_is_cut;
                                let is_copied_item = in_clipboard && !clip_is_cut;
                                let is_drop_dir = entry.is_dir() && !entry.is_locked();
                                let git_sum = entry
                                    .is_git_repo()
                                    .then(|| this.git_summaries.get(&entry_path))
                                    .flatten()
                                    .cloned();
                                let file_git_ch = (!entry.is_dir())
                                    .then(|| this.active_git_changes.get(&entry_path))
                                    .flatten()
                                    .cloned();

                                let icon_el = if entry.is_dir() {
                                    let kind = IconIndex::folder_kind_for(
                                        entry,
                                        parent_dir,
                                        &this.user_dirs,
                                    );
                                    let asset_key = folder_asset_path(kind, folder_color);
                                    img(SharedString::from(asset_key.as_str()))
                                        .size(px(icon_px))
                                        .object_fit(gpui::ObjectFit::Contain)
                                        .into_any_element()
                                } else if let Some(render_img) =
                                    this.request_thumbnail_for(entry, parent_dir)
                                {
                                    img(render_img)
                                        .size(px(icon_px))
                                        .rounded(px(6.0))
                                        .object_fit(gpui::ObjectFit::Contain)
                                        .into_any_element()
                                } else if let Some(p) =
                                    icon_idx.resolve_entry_icon(entry, parent_dir, &this.user_dirs)
                                {
                                    img(p.clone())
                                        .size(px(icon_px))
                                        .object_fit(gpui::ObjectFit::Contain)
                                        .into_any_element()
                                } else {
                                    render_symbolic_icon("text-x-generic-symbolic", icon_px * 0.78, fg)
                                };

                                let emblem = entry_emblem(entry);
                                let name_str = entry.name.clone();
                                let is_hidden = entry.is_hidden();

                                let drag_paths: Arc<[PathBuf]> = if is_selected
                                    && let Some(ref sp) = selected_drag_paths
                                {
                                    sp.clone()
                                } else {
                                    Arc::from([entry_path.clone()])
                                };
                                let drag_label: SharedString = if drag_paths.len() > 1 {
                                    format!("{} items", drag_paths.len()).into()
                                } else {
                                    SharedString::from(name_str.as_str())
                                };
                                let drag_count = drag_paths.len();
                                let drag_icon: Option<SharedString> = if entry.is_dir() {
                                    let kind = IconIndex::folder_kind_for(
                                        entry,
                                        parent_dir,
                                        &this.user_dirs,
                                    );
                                    Some(SharedString::from(folder_asset_path(kind, folder_color).as_str()))
                                } else {
                                    None
                                };
                                let drop_target_dir = entry_path.clone();

                                cells.push(
                                    div()
                                        .id(("grid-cell", display_idx))
                                        .flex_1()
                                        .min_w(px(cell_w * 0.85))
                                        .h(px(cell_h))
                                        .rounded(px(10.0))
                                        .px(px(6.0))
                                        .py(px(6.0))
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_start()
                                        .gap(px(5.0))
                                        .when(is_selected, |c| c.bg(sel_bg))
                                        .when(!is_selected, |c| c.hover(|s| s.bg(hover_bg)))
                                        .when(is_copied_item, |c| {
                                            c.border(px(1.5)).border_color(rgba((accent << 8) | 0x88))
                                        })
                                        .when(is_cut_item, |c| {
                                            c.opacity(0.46)
                                                .border(px(1.5))
                                                .border_color(rgba((fg << 8) | 0x35))
                                        })
                                        .when(is_hidden && !is_cut_item, |c| c.opacity(0.62))
                                        .on_drag(
                                            DraggedEntries {
                                                paths: drag_paths,
                                                label: drag_label,
                                                count: drag_count,
                                                icon_asset: drag_icon,
                                            },
                                            move |dragged, _, _, cx| {
                                                cx.new(|_| DragChip {
                                                    label: dragged.label.clone(),
                                                    count: dragged.count,
                                                    icon_asset: dragged.icon_asset.clone(),
                                                    bg: chip_bg,
                                                    fg,
                                                    accent,
                                                    accent_fg,
                                                })
                                            },
                                        )
                                        .when(is_drop_dir, |c| {
                                            let td2 = drop_target_dir.clone();
                                            c.drag_over::<DraggedEntries>(move |s, _, _, _| s.bg(drop_bg))
                                                .on_drop(cx.listener(
                                                    move |this, dragged: &DraggedEntries, _, cx| {
                                                        this.handle_drop_paths(
                                                            dragged.paths.to_vec(),
                                                            drop_target_dir.clone(),
                                                            false,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .on_drop(cx.listener(
                                                    move |this, ext: &ExternalPaths, _, cx| {
                                                        this.handle_drop_paths(
                                                            ext.paths().to_vec(),
                                                            td2.clone(),
                                                            true,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                        })
                                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                            cx.stop_propagation();
                                            this.drag_select = None;
                                            this.focus_handle.focus(window, cx);
                                            this.active_popover = None;
                                            if ev.click_count >= 2 {
                                                this.pending_click_narrow = None;
                                                this.open_entry_at(display_idx, window, cx);
                                            } else if !ev.modifiers.control
                                                && !ev.modifiers.shift
                                                && this.tab().selected.len() > 1
                                                && this.tab().selected.contains(&display_idx)
                                            {
                                                // Preserve multi-selection on press so drag moves all items;
                                                // narrow selection only on plain release without dragging.
                                                this.pending_click_narrow = Some(display_idx);
                                            } else {
                                                this.pending_click_narrow = None;
                                                this.select_display_index(
                                                    display_idx,
                                                    ev.modifiers.control,
                                                    ev.modifiers.shift,
                                                    cx,
                                                );
                                            }
                                        }))
                                        .on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                            if this.pending_click_narrow.take() == Some(display_idx) {
                                                this.select_display_index(display_idx, false, false, cx);
                                            }
                                        }))
                                        .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                            cx.stop_propagation();
                                            this.focus_handle.focus(window, cx);
                                            if !this.tab().selected.contains(&display_idx) {
                                                this.select_display_index(display_idx, false, false, cx);
                                            }
                                            this.open_context_menu(ev.position, Some(display_idx), cx);
                                        }))
                                        .child(
                                            div()
                                                .size(px(icon_px))
                                                .relative()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(icon_el)
                                                .children(emblem.map(|emb| {
                                                    div()
                                                        .absolute()
                                                        .right(px(-2.0))
                                                        .top(px(-2.0))
                                                        .size(px(18.0))
                                                        .rounded_full()
                                                        .bg(badge_bg)
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .child(render_symbolic_icon(emb, 11.0, fg))
                                                }))
                                                .when(in_clipboard, |icon_wrap| {
                                                    icon_wrap.child(
                                                        div()
                                                            .absolute()
                                                            .left(px(-4.0))
                                                            .bottom(px(-2.0))
                                                            .px(px(5.0))
                                                            .py(px(1.5))
                                                            .rounded(px(5.0))
                                                            .bg(rgb(if is_cut_item { 0x3b2c2a } else { accent }))
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap(px(3.0))
                                                            .child(render_symbolic_icon(
                                                                if is_cut_item {
                                                                    "edit-cut-symbolic"
                                                                } else {
                                                                    "edit-copy-symbolic"
                                                                },
                                                                9.5,
                                                                if is_cut_item { fg } else { accent_fg },
                                                            ))
                                                            .child(
                                                                div()
                                                                    .text_size(px(9.5))
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(rgb(if is_cut_item {
                                                                        fg
                                                                    } else {
                                                                        accent_fg
                                                                    }))
                                                                    .child(if is_cut_item { "Cut" } else { "Copied" }),
                                                            ),
                                                    )
                                                })
                                                .when_some(git_sum, |icon_wrap, gs| {
                                                    let ahead = gs.ahead;
                                                    let behind = gs.behind;
                                                    let dirty = gs.dirty_total();
                                                    let git_ahead_green = 0x8ff0a4u32;
                                                    let git_behind_pink = 0xff8fa3u32;
                                                    let git_dirty_amber = 0xe5a50au32;
                                                    icon_wrap.when(ahead > 0 || behind > 0 || dirty > 0, |iw| {
                                                        iw.child(
                                                            div()
                                                                .absolute()
                                                                .right(px(-3.0))
                                                                .bottom(px(-2.0))
                                                                .px(px(4.5))
                                                                .py(px(1.0))
                                                                .rounded(px(4.0))
                                                                .bg(rgba(0x1014189e))
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap(px(4.0))
                                                                .text_size(px(10.0))
                                                                .font_weight(gpui::FontWeight::BOLD)
                                                                .when(ahead > 0, |row| {
                                                                    row.child(
                                                                        div()
                                                                            .text_color(rgb(git_ahead_green))
                                                                            .child(format!("+{ahead}")),
                                                                    )
                                                                })
                                                                .when(behind > 0, |row| {
                                                                    row.child(
                                                                        div()
                                                                            .text_color(rgb(git_behind_pink))
                                                                            .child(format!("-{behind}")),
                                                                    )
                                                                })
                                                                .when(dirty > 0, |row| {
                                                                    row.child(
                                                                        div()
                                                                            .text_color(rgb(git_dirty_amber))
                                                                            .child(format!("•{dirty}")),
                                                                    )
                                                                }),
                                                        )
                                                    })
                                                })
                                                .when_some(file_git_ch, |icon_wrap, ch| {
                                                    let badge_c = if ch.is_staged() {
                                                        0x57e389u32
                                                    } else if ch.is_untracked() {
                                                        accent
                                                    } else {
                                                        0xe5a50au32
                                                    };
                                                    icon_wrap.child(
                                                        div()
                                                            .absolute()
                                                            .right(px(-3.0))
                                                            .bottom(px(-2.0))
                                                            .px(px(4.5))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(rgb(0x1f2529))
                                                            .text_size(px(9.5))
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .text_color(rgb(badge_c))
                                                            .child(ch.badge_char().to_string()),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .max_h(px(40.0))
                                                .overflow_hidden()
                                                .text_center()
                                                .text_size(px(12.0))
                                                .line_height(px(13.5))
                                                .text_color(rgb(fg))
                                                .child(SharedString::from(name_str.as_str())),
                                        ),
                                );
                            }

                            while cells.len() < cols {
                                let spacer_idx = row_idx * cols + cells.len();
                                cells.push(div().id(("grid-spacer", spacer_idx)).flex_1().h(px(cell_h)));
                            }

                            out.push(
                                div()
                                    .id(("grid-row", row_idx))
                                    .w_full()
                                    .h(row_h)
                                    .flex()
                                    .flex_row()
                                    .items_start()
                                    .gap(px(4.0))
                                    .children(cells),
                            );
                        }
                        out
                    }),
                )
                .track_scroll(&scroll_handle)
                .size_full(),
            )
            // Soft borderless marquee rectangle
            .children(drag_rect.map(|(rx, ry, rw, rh)| {
                div()
                    .absolute()
                    .left(rx - grid_origin.x)
                    .top(ry - grid_origin.y)
                    .w(rw)
                    .h(rh)
                    .rounded(px(6.0))
                    .bg(rgba((accent << 8) | 0x26))
            }))
    }

    fn update_marquee_selection(&mut self, cx: &mut Context<Self>) {
        let Some(ref ds) = self.drag_select else {
            return;
        };
        let Some(bounds) = self.last_grid_bounds.get() else {
            return;
        };
        let (cell_w, cell_h) = self.prefs.grid_zoom.cell_size();
        let row_h = f32::from(row_height_for(self.prefs.grid_zoom));
        let cols = viewport_cols(bounds.size.width, cell_w);
        let col_slot_w = ((f32::from(bounds.size.width) - 24.0).max(cell_w)) / (cols as f32);
        let count = self.tab().visible_count();

        let min_x = f32::from(ds.origin.x.min(ds.current.x) - bounds.origin.x) - 12.0;
        let max_x = f32::from(ds.origin.x.max(ds.current.x) - bounds.origin.x) - 12.0;
        let scroll_y = f32::from(-self.tab().scroll_handle.0.borrow().base_handle.offset().y);
        let min_y = f32::from(ds.origin.y.min(ds.current.y) - bounds.origin.y) - 6.0 + scroll_y;
        let max_y = f32::from(ds.origin.y.max(ds.current.y) - bounds.origin.y) - 6.0 + scroll_y;

        if (max_x - min_x) < 6.0 && (max_y - min_y) < 6.0 {
            return;
        }

        let mut next_selected = std::collections::HashSet::new();
        for idx in 0..count {
            let r = (idx / cols) as f32;
            let c = (idx % cols) as f32;
            let cx0 = c * col_slot_w;
            let cy0 = r * row_h;
            let cx1 = cx0 + col_slot_w;
            let cy1 = cy0 + cell_h;
            if cx1 >= min_x && cx0 <= max_x && cy1 >= min_y && cy0 <= max_y {
                next_selected.insert(idx);
            }
        }
        // Smooth edge auto-scroll when dragging marquee near top/bottom edge
        let top_edge = bounds.origin.y + px(36.0);
        let bottom_edge = bounds.origin.y + bounds.size.height - px(36.0);
        let delta_y = if ds.current.y < top_edge {
            -24.0f32
        } else if ds.current.y > bottom_edge {
            24.0f32
        } else {
            0.0f32
        };
        if delta_y != 0.0 {
            let cur_offset = self.tab().scroll_handle.0.borrow().base_handle.offset();
            let next_y = (f32::from(cur_offset.y) - delta_y).min(0.0);
            self.tab()
                .scroll_handle
                .0
                .borrow()
                .base_handle
                .set_offset(gpui::point(cur_offset.x, px(next_y)));
        }
        let tab = self.tab_mut();
        if tab.selected != next_selected {
            tab.selected = next_selected;
            cx.notify();
        }
    }

    fn render_list_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let fg = self.theme.window_fg;
        let muted = self.theme.muted_fg;
        let accent = self.theme.accent;
        let accent_fg = self.theme.accent_fg;
        let sel_bg = rgba((fg << 8) | 0x1b);
        let hover_bg = rgba((fg << 8) | 0x0c);
        let drop_bg = rgba((accent << 8) | 0x26);
        let sort = self.prefs.sort;
        let folder_color = self.effective_folder_color();
        let chip_bg = self.theme.card_bg;

        let count = self.tab().visible_count();
        let scroll_handle = self.tab().scroll_handle.clone();

        let sort_marker = |col: SortColumn| -> &'static str {
            if sort.column == col {
                if sort.ascending { " ↑" } else { " ↓" }
            } else {
                ""
            }
        };

        div()
            .id("list-container")
            .flex_1()
            .min_h_0()
            .size_full()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                this.focus_handle.focus(window, cx);
                this.active_popover = None;
                if !ev.modifiers.control && !ev.modifiers.shift {
                    this.tab_mut().selected.clear();
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_context_menu(ev.position, None, cx);
            }))
            .child(
                div()
                    .w_full()
                    .h(px(32.0))
                    .px(px(16.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(muted))
                    .child(
                        div()
                            .id("col-name")
                            .flex_1()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.set_sort(SortColumn::Name, cx)))
                            .child(format!("Name{}", sort_marker(SortColumn::Name))),
                    )
                    .child(
                        div()
                            .id("col-size")
                            .w(px(100.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.set_sort(SortColumn::Size, cx)))
                            .child(format!("Size{}", sort_marker(SortColumn::Size))),
                    )
                    .child(
                        div()
                            .id("col-type")
                            .w(px(130.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.set_sort(SortColumn::Type, cx)))
                            .child(format!("Type{}", sort_marker(SortColumn::Type))),
                    )
                    .child(
                        div()
                            .id("col-mod")
                            .w(px(160.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.set_sort(SortColumn::Modified, cx)))
                            .child(format!("Modified{}", sort_marker(SortColumn::Modified))),
                    ),
            )
            .child(
                uniform_list(
                    "list-rows",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                        let mut out = Vec::with_capacity(range.len());
                        let tab = &this.tabs[this.active_tab];
                        let parent_dir = tab.snapshot.dir.as_ref();
                        let selected_drag_paths: Option<Arc<[PathBuf]>> =
                            (!tab.selected.is_empty()).then(|| this.selected_paths_arc());
                        let clip_set: HashSet<&PathBuf> = this.clipboard.paths.iter().collect();
                        let clip_is_cut = this.clipboard.is_cut;
                        let icon_idx = this.icon_index.read();

                        for display_idx in range {
                            let Some(entry) = tab.entry_at_display(display_idx) else {
                                continue;
                            };
                            let is_selected = tab.selected.contains(&display_idx);
                            let entry_path = entry.resolve_path(parent_dir);
                            let in_clipboard = clip_set.contains(&entry_path);
                            let is_cut_item = in_clipboard && clip_is_cut;
                            let is_copied_item = in_clipboard && !clip_is_cut;
                            let is_drop_dir = entry.is_dir() && !entry.is_locked();
                            let is_git = entry.is_git_repo();
                            let git_sum = is_git
                                .then(|| this.git_summaries.get(&entry_path))
                                .flatten()
                                .cloned();
                            let file_git_ch = (!entry.is_dir())
                                .then(|| this.active_git_changes.get(&entry_path))
                                .flatten()
                                .cloned();

                            let icon_el = if entry.is_dir() {
                                let kind = IconIndex::folder_kind_for(
                                    entry,
                                    parent_dir,
                                    &this.user_dirs,
                                );
                                let asset_key = folder_asset_path(kind, folder_color);
                                img(SharedString::from(asset_key.as_str()))
                                    .size(px(22.0))
                                    .object_fit(gpui::ObjectFit::Contain)
                                    .into_any_element()
                            } else if let Some(p) =
                                icon_idx.resolve_entry_icon(entry, parent_dir, &this.user_dirs)
                            {
                                img(p.clone())
                                    .size(px(22.0))
                                    .object_fit(gpui::ObjectFit::Contain)
                                    .into_any_element()
                            } else {
                                render_symbolic_icon("folder-symbolic", 18.0, fg)
                            };
                            let size_str = if entry.is_dir() {
                                "—".to_string()
                            } else {
                                format_bytes(entry.size).to_string()
                            };
                            let date_str = format_timestamp(entry.modified_secs);
                            let emblem = entry_emblem(entry);

                            let drag_paths: Arc<[PathBuf]> = if is_selected
                                && let Some(ref sp) = selected_drag_paths
                            {
                                sp.clone()
                            } else {
                                Arc::from([entry_path.clone()])
                            };
                            let drag_label: SharedString = if drag_paths.len() > 1 {
                                format!("{} items", drag_paths.len()).into()
                            } else {
                                SharedString::from(entry.name.as_str())
                            };
                            let drag_count = drag_paths.len();
                            let drag_icon: Option<SharedString> = if entry.is_dir() {
                                let kind = IconIndex::folder_kind_for(
                                    entry,
                                    parent_dir,
                                    &this.user_dirs,
                                );
                                Some(SharedString::from(folder_asset_path(kind, folder_color).as_str()))
                            } else {
                                None
                            };
                            let drop_target_dir = entry_path.clone();

                            out.push(
                                div()
                                    .id(("list-row", display_idx))
                                    .w_full()
                                    .h(px(36.0))
                                    .px(px(16.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .when(is_selected, |r| r.bg(sel_bg))
                                    .when(!is_selected, |r| r.hover(|s| s.bg(hover_bg)))
                                    .when(is_copied_item, |r| {
                                        r.border(px(1.0)).border_color(rgba((accent << 8) | 0x80))
                                    })
                                    .when(is_cut_item, |r| r.opacity(0.46))
                                    .when(entry.is_hidden() && !is_cut_item, |r| r.opacity(0.62))
                                    .on_drag(
                                        DraggedEntries {
                                            paths: drag_paths,
                                            label: drag_label,
                                            count: drag_count,
                                            icon_asset: drag_icon,
                                        },
                                        move |dragged, _, _, cx| {
                                            cx.new(|_| DragChip {
                                                label: dragged.label.clone(),
                                                count: dragged.count,
                                                icon_asset: dragged.icon_asset.clone(),
                                                bg: chip_bg,
                                                fg,
                                                accent,
                                                accent_fg,
                                            })
                                        },
                                    )
                                    .when(is_drop_dir, |r| {
                                        let td2 = drop_target_dir.clone();
                                        r.drag_over::<DraggedEntries>(move |s, _, _, _| s.bg(drop_bg))
                                            .on_drop(cx.listener(
                                                move |this, dragged: &DraggedEntries, _, cx| {
                                                    this.handle_drop_paths(
                                                        dragged.paths.to_vec(),
                                                        drop_target_dir.clone(),
                                                        false,
                                                        cx,
                                                    );
                                                },
                                            ))
                                            .on_drop(cx.listener(
                                                move |this, ext: &ExternalPaths, _, cx| {
                                                    this.handle_drop_paths(
                                                        ext.paths().to_vec(),
                                                        td2.clone(),
                                                        true,
                                                        cx,
                                                    );
                                                },
                                            ))
                                    })
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.drag_select = None;
                                        this.focus_handle.focus(window, cx);
                                        this.active_popover = None;
                                        if ev.click_count >= 2 {
                                            this.pending_click_narrow = None;
                                            this.open_entry_at(display_idx, window, cx);
                                        } else if !ev.modifiers.control
                                            && !ev.modifiers.shift
                                            && this.tab().selected.len() > 1
                                            && this.tab().selected.contains(&display_idx)
                                        {
                                            this.pending_click_narrow = Some(display_idx);
                                        } else {
                                            this.pending_click_narrow = None;
                                            this.select_display_index(
                                                display_idx,
                                                ev.modifiers.control,
                                                ev.modifiers.shift,
                                                cx,
                                            );
                                        }
                                    }))
                                    .on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                        if this.pending_click_narrow.take() == Some(display_idx) {
                                            this.select_display_index(display_idx, false, false, cx);
                                        }
                                    }))
                                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.focus_handle.focus(window, cx);
                                        if !this.tab().selected.contains(&display_idx) {
                                            this.select_display_index(display_idx, false, false, cx);
                                        }
                                        this.open_context_menu(ev.position, Some(display_idx), cx);
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .pr(px(12.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(icon_el)
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .text_size(px(13.0))
                                                    .text_color(rgb(fg))
                                                    .child(SharedString::from(entry.name.as_str())),
                                            )
                                            .when(in_clipboard, |el| {
                                                el.child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.5))
                                                        .rounded(px(4.0))
                                                        .bg(rgba((if is_cut_item { fg } else { accent } << 8) | 0x24))
                                                        .text_size(px(10.5))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(rgb(if is_cut_item { fg } else { accent }))
                                                        .child(if is_cut_item { "Cut" } else { "Copied" }),
                                                )
                                            })
                                            .when_some(file_git_ch, |el, ch| {
                                                let badge_c = if ch.is_staged() {
                                                    0x57e389u32
                                                } else if ch.is_untracked() {
                                                    accent
                                                } else {
                                                    0xe5a50au32
                                                };
                                                el.child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.5))
                                                        .rounded(px(4.0))
                                                        .bg(rgba((badge_c << 8) | 0x22))
                                                        .text_size(px(10.5))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(rgb(badge_c))
                                                        .child(ch.badge_char().to_string()),
                                                )
                                            })
                                            .when(is_git, |el| {
                                                let git_ahead_green = 0x8ff0a4u32;
                                                let git_behind_pink = 0xff8fa3u32;
                                                let git_dirty_amber = 0xe5a50au32;
                                                let branch_lbl = git_sum
                                                    .as_ref()
                                                    .map(|gs| gs.branch.to_string())
                                                    .unwrap_or_else(|| "git".to_string());
                                                let ahead = git_sum.as_ref().map_or(0, |gs| gs.ahead);
                                                let behind = git_sum.as_ref().map_or(0, |gs| gs.behind);
                                                let dirty = git_sum.as_ref().map_or(0, |gs| gs.dirty_total());
                                                el.child(
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.5))
                                                        .rounded(px(4.0))
                                                        .bg(rgba((accent << 8) | 0x18))
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(5.0))
                                                        .text_size(px(10.5))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .child(div().text_color(rgb(accent)).child(branch_lbl))
                                                        .when(ahead > 0, |row| {
                                                            row.child(
                                                                div()
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(rgb(git_ahead_green))
                                                                    .child(format!("+{ahead}")),
                                                            )
                                                        })
                                                        .when(behind > 0, |row| {
                                                            row.child(
                                                                div()
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(rgb(git_behind_pink))
                                                                    .child(format!("-{behind}")),
                                                            )
                                                        })
                                                        .when(dirty > 0, |row| {
                                                            row.child(
                                                                div()
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(rgb(git_dirty_amber))
                                                                    .child(format!("•{dirty}")),
                                                            )
                                                        }),
                                                )
                                            })
                                            .children(emblem.map(|e| render_symbolic_icon(e, 12.0, muted))),
                                    )
                                    .child(
                                        div()
                                            .w(px(100.0))
                                            .text_size(px(12.5))
                                            .text_color(rgb(muted))
                                            .child(size_str),
                                    )
                                    .child(
                                        div()
                                            .w(px(130.0))
                                            .text_size(px(12.5))
                                            .text_color(rgb(muted))
                                            .child(if is_git { "Git Repository" } else { entry.category.label() }),
                                    )
                                    .child(
                                        div()
                                            .w(px(160.0))
                                            .text_size(px(12.5))
                                            .text_color(rgb(muted))
                                            .child(date_str),
                                    ),
                            );
                        }
                        out
                    }),
                )
                .track_scroll(&scroll_handle)
                .flex_1()
                .size_full(),
            )
    }
}

fn entry_emblem(entry: &FileEntry) -> Option<&'static str> {
    if entry.is_locked() || entry.is_git_repo() {
        None
    } else if entry.is_readonly() {
        Some("changes-prevent-symbolic")
    } else if entry.is_symlink() {
        Some("emblem-symbolic-link-symbolic")
    } else if entry.is_starred() {
        Some("starred-symbolic")
    } else {
        None
    }
}

pub fn format_timestamp(secs: i64) -> String {
    if secs <= 0 {
        return "—".to_string();
    }
    DateTime::from_timestamp(secs, 0)
        .map(|utc| utc.with_timezone(&Local).format("%m/%d/%Y, %H:%M:%S").to_string())
        .unwrap_or_else(|| "—".to_string())
}
