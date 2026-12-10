//! Fonts bundled into the binary, so codelens looks the same on any machine.

use std::borrow::Cow;

use gpui::App;

macro_rules! font {
    ($file:literal) => {
        Cow::Borrowed(include_bytes!(concat!("../assets/fonts/", $file)).as_slice())
    };
}

pub fn load(cx: &App) {
    let fonts = vec![
        font!("JetBrainsMono-Regular.ttf"),
        font!("JetBrainsMono-Medium.ttf"),
        font!("JetBrainsMono-SemiBold.ttf"),
        font!("JetBrainsMono-Bold.ttf"),
        font!("JetBrainsMono-ExtraBold.ttf"),
        font!("JetBrainsMono-Italic.ttf"),
        font!("Inter-Regular.otf"),
        font!("Inter-Medium.otf"),
        font!("Inter-SemiBold.otf"),
        font!("Inter-Bold.otf"),
        font!("Inter-ExtraBold.otf"),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        log::warn!("failed to load bundled fonts: {err:#}");
    }
}
