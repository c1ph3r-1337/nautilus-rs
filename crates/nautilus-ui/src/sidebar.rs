use crate::state::{ActivePopover, DraggedEntries, Location};
use crate::window::{NautilusWindow, render_symbolic_icon};
use gpui::{Context, ExternalPaths, MouseButton, MouseDownEvent, SharedString, div, prelude::*, px, rgb, rgba};
use std::path::Path;

impl NautilusWindow {
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar_bg = rgb(self.theme.sidebar_bg);
        let fg = self.theme.sidebar_fg;
        let muted = self.theme.muted_fg;
        let accent = self.theme.accent;
        let active_bg = rgba((fg << 8) | 0x16);
        let hover_bg = rgba((fg << 8) | 0x0b);
        let drop_bg = rgba((accent << 8) | 0x26);
        let divider = rgba((fg << 8) | 0x14);

        let cur_loc = self.tab().location.clone();
        let home_loc = Location::Path(self.user_dirs.home.clone());
        let is_chooser = self.chooser.is_some();

        let mut places: Vec<(&'static str, &'static str, Location)> = vec![
            ("Home", "user-home-symbolic", home_loc),
            ("Recent", "document-open-recent-symbolic", Location::Recent),
            ("Starred", "starred-symbolic", Location::Starred),
            ("Network", "network-workgroup-symbolic", Location::Network),
        ];
        if !is_chooser {
            places.push(("Trash", "user-trash-symbolic", Location::Trash));
        }

        div()
            .id("nautilus-sidebar")
            .w(px(220.0))
            .h_full()
            .bg(sidebar_bg)
            .px(px(8.0))
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .overflow_y_scroll()
            // Top Places
            .children(places.into_iter().enumerate().map(|(i, (label, icon, loc))| {
                let is_active = cur_loc == loc;
                let loc_click = loc.clone();
                let loc_rclick = loc.clone();
                let path_opt = loc.as_path().cloned();
                let drop_dir = path_opt.clone();
                let drop_dir_ext = path_opt.clone();

                div()
                    .id(("place", i))
                    .w_full()
                    .h(px(36.0))
                    .px(px(12.0))
                    .rounded(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .cursor_pointer()
                    .when(is_active, |b| b.bg(active_bg))
                    .when(!is_active, |b| b.hover(|s| s.bg(hover_bg)))
                    .when_some(drop_dir, |b, dp| {
                        b.drag_over::<DraggedEntries>(move |s, _, _, _| s.bg(drop_bg))
                            .on_drop(cx.listener(move |this, dragged: &DraggedEntries, _, cx| {
                                this.handle_drop_paths(dragged.paths.to_vec(), dp.clone(), false, cx);
                            }))
                    })
                    .when_some(drop_dir_ext, |b, dp| {
                        b.on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
                            this.handle_drop_paths(ext.paths().to_vec(), dp.clone(), true, cx);
                        }))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate_to(loc_click.clone(), cx);
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.active_popover = Some(ActivePopover::SidebarMenu {
                            position: ev.position,
                            path: path_opt.clone(),
                            location: loc_rclick.clone(),
                            is_bookmark: false,
                        });
                        cx.notify();
                    }))
                    .child(render_symbolic_icon(icon, 16.0, fg))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(if is_active {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(rgb(fg))
                            .child(label),
                    )
            }))
            // Subtle Libadwaita section divider
            .child(div().my(px(6.0)).mx(px(8.0)).h(px(1.0)).bg(divider))
            // Bookmarks
            .children(self.bookmarks.iter().enumerate().map(|(i, bm)| {
                let bm_loc = Location::Path(bm.path.clone());
                let is_active = cur_loc == bm_loc;
                let icon_name = bookmark_icon_name(&bm.path, &self.user_dirs);
                let bm_path = bm.path.clone();
                let bm_path_rclick = bm.path.clone();
                let bm_path_drop = bm.path.clone();
                let bm_path_ext = bm.path.clone();

                div()
                    .id(("bookmark", i))
                    .w_full()
                    .h(px(36.0))
                    .px(px(12.0))
                    .rounded(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .when(is_active, |b| b.bg(active_bg))
                    .when(!is_active, |b| b.hover(|s| s.bg(hover_bg)))
                    .drag_over::<DraggedEntries>(move |s, _, _, _| s.bg(drop_bg))
                    .on_drop(cx.listener(move |this, dragged: &DraggedEntries, _, cx| {
                        this.handle_drop_paths(dragged.paths.to_vec(), bm_path_drop.clone(), false, cx);
                    }))
                    .on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
                        this.handle_drop_paths(ext.paths().to_vec(), bm_path_ext.clone(), true, cx);
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate_to(Location::Path(bm_path.clone()), cx);
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.active_popover = Some(ActivePopover::SidebarMenu {
                            position: ev.position,
                            path: Some(bm_path_rclick.clone()),
                            location: Location::Path(bm_path_rclick.clone()),
                            is_bookmark: bm_path_rclick != Path::new("/"),
                        });
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .min_w_0()
                            .child(render_symbolic_icon(icon_name, 16.0, fg))
                            .child(
                                div()
                                    .overflow_hidden()
                                    .text_size(px(13.5))
                                    .text_color(rgb(fg))
                                    .child(SharedString::from(bm.label.as_str())),
                            ),
                    )
            }))
            // Subtle divider before Volumes
            .when(!self.volumes.is_empty(), |el| {
                el.child(div().my(px(6.0)).mx(px(8.0)).h(px(1.0)).bg(divider))
            })
            // Volumes
            .children(self.volumes.iter().enumerate().map(|(i, vol)| {
                let is_active = vol
                    .mount_point
                    .as_ref()
                    .is_some_and(|mp| matches!(&cur_loc, Location::Path(p) if p == mp));
                let vol_click = vol.clone();
                let vol_rclick_mp = vol.mount_point.clone();
                let vol_drop_mp = vol.mount_point.clone();
                let vol_drop_ext = vol.mount_point.clone();
                let vol_eject = vol.clone();
                let show_eject = vol.is_mounted && (vol.is_ejectable || !vol.is_internal);

                div()
                    .id(("volume", i))
                    .w_full()
                    .h(px(36.0))
                    .px(px(12.0))
                    .rounded(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .when(is_active, |b| b.bg(active_bg))
                    .when(!is_active, |b| b.hover(|s| s.bg(hover_bg)))
                    .when_some(vol_drop_mp, |b, mp| {
                        b.drag_over::<DraggedEntries>(move |s, _, _, _| s.bg(drop_bg))
                            .on_drop(cx.listener(move |this, dragged: &DraggedEntries, _, cx| {
                                this.handle_drop_paths(dragged.paths.to_vec(), mp.clone(), false, cx);
                            }))
                    })
                    .when_some(vol_drop_ext, |b, mp| {
                        b.on_drop(cx.listener(move |this, ext: &ExternalPaths, _, cx| {
                            this.handle_drop_paths(ext.paths().to_vec(), mp.clone(), true, cx);
                        }))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.activate_volume(vol_click.clone(), cx);
                    }))
                    .when_some(vol_rclick_mp, |row, mp| {
                        row.on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.active_popover = Some(ActivePopover::SidebarMenu {
                                position: ev.position,
                                path: Some(mp.clone()),
                                location: Location::Path(mp.clone()),
                                is_bookmark: false,
                            });
                            cx.notify();
                        }))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(render_symbolic_icon("drive-harddisk-symbolic", 16.0, fg))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_size(px(13.5))
                                    .text_color(rgb(fg))
                                    .child(SharedString::from(vol.label.as_str())),
                            ),
                    )
                    .when(show_eject, |row| {
                        row.child(
                            div()
                                .id(("eject", i))
                                .size(px(22.0))
                                .rounded(px(5.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(hover_bg))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.unmount_or_eject_volume(vol_eject.clone(), cx);
                                }))
                                .child(render_symbolic_icon("media-eject-symbolic", 13.0, muted)),
                        )
                    })
            }))
    }
}

fn bookmark_icon_name(path: &Path, user_dirs: &nautilus_xdg::UserDirs) -> &'static str {
    if path == Path::new("/") {
        "folder-symbolic"
    } else if user_dirs.downloads.as_deref() == Some(path) {
        "folder-download-symbolic"
    } else if user_dirs.pictures.as_deref() == Some(path) {
        "folder-pictures-symbolic"
    } else if user_dirs.documents.as_deref() == Some(path) {
        "folder-documents-symbolic"
    } else if user_dirs.music.as_deref() == Some(path) {
        "folder-music-symbolic"
    } else if user_dirs.videos.as_deref() == Some(path) {
        "folder-videos-symbolic"
    } else {
        "folder-symbolic"
    }
}
