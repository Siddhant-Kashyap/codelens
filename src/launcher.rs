//! Start screen when codelens is opened without a folder (e.g. from the app
//! menu): recent projects and "Open Folder…".

use std::path::PathBuf;

use gpui::{
    App, ClickEvent, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
    px,
};

use crate::chrome;
use crate::theme::{self, Theme};
use crate::workspace::{self, OpenFolder, Workspace};

pub struct Launcher {
    recent: Vec<PathBuf>,
    focus: FocusHandle,
}

impl Launcher {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Launcher {
            recent: crate::recent::list(),
            focus: cx.focus_handle(),
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }
}

/// Shows the folder picker, then opens the choice in this window.
pub fn prompt_and_open<V: 'static>(window: &mut Window, cx: &mut Context<V>) {
    let rx = workspace::folder_prompt(cx);
    cx.spawn_in(window, async move |_, cx| {
        let Ok(Ok(Some(paths))) = rx.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        cx.update(|window, cx| open_in_window(path, window, cx))
            .ok();
    })
    .detach();
}

/// Replaces the window's content with a workspace for `path`.
pub fn open_in_window(path: PathBuf, window: &mut Window, cx: &mut App) {
    let view = window.replace_root(cx, |_, cx| Workspace::new(path, cx));
    let (title, focus) = {
        let ws = view.read(cx);
        (ws.title(), ws.focus_handle().clone())
    };
    window.set_window_title(&title);
    window.focus(&focus, cx);
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let recent = self.recent.iter().enumerate().map(|(ix, path)| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let parent = path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let path = path.clone();
            div()
                .id(("recent", ix))
                .w_full()
                .px_3()
                .py(px(8.))
                .rounded_md()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .hover(|s| s.bg(Theme::hover()))
                .child(
                    div()
                        .text_color(Theme::text())
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.))
                        .text_color(Theme::text_faint())
                        .child(parent),
                )
                .on_click(move |_: &ClickEvent, window, cx| {
                    open_in_window(path.clone(), window, cx)
                })
        });

        let body = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(Theme::editor_bg())
            .child(
                div()
                    .w(px(460.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_5()
                    .child(
                        div()
                            .size(px(72.))
                            .rounded_2xl()
                            .bg(Theme::logo_gradient())
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_family(theme::code_font())
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_size(px(30.))
                            .text_color(Theme::on_accent())
                            .child("cl"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("codelens"),
                            )
                            .child(
                                div()
                                    .text_color(Theme::text_muted())
                                    .child("Read what your agents changed."),
                            ),
                    )
                    .child(
                        div()
                            .id("open-folder")
                            .px_5()
                            .h(px(36.))
                            .rounded_lg()
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .bg(Theme::accent_gradient())
                            .text_color(Theme::on_accent())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Open Folder…")
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .opacity(0.7)
                                    .child(workspace::cmd_label("O")),
                            )
                            .on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
                                prompt_and_open(window, cx)
                            })),
                    )
                    .when(!self.recent.is_empty(), |d| {
                        d.child(
                            div()
                                .w_full()
                                .mt_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .px_3()
                                        .pb_1()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(Theme::text_muted())
                                        .child("RECENT"),
                                )
                                .children(recent),
                        )
                    }),
            );

        div()
            .key_context("Launcher")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &OpenFolder, window, cx| prompt_and_open(window, cx)))
            .size_full()
            .font_family(theme::ui_font())
            .text_size(theme::ui_size())
            .text_color(Theme::text())
            .child(chrome::frame(
                window,
                "codelens".into(),
                body.into_any_element(),
            ))
    }
}
