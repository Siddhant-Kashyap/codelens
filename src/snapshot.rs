//! Developer tool: renders the real UI headlessly and writes a PNG.
//!
//! cargo run --features snapshot -- --snapshot <repo> <out.png> [action ...]
//!
//! Actions are dispatched in order before the capture, e.g.
//! `codelens::ToggleMode` or `codelens::NextChange`.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{AppContext as _, HeadlessAppContext, px, size};

use crate::workspace::{self, Workspace};

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let [repo, out, actions @ ..] = args else {
        anyhow::bail!("usage: --snapshot <repo> <out.png> [action ...]");
    };
    let repo = PathBuf::from(repo).canonicalize()?;

    let text_system = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Inter"));
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    cx.allow_parking();
    cx.update(workspace::bind_keys);

    let window = cx.open_window(size(px(1440.), px(900.)), |window, cx| {
        let view = cx.new(|cx| Workspace::new(repo, cx));
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
        view
    })?;
    let handle = window.into();
    settle(&mut cx);

    for name in actions {
        let action = cx.update(|cx| cx.build_action(name, None))?;
        cx.update_window(handle, |_, window, cx| window.dispatch_action(action, cx))?;
        settle(&mut cx);
    }

    let image = cx.capture_screenshot(handle)?;
    image.save(out)?;
    println!("wrote {out} ({}x{})", image.width(), image.height());
    Ok(())
}

/// Lets background loads finish and draws a frame.
fn settle(cx: &mut HeadlessAppContext) {
    for _ in 0..5 {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(60));
        cx.advance_clock(std::time::Duration::from_millis(200));
    }
    cx.run_until_parked();
}
