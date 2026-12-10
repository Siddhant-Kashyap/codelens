//! Developer tool: renders the real UI headlessly and writes a PNG.
//!
//! cargo run --features snapshot -- --snapshot <repo> <out.png> [action ...]
//!
//! Steps run in order before the capture:
//! - an action name, e.g. `codelens::ToggleMode` or `codelens::NextChange`
//! - `keys:ctrl-f t o d o` types keystrokes (as if pressed)
//! - `wait:<seconds>` lets background work (e.g. an Explain call) finish
//! - `append:<rel path>=<text>` appends a line to a file in the repo, to
//!   exercise live refresh; `\n` in the text becomes a newline

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{AppContext as _, HeadlessAppContext, Keystroke, px, size};

use crate::workspace::{self, Workspace};

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let [repo, out, actions @ ..] = args else {
        anyhow::bail!("usage: --snapshot <repo> <out.png> [action ...]");
    };
    let repo = PathBuf::from(repo).canonicalize()?;
    let repo_root = repo.clone();

    let text_system =
        Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("Inter"));
    let mut cx =
        HeadlessAppContext::with_platform(text_system, Arc::new(crate::assets::Assets), || {
            gpui_platform::current_headless_renderer()
        });
    cx.allow_parking();
    cx.update(|cx| {
        crate::fonts::load(cx);
        // Settings (and so the theme) come from $XDG_CONFIG_HOME/codelens.
        crate::settings::reload();
        crate::theme::settings_changed(cx);
        workspace::bind_keys(cx);
    });

    let window = cx.open_window(size(px(1440.), px(900.)), |window, cx| {
        let view = cx.new(|cx| Workspace::new(repo, cx));
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
        view
    })?;
    let handle = window.into();
    settle(&mut cx);

    for step in actions {
        if let Some(keys) = step.strip_prefix("keys:") {
            for key in keys.split(' ').filter(|k| !k.is_empty()) {
                let mut ks = Keystroke::parse_with_os(key, gpui::OperatingSystem::Linux)
                    .map_err(|e| anyhow::anyhow!("{key}: {e:?}"))?;
                if ks.key.chars().count() == 1 && !ks.modifiers.control {
                    ks.key_char = Some(ks.key.clone());
                }
                cx.update_window(handle, |_, window, cx| {
                    window.dispatch_keystroke(ks, cx);
                })?;
                settle(&mut cx);
            }
        } else if let Some(secs) = step.strip_prefix("wait:") {
            // Real time, for background work such as `claude` calls.
            let until = std::time::Instant::now() + std::time::Duration::from_secs(secs.parse()?);
            while std::time::Instant::now() < until {
                settle(&mut cx);
            }
        } else if let Some(spec) = step.strip_prefix("append:") {
            let (rel, text) = spec
                .split_once('=')
                .ok_or_else(|| anyhow::anyhow!("append:<path>=<text>"))?;
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(repo_root.join(rel))?;
            writeln!(f, "{}", text.replace("\\n", "\n"))?;
            // Real time for the file watcher and its debounce.
            std::thread::sleep(std::time::Duration::from_millis(400));
            settle(&mut cx);
            settle(&mut cx);
        } else {
            let action = cx.update(|cx| cx.build_action(step, None))?;
            cx.update_window(handle, |_, window, cx| window.dispatch_action(action, cx))?;
            settle(&mut cx);
        }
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
