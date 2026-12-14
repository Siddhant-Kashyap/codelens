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
    KeyContext, ListHorizontalSizingBehavior, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText,
    Window, div, prelude::FluentBuilder, px, uniform_list,
};

use super::{Explaining, Pos, PrStatus, Since, Tab, Workspace};
use crate::doc::{CardKind, Item, Mode, RowKind};
use crate::git::ChangeKind;
use crate::theme::{self, Theme, file_badge};
use crate::{chrome, highlight};

const ACTIVITY_W: f32 = 52.;
const SIDEBAR_W: f32 = 288.;
const GUTTER_NUM_W: f32 = 50.;

/// Which side of the diff a row is drawn for.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// Unified view: one full-width row.
    Both,
    /// Split view, left: the old file.
    Old,
    /// Split view, right: the new file.
    New,
}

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
                        .font_family(theme::code_font())
                        .text_color(if active {
                            Theme::text()
                        } else {
                            Theme::text_faint()
                        })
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
                            .text_color(Theme::on_accent())
                            .child(if n > 99 {
                                "99+".to_string()
                            } else {
                                n.to_string()
                            }),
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
                    .font_family(theme::code_font())
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_size(px(13.))
                    .text_color(Theme::on_accent())
                    .child("cl"),
            )
            .child(item(
                "act-changes",
                "±",
                Tab::Changes,
                Some(self.changes.len()),
            ))
            .child(item("act-files", "≡", Tab::Files, None))
            .child(icon_button(
                "act-search",
                "icons/search.svg",
                self.finder.is_some(),
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.search_everywhere(&super::SearchEverywhere, window, cx);
                }),
            ))
            .child(icon_button(
                "act-prs",
                "icons/pull-request.svg",
                self.since == Since::Pr || self.pr_picker.is_some(),
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.open_pull_requests(&super::OpenPullRequests, window, cx);
                }),
            ))
            .child(div().flex_1())
            .child(icon_button(
                "act-theme",
                "icons/palette.svg",
                false,
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.settings_open = false;
                    this.select_theme(&super::SelectTheme, window, cx);
                }),
            ))
            .child(icon_button(
                "act-settings",
                "icons/gear.svg",
                self.settings_open,
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.toggle_settings(&super::OpenSettings, window, cx);
                }),
            ))
            .child(div().h(px(8.)))
            .into_any_element()
    }

    // ---- Sidebar ---------------------------------------------------------

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let in_pr = self.since == Since::Pr;
        let (title, count) = match self.tab {
            Tab::Changes if in_pr => ("PULL REQUEST", Some(self.changes.len())),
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
                .child(div().text_color(Theme::text()).child(if in_pr {
                    "No changes in this pull request"
                } else if self.is_repo {
                    "Working tree clean"
                } else {
                    "Not a git repository"
                }))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(Theme::text_muted())
                        .child(if in_pr {
                            "Its head is the same as the branch it targets."
                        } else if self.is_repo {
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
            .when(self.tab == Tab::Changes, |d| {
                match self.render_pr_banner(cx) {
                    Some(banner) => d.child(banner),
                    None => d.children(self.render_turn_banner(cx)),
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .pb_2()
                    .child(body),
            )
            .into_any_element()
    }

    /// The pull request being reviewed (or fetched), with a way back to the
    /// local changes.
    fn render_pr_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (status, title, detail, failed) = match (&self.pr_status, &self.pr) {
            (Some(PrStatus::Fetching(n)), _) => (
                format!("Fetching #{n}\u{2026}"),
                "Downloading the pull request from GitHub.".to_string(),
                None,
                false,
            ),
            (Some(PrStatus::Failed(err)), _) => (
                "Could not open the pull request".to_string(),
                err.clone(),
                None,
                true,
            ),
            (None, Some(f)) if self.since == Since::Pr => {
                let pr = &f.pr;
                let mut detail = String::new();
                if !pr.author.is_empty() {
                    detail.push_str(&pr.author);
                    detail.push_str(" \u{b7} ");
                }
                if !pr.head_ref.is_empty() {
                    detail.push_str(&format!("{} \u{2192} ", pr.head_ref));
                }
                detail.push_str(&pr.base_ref);
                (
                    format!("PULL REQUEST #{}", pr.number),
                    truncate(&pr.title, 140),
                    Some(detail),
                    false,
                )
            }
            _ => return None,
        };
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_1()
                .h(px(24.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .bg(Theme::chrome())
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Theme::text_muted())
                .hover(|s| s.text_color(Theme::text()).bg(Theme::hover()))
                .child(label)
        };
        let color = if failed {
            Theme::removed()
        } else {
            Theme::cyan()
        };
        Some(
            div()
                .mx(px(10.))
                .mb(px(8.))
                .p(px(10.))
                .rounded_lg()
                .bg(if failed {
                    Theme::removed_bg()
                } else {
                    Theme::accent_soft()
                })
                .border_1()
                .border_color(Theme::accent_border())
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(color)
                        .child(status),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(Theme::text())
                        .line_height(px(17.))
                        .child(title),
                )
                .when_some(detail, |d, detail| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(Theme::text_muted())
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(detail),
                    )
                })
                .child(
                    div()
                        .mt(px(2.))
                        .flex()
                        .flex_row()
                        .gap(px(6.))
                        .child(
                            button("pr-change", "Other PR \u{21e7}P").on_click(cx.listener(
                                |this, _: &ClickEvent, window, cx| {
                                    this.open_pull_requests(&super::OpenPullRequests, window, cx)
                                },
                            )),
                        )
                        .child(button("pr-close", "Back to local changes").on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.close_pr(cx)),
                        )),
                )
                .into_any_element(),
        )
    }

    /// The agent's current turn: its prompt, status, and a switch between
    /// "everything since the last commit" and "only this turn".
    fn render_turn_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let turn = self.turn.as_ref()?;
        let running = turn.is_running();
        let ago = ago(turn.ended.unwrap_or(turn.started));
        let auto = turn.source == "auto";
        let status = match (running, auto) {
            (true, false) => "Agent working".to_string(),
            (true, true) => "Files changing".to_string(),
            (false, false) => format!("Turn finished {ago}"),
            (false, true) => format!("Edits settled {ago}"),
        };
        // Automatic turns have no prompt: say what they are.
        let prompt = if turn.prompt.is_empty() {
            "Latest round of edits, since the files were last quiet.".to_string()
        } else {
            truncate(&turn.prompt, 140)
        };
        let segment = |id: &'static str, label: &'static str, since: Since, active: bool| {
            div()
                .id(id)
                .flex_1()
                .h_full()
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .when(active, |d| d.bg(Theme::raised()).text_color(Theme::text()))
                .when(!active, |d| {
                    d.text_color(Theme::text_muted())
                        .hover(|s| s.text_color(Theme::text()))
                })
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_since(since, cx)))
        };
        Some(
            div()
                .mx(px(10.))
                .mb(px(8.))
                .p(px(10.))
                .rounded_lg()
                .bg(Theme::accent_soft())
                .border_1()
                .border_color(Theme::accent_border())
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.))
                        .child(div().size(px(7.)).rounded_full().bg(if running {
                            Theme::added()
                        } else {
                            Theme::text_faint()
                        }))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if running {
                                    Theme::added()
                                } else {
                                    Theme::text_muted()
                                })
                                .child(status),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(Theme::text())
                        .line_height(px(17.))
                        .child(prompt),
                )
                .child(
                    div()
                        .h(px(26.))
                        .p(px(2.))
                        .rounded_lg()
                        .bg(Theme::chrome())
                        .flex()
                        .flex_row()
                        .gap(px(2.))
                        .child(segment(
                            "since-turn",
                            "This turn",
                            Since::Turn,
                            self.since == Since::Turn,
                        ))
                        .child(segment(
                            "since-commit",
                            "Since commit",
                            Since::Commit,
                            self.since == Since::Commit,
                        )),
                )
                .into_any_element(),
        )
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
                    .text_color(if selected {
                        Theme::text()
                    } else {
                        c_text_soft()
                    })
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
            .when_some(
                change.stats.filter(|(a, d)| a + d > 0),
                |row, (adds, dels)| {
                    row.child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .gap(px(4.))
                            .font_family(theme::code_font())
                            .text_size(px(10.5))
                            .when(adds > 0, |d| {
                                d.child(div().text_color(Theme::added()).child(format!("+{adds}")))
                            })
                            .when(dels > 0, |d| {
                                d.child(
                                    div().text_color(Theme::removed()).child(format!("−{dels}")),
                                )
                            }),
                    )
                },
            )
            .child(
                div()
                    .flex_none()
                    .w(px(14.))
                    .flex()
                    .justify_end()
                    .font_family(theme::code_font())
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

        // One tab per open file; the active one is raised and underlined.
        let active_rel = self.loading.clone().unwrap_or_else(|| open.rel.clone());
        let tabs = self.tabs.iter().enumerate().map(|(i, rel)| {
            let active = *rel == active_rel;
            let kind = self.change_kind(rel);
            let (open_rel, close_rel, middle_rel) = (rel.clone(), rel.clone(), rel.clone());
            div()
                .id(("tab", i))
                .group("tab")
                .relative()
                .flex_none()
                .h_full()
                .pl_3()
                .pr(px(6.))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .border_r_1()
                .border_color(Theme::border())
                .when(active, |d| d.bg(Theme::editor_bg()))
                .when(!active, |d| d.hover(|s| s.bg(Theme::hover())))
                .child(badge(rel))
                .child(
                    div()
                        .text_color(if active {
                            Theme::text()
                        } else {
                            Theme::text_muted()
                        })
                        .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                        .child(file_name(rel)),
                )
                .when_some(kind, |d, k| {
                    d.child(div().size(px(7.)).rounded_full().bg(kind_color(k)))
                })
                .child(
                    div()
                        .id(("tab-close", i))
                        .size(px(18.))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(14.))
                        .text_color(Theme::text_faint())
                        // Shown on the active tab and on hover, like VS Code.
                        .when(!active, |d| {
                            d.invisible().group_hover("tab", |s| s.visible())
                        })
                        .hover(|s| s.bg(Theme::hover()).text_color(Theme::text()))
                        .child("\u{d7}")
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.close_tab(&close_rel, cx);
                        })),
                )
                .when(active, |d| {
                    // Glowing accent underline.
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(Theme::accent_gradient()),
                    )
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.open_file(open_rel.clone(), cx);
                }))
                .on_mouse_up(
                    MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| this.close_tab(&middle_rel, cx)),
                )
        });
        let tab = div()
            .id("tabs")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_row()
            .overflow_x_scroll()
            .children(tabs);

        // `None` is the Markdown preview.
        let segment = |id: &'static str, label: &'static str, mode: Option<Mode>, active: bool| {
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
                .when(active, |d| {
                    d.bg(Theme::accent_gradient())
                        .text_color(Theme::on_accent())
                })
                .when(!active, |d| {
                    d.text_color(Theme::text_muted())
                        .hover(|s| s.text_color(Theme::text()))
                })
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| match mode {
                    Some(mode) => this.set_mode(mode, cx),
                    None => {
                        this.preview = true;
                        cx.notify();
                    }
                }))
        };
        let is_md = open.markdown.is_some();
        let previewing = self.showing_preview();

        // Unified / Split, for the diff.
        let split = crate::settings::get().split;
        let layout_toggle =
            (!previewing && open.doc.has_diff && self.mode == Mode::Diff).then(|| {
                let seg = |id: &'static str, label: &'static str, on: bool, active: bool| {
                    div()
                        .id(id)
                        .h_full()
                        .px(px(11.))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .when(active, |d| d.bg(Theme::raised()).text_color(Theme::text()))
                        .when(!active, |d| {
                            d.text_color(Theme::text_muted())
                                .hover(|s| s.text_color(Theme::text()))
                        })
                        .child(label)
                        .on_click(
                            cx.listener(move |this, _: &ClickEvent, _, cx| this.set_split(on, cx)),
                        )
                };
                div()
                    .h(px(28.))
                    .mb(px(6.))
                    .mr_2()
                    .p(px(3.))
                    .flex()
                    .flex_row()
                    .gap(px(2.))
                    .rounded_lg()
                    .border_1()
                    .border_color(Theme::border())
                    .child(seg("layout-unified", "Unified", false, !split))
                    .child(seg("layout-split", "Split", true, split))
            });

        bar.child(tab)
            .children(layout_toggle)
            .when(open.doc.has_diff || is_md, |d| {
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
                        .when(is_md, |d| {
                            d.child(segment("mode-preview", "Preview", None, previewing))
                        })
                        .when(open.doc.has_diff, |d| {
                            d.child(segment(
                                "mode-diff",
                                "Diff",
                                Some(Mode::Diff),
                                !previewing && self.mode == Mode::Diff,
                            ))
                        })
                        .child(segment(
                            "mode-full",
                            if open.doc.has_diff { "Full" } else { "Source" },
                            Some(Mode::Full),
                            !previewing && (self.mode == Mode::Full || !open.doc.has_diff),
                        )),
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
                    .text_color(if i == last {
                        Theme::text()
                    } else {
                        Theme::text_muted()
                    })
                    .child(part),
            );
        }

        let hunks = if open.collapsed {
            0
        } else {
            open.doc.hunk_starts.len()
        };
        let explain = self.render_explain_button(cx);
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
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.step_change(forward, cx)),
                )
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
                d.when(open.doc.additions > 0, |d| {
                    d.child(stat_pill(
                        format!("+{}", open.doc.additions),
                        Theme::added(),
                    ))
                })
                .when(open.doc.deletions > 0, |d| {
                    d.child(stat_pill(
                        format!("−{}", open.doc.deletions),
                        Theme::removed(),
                    ))
                })
            })
            .child(div().flex_1())
            .child(explain)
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
                                .font_family(theme::code_font())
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
        if open.collapsed {
            return self.render_collapsed(cx).into_any_element();
        }
        if open.items.is_empty() {
            return message("This file was deleted. Press D to see what was removed.")
                .into_any_element();
        }
        if self.showing_preview() {
            return self.render_markdown(cx);
        }
        let split = self.split_view();
        let mut list = uniform_list(
            "code",
            open.items.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|ix| this.render_item(ix, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        // As wide as the longest line, not just the first one.
        .with_width_from_item(Some(open.widest))
        // Unified scrolls sideways itself; split halves share `split_x`.
        .with_horizontal_sizing_behavior(if split {
            ListHorizontalSizingBehavior::FitList
        } else {
            ListHorizontalSizingBehavior::Unconstrained
        })
        .size_full()
        .pt(px(6.))
        .font_family(theme::code_font())
        .text_size(theme::code_size())
        .line_height(theme::line_height());
        if split {
            // Sideways input must not turn into vertical scrolling here.
            list.interactivity().base_style.restrict_scroll_to_axis = Some(true);
        }
        div()
            .size_full()
            .relative()
            .when(split, |d| {
                d.on_scroll(cx.listener(|this, e: &gpui::ScrollEvent, window, cx| {
                    let delta = e.delta.pixel_delta(theme::line_height());
                    let dx = f32::from(delta.x);
                    if dx != 0. && dx.abs() >= f32::from(delta.y).abs() {
                        this.scroll_split_x(-dx, window, cx);
                    }
                }))
            })
            .child(list)
            .children(self.render_search_bar(cx))
            .into_any_element()
    }

    /// Lockfiles and other generated files: a summary instead of 1000s of lines.
    fn render_collapsed(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.open.as_ref().unwrap();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(440.))
                    .p_5()
                    .rounded_xl()
                    .bg(Theme::raised())
                    .border_1()
                    .border_color(Theme::border_strong())
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(badge(&open.rel))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(file_name(&open.rel)),
                            ),
                    )
                    .child(
                        div()
                            .text_color(Theme::text_muted())
                            .line_height(px(19.))
                            .child(
                                "Generated file. It changes as a side effect of installs and \
                             builds, so it is collapsed to keep the review on real code.",
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(stat_pill(
                                format!("+{}", open.doc.additions),
                                Theme::added(),
                            ))
                            .child(stat_pill(
                                format!("−{}", open.doc.deletions),
                                Theme::removed(),
                            ))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("expand-generated")
                                    .px_3()
                                    .h(px(28.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(Theme::accent_border())
                                    .text_color(Theme::cyan())
                                    .hover(|s| s.bg(Theme::accent_soft()))
                                    .child("Show diff")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.expand_generated(cx)
                                    })),
                            ),
                    ),
            )
    }

    fn render_explain_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_summary = self.open.as_ref().is_some_and(|o| o.summary.is_some());
        let (label, color, busy) = match &self.explaining {
            Explaining::Running => ("Explaining…".to_string(), Theme::cyan(), true),
            Explaining::Failed(_) => ("Retry explain".to_string(), Theme::removed(), false),
            Explaining::Idle if has_summary && self.visible_explained() => {
                ("Explained".to_string(), Theme::text_muted(), false)
            }
            // A long file explained further up: offer this part.
            Explaining::Idle if has_summary => {
                ("Explain this part".to_string(), Theme::cyan(), false)
            }
            Explaining::Idle => ("Explain".to_string(), Theme::cyan(), false),
        };
        div()
            .id("explain")
            .px(px(10.))
            .h(px(22.))
            .rounded_md()
            .flex()
            .items_center()
            .gap_1()
            .cursor_pointer()
            .border_1()
            .border_color(if busy {
                Theme::accent_border()
            } else {
                Theme::border_strong()
            })
            .when(busy, |d| d.bg(Theme::accent_soft()))
            .hover(|s| s.bg(Theme::accent_soft()))
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(label)
            .child(div().text_color(Theme::text_faint()).child("E"))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.start_explain(cx)))
            .into_any_element()
    }

    /// Why Explain failed (e.g. not signed in to Claude Code), in full.
    fn render_explain_error(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Explaining::Failed(err) = &self.explaining else {
            return None;
        };
        Some(
            div()
                .flex_none()
                .px_4()
                .py(px(8.))
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .bg(Theme::removed_bg())
                .border_b_1()
                .border_color(Theme::border())
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(Theme::removed())
                        .child("EXPLAIN FAILED"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(Theme::text())
                        .child(err.clone()),
                )
                .child(
                    div()
                        .id("dismiss-explain-error")
                        .px_2()
                        .h(px(22.))
                        .rounded_md()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_color(Theme::text_muted())
                        .hover(|s| s.bg(Theme::hover()).text_color(Theme::text()))
                        .child("Dismiss")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.explaining = super::Explaining::Idle;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_search_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let search = self.search.as_ref()?;
        let count = match (search.current, search.matches.len()) {
            (_, 0) if !search.query.is_empty() => "No results".to_string(),
            (_, 0) => String::new(),
            (Some(c), n) => format!("{} of {n}", c + 1),
            (None, n) => format!("{n} found"),
        };
        let button = |id: &'static str, glyph: &'static str| {
            div()
                .id(id)
                .size(px(22.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(Theme::text_muted())
                .hover(|s| s.bg(Theme::hover()).text_color(Theme::text()))
                .child(glyph)
        };
        Some(
            div()
                .absolute()
                .top(px(8.))
                .right(px(18.))
                .w(px(380.))
                .h(px(36.))
                .px_2()
                .rounded_lg()
                .bg(Theme::raised())
                .border_1()
                .border_color(Theme::accent_border())
                .shadow_lg()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .font_family(theme::ui_font())
                .text_size(px(12.5))
                .child(
                    div()
                        .id("search-input")
                        .key_context("SearchInput")
                        .track_focus(&self.search_focus)
                        .on_key_down(
                            cx.listener(|this, e, window, cx| this.search_key(e, window, cx)),
                        )
                        .flex_1()
                        .h(px(26.))
                        .px_2()
                        .rounded_md()
                        .bg(Theme::chrome())
                        .flex()
                        .items_center()
                        .font_family(theme::code_font())
                        .text_color(Theme::text())
                        .child(search.query.clone())
                        // Caret
                        .child(div().ml(px(1.)).w(px(1.5)).h(px(15.)).bg(Theme::cyan()))
                        .when(search.query.is_empty(), |d| {
                            d.child(
                                div()
                                    .ml_1()
                                    .font_family(theme::ui_font())
                                    .text_color(Theme::text_faint())
                                    .child("Find in file"),
                            )
                        }),
                )
                .child(
                    div()
                        .min_w(px(62.))
                        .flex()
                        .justify_end()
                        .text_size(px(11.5))
                        .text_color(Theme::text_muted())
                        .child(count),
                )
                .child(button("search-prev", "↑").on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.step_search(false);
                        cx.notify();
                    },
                )))
                .child(button("search-next", "↓").on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.step_search(true);
                        cx.notify();
                    },
                )))
                .child(button("search-close", "×").on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.close_search(window, cx)),
                ))
                .into_any_element(),
        )
    }

    fn render_item(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let open = self.open.as_ref().unwrap();
        let diff_view = self.mode == Mode::Diff && open.doc.has_diff;
        match &open.items[ix] {
            Item::Row(r) => self
                .render_row(*r, ix, diff_view, Side::Both, cx)
                .into_any_element(),
            Item::Pair { left, right } => {
                let half = |row: Option<usize>, side: Side, cx: &mut Context<Self>| match row {
                    Some(r) => self
                        .render_row(r, ix, diff_view, side, cx)
                        .into_any_element(),
                    // Nothing on this side: a quiet filler.
                    None => div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .bg(Theme::gutter_bg())
                        .into_any_element(),
                };
                let (left, right) = (*left, *right);
                div()
                    .h(theme::line_height())
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(half(left, Side::Old, cx))
                    .child(div().w(px(1.)).h_full().bg(Theme::border_strong()))
                    .child(half(right, Side::New, cx))
                    .into_any_element()
            }
            Item::Card { card, line, .. } => self
                .render_card_line(*card, *line, ix, diff_view)
                .into_any_element(),
            Item::Fold(range) => {
                let range = range.clone();
                let count = range.len();
                let gutter = gutter_w(diff_view);
                div()
                    .id(("fold", ix))
                    .h(theme::line_height())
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
                            .font_family(theme::ui_font())
                            .text_size(px(11.))
                            .text_color(Theme::cyan())
                            .hover(|s| s.bg(Theme::selected()))
                            .child("↕")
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
                        .font_family(theme::code_font())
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
                    .font_family(theme::code_font())
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_size(px(26.))
                    .text_color(Theme::on_accent())
                    .child("cl"),
            )
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Theme::text())
                    .child(if self.loading.is_some() {
                        "Loading…"
                    } else {
                        "codelens"
                    }),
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
        if let (Since::Pr, Some(f)) = (self.since, &self.pr) {
            left = left.child(item(format!(
                "PR #{}  {} \u{2192} {}",
                f.pr.number,
                if f.pr.head_ref.is_empty() {
                    "head"
                } else {
                    &f.pr.head_ref
                },
                f.pr.base_ref
            )));
        } else if let Some(branch) = &self.branch {
            left = left.child(item(format!("⎇  {branch}")));
        }
        if self.is_repo {
            left = left.child(item(format!("●  {} changed", self.changes.len())));
        }
        let mut right = div().flex().flex_row().items_center().gap_4();
        // Problems with settings.json or the chosen theme, or a short notice.
        let message = theme::notice()
            .or_else(|| crate::settings::get().error.clone())
            .or_else(|| theme::theme_error().map(|e| format!("Theme: {e} (using Midnight)")));
        if let Some(message) = message {
            right = right.child(item(message));
        }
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
                        .bg(theme::alpha(Theme::status_fg(), 0.18))
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(10.))
                        .child(match self.mode {
                            Mode::Diff if self.split_view() => "SPLIT",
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
            .text_color(Theme::status_fg())
            .child(left)
            .child(right)
    }
}

impl Workspace {
    fn render_row(
        &self,
        r: usize,
        ix: usize,
        diff_view: bool,
        side: Side,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let open = self.open.as_ref().unwrap();
        let row = &open.doc.rows[r];
        let has_diff = open.doc.has_diff;
        let modified_color = if row.modified {
            Theme::modified()
        } else {
            Theme::added()
        };
        let (bg, gutter_bg, bar, sign, num_color) = match row.kind {
            RowKind::Context => (None, Theme::gutter_bg(), None, " ", Theme::line_no()),
            RowKind::Added if diff_view => (
                Some(Theme::added_bg()),
                Theme::added_gutter(),
                Some(Theme::added()),
                "+",
                Theme::added(),
            ),
            RowKind::Added => (
                None,
                Theme::gutter_bg(),
                Some(modified_color),
                " ",
                modified_color,
            ),
            RowKind::Removed => (
                Some(Theme::removed_bg()),
                Theme::removed_gutter(),
                Some(Theme::removed()),
                "−",
                Theme::removed(),
            ),
        };
        let numbers = crate::settings::get().line_numbers;
        let line_no = |n: Option<u32>| {
            div()
                .w(px(if numbers { GUTTER_NUM_W } else { 0. }))
                .when(numbers, |d| {
                    d.pr(px(12.))
                        .flex()
                        .justify_end()
                        .child(n.map(|n| n.to_string()).unwrap_or_default())
                })
        };

        // Background layers, lowest first: changed words, search, selection.
        let mut layers: Vec<(std::ops::Range<usize>, Hsla)> = Vec::new();
        let show_emph = diff_view || row.kind == RowKind::Added;
        if show_emph {
            let emph = match row.kind {
                RowKind::Removed => Theme::removed_word(),
                _ => Theme::added_word(),
            };
            layers.extend(row.emph.iter().map(|range| (range.clone(), emph)));
        }
        if let Some(search) = &self.search {
            for (i, (mr, range)) in search.matches.iter().enumerate() {
                if *mr == r {
                    let current = search.current == Some(i);
                    let color = if current {
                        Theme::search_current()
                    } else {
                        Theme::search()
                    };
                    layers.push((range.clone(), color));
                }
            }
        }
        let selected = self
            .selection
            .and_then(|sel| sel.cols_in(r, row.text.len()));
        if let Some(cols) = &selected {
            layers.push((cols.clone(), Theme::selection()));
        }
        let highlights = highlight::compose(row.text.len(), &row.spans, &layers);
        let text =
            StyledText::new(SharedString::from(row.text.clone())).with_highlights(highlights);
        let layout = text.layout().clone();
        let layout_drag = layout.clone();
        let deletion_marker = has_diff && !diff_view && row.deleted_above;
        // A fully selected empty line still shows as selected.
        let whole_line_selected = selected
            .as_ref()
            .is_some_and(|c| row.text.is_empty() && c.start == 0)
            || self.selection.is_some_and(|sel| {
                let (a, b) = sel.ordered();
                a.row < r && r < b.row
            });

        div()
            .id(("row", ix * 3 + side as usize))
            .h(theme::line_height())
            .when(side == Side::Both, |d| {
                // At least as wide as the longest line, so the list can
                // scroll sideways to its end.
                let code_w = open.widest_len as f32 * self.char_w + 40.;
                d.w_full()
                    .min_w(px(gutter_w(diff_view) + 3. + 22. + code_w))
            })
            .when(side != Side::Both, |d| {
                d.flex_1().min_w_0().overflow_hidden()
            })
            .flex()
            .flex_row()
            .cursor_text()
            .when_some(bg, |d, bg| d.bg(bg))
            .when(bg.is_none(), |d| d.hover(|s| s.bg(Theme::row_hover())))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    let col = match layout.index_for_position(e.position) {
                        Ok(i) | Err(i) => i,
                    };
                    window.focus(&this.focus, cx);
                    this.select_start(Pos { row: r, col }, e.modifiers.shift, e.click_count, cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if !this.dragging {
                    return;
                }
                if e.pressed_button != Some(MouseButton::Left) {
                    this.dragging = false;
                    return;
                }
                let col = match layout_drag.index_for_position(e.position) {
                    Ok(i) | Err(i) => i,
                };
                this.select_drag(Pos { row: r, col }, cx);
            }))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .text_size(px(12.))
                    .text_color(num_color)
                    .bg(gutter_bg)
                    .map(|d| match side {
                        Side::Both if diff_view => {
                            d.child(line_no(row.old_no)).child(line_no(row.new_no))
                        }
                        Side::Both | Side::New => d.child(line_no(row.new_no)),
                        Side::Old => d.child(line_no(row.old_no)),
                    }),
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
            .map(|d| {
                let code = div()
                    .flex_none()
                    .min_w(px(8.))
                    .pr_8()
                    .whitespace_nowrap()
                    .text_color(Theme::text())
                    .when(whole_line_selected, |d| {
                        d.bg(theme::alpha(Theme::selection(), Theme::selection().a * 0.5))
                    })
                    .child(text);
                let blame = self.render_blame(r, side);
                if side == Side::Both {
                    d.child(code).children(blame)
                } else {
                    // Split halves share one sideways scroll, clipped to the half.
                    d.child(
                        div().flex_1().min_w_0().h_full().overflow_hidden().child(
                            div()
                                .flex()
                                .flex_row()
                                .ml(px(-self.split_x))
                                .child(code)
                                .children(blame),
                        ),
                    )
                }
            })
    }

    /// Who last changed the clicked line: shown after its text.
    fn render_blame(&self, r: usize, side: Side) -> Option<impl IntoElement> {
        if self.blame_row != Some(r) || !self.is_repo {
            return None;
        }
        let open = self.open.as_ref()?;
        let row = &open.doc.rows[r];
        // Unchanged lines show on both sides of a split; annotate the right.
        if side == Side::Old && row.kind == RowKind::Context {
            return None;
        }
        let (new_side, line) = match (side, row.new_no, row.old_no) {
            (Side::Old, _, Some(old)) => (false, old),
            (_, Some(new), _) => (true, new),
            (_, None, Some(old)) => (false, old),
            _ => return None,
        };
        let text = match &open.blame {
            None => "Loading blame\u{2026}".to_string(),
            Some(blame) => match blame.line(new_side, line) {
                None => return None,
                Some(b) if b.uncommitted() => "You \u{b7} Not committed yet".to_string(),
                Some(b) => format!(
                    "{} \u{b7} {} \u{b7} {} \u{b7} {}",
                    b.authors.join(", "),
                    ago(b.time.max(0) as u64),
                    b.commit,
                    b.summary
                ),
            },
        };
        Some(
            div()
                .flex_none()
                .ml(px(28.))
                .pr_8()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .font_family(theme::ui_font())
                .text_size(px(12.))
                .text_color(Theme::text_faint())
                .child(text),
        )
    }

    /// One line of an annotation card. Consecutive lines form one block.
    fn render_card_line(
        &self,
        card: usize,
        line: usize,
        ix: usize,
        diff_view: bool,
    ) -> impl IntoElement {
        let open = self.open.as_ref().unwrap();
        let card = &open.doc.cards[card];
        let last = line + 1 == card.lines.len();
        let (label, color) = match card.kind {
            CardKind::Overview => ("AI · FILE", Theme::cyan()),
            CardKind::Summary => ("AI · BLOCK", Theme::ai_card()),
            CardKind::Note => ("◆ AGENT", Theme::agent_card()),
        };
        let gutter = gutter_w(diff_view);
        div()
            .id(("card", ix))
            .h(theme::line_height())
            .w_full()
            .flex()
            .flex_row()
            .child(
                div()
                    .w(px(gutter + 3.))
                    .h_full()
                    .flex_none()
                    .bg(Theme::gutter_bg()),
            )
            .child(
                div()
                    .ml(px(14.))
                    .mr(px(24.))
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .bg(Hsla { a: 0.07, ..color })
                    .border_l_2()
                    .border_color(color)
                    .when(line == 0, |d| d.rounded_tr_md())
                    .when(last, |d| d.rounded_br_md())
                    .child(
                        div()
                            .w(px(74.))
                            .flex_none()
                            .pl(px(10.))
                            .font_family(theme::ui_font())
                            .text_size(px(9.5))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_color(color)
                            .child(if line == 0 { label } else { "" }),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .font_family(theme::ui_font())
                            .map(|d| {
                                // Details (flow, in → out, used in) are quieter.
                                if line >= card.detail_from {
                                    d.text_size(px(11.5)).text_color(Theme::text_muted())
                                } else {
                                    d.text_size(px(12.5)).text_color(c_text_soft())
                                }
                            })
                            .child(card.lines[line].clone()),
                    ),
            )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.note_char_width(window);
        let activity = self.render_activity_bar(cx);
        let sidebar = self.render_sidebar(cx);
        let tabs = self.render_tab_bar(cx);
        let crumbs = self.render_breadcrumbs(cx);
        let code = self.render_code(cx);
        let mut context = KeyContext::default();
        context.add("Workspace");
        if self.search_focus.is_focused(window) {
            context.add("searching");
        }
        if self.picker.is_some() || self.pr_picker.is_some() || self.finder.is_some() {
            context.add("picking");
        }
        let body = div()
            .size_full()
            .flex()
            .flex_col()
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
                            .children(self.render_explain_error(cx))
                            .child(div().flex_1().min_h_0().bg(Theme::editor_bg()).child(code)),
                    ),
            )
            .child(self.render_status());
        div()
            .key_context(context)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::toggle_mode))
            .on_action(cx.listener(Self::select_theme))
            .on_action(cx.listener(Self::toggle_settings))
            .on_action(cx.listener(Self::toggle_preview))
            .on_action(cx.listener(Self::toggle_split))
            .on_action(cx.listener(Self::open_pull_requests))
            .on_action(cx.listener(Self::search_everywhere))
            .on_action(cx.listener(Self::close_active_tab))
            .on_action(cx.listener(Self::next_change))
            .on_action(cx.listener(Self::prev_change))
            .on_action(cx.listener(Self::next_file))
            .on_action(cx.listener(Self::prev_file))
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::show_changes))
            .on_action(cx.listener(Self::show_files))
            .on_action(cx.listener(Self::scroll_up))
            .on_action(cx.listener(Self::scroll_down))
            .on_action(cx.listener(Self::scroll_left))
            .on_action(cx.listener(Self::scroll_right))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::scroll_top))
            .on_action(cx.listener(Self::scroll_bottom))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::open_search))
            .on_action(cx.listener(Self::explain))
            .on_action(cx.listener(Self::toggle_cards))
            .on_action(cx.listener(Self::toggle_since))
            .on_action(cx.listener(Self::open_folder))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .size_full()
            .bg(Theme::editor_bg())
            .text_color(Theme::text())
            .font_family(theme::ui_font())
            .text_size(theme::ui_size())
            .relative()
            .child(chrome::frame(
                window,
                self.title().into(),
                body.into_any_element(),
            ))
            .children(self.render_settings(cx))
            .children(self.render_picker(cx))
            .children(self.render_pr_picker(cx))
            .children(self.render_finder(cx))
    }
}

// ---- Pieces --------------------------------------------------------------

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

/// An icon button at the bottom of the activity bar (theme, settings).
fn icon_button(
    id: &'static str,
    icon: &'static str,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .h(px(44.))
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
                .when(active, |d| d.bg(Theme::accent_soft()))
                .hover(|s| s.bg(Theme::hover()))
                .child(gpui::svg().path(icon).size(px(19.)).text_color(if active {
                    Theme::text()
                } else {
                    Theme::text_muted()
                })),
        )
        .on_click(on_click)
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
        .font_family(theme::code_font())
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
        .font_family(theme::code_font())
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

fn truncate(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        flat.chars().take(max).collect::<String>() + "…"
    }
}

/// "just now", "3 min ago", "2 h ago".
fn ago(unix: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let secs = now.saturating_sub(unix);
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86399 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86400),
    }
}

fn c_text_soft() -> Hsla {
    Theme::text_soft()
}

/// Width of the line-number columns (two in diff view, none when
/// `editor.lineNumbers` is off).
fn gutter_w(diff_view: bool) -> f32 {
    if !crate::settings::get().line_numbers {
        return 0.;
    }
    if diff_view {
        GUTTER_NUM_W * 2.
    } else {
        GUTTER_NUM_W
    }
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
