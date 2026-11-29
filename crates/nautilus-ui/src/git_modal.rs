use crate::state::{ActiveModal, GitManagerState, GitModalTab};
use crate::window::{NautilusWindow, render_symbolic_icon};
use gpui::{
    AnyElement, Context, CursorStyle, MouseButton, SharedString, Window, div, prelude::*, px,
    rgb, rgba,
};
use nautilus_core::format_bytes;

impl NautilusWindow {
    pub fn render_git_manager_modal(
        &self,
        gm: &GitManagerState,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dialog_bg = rgb(self.theme.sidebar_bg);
        let box_bg = rgb(self.theme.card_bg);
        let input_bg = rgb(self.theme.window_bg);
        let fg = self.theme.window_fg;
        let muted = self.theme.muted_fg;
        let accent = self.theme.accent;
        let accent_fg = self.theme.accent_fg;
        let destructive = self.theme.destructive;
        let warn_amber = 0xe5a50au32;
        let ok_green = 0x57e389u32;
        let git_ahead_green = 0x8ff0a4u32;
        let git_behind_pink = 0xff8fa3u32;
        let hover = rgba((fg << 8) | 0x10);

        let d = &gm.dashboard;
        let sum = &d.summary;
        let repo_dir = gm.repo_dir.clone();
        let repo_name = d
            .repo_root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Repository".to_string());

        let sync_badge = if sum.ahead > 0 && sum.behind > 0 {
            format!("+{} ahead · -{} behind", sum.ahead, sum.behind)
        } else if sum.ahead > 0 {
            format!("+{} commit(s) ahead", sum.ahead)
        } else if !sum.has_upstream && sum.has_commits {
            "Not pushed (no upstream)".to_string()
        } else if sum.behind > 0 {
            format!("-{} commit(s) behind", sum.behind)
        } else if !sum.has_commits {
            "Empty repository".to_string()
        } else {
            "Synced with remote".to_string()
        };
        let sync_tint = if sum.behind > 0 {
            git_behind_pink
        } else if sum.ahead > 0 || sum.is_unpushed() {
            git_ahead_green
        } else {
            accent
        };
        let needs_push = sum.is_unpushed();

        let action_pill = |id: &'static str, lbl: &'static str, primary: bool, busy: bool| {
            div()
                .id(id)
                .h(px(30.0))
                .px(px(11.0))
                .rounded(px(7.0))
                .bg(if primary { rgb(accent) } else { rgba((fg << 8) | 0x10) })
                .when(busy, |b| b.opacity(0.55))
                .when(!busy, |b| b.cursor_pointer().hover(|s| s.opacity(0.86)))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(if primary { accent_fg } else { fg }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(lbl)
        };

        let busy = gm.busy;
        let r_fetch = repo_dir.clone();
        let r_pull = repo_dir.clone();
        let r_push = repo_dir.clone();
        let r_sync = repo_dir.clone();
        let r_term = repo_dir.clone();

        let body_content: AnyElement = match gm.active_tab {
            GitModalTab::Changes => {
                let r_commit = repo_dir.clone();
                let r_commit_push = repo_dir.clone();
                let r_stage_all = repo_dir.clone();
                let r_unstage_all = repo_dir.clone();

                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    // Commit input row
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(36.0))
                                    .px(px(12.0))
                                    .rounded(px(9.0))
                                    .bg(input_bg)
                                    .flex()
                                    .items_center()
                                    .child(self.git_commit_input.clone()),
                            )
                            .child(
                                action_pill("gm-commit", "Commit", false, busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.git_action_commit(r_commit.clone(), false, cx);
                                        }
                                    }),
                                ),
                            )
                            .child(
                                action_pill("gm-commit-push", "Commit & Push", true, busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.git_action_commit(r_commit_push.clone(), true, cx);
                                        }
                                    }),
                                ),
                            ),
                    )
                    // Stage All / Unstage All toolbar
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(muted))
                                    .child(format!(
                                        "{} staged · {} modified · {} untracked",
                                        sum.staged, sum.modified, sum.untracked
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(
                                        action_pill("gm-stage-all", "Stage All", false, busy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !busy {
                                                    this.git_action_stage_all(r_stage_all.clone(), cx);
                                                }
                                            })),
                                    )
                                    .child(
                                        action_pill("gm-unstage-all", "Unstage All", false, busy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !busy {
                                                    this.git_action_unstage_all(
                                                        r_unstage_all.clone(),
                                                        cx,
                                                    );
                                                }
                                            })),
                                    ),
                            ),
                    )
                    // File list + Diff split
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_row()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("gm-changes-scroll")
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .rounded(px(10.0))
                                    .bg(box_bg)
                                    .p(px(8.0))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .when(d.changes.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .p(px(16.0))
                                                .text_size(px(13.0))
                                                .text_color(rgb(muted))
                                                .child("Working tree clean — nothing to commit."),
                                        )
                                    })
                                    .children(d.changes.iter().enumerate().map(|(idx, ch)| {
                                        let staged = ch.is_staged();
                                        let untracked = ch.is_untracked();
                                        let badge_c = if staged {
                                            ok_green
                                        } else if untracked {
                                            accent
                                        } else {
                                            warn_amber
                                        };
                                        let rel1 = ch.path.clone();
                                        let rel2 = ch.path.clone();
                                        let rel3 = ch.path.clone();
                                        let rd1 = repo_dir.clone();
                                        let rd2 = repo_dir.clone();
                                        let rd3 = repo_dir.clone();

                                        div()
                                            .w_full()
                                            .px(px(8.0))
                                            .py(px(6.0))
                                            .rounded(px(7.0))
                                            .hover(|s| s.bg(hover))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .w(px(18.0))
                                                            .text_center()
                                                            .text_size(px(11.5))
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .text_color(rgb(badge_c))
                                                            .child(ch.badge_char().to_string()),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .text_size(px(12.5))
                                                            .text_color(rgb(fg))
                                                            .child(ch.path.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(
                                                        div()
                                                            .id(("gm-diff", idx))
                                                            .px(px(7.0))
                                                            .py(px(3.0))
                                                            .rounded(px(5.0))
                                                            .bg(rgba((fg << 8) | 0x0e))
                                                            .text_size(px(11.0))
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(hover))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                this.git_load_file_diff(
                                                                    rd1.clone(),
                                                                    rel1.clone(),
                                                                    staged,
                                                                    cx,
                                                                );
                                                            }))
                                                            .child("Diff"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(("gm-stg", idx))
                                                            .px(px(7.0))
                                                            .py(px(3.0))
                                                            .rounded(px(5.0))
                                                            .bg(rgba((accent << 8) | 0x22))
                                                            .text_size(px(11.0))
                                                            .text_color(rgb(accent))
                                                            .cursor_pointer()
                                                            .hover(|s| s.opacity(0.85))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                if staged {
                                                                    this.git_action_unstage(
                                                                        rd2.clone(),
                                                                        rel2.clone(),
                                                                        cx,
                                                                    );
                                                                } else {
                                                                    this.git_action_stage(
                                                                        rd2.clone(),
                                                                        rel2.clone(),
                                                                        cx,
                                                                    );
                                                                }
                                                            }))
                                                            .child(if staged { "Unstage" } else { "Stage" }),
                                                    )
                                                    .when(!staged, |row| {
                                                        row.child(
                                                            div()
                                                                .id(("gm-disc", idx))
                                                                .px(px(7.0))
                                                                .py(px(3.0))
                                                                .rounded(px(5.0))
                                                                .bg(rgba((destructive << 8) | 0x22))
                                                                .text_size(px(11.0))
                                                                .text_color(rgb(destructive))
                                                                .cursor_pointer()
                                                                .hover(|s| s.opacity(0.85))
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.git_action_discard(
                                                                            rd3.clone(),
                                                                            rel3.clone(),
                                                                            untracked,
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child("Discard"),
                                                        )
                                                    }),
                                            )
                                    })),
                            )
                            .when_some(gm.selected_diff.as_ref(), |row, diff_text| {
                                row.child(render_diff_pane(
                                    gm.selected_diff_title.as_deref().unwrap_or("Diff"),
                                    diff_text,
                                    input_bg,
                                    fg,
                                    muted,
                                    accent,
                                    ok_green,
                                    destructive,
                                    cx,
                                ))
                            }),
                    )
                    .into_any_element()
            }

            GitModalTab::History => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(
                    div()
                        .id("gm-history-scroll")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .rounded(px(10.0))
                        .bg(box_bg)
                        .p(px(8.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .when(d.commits.is_empty(), |el| {
                            el.child(
                                div()
                                    .p(px(16.0))
                                    .text_size(px(13.0))
                                    .text_color(rgb(muted))
                                    .child("No commits yet."),
                            )
                        })
                        .children(d.commits.iter().enumerate().map(|(idx, c)| {
                            let sha_show = c.hash.to_string();
                            let sha_rev = c.hash.to_string();
                            let rd_show = repo_dir.clone();
                            let rd_rev = repo_dir.clone();

                            div()
                                .w_full()
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(8.0))
                                .hover(|s| s.bg(hover))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.5))
                                                        .rounded(px(4.0))
                                                        .bg(rgba((accent << 8) | 0x22))
                                                        .text_size(px(11.0))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(rgb(accent))
                                                        .child(SharedString::from(c.short_hash.as_str())),
                                                )
                                                .when(c.is_unpushed, |row| {
                                                    row.child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.5))
                                                            .rounded(px(4.0))
                                                            .bg(rgba((warn_amber << 8) | 0x26))
                                                            .text_size(px(10.0))
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .text_color(rgb(warn_amber))
                                                            .child("Unpushed"),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .text_size(px(12.5))
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(rgb(fg))
                                                        .child(c.subject.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(rgb(muted))
                                                .child(if c.refs.is_empty() {
                                                    format!("{} · {}", c.author, c.relative_time)
                                                } else {
                                                    format!(
                                                        "{} · {} · [{}]",
                                                        c.author, c.relative_time, c.refs
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .id(("gm-hist-show", idx))
                                                .px(px(8.0))
                                                .py(px(4.0))
                                                .rounded(px(5.0))
                                                .bg(rgba((fg << 8) | 0x10))
                                                .text_size(px(11.0))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(hover))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.git_load_commit_show(
                                                        rd_show.clone(),
                                                        sha_show.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child("Inspect"),
                                        )
                                        .child(
                                            div()
                                                .id(("gm-hist-rev", idx))
                                                .px(px(8.0))
                                                .py(px(4.0))
                                                .rounded(px(5.0))
                                                .bg(rgba((destructive << 8) | 0x1e))
                                                .text_size(px(11.0))
                                                .text_color(rgb(destructive))
                                                .cursor_pointer()
                                                .hover(|s| s.opacity(0.85))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.git_action_revert_commit(
                                                        rd_rev.clone(),
                                                        sha_rev.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child("Revert"),
                                        ),
                                )
                        })),
                )
                .when_some(gm.selected_diff.as_ref(), |row, diff_text| {
                    row.child(render_diff_pane(
                        gm.selected_diff_title.as_deref().unwrap_or("Commit"),
                        diff_text,
                        input_bg,
                        fg,
                        muted,
                        accent,
                        ok_green,
                        destructive,
                        cx,
                    ))
                })
                .into_any_element(),

            GitModalTab::Branches => {
                let r_br = repo_dir.clone();
                let r_tag = repo_dir.clone();
                let r_rem = repo_dir.clone();

                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(36.0))
                                    .px(px(12.0))
                                    .rounded(px(9.0))
                                    .bg(input_bg)
                                    .flex()
                                    .items_center()
                                    .child(self.git_branch_input.clone()),
                            )
                            .child(
                                action_pill("gm-new-br", "New Branch", true, busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.git_action_create_branch(r_br.clone(), cx);
                                        }
                                    }),
                                ),
                            )
                            .child(
                                action_pill("gm-new-tag", "Create Tag", false, busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.git_action_create_tag(r_tag.clone(), cx);
                                        }
                                    }),
                                ),
                            )
                            .child(
                                action_pill("gm-set-rem", "Set Origin", false, busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.git_action_set_remote(r_rem.clone(), cx);
                                        }
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(8.0))
                            .bg(box_bg)
                            .text_size(px(12.0))
                            .text_color(rgb(muted))
                            .child(format!(
                                "Origin URL: {}",
                                d.info.remote_url.as_deref().unwrap_or("Not configured")
                            )),
                    )
                    .child(
                        div()
                            .id("gm-br-scroll")
                            .flex_1()
                            .min_h_0()
                            .rounded(px(10.0))
                            .bg(box_bg)
                            .p(px(10.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(muted))
                                    .child("Local Branches"),
                            )
                            .children(d.info.local_branches.iter().enumerate().map(|(i, b)| {
                                let is_cur = b.as_str() == sum.branch.as_str();
                                let b_chk = b.to_string();
                                let b_mrg = b.to_string();
                                let b_del = b.to_string();
                                let rd1 = repo_dir.clone();
                                let rd2 = repo_dir.clone();
                                let rd3 = repo_dir.clone();

                                div()
                                    .w_full()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(if is_cur {
                                        rgba((accent << 8) | 0x1a)
                                    } else {
                                        rgba((fg << 8) | 0x05)
                                    })
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(if is_cur {
                                                gpui::FontWeight::BOLD
                                            } else {
                                                gpui::FontWeight::NORMAL
                                            })
                                            .text_color(rgb(if is_cur { accent } else { fg }))
                                            .child(if is_cur {
                                                format!("✓ {} (current)", b)
                                            } else {
                                                b.to_string()
                                            }),
                                    )
                                    .when(!is_cur, |row| {
                                        row.child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .id(("gm-br-co", i))
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(px(5.0))
                                                        .bg(rgba((accent << 8) | 0x20))
                                                        .text_size(px(11.0))
                                                        .text_color(rgb(accent))
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.git_action_checkout(
                                                                rd1.clone(),
                                                                b_chk.clone(),
                                                                cx,
                                                            );
                                                        }))
                                                        .child("Switch"),
                                                )
                                                .child(
                                                    div()
                                                        .id(("gm-br-mg", i))
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(px(5.0))
                                                        .bg(rgba((fg << 8) | 0x10))
                                                        .text_size(px(11.0))
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.git_action_merge_branch(
                                                                rd2.clone(),
                                                                b_mrg.clone(),
                                                                cx,
                                                            );
                                                        }))
                                                        .child("Merge"),
                                                )
                                                .child(
                                                    div()
                                                        .id(("gm-br-dl", i))
                                                        .px(px(8.0))
                                                        .py(px(3.0))
                                                        .rounded(px(5.0))
                                                        .bg(rgba((destructive << 8) | 0x20))
                                                        .text_size(px(11.0))
                                                        .text_color(rgb(destructive))
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.git_action_delete_branch(
                                                                rd3.clone(),
                                                                b_del.clone(),
                                                                cx,
                                                            );
                                                        }))
                                                        .child("Delete"),
                                                ),
                                        )
                                    })
                            }))
                            .when(!d.tags.is_empty(), |col| {
                                col.child(
                                    div()
                                        .pt(px(8.0))
                                        .text_size(px(12.0))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(rgb(muted))
                                        .child("Recent Tags"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .children(d.tags.iter().map(|t| {
                                            div()
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(6.0))
                                                .bg(rgba((fg << 8) | 0x0e))
                                                .text_size(px(11.5))
                                                .text_color(rgb(fg))
                                                .child(t.clone())
                                        })),
                                )
                            }),
                    )
                    .into_any_element()
            }

            GitModalTab::Backups => {
                let r_st = repo_dir.clone();
                let r_bun = repo_dir.clone();
                let r_arc = repo_dir.clone();
                let r_open_b = d.repo_root.clone();

                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    // Stash creator
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(36.0))
                                    .px(px(12.0))
                                    .rounded(px(9.0))
                                    .bg(input_bg)
                                    .flex()
                                    .items_center()
                                    .child(self.git_stash_input.clone()),
                            )
                            .child(
                                action_pill("gm-stash-push", "Stash Changes", false, busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.git_action_stash_push(r_st.clone(), cx);
                                        }
                                    }),
                                ),
                            ),
                    )
                    // Backup creator buttons
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                action_pill("gm-bun-create", "Create Git Bundle (.bundle)", true, busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.git_action_bundle_backup(r_bun.clone(), cx);
                                        }
                                    })),
                            )
                            .child(
                                action_pill("gm-arc-create", "Export Snapshot (.tar.gz)", false, busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !busy {
                                            this.git_action_archive_backup(r_arc.clone(), cx);
                                        }
                                    })),
                            )
                            .child(
                                action_pill("gm-open-bak", "Open Backups Folder", false, false)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.git_open_backup_folder(&r_open_b, cx);
                                    })),
                            ),
                    )
                    // Stashes + Backups list
                    .child(
                        div()
                            .id("gm-bak-scroll")
                            .flex_1()
                            .min_h_0()
                            .rounded(px(10.0))
                            .bg(box_bg)
                            .p(px(10.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(muted))
                                    .child(format!("Stashes ({})", d.stashes.len())),
                            )
                            .when(d.stashes.is_empty(), |c| {
                                c.child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(rgb(muted))
                                        .child("No stashes saved."),
                                )
                            })
                            .children(d.stashes.iter().enumerate().map(|(i, st)| {
                                let r1 = st.reference.clone();
                                let r2 = st.reference.clone();
                                let r3 = st.reference.clone();
                                let rd1 = repo_dir.clone();
                                let rd2 = repo_dir.clone();
                                let rd3 = repo_dir.clone();

                                div()
                                    .w_full()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(7.0))
                                    .bg(rgba((fg << 8) | 0x06))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.0))
                                            .text_color(rgb(fg))
                                            .child(format!("{}: {}", st.reference, st.message)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .id(("gm-st-app", i))
                                                    .px(px(7.0))
                                                    .py(px(3.0))
                                                    .rounded(px(5.0))
                                                    .bg(rgba((fg << 8) | 0x10))
                                                    .text_size(px(11.0))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.git_action_stash_apply(
                                                            rd1.clone(),
                                                            r1.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Apply"),
                                            )
                                            .child(
                                                div()
                                                    .id(("gm-st-pop", i))
                                                    .px(px(7.0))
                                                    .py(px(3.0))
                                                    .rounded(px(5.0))
                                                    .bg(rgba((accent << 8) | 0x20))
                                                    .text_size(px(11.0))
                                                    .text_color(rgb(accent))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.git_action_stash_pop(
                                                            rd2.clone(),
                                                            r2.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Pop"),
                                            )
                                            .child(
                                                div()
                                                    .id(("gm-st-drp", i))
                                                    .px(px(7.0))
                                                    .py(px(3.0))
                                                    .rounded(px(5.0))
                                                    .bg(rgba((destructive << 8) | 0x20))
                                                    .text_size(px(11.0))
                                                    .text_color(rgb(destructive))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.git_action_stash_drop(
                                                            rd3.clone(),
                                                            r3.clone(),
                                                            cx,
                                                        );
                                                    }))
                                                    .child("Drop"),
                                            ),
                                    )
                            }))
                            .child(
                                div()
                                    .pt(px(8.0))
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(muted))
                                    .child(format!(
                                        "Saved Repo Backups ({}) · ~/Backups/nautilus-git/",
                                        d.backups.len()
                                    )),
                            )
                            .when(d.backups.is_empty(), |c| {
                                c.child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(rgb(muted))
                                        .child("No backups created yet."),
                                )
                            })
                            .children(d.backups.iter().map(|b| {
                                div()
                                    .w_full()
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(rgba((fg << 8) | 0x05))
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .child(div().text_size(px(12.0)).text_color(rgb(fg)).child(b.name.clone()))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(muted))
                                            .child(format_bytes(b.size).to_string()),
                                    )
                            })),
                    )
                    .into_any_element()
            }
        };

        let tab_pill = |id: &'static str, lbl: String, tab: GitModalTab, active: GitModalTab| {
            let is_active = tab == active;
            div()
                .id(id)
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(if is_active {
                    rgba((accent << 8) | 0x26)
                } else {
                    rgba((fg << 8) | 0x06)
                })
                .text_size(px(12.5))
                .font_weight(if is_active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(rgb(if is_active { accent } else { muted }))
                .cursor_pointer()
                .hover(|s| s.bg(hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(ActiveModal::GitManager(ref mut state)) = this.active_modal {
                        state.active_tab = tab;
                        state.selected_diff = None;
                        state.selected_diff_title = None;
                        cx.notify();
                    }
                }))
                .child(lbl)
        };

        div()
            .id("git-modal-backdrop")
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
                    .id("git-modal-card")
                    .w(px(820.0))
                    .h(px(600.0))
                    .p(px(18.0))
                    .rounded(px(16.0))
                    .bg(dialog_bg)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    // Header row
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(render_symbolic_icon("git-branch-symbolic", 16.0, accent))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(rgb(fg))
                                            .child(format!("{repo_name} ({})", d.info.branch)),
                                    )
                                    .child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .bg(rgba((sync_tint << 8) | 0x22))
                                            .text_size(px(11.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(sync_tint))
                                            .child(sync_badge),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(action_pill("gm-fetch", "Fetch", false, busy).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            if !busy {
                                                this.git_action_fetch(r_fetch.clone(), cx);
                                            }
                                        }),
                                    ))
                                    .child(action_pill("gm-pull", "Pull", false, busy).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            if !busy {
                                                this.git_action_pull(r_pull.clone(), cx);
                                            }
                                        }),
                                    ))
                                    .child(
                                        action_pill("gm-push", "Push", needs_push, busy).on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if !busy {
                                                    this.git_action_push(r_push.clone(), cx);
                                                }
                                            }),
                                        ),
                                    )
                                    .child(
                                        action_pill("gm-sync", "Sync", !needs_push, busy).on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if !busy {
                                                    this.git_action_sync(r_sync.clone(), cx);
                                                }
                                            }),
                                        ),
                                    )
                                    .child(action_pill("gm-term", "Terminal", false, false).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.open_terminal_at(&r_term, cx);
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .id("gm-close")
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
                            ),
                    )
                    // Sub-tabs row
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(tab_pill(
                                "gm-tab-changes",
                                format!("Changes ({})", d.changes.len()),
                                GitModalTab::Changes,
                                gm.active_tab,
                            ))
                            .child(tab_pill(
                                "gm-tab-history",
                                format!("History ({})", d.commits.len()),
                                GitModalTab::History,
                                gm.active_tab,
                            ))
                            .child(tab_pill(
                                "gm-tab-branches",
                                format!("Branches ({})", d.info.local_branches.len()),
                                GitModalTab::Branches,
                                gm.active_tab,
                            ))
                            .child(tab_pill(
                                "gm-tab-backups",
                                format!("Stash & Backups ({}/{})", d.stashes.len(), d.backups.len()),
                                GitModalTab::Backups,
                                gm.active_tab,
                            )),
                    )
                    .child(body_content)
                    .when_some(gm.last_output.as_ref(), |card, output| {
                        card.child(
                            div()
                                .id("gm-output-log")
                                .w_full()
                                .max_h(px(74.0))
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .bg(input_bg)
                                .overflow_y_scroll()
                                .text_size(px(11.5))
                                .text_color(rgb(muted))
                                .child(output.clone()),
                        )
                    }),
            )
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_diff_pane(
    title: &str,
    diff_text: &str,
    bg: gpui::Rgba,
    fg: u32,
    muted: u32,
    accent: u32,
    ok_green: u32,
    destructive: u32,
    cx: &mut Context<NautilusWindow>,
) -> AnyElement {
    div()
        .id("gm-diff-pane")
        .w(px(360.0))
        .h_full()
        .rounded(px(10.0))
        .bg(bg)
        .p(px(10.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(fg))
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .id("gm-diff-close")
                        .size(px(20.0))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(ActiveModal::GitManager(ref mut gm)) = this.active_modal {
                                gm.selected_diff = None;
                                gm.selected_diff_title = None;
                                cx.notify();
                            }
                        }))
                        .child(render_symbolic_icon("window-close-symbolic", 11.0, muted)),
                ),
        )
        .child(
            div()
                .id("gm-diff-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(1.5))
                .children(diff_text.lines().take(220).map(|line| {
                    let color = if line.starts_with('+') && !line.starts_with("+++") {
                        ok_green
                    } else if line.starts_with('-') && !line.starts_with("---") {
                        destructive
                    } else if line.starts_with("@@") {
                        accent
                    } else {
                        fg
                    };
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(color))
                        .child(line.to_string())
                })),
        )
        .into_any_element()
}
