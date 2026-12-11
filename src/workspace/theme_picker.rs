//! Color theme picker (Ctrl+K Ctrl+T), like VS Code's: type to filter, arrows
//! preview live, Enter keeps the theme, Escape restores the previous one.

use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::{SelectTheme, Workspace};
use crate::settings::{self, DAYLIGHT, MIDNIGHT};
use crate::theme::{self, Theme};
use crate::vscode_theme;

/// Rows shown at once.
const VISIBLE: usize = 12;

struct Entry {
    label: String,
    light: bool,
    source: &'static str,
}

pub(super) struct ThemePicker {
    query: String,
    entries: Vec<Entry>,
    filtered: Vec<usize>,
    selected: usize,
    /// Theme active when the picker opened, restored on Escape.
    original: String,
    pub(super) focus: FocusHandle,
}

impl ThemePicker {
    fn refilter(&mut self) {
        let words: Vec<String> = self
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        self.filtered = (0..self.entries.len())
            .filter(|&i| {
                let hay = self.entries[i].label.to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        self.selected = self
            .filtered
            .iter()
            .position(|&i| self.entries[i].label == self.original)
            .unwrap_or(0);
    }

    fn current(&self) -> Option<&Entry> {
        self.filtered.get(self.selected).map(|&i| &self.entries[i])
    }
}

/// The built-in themes, then every installed one.
fn entries(installed: Vec<vscode_theme::ThemeEntry>) -> Vec<Entry> {
    let mut entries = vec![
        Entry {
            label: MIDNIGHT.into(),
            light: false,
            source: "built-in",
        },
        Entry {
            label: DAYLIGHT.into(),
            light: true,
            source: "built-in",
        },
    ];
    entries.extend(installed.into_iter().map(|t| Entry {
        label: t.label,
        light: t.light,
        source: t.source,
    }));
    entries
}

impl Workspace {
    pub(super) fn select_theme(
        &mut self,
        _: &SelectTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut picker = ThemePicker {
            query: String::new(),
            entries: entries(vscode_theme::discover()),
            filtered: Vec::new(),
            selected: 0,
            original: theme::palette().name.clone(),
            focus: cx.focus_handle(),
        };
        picker.refilter();
        window.focus(&picker.focus, cx);
        self.picker = Some(picker);
        cx.notify();

        // Opens at once from the last scan; themes installed since then are
        // picked up by scanning again off the UI thread.
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async { vscode_theme::rescan() })
                .await;
            this.update(cx, |this, cx| {
                let Some(picker) = &mut this.picker else {
                    return;
                };
                let chosen = picker.current().map(|e| e.label.clone());
                picker.entries = entries(found);
                picker.refilter();
                if let Some(pos) = chosen.and_then(|label| {
                    picker
                        .filtered
                        .iter()
                        .position(|&i| picker.entries[i].label == label)
                }) {
                    picker.selected = pos;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn preview_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(entry) = self.picker.as_ref().and_then(ThemePicker::current)
            && theme::palette().name != entry.label
            && theme::preview(&entry.label)
        {
            cx.refresh_windows();
        }
    }

    fn close_picker(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        if let Some(entry) = keep.then(|| picker.current()).flatten() {
            let s = settings::get();
            // With "follow system" on, VS Code updates the preferred theme
            // for that brightness instead.
            let key = match (s.auto_detect, entry.light) {
                (false, _) => "workbench.colorTheme",
                (true, true) => "workbench.preferredLightColorTheme",
                (true, false) => "workbench.preferredDarkColorTheme",
            };
            if let Err(err) = settings::write_string(key, &entry.label) {
                theme::set_notice(format!("Could not save the theme: {err}"));
            }
        }
        theme::invalidate();
        theme::settings_changed(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn picker_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let Some(picker) = &mut self.picker else {
            return;
        };
        let ctrl = ks.modifiers.control || ks.modifiers.platform;
        let n = picker.filtered.len();
        match ks.key.as_str() {
            "escape" => return self.close_picker(false, window, cx),
            "enter" => return self.close_picker(true, window, cx),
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
                picker.refilter();
            }
            _ => match &ks.key_char {
                Some(ch) if !ctrl && !ch.chars().any(char::is_control) => {
                    picker.query.push_str(ch);
                    picker.refilter();
                }
                _ => return,
            },
        }
        cx.stop_propagation();
        self.preview_selected(cx);
        cx.notify();
    }

    pub(super) fn render_picker(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.picker.as_ref()?;
        let n = picker.filtered.len();
        let start = (picker.selected + 1).saturating_sub(VISIBLE);
        let rows = picker
            .filtered
            .iter()
            .enumerate()
            .skip(start)
            .take(VISIBLE)
            .map(|(pos, &i)| {
                let entry = &picker.entries[i];
                let active = pos == picker.selected;
                let kind = if entry.light { "light" } else { "dark" };
                div()
                    .id(("theme", i))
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
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(if active {
                                Theme::text()
                            } else {
                                Theme::text_soft()
                            })
                            .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(entry.label.clone()),
                    )
                    .when(entry.label == picker.original, |d| {
                        d.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(Theme::cyan())
                                .child("current"),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(Theme::text_muted())
                            .child(format!("{kind} \u{b7} {}", entry.source)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if let Some(p) = &mut this.picker {
                                p.selected = pos;
                            }
                            this.close_picker(true, window, cx);
                        }),
                    )
            });

        let panel = div()
            .id("theme-picker")
            .key_context("ThemePicker")
            .track_focus(&picker.focus)
            .on_key_down(cx.listener(|this, e, window, cx| this.picker_key(e, window, cx)))
            // Clicks inside the panel must not reach the backdrop.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(560.))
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
                                .child("Select Color Theme (type to filter, \u{2191}\u{2193} to preview)"),
                        )
                    }),
            )
            .children(rows)
            .when(n == 0, |d| {
                d.child(
                    div()
                        .h(px(30.))
                        .px_3()
                        .flex()
                        .items_center()
                        .text_color(Theme::text_muted())
                        .child("No matching themes"),
                )
            })
            .child(
                div()
                    .mt_1()
                    .px_3()
                    .text_size(px(11.))
                    .text_color(Theme::text_faint())
                    .child(format!(
                        "{n} themes \u{b7} from VS Code, Cursor, Windsurf, VSCodium and codelens install-theme"
                    )),
            );

        Some(
            div()
                .id("theme-picker-backdrop")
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
                    cx.listener(|this, _, window, cx| this.close_picker(false, window, cx)),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}
