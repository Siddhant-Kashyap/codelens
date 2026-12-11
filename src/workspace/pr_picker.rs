//! Pull request picker (Shift+P): lists open pull requests via the GitHub
//! CLI; type to filter, or type a number to open any PR, open or merged.

use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Styled, Task, Window, div, prelude::FluentBuilder, px,
};

use super::{OpenPullRequests, PrStatus, Since, Workspace};
use crate::pr::{self, PullRequest};
use crate::theme::{self, Theme};

/// Rows shown at once.
const VISIBLE: usize = 12;

enum List {
    Loading,
    Ready(Vec<PullRequest>),
    /// Listing failed (no gh, not signed in); typing a number still works.
    Failed(String),
}

pub(super) struct PrPicker {
    query: String,
    list: List,
    selected: usize,
    pub(super) focus: FocusHandle,
    _task: Option<Task<()>>,
}

/// One row of the picker.
#[derive(Clone)]
enum Choice {
    /// A number typed that isn't in the list.
    Number(u32),
    Pr(PullRequest),
}

impl Choice {
    fn number(&self) -> u32 {
        match self {
            Choice::Number(n) => *n,
            Choice::Pr(pr) => pr.number,
        }
    }
}

impl PrPicker {
    fn choices(&self) -> Vec<Choice> {
        let query = self.query.trim().trim_start_matches('#');
        let typed: Option<u32> = query.parse().ok().filter(|&n| n > 0);
        let prs: &[PullRequest] = match &self.list {
            List::Ready(prs) => prs,
            _ => &[],
        };
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut out: Vec<Choice> = prs
            .iter()
            .filter(|pr| {
                let hay = format!("{} {} {} {}", pr.number, pr.title, pr.author, pr.head_ref)
                    .to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .cloned()
            .map(Choice::Pr)
            .collect();
        if let Some(n) = typed
            && !prs.iter().any(|pr| pr.number == n)
        {
            out.insert(0, Choice::Number(n));
        }
        out
    }
}

impl Workspace {
    pub(super) fn open_pull_requests(
        &mut self,
        _: &OpenPullRequests,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_repo {
            theme::set_notice("Pull requests need a git repository".to_string());
            cx.notify();
            return;
        }
        let root = self.root.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { pr::list(&root) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(picker) = &mut this.pr_picker {
                    picker.list = match result {
                        Ok(prs) => List::Ready(prs),
                        Err(err) => List::Failed(format!("{err:#}")),
                    };
                    picker.selected = 0;
                    cx.notify();
                }
            })
            .ok();
        });
        let picker = PrPicker {
            query: String::new(),
            list: List::Loading,
            selected: 0,
            focus: cx.focus_handle(),
            _task: Some(task),
        };
        window.focus(&picker.focus, cx);
        self.settings_open = false;
        self.pr_picker = Some(picker);
        cx.notify();
    }

    fn close_pr_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pr_picker = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Fetches pull request `number` and shows its diff.
    pub(super) fn open_pr(&mut self, number: u32, cx: &mut Context<Self>) {
        let root = self.root.clone();
        self.pr_status = Some(PrStatus::Fetching(number));
        self.tab = super::Tab::Changes;
        cx.notify();
        self.pr_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { pr::fetch(&root, number) })
                .await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(fetched) => {
                        this.pr_status = None;
                        this.pr = Some(fetched);
                        this.show_since(Since::Pr, cx);
                        // Review a PR side by side, like GitHub's split diff.
                        if !crate::settings::get().split {
                            this.set_split(true, cx);
                        }
                    }
                    Err(err) => this.pr_status = Some(PrStatus::Failed(format!("{err:#}"))),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Back from a pull request to the local changes.
    pub(super) fn close_pr(&mut self, cx: &mut Context<Self>) {
        self.pr_task = None;
        self.pr_status = None;
        if self.pr.take().is_some() || self.since == Since::Pr {
            self.show_since(Since::Commit, cx);
        }
        cx.notify();
    }

    /// Switches what the Changes list compares against, starting afresh.
    fn show_since(&mut self, since: Since, cx: &mut Context<Self>) {
        self.since = since;
        self.first_load = true;
        self.open = None;
        self.loading = None;
        self.tabs.clear();
        self.tab_rows.clear();
        self.changes.clear();
        self.refresh(cx);
    }

    fn pr_picker_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let Some(picker) = &mut self.pr_picker else {
            return;
        };
        let ctrl = ks.modifiers.control || ks.modifiers.platform;
        let n = picker.choices().len();
        match ks.key.as_str() {
            "escape" => return self.close_pr_picker(window, cx),
            "enter" => {
                let choice = picker.choices().get(picker.selected).cloned();
                self.close_pr_picker(window, cx);
                if let Some(choice) = choice {
                    self.open_pr(choice.number(), cx);
                }
                return;
            }
            "up" if n > 0 => picker.selected = (picker.selected + n - 1) % n,
            "down" if n > 0 => picker.selected = (picker.selected + 1) % n,
            "pageup" => picker.selected = picker.selected.saturating_sub(VISIBLE),
            "pagedown" if n > 0 => picker.selected = (picker.selected + VISIBLE).min(n - 1),
            "backspace" => {
                if ctrl {
                    picker.query.clear();
                } else {
                    picker.query.pop();
                }
                picker.selected = 0;
            }
            _ => match &ks.key_char {
                Some(ch) if !ctrl && !ch.chars().any(char::is_control) => {
                    picker.query.push_str(ch);
                    picker.selected = 0;
                }
                _ => return,
            },
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn render_pr_picker(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.pr_picker.as_ref()?;
        let choices = picker.choices();
        let start = (picker.selected + 1).saturating_sub(VISIBLE);
        let current = self.pr.as_ref().map(|p| p.pr.number);
        let rows = choices
            .iter()
            .enumerate()
            .skip(start)
            .take(VISIBLE)
            .map(|(pos, choice)| {
                let active = pos == picker.selected;
                let number = choice.number();
                let (title, detail, draft) = match choice {
                    Choice::Number(n) => (
                        format!("Open pull request #{n}"),
                        "fetch it from GitHub".to_string(),
                        false,
                    ),
                    Choice::Pr(pr) => (
                        pr.title.clone(),
                        format!(
                            "{} \u{b7} {} \u{2192} {}",
                            pr.author, pr.head_ref, pr.base_ref
                        ),
                        pr.draft,
                    ),
                };
                div()
                    .id(("pr", pos))
                    .h(px(30.))
                    .px_3()
                    .rounded_md()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(active, |d| d.bg(Theme::selected()))
                    .when(!active, |d| d.hover(|s| s.bg(Theme::hover())))
                    .child(
                        div()
                            .w(px(48.))
                            .flex_none()
                            .font_family(theme::code_font())
                            .text_color(Theme::cyan())
                            .child(format!("#{number}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(if active {
                                Theme::text()
                            } else {
                                Theme::text_soft()
                            })
                            .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(title),
                    )
                    .when(draft, |d| {
                        d.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Theme::text_faint())
                                .child("draft"),
                        )
                    })
                    .when(current == Some(number), |d| {
                        d.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Theme::cyan())
                                .child("open"),
                        )
                    })
                    .child(
                        div()
                            .max_w(px(230.))
                            .flex_none()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(10.5))
                            .text_color(Theme::text_muted())
                            .child(detail),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.close_pr_picker(window, cx);
                            this.open_pr(number, cx);
                        }),
                    )
            })
            .collect::<Vec<_>>();
        let empty = rows.is_empty();
        let footer = match &picker.list {
            List::Loading => "Loading open pull requests\u{2026}".to_string(),
            List::Ready(prs) if prs.is_empty() => {
                "No open pull requests \u{b7} type a number to open a closed or merged one"
                    .to_string()
            }
            List::Ready(prs) => format!(
                "{} open \u{b7} type to filter, or a number for any PR \u{b7} Enter opens",
                prs.len()
            ),
            List::Failed(err) => err.clone(),
        };

        let panel = div()
            .id("pr-picker")
            .key_context("PrPicker")
            .track_focus(&picker.focus)
            .on_key_down(cx.listener(|this, e, window, cx| this.pr_picker_key(e, window, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(680.))
            .p_2()
            .rounded_lg()
            .bg(Theme::raised())
            .border_1()
            .border_color(Theme::border_strong())
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_1()
            .font_family(theme::ui_font())
            .text_size(px(12.5))
            .child(
                div()
                    .h(px(32.))
                    .px_3()
                    .rounded_md()
                    .bg(Theme::editor_bg())
                    .border_1()
                    .border_color(Theme::accent_border())
                    .flex()
                    .flex_row()
                    .items_center()
                    .text_color(Theme::text())
                    .child(picker.query.clone())
                    .child(div().ml(px(1.)).w(px(1.5)).h(px(15.)).bg(Theme::cyan()))
                    .when(picker.query.is_empty(), |d| {
                        d.child(
                            div()
                                .ml_1()
                                .text_color(Theme::text_faint())
                                .child("Open a pull request (type to filter, or a PR number)"),
                        )
                    }),
            )
            .children(rows)
            .when(empty && matches!(picker.list, List::Ready(_)), |d| {
                d.child(
                    div()
                        .h(px(30.))
                        .px_3()
                        .flex()
                        .items_center()
                        .text_color(Theme::text_muted())
                        .child("No matching pull requests"),
                )
            })
            .child(
                div()
                    .mt_1()
                    .px_3()
                    .text_size(px(11.))
                    .text_color(if matches!(picker.list, List::Failed(_)) {
                        Theme::text_muted()
                    } else {
                        Theme::text_faint()
                    })
                    .child(footer),
            );

        Some(
            div()
                .id("pr-picker-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .pt(px(64.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_pr_picker(window, cx)),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}
