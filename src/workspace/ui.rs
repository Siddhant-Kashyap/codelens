//! Rendering for the workspace window.
//!
//! ┌──┬──────────────┬───────────────────────────────────────────┐
//! │A │ SIDEBAR      │ tab bar                       [Diff|Full] │
//! │c │              ├───────────────────────────────────────────┤
//! │t │              │ breadcrumbs · +12 −3          ‹ 2 of 5 ›  │
//! │i │              ├───────────────────────────────────────────┤
//! │v │              │ code                                      │
//! │. │              │                                           │
//! ├──┴──────────────┴───────────────────────────────────────────┤
//! │ status bar                                                  │
//! └─────────────────────────────────────────────────────────────┘

use std::path::Path;

use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    ListHorizontalSizingBehavior, ParentElement, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, StyledText, Window, div, prelude::FluentBuilder, px,
    uniform_list,
};

use super::{Tab, Workspace};
use crate::doc::{Item, Mode, Row, RowKind};
use crate::git::ChangeKind;
use crate::theme::{self, Theme, file_badge};

const ACTIVITY_W: f32 = 52.;
const SIDEBAR_W: f32 = 288.;
const GUTTER_NUM_W: f32 = 50.;

impl Workspace {
    fn is_open(&self, rel: &Path) -> bool {
        self.open.as_ref().is_some_and(|o| o.rel == rel) || self.loading.as_deref() == Some(rel)
    }

    // ---- Activity bar ----------------------------------------------------

    fn render_activity_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let item = |id: &'static str, glyph: &'static str, tab: Tab, badge: Option<usize>| {
            let active = self.tab == tab;
            div()
                .id(id)
                .relative()
                .w_full()
                .h(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(
                    div()
                        .size(px(36.))
                        .rounded_lg()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(18.))
                        .text_color(if active { Theme::text() } else { Theme::text_faint() })
                        .when(active, |d| d.bg(Theme::accent_soft()))
                        .hover(|s| s.text_color(Theme::text()))
                        .child(glyph),
                )
                // Accent rail on the active item.
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(12.))
                            .w(px(3.))
                            .h(px(24.))
                            .rounded_r_md()
                            .bg(Theme::accent_gradient()),
                    )
                })
                .when_some(badge.filter(|&n| n > 0), |d, n| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .right(px(6.))
                            .min_w(px(16.))
                            .h(px(16.))
                            .px(px(4.))
                            .rounded_full()
                            .bg(Theme::accent_gradient())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(9.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(Theme::chrome())
                            .child(if n > 99 { "99+".to_string() } else { n.to_string() }),
                    )
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.tab = tab;
                    cx.notify();
                }))
        };

        div()
            .w(px(ACTIVITY_W))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .bg(Theme::chrome())
            .border_r_1()
            .border_color(Theme::border())
            .child(
                // Logo
                div()
                    .mt(px(10.))
                    .mb(px(10.))
                    .size(px(30.))
                    .rounded_lg()
                    .bg(Theme::logo_gradient())
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(theme::CODE_FONT)
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_size(px(13.))
                    .text_color(Theme::chrome())
                    .child("cl"),
            )
            .child(item("act-changes", "±", Tab::Changes, Some(self.changes.len())))
            .child(item("act-files", "☰", Tab::Files, None))
            .into_any_element()
    }

    // ---- Sidebar ---------------------------------------------------------

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (title, count) = match self.tab {
            Tab::Changes => ("CHANGES", Some(self.changes.len())),
            Tab::Files => ("EXPLORER", None),
        };
        let repo_name = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        let header = div()
            .h(px(44.))
            .flex_none()
            .px_4()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(Theme::text_muted())
                    .child(title),
            )
            .when_some(count, |d, n| {
                d.child(
                    div()
                        .px(px(7.))
                        .h(px(18.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .bg(Theme::accent_soft())
                        .border_1()
                        .border_color(Theme::accent_border())
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(Theme::cyan())
                        .child(n.to_string()),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(Theme::text_faint())
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(repo_name),
            );

        let body: AnyElement = match self.tab {
            Tab::Changes if self.changes.is_empty() => div()
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_color(Theme::text())
                        .child(if self.is_repo { "Working tree clean" } else { "Not a git repository" }),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(Theme::text_muted())
                        .child(if self.is_repo {
                            "Changes made by you or an agent appear here live."
                        } else {
                            "Browse files in the Explorer."
                        }),
                )
                .into_any_element(),
            Tab::Changes => uniform_list(
                "changes",
                self.changes.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|ix| this.render_change(ix, cx).into_any_element())
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.sidebar_scroll)
            .flex_1()
            .w_full()
            .px(px(6.))
            .into_any_element(),
            Tab::Files => uniform_list(
                "files",
                self.visible_nodes.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|ix| this.render_node(ix, cx).into_any_element())
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .w_full()
            .px(px(6.))
            .into_any_element(),
        };

        div()
            .w(px(SIDEBAR_W))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(Theme::sidebar_bg())
            .border_r_1()
            .border_color(Theme::border())
            .child(header)
            .child(div().flex_1().min_h_0().flex().flex_col().pb_2().child(body))
            .into_any_element()
    }

    fn render_change(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let change = &self.changes[ix];
        let path = change.path.clone();
        let dir = path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let selected = self.is_open(&path);
        sidebar_row(("change", ix), selected)
            .h(px(30.))
            .pl(px(12.))
            .pr(px(10.))
            .gap(px(9.))
            .child(badge(&path))
            .child(
                div()
                    .flex_none()
                    .text_color(if selected { Theme::text() } else { c_text_soft() })
                    .when(change.kind == ChangeKind::Deleted, |d| {
                        d.line_through().text_color(Theme::text_muted())
                    })
                    .child(file_name(&path)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(11.5))
                    .text_color(Theme::text_faint())
                    .child(dir),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(14.))
                    .flex()
                    .justify_end()
                    .font_family(theme::CODE_FONT)
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(kind_color(change.kind))
                    .child(change.kind.letter()),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_file(path.clone(), cx);
                window.focus(&this.focus, cx);
            }))
    }

    fn render_node(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = self.tree.as_ref().unwrap();
        let node = &tree.nodes[self.visible_nodes[ix]];
        let path = node.path.clone();
        let is_dir = node.is_dir;
        let expanded = is_dir && self.expanded.contains(&path);
        let kind = self.change_kind(&path);
        let selected = !is_dir && self.is_open(&path);
        let name_color = match kind {
            Some(k) => kind_color(k),
            None if is_dir => c_text_soft(),
            None => Theme::text_muted(),
        };
        sidebar_row(("node", ix), selected)
            .h(px(26.))
            .pl(px(10. + node.depth as f32 * 14.))
            .pr_2()
            .gap(px(7.))
            .child(
                div()
                    .w(px(12.))
                    .flex_none()
                    .text_size(px(10.))
                    .text_color(Theme::text_faint())
                    .child(if !is_dir {
                        ""
                    } else if expanded {
                        "▾"
                    } else {
                        "▸"
                    }),
            )
            .when(!is_dir, |d| d.child(badge(&path)))
            .child(
                div()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(name_color)
                    .when(is_dir, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(node.name.clone()),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                if is_dir {
                    this.toggle_dir(path.clone(), cx);
                } else {
                    this.open_file(path.clone(), cx);
                    window.focus(&this.focus, cx);
                }
            }))
    }

    // ---- Editor chrome ---------------------------------------------------

    fn render_tab_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let bar = div()
            .h(px(40.))
            .flex_none()
            .flex()
            .flex_row()
            .items_end()
            .bg(Theme::sidebar_bg())
            .border_b_1()
            .border_color(Theme::border());
        let Some(open) = &self.open else {
            return bar.into_any_element();
        };

        let tab = div()
            .relative()
            .h_full()
            .px_4()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .bg(Theme::editor_bg())
            .border_r_1()
            .border_color(Theme::border())
            .child(badge(&open.rel))
            .child(
                div()
                    .text_color(Theme::text())
                    .font_weight(FontWeight::MEDIUM)
                    .child(file_name(&open.rel)),
            )
            .when_some(open.kind, |d, k| {
                d.child(div().size(px(7.)).rounded_full().bg(kind_color(k)))
            })
            // Glowing accent underline.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .bg(Theme::accent_gradient()),
            );

        let segment = |id: &'static str, label: &'static str, mode: Mode, active: bool| {
            div()
                .id(id)
                .h_full()
                .px(px(14.))
                .rounded_md()
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(active, |d| d.bg(Theme::accent_gradient()).text_color(Theme::chrome()))
                .when(!active, |d| {
                    d.text_color(Theme::text_muted())
                        .hover(|s| s.text_color(Theme::text()))
                })
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_mode(mode, cx)))
        };

        bar.child(tab)
            .child(div().flex_1())
            .when(open.doc.has_diff, |d| {
                d.child(
                    div()
                        .h(px(28.))
                        .mb(px(6.))
                        .mr_3()
                        .p(px(3.))
                        .flex()
                        .flex_row()
                        .gap(px(2.))
                        .rounded_lg()
                        .bg(Theme::chrome())
                        .border_1()
                        .border_color(Theme::border_strong())
                        .child(segment("mode-diff", "Diff", Mode::Diff, self.mode == Mode::Diff))
                        .child(segment("mode-full", "Full", Mode::Full, self.mode == Mode::Full)),
                )
            })
            .into_any_element()
    }

    fn render_breadcrumbs(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = &self.open else {
            return div().into_any_element();
        };
        let mut crumbs = div().flex().flex_row().items_center().gap(px(6.)).min_w_0();
        let parts: Vec<String> = open
            .rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let last = parts.len().saturating_sub(1);
        for (i, part) in parts.into_iter().enumerate() {
            if i > 0 {
                crumbs = crumbs.child(div().text_color(Theme::text_faint()).child("›"));
            }
            crumbs = crumbs.child(
                div()
                    .whitespace_nowrap()
                    .text_color(if i == last { Theme::text() } else { Theme::text_muted() })
                    .child(part),
            );
        }

        let hunks = open.doc.hunk_starts.len();
        let nav = |id: &'static str, glyph: &'static str, forward: bool| {
            div()
                .id(id)
                .size(px(22.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(Theme::text_muted())
                .hover(|s| s.bg(Theme::hover()).text_color(Theme::cyan()))
                .child(glyph)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.step_change(forward, cx)
                }))
        };

        div()
            .h(px(34.))
            .flex_none()
            .px_4()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .bg(Theme::editor_bg())
            .border_b_1()
            .border_color(Theme::border())
            .text_size(px(12.5))
            .child(crumbs)
            .when_some(
                match open.kind {
                    Some(ChangeKind::Added) => Some(("NEW", Theme::added())),
                    Some(ChangeKind::Deleted) => Some(("DELETED", Theme::removed())),
                    Some(ChangeKind::Renamed) => Some(("RENAMED", Theme::modified())),
                    _ => None,
                },
                |d, (label, color)| d.child(pill(label, color)),
            )
            .when(open.doc.is_changed(), |d| {
                d.child(stat_pill(format!("+{}", open.doc.additions), Theme::added()))
                    .child(stat_pill(format!("−{}", open.doc.deletions), Theme::removed()))
            })
            .child(div().flex_1())
            .when(hunks > 0, |d| {
                let label = match self.current_hunk {
                    Some(h) => format!("{} / {hunks}", h + 1),
                    None => format!("{hunks} change{}", if hunks == 1 { "" } else { "s" }),
                };
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(nav("prev-change", "‹", false))
                        .child(
                            div()
                                .min_w(px(70.))
                                .flex()
                                .justify_center()
                                .font_family(theme::CODE_FONT)
                                .text_size(px(11.5))
                                .text_color(Theme::text_muted())
                                .child(label),
                        )
                        .child(nav("next-change", "›", true)),
                )
            })
            .into_any_element()
    }

    // ---- Code ------------------------------------------------------------

    fn render_code(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = &self.open else {
            return self.render_welcome().into_any_element();
        };
        if let Some(notice) = &open.doc.notice {
            return message(notice.clone()).into_any_element();
        }
        if open.doc.rows.is_empty() {
            return message("Empty file").into_any_element();
        }
        if open.items.is_empty() {
            return message("This file was deleted. Press D to see what was removed.")
                .into_any_element();
        }
        uniform_list(
            "code",
            open.items.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|ix| this.render_item(ix, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .size_full()
        .pt(px(6.))
        .font_family(theme::CODE_FONT)
        .text_size(theme::CODE_SIZE)
        .line_height(theme::LINE_HEIGHT)
        .into_any_element()
    }

    fn render_item(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let open = self.open.as_ref().unwrap();
        let diff_view = self.mode == Mode::Diff && open.doc.has_diff;
        match &open.items[ix] {
            Item::Row(r) => {
                render_row(&open.doc.rows[*r], ix, diff_view, open.doc.has_diff).into_any_element()
            }
            Item::Fold(range) => {
                let range = range.clone();
                let count = range.len();
                let gutter = if diff_view { GUTTER_NUM_W * 2. } else { GUTTER_NUM_W };
                div()
                    .id(("fold", ix))
                    .h(theme::LINE_HEIGHT)
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .w(px(gutter + 3.))
                            .h_full()
                            .flex_none()
                            .bg(Theme::gutter_bg()),
                    )
                    .child(
                        div()
                            .ml(px(18.))
                            .h(px(18.))
                            .px(px(10.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .bg(Theme::accent_soft())
                            .border_1()
                            .border_color(Theme::accent_border())
                            .font_family(theme::UI_FONT)
                            .text_size(px(11.))
                            .text_color(Theme::cyan())
                            .hover(|s| s.bg(Theme::selected()))
                            .child("⇕")
                            .child(format!(
                                "{count} unchanged line{}",
                                if count == 1 { "" } else { "s" }
                            )),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.reveal(range.clone(), cx)
                    }))
                    .into_any_element()
            }
        }
    }

    fn render_welcome(&self) -> impl IntoElement {
        let key = |k: &'static str, what: &'static str| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .min_w(px(28.))
                        .h(px(22.))
                        .px(px(7.))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(Theme::raised())
                        .border_1()
                        .border_color(Theme::border_strong())
                        .font_family(theme::CODE_FONT)
                        .text_size(px(11.))
                        .text_color(Theme::text())
                        .child(k),
                )
                .child(div().text_color(Theme::text_muted()).child(what))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_6()
            .child(
                div()
                    .size(px(64.))
                    .rounded_2xl()
                    .bg(Theme::logo_gradient())
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(theme::CODE_FONT)
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_size(px(26.))
                    .text_color(Theme::chrome())
                    .child("cl"),
            )
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Theme::text())
                    .child(if self.loading.is_some() { "Loading…" } else { "codelens" }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(key("D", "Toggle diff / full file"))
                    .child(key("N", "Next change"))
                    .child(key("]", "Next changed file"))
                    .child(key("^2", "Explorer")),
            )
    }

    // ---- Status bar ------------------------------------------------------

    fn render_status(&self) -> impl IntoElement {
        let item = |text: String| div().flex().items_center().child(text);
        let mut left = div().flex().flex_row().items_center().gap_4();
        if let Some(branch) = &self.branch {
            left = left.child(item(format!("⎇  {branch}")));
        }
        if self.is_repo {
            left = left.child(item(format!("●  {} changed", self.changes.len())));
        }
        let mut right = div().flex().flex_row().items_center().gap_4();
        if let Some(open) = &self.open {
            if let Some(lang) = open.doc.lang {
                right = right.child(item(lang.name().to_string()));
            }
            let lines = open.doc.rows.iter().filter(|r| r.new_no.is_some()).count();
            right = right.child(item(format!("{lines} lines")));
            if open.doc.has_diff {
                right = right.child(
                    div()
                        .px(px(7.))
                        .h(px(16.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .bg(gpui::Hsla { a: 0.18, ..gpui::white() })
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(10.))
                        .child(match self.mode {
                            Mode::Diff => "DIFF",
                            Mode::Full => "FULL",
                        }),
                );
            }
        }
        div()
            .h(px(24.))
            .flex_none()
            .px_3()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .bg(Theme::status_gradient())
            .text_size(px(11.5))
            .text_color(gpui::white())
            .child(left)
            .child(right)
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let activity = self.render_activity_bar(cx);
        let sidebar = self.render_sidebar(cx);
        let tabs = self.render_tab_bar(cx);
        let crumbs = self.render_breadcrumbs(cx);
        let code = self.render_code(cx);
        div()
            .key_context("Workspace")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::toggle_mode))
            .on_action(cx.listener(Self::next_change))
            .on_action(cx.listener(Self::prev_change))
            .on_action(cx.listener(Self::next_file))
            .on_action(cx.listener(Self::prev_file))
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::show_changes))
            .on_action(cx.listener(Self::show_files))
            .on_action(cx.listener(Self::scroll_up))
            .on_action(cx.listener(Self::scroll_down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::scroll_top))
            .on_action(cx.listener(Self::scroll_bottom))
            .on_action(cx.listener(Self::quit))
            .size_full()
            .flex()
            .flex_col()
            .bg(Theme::editor_bg())
            .text_color(Theme::text())
            .font_family(theme::UI_FONT)
            .text_size(theme::UI_SIZE)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(activity)
                    .child(sidebar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(tabs)
                            .child(crumbs)
                            .child(div().flex_1().min_h_0().bg(Theme::editor_bg()).child(code)),
                    ),
            )
            .child(self.render_status())
    }
}

// ---- Pieces --------------------------------------------------------------

fn render_row(row: &Row, ix: usize, diff_view: bool, has_diff: bool) -> impl IntoElement {
    let modified_color = if row.modified { Theme::modified() } else { Theme::added() };
    let (bg, gutter_bg, bar, sign, num_color) = match row.kind {
        RowKind::Context => (None, Theme::gutter_bg(), None, " ", Theme::line_no()),
        RowKind::Added if diff_view => (
            Some(Theme::added_bg()),
            Theme::added_gutter(),
            Some(Theme::added()),
            "+",
            Theme::added(),
        ),
        RowKind::Added => (None, Theme::gutter_bg(), Some(modified_color), " ", modified_color),
        RowKind::Removed => (
            Some(Theme::removed_bg()),
            Theme::removed_gutter(),
            Some(Theme::removed()),
            "−",
            Theme::removed(),
        ),
    };
    let line_no = |n: Option<u32>| {
        div()
            .w(px(GUTTER_NUM_W))
            .pr(px(12.))
            .flex()
            .justify_end()
            .child(n.map(|n| n.to_string()).unwrap_or_default())
    };
    let highlights: Vec<_> = row
        .spans
        .iter()
        .filter(|(range, _)| range.end <= row.text.len())
        .map(|(range, class)| (range.clone(), theme::syntax_style(*class)))
        .collect();
    let text = StyledText::new(SharedString::from(row.text.clone())).with_highlights(highlights);
    let deletion_marker = has_diff && !diff_view && row.deleted_above;

    div()
        .id(("row", ix))
        .h(theme::LINE_HEIGHT)
        .w_full()
        .flex()
        .flex_row()
        .when_some(bg, |d, bg| d.bg(bg))
        .when(bg.is_none(), |d| d.hover(|s| s.bg(Theme::row_hover())))
        .child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .text_size(px(12.))
                .text_color(num_color)
                .bg(gutter_bg)
                .when(diff_view, |d| d.child(line_no(row.old_no)))
                .child(line_no(row.new_no)),
        )
        .child(
            div()
                .flex_none()
                .w(px(3.))
                .h_full()
                .relative()
                .when_some(bar, |d, c| d.bg(c))
                .when(deletion_marker, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .left_0()
                            .w(px(9.))
                            .h(px(6.))
                            .rounded_r_md()
                            .bg(Theme::removed()),
                    )
                }),
        )
        .child(
            div()
                .flex_none()
                .w(px(22.))
                .flex()
                .justify_center()
                .font_weight(FontWeight::BOLD)
                .text_color(match row.kind {
                    RowKind::Added => Theme::added(),
                    RowKind::Removed => Theme::removed(),
                    RowKind::Context => Theme::text_faint(),
                })
                .child(if diff_view { sign } else { "" }),
        )
        .child(
            div()
                .flex_none()
                .pr_8()
                .whitespace_nowrap()
                .text_color(Theme::text())
                .child(text),
        )
}

fn sidebar_row(id: (&'static str, usize), selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .w_full()
        .rounded_md()
        .flex()
        .flex_row()
        .items_center()
        .cursor_pointer()
        .when(selected, |d| {
            d.bg(Theme::selected()).child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(6.))
                    .bottom(px(6.))
                    .w(px(2.))
                    .rounded_full()
                    .bg(Theme::cyan()),
            )
        })
        .when(!selected, |d| d.hover(|s| s.bg(Theme::hover())))
}

fn badge(path: &Path) -> impl IntoElement {
    let (label, color) = file_badge(path);
    div()
        .flex_none()
        .min_w(px(24.))
        .h(px(16.))
        .px(px(3.))
        .rounded(px(4.))
        .flex()
        .items_center()
        .justify_center()
        .bg(Hsla { a: 0.14, ..color })
        .font_family(theme::CODE_FONT)
        .text_size(px(8.5))
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_color(color)
        .child(label)
}

fn pill(label: &'static str, color: Hsla) -> impl IntoElement {
    div()
        .px(px(7.))
        .h(px(18.))
        .rounded_md()
        .flex()
        .items_center()
        .bg(Hsla { a: 0.12, ..color })
        .border_1()
        .border_color(Hsla { a: 0.35, ..color })
        .text_size(px(10.))
        .font_weight(FontWeight::BOLD)
        .text_color(color)
        .child(label)
}

fn stat_pill(text: String, color: Hsla) -> impl IntoElement {
    div()
        .px(px(6.))
        .h(px(18.))
        .rounded_md()
        .flex()
        .items_center()
        .bg(Hsla { a: 0.10, ..color })
        .font_family(theme::CODE_FONT)
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(color)
        .child(text)
}

fn message(text: impl Into<SharedString>) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(Theme::text_muted())
        .child(text.into())
}

fn c_text_soft() -> Hsla {
    theme::c(0xc5cfdc)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn kind_color(kind: ChangeKind) -> Hsla {
    match kind {
        ChangeKind::Added => Theme::added(),
        ChangeKind::Modified | ChangeKind::Renamed => Theme::modified(),
        ChangeKind::Deleted => Theme::removed(),
    }
}
