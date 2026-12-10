//! In-app Settings screen (gear button or Ctrl+,). Every control writes to
//! `settings.json`, so the file and the screen always agree.

use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use serde_json::Value;

use super::{OpenSettings, SelectTheme, Workspace};
use crate::settings;
use crate::theme::{self, Theme};

impl Workspace {
    pub(super) fn toggle_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_open = !self.settings_open;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn set(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        match settings::write_value(key, &value) {
            Ok(()) => theme::settings_changed(cx),
            Err(err) => theme::set_notice(format!("Could not save settings: {err}")),
        }
        cx.notify();
    }

    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.settings_open {
            return None;
        }
        let s = settings::get();
        let auto_height = (s.line_height - (s.code_size * 1.63).round()).abs() < 0.5;

        let theme_button = button("set-theme", &theme::palette().name)
            .min_w(px(220.))
            .justify_between()
            .child(div().text_color(Theme::text_muted()).child("\u{25be}"))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.settings_open = false;
                this.select_theme(&SelectTheme, window, cx);
            }));

        let body = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section("Appearance"))
            .child(row(
                "Color theme",
                "Built-in or any installed VS Code theme. Ctrl+K Ctrl+T",
                theme_button.into_any_element(),
            ))
            .child(row(
                "Follow system light/dark",
                if s.auto_detect {
                    format!(
                        "Dark: {} \u{b7} Light: {}",
                        s.preferred_dark, s.preferred_light
                    )
                } else {
                    "Switch themes with the system appearance".to_string()
                },
                toggle("set-auto", s.auto_detect)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let on = !settings::get().auto_detect;
                        this.set("window.autoDetectColorScheme", on.into(), cx);
                    }))
                    .into_any_element(),
            ))
            .child(section("Editor"))
            .child(row(
                "Font size",
                format!("editor.fontSize \u{b7} {}", s.code_fonts.join(", ")),
                stepper(
                    "set-font",
                    format_num(s.code_size),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        let v = (settings::get().code_size - 0.5).max(8.);
                        this.set("editor.fontSize", num(v), cx);
                    }),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        let v = (settings::get().code_size + 0.5).min(32.);
                        this.set("editor.fontSize", num(v), cx);
                    }),
                ),
            ))
            .child(row(
                "Line height",
                if auto_height {
                    "Automatic (from the font size)".to_string()
                } else {
                    "Pixels \u{b7} Set to automatic with \u{21ba}".to_string()
                },
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .when(!auto_height, |d| {
                        d.child(button("set-lh-auto", "\u{21ba}").on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.set("editor.lineHeight", 0.into(), cx);
                            },
                        )))
                    })
                    .child(stepper(
                        "set-lh",
                        format_num(s.line_height),
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            let v = (settings::get().line_height - 1.).max(12.);
                            this.set("editor.lineHeight", num(v), cx);
                        }),
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            let v = (settings::get().line_height + 1.).min(48.);
                            this.set("editor.lineHeight", num(v), cx);
                        }),
                    ))
                    .into_any_element(),
            ))
            .child(row(
                "Tab size",
                "Columns per tab character",
                stepper(
                    "set-tab",
                    s.tab_size.to_string(),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        let v = settings::get().tab_size.saturating_sub(1).max(1);
                        this.set("editor.tabSize", v.into(), cx);
                    }),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        let v = (settings::get().tab_size + 1).min(8);
                        this.set("editor.tabSize", v.into(), cx);
                    }),
                ),
            ))
            .child(row(
                "Line numbers",
                "editor.lineNumbers",
                toggle("set-lines", s.line_numbers)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let on = !settings::get().line_numbers;
                        this.set(
                            "editor.lineNumbers",
                            (if on { "on" } else { "off" }).into(),
                            cx,
                        );
                    }))
                    .into_any_element(),
            ))
            .child(row(
                "Open changed files in",
                "codelens.defaultView \u{b7} applies to newly opened windows",
                segmented(
                    !s.default_full,
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set("codelens.defaultView", "diff".into(), cx);
                    }),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set("codelens.defaultView", "full".into(), cx);
                    }),
                ),
            ))
            .child(row(
                "Diff layout",
                "diffEditor.renderSideBySide \u{b7} or press S",
                segmented_labels(
                    ("Unified", "Split"),
                    !s.split,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.set_split(false, cx)),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.set_split(true, cx)),
                ),
            ))
            .child(section("Interface"))
            .child(row(
                "Interface font size",
                format!("codelens.ui.fontSize \u{b7} {}", s.ui_fonts.join(", ")),
                stepper(
                    "set-ui",
                    format_num(s.ui_size),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        let v = (settings::get().ui_size - 0.5).max(10.);
                        this.set("codelens.ui.fontSize", num(v), cx);
                    }),
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        let v = (settings::get().ui_size + 0.5).min(20.);
                        this.set("codelens.ui.fontSize", num(v), cx);
                    }),
                ),
            ))
            .child(section("AI"))
            .child(row(
                "AI tool for Explain",
                "codelens.ai.command \u{b7} click to switch between installed tools",
                {
                    let installed = crate::ai::installed();
                    let label = match s.ai_command.trim() {
                        "" | "auto" => match installed.first() {
                            Some(p) => format!("Auto \u{b7} {}", p.name),
                            None => "Auto \u{b7} none installed".to_string(),
                        },
                        id => crate::ai::PRESETS
                            .iter()
                            .find(|p| p.id == id)
                            .map_or_else(|| id.to_string(), |p| p.name.to_string()),
                    };
                    button("set-ai", &label)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            // Auto, then each installed tool, then Auto again.
                            let ids: Vec<&str> =
                                crate::ai::installed().iter().map(|p| p.id).collect();
                            let current = settings::get().ai_command.clone();
                            let next = match ids.iter().position(|id| *id == current.trim()) {
                                Some(i) if i + 1 < ids.len() => ids[i + 1],
                                Some(_) => "",
                                None if current.trim().is_empty() => {
                                    ids.first().copied().unwrap_or("")
                                }
                                None => "",
                            };
                            this.set("codelens.ai.command", next.into(), cx);
                        }))
                        .into_any_element()
                },
            ))
            .child(row(
                "Detect turns automatically",
                "codelens.turns.auto \u{b7} for AI tools without hooks",
                toggle("set-turns", s.auto_turns)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        let on = !settings::get().auto_turns;
                        this.set("codelens.turns.auto", on.into(), cx);
                    }))
                    .into_any_element(),
            ))
            .child(section("Files"))
            .child(row(
                "Hidden from the file tree",
                "files.exclude \u{b7} edit in settings.json",
                div()
                    .max_w(px(260.))
                    .text_color(Theme::text_muted())
                    .font_family(theme::GLYPH_FONT)
                    .text_size(px(11.5))
                    .child(if s.files_exclude.is_empty() {
                        "none".to_string()
                    } else {
                        s.files_exclude.join("  ")
                    })
                    .into_any_element(),
            ));

        let footer = div()
            .mt_3()
            .pt_3()
            .border_t_1()
            .border_color(Theme::border())
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                button("set-json", "Open settings.json").on_click(|_, _, _| {
                    settings::open_in_editor();
                }),
            )
            .child(
                button("set-vsix", "Install theme from .vsix\u{2026}").on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(super::InstallTheme), cx);
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(11.))
                    .text_color(Theme::text_faint())
                    .child(settings::path().display().to_string()),
            );

        let panel = div()
            .id("settings-panel")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(720.))
            .max_h(px(720.))
            .overflow_y_scroll()
            .p_5()
            .rounded_xl()
            .bg(Theme::raised())
            .border_1()
            .border_color(Theme::border_strong())
            .shadow_lg()
            .font_family(theme::ui_font())
            .text_size(px(13.))
            .text_color(Theme::text())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .mb_2()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(button("set-close", "\u{d7}").on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| {
                            this.settings_open = false;
                            cx.notify();
                        },
                    ))),
            )
            .child(body)
            .child(footer);

        Some(
            div()
                .id("settings-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(theme::alpha(gpui::black(), 0.35))
                .flex()
                .flex_col()
                .items_center()
                .pt(px(56.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.settings_open = false;
                        cx.notify();
                    }),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}

/// Whole numbers without a trailing ".0".
fn format_num(v: f32) -> String {
    if v.fract().abs() < 0.01 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

fn num(v: f32) -> Value {
    if v.fract().abs() < 0.01 {
        Value::from(v.round() as i64)
    } else {
        Value::from((v as f64 * 10.).round() / 10.)
    }
}

fn section(title: &'static str) -> Div {
    div()
        .mt_4()
        .mb_1()
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .text_color(Theme::cyan())
        .child(title.to_uppercase())
}

fn row(title: &'static str, hint: impl Into<String>, control: AnyElement) -> Div {
    div()
        .py_2()
        .px_3()
        .rounded_lg()
        .flex()
        .flex_row()
        .items_center()
        .gap_4()
        .hover(|s| s.bg(Theme::hover()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::MEDIUM).child(title))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(Theme::text_muted())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(hint.into()),
                ),
        )
        .child(control)
}

fn button(id: &'static str, label: &str) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(28.))
        .px_3()
        .rounded_md()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .bg(Theme::editor_bg())
        .border_1()
        .border_color(Theme::border_strong())
        .hover(|s| s.border_color(Theme::cyan()))
        .child(label.to_string())
}

fn toggle(id: &'static str, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(38.))
        .h(px(22.))
        .rounded_full()
        .p(px(3.))
        .flex()
        .flex_row()
        .when(on, |d| d.justify_end())
        .cursor_pointer()
        .when(on, |d| d.bg(Theme::accent_gradient()))
        .when(!on, |d| d.bg(Theme::border_strong()))
        .child(div().size(px(16.)).rounded_full().bg(gpui::white()))
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>;

fn stepper(
    id: &'static str,
    value: String,
    down: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    up: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let (down, up): (Click, Click) = (Box::new(down), Box::new(up));
    let step = |suffix: &'static str, glyph: &'static str, handler: Click| {
        div()
            .id((id, usize::from(suffix != "-")))
            .w(px(28.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(Theme::text_muted())
            .hover(|s| s.bg(Theme::hover()).text_color(Theme::text()))
            .child(glyph)
            .on_click(handler)
    };
    div()
        .h(px(28.))
        .rounded_md()
        .border_1()
        .border_color(Theme::border_strong())
        .bg(Theme::editor_bg())
        .flex()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .child(step("-", "\u{2212}", down))
        .child(
            div()
                .w(px(48.))
                .flex()
                .justify_center()
                .font_family(theme::GLYPH_FONT)
                .text_size(px(12.5))
                .child(value),
        )
        .child(step("+", "+", up))
        .into_any_element()
}

fn segmented(
    first: bool,
    on_first: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_second: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    segmented_labels(("Diff", "Full"), first, on_first, on_second)
}

fn segmented_labels(
    labels: (&'static str, &'static str),
    first: bool,
    on_first: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_second: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let seg = |id: &'static str, label: &'static str, active: bool| {
        div()
            .id(id)
            .h(px(24.))
            .px_3()
            .rounded_md()
            .flex()
            .items_center()
            .cursor_pointer()
            .when(active, |d| {
                d.bg(Theme::accent_gradient())
                    .text_color(Theme::on_accent())
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!active, |d| {
                d.text_color(Theme::text_muted())
                    .hover(|s| s.text_color(Theme::text()))
            })
            .child(label)
    };
    div()
        .p(px(2.))
        .rounded_lg()
        .bg(Theme::editor_bg())
        .border_1()
        .border_color(Theme::border_strong())
        .flex()
        .flex_row()
        .child(seg(ids(labels.0), labels.0, first).on_click(on_first))
        .child(seg(ids(labels.1), labels.1, !first).on_click(on_second))
        .into_any_element()
}

/// A stable element id for a segment label.
fn ids(label: &'static str) -> &'static str {
    match label {
        "Diff" => "set-diff",
        "Full" => "set-full",
        "Unified" => "set-unified",
        _ => "set-split",
    }
}
