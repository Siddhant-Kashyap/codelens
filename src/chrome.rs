//! Window frame. Where the compositor leaves decorations to the app (GNOME
//! on Wayland), codelens draws its own title bar and resize edges, so the
//! window can always be moved, resized, maximized and closed.

use gpui::{
    AnyElement, CursorStyle, Decorations, Div, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, ResizeEdge, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, px,
};

use crate::theme::{self, Theme};

pub const TITLEBAR_H: f32 = 36.;
const EDGE: f32 = 5.;

/// Wraps `body` with a title bar and resize edges when the app must draw them.
pub fn frame(window: &Window, title: SharedString, body: AnyElement) -> AnyElement {
    let Decorations::Client { .. } = window.window_decorations() else {
        return body;
    };
    let maximized = window.is_maximized();
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .bg(Theme::chrome())
        .child(titlebar(title, maximized))
        .child(div().flex_1().min_h_0().child(body))
        .when(!maximized, |d| d.children(resize_edges()))
        .into_any_element()
}

fn titlebar(title: SharedString, maximized: bool) -> impl IntoElement {
    let button = |id: &'static str, icon: Div, danger: bool| {
        div()
            .id(id)
            .w(px(46.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(Theme::text_muted())
            .hover(move |s| {
                if danger {
                    s.bg(theme::c(0xe5484d)).text_color(gpui::white())
                } else {
                    s.bg(Theme::hover()).text_color(Theme::text())
                }
            })
            // Don't start a window drag from a button.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(icon)
    };
    let line = || div().w(px(10.)).h(px(1.)).bg(gpui::white().opacity(0.75));
    let square = || {
        div()
            .size(px(10.))
            .border_1()
            .border_color(gpui::white().opacity(0.75))
            .rounded(px(1.))
    };
    let cross = || div().text_size(px(16.)).line_height(px(16.)).child("×");

    div()
        .id("titlebar")
        .h(px(TITLEBAR_H))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .bg(Theme::chrome())
        .border_b_1()
        .border_color(Theme::border())
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count >= 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
        .child(
            div()
                .ml(px(12.))
                .size(px(18.))
                .rounded(px(5.))
                .bg(Theme::logo_gradient())
                .flex()
                .items_center()
                .justify_center()
                .font_family(theme::CODE_FONT)
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_size(px(9.))
                .text_color(Theme::chrome())
                .child("cl"),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .justify_center()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(Theme::text_muted())
                .child(title),
        )
        .child(button("win-min", line(), false).on_click(|_, window, _| window.minimize_window()))
        .child(
            button(
                "win-max",
                if maximized {
                    square().size(px(9.))
                } else {
                    square()
                },
                false,
            )
            .on_click(|_, window, _| window.zoom_window()),
        )
        .child(button("win-close", cross(), true).on_click(|_, window, _| window.remove_window()))
}

fn resize_edges() -> Vec<AnyElement> {
    let zone = |edge: ResizeEdge, cursor: CursorStyle| {
        div()
            .absolute()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.start_window_resize(edge);
            })
    };
    let (e, c) = (px(EDGE), px(EDGE * 2.));
    vec![
        zone(ResizeEdge::Top, CursorStyle::ResizeUpDown)
            .top_0()
            .left(c)
            .right(c)
            .h(e),
        zone(ResizeEdge::Bottom, CursorStyle::ResizeUpDown)
            .bottom_0()
            .left(c)
            .right(c)
            .h(e),
        zone(ResizeEdge::Left, CursorStyle::ResizeLeftRight)
            .left_0()
            .top(c)
            .bottom(c)
            .w(e),
        zone(ResizeEdge::Right, CursorStyle::ResizeLeftRight)
            .right_0()
            .top(c)
            .bottom(c)
            .w(e),
        zone(ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight)
            .top_0()
            .left_0()
            .size(c),
        zone(ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft)
            .top_0()
            .right_0()
            .size(c),
        zone(ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft)
            .bottom_0()
            .left_0()
            .size(c),
        zone(ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight)
            .bottom_0()
            .right_0()
            .size(c),
    ]
    .into_iter()
    .map(IntoElement::into_any_element)
    .collect()
}
