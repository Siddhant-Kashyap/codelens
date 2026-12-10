mod agent;
mod chrome;
mod doc;
mod fonts;
mod git;
mod highlight;
mod launcher;
mod recent;
#[cfg(feature = "snapshot")]
mod snapshot;
mod summarize;
mod syntax;
mod theme;
mod tree;
mod workspace;

use std::path::PathBuf;

use gpui::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px,
    size,
};
use gpui_platform::application;

use workspace::Workspace;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    #[cfg(feature = "snapshot")]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.first().map(String::as_str) == Some("--snapshot") {
            if let Err(err) = snapshot::run(&args[1..]) {
                eprintln!("snapshot failed: {err:#}");
                std::process::exit(1);
            }
            return;
        }
    }

    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|a| a.to_str()) {
        // Called by Claude Code hooks: record the agent's turn and edits.
        Some("hook") => {
            agent::run_hook();
            return;
        }
        Some("install-hooks") => {
            let project = args.get(1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
            let exe = std::env::current_exe().expect("cannot locate codelens executable");
            match agent::install_hooks(&project, &exe) {
                Ok(file) => println!(
                    "codelens: hooks installed in {}\nNew Claude Code sessions in this project now record turns and edit reasons.",
                    file.display()
                ),
                Err(err) => {
                    eprintln!("codelens: {err:#}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Some("--help" | "-h") => {
            println!(
                "usage: codelens [FOLDER]\n       codelens install-hooks [FOLDER]\n\n\
                 Without FOLDER, codelens shows recent projects and a folder picker."
            );
            return;
        }
        _ => {}
    }

    let path = match args.first().map(PathBuf::from) {
        None => None,
        Some(path) => match path.canonicalize() {
            Ok(p) => Some(p),
            Err(err) => {
                eprintln!("codelens: {}: {err}", path.display());
                std::process::exit(1);
            }
        },
    };

    application().run(move |cx: &mut App| {
        // GPUI silently falls back to headless (invisible) mode when it can't
        // reach a display server. A viewer with no window is useless: fail loudly.
        if cx.displays().is_empty() {
            eprintln!(
                "codelens: no display found. Run it from a desktop session \
                 (WAYLAND_DISPLAY or DISPLAY must be set)."
            );
            std::process::exit(1);
        }
        fonts::load(cx);
        workspace::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("codelens".into()),
                ..Default::default()
            }),
            app_id: Some("codelens".into()),
            // Draw our own title bar where the compositor won't (GNOME/Wayland).
            window_decorations: Some(WindowDecorations::Client),
            ..Default::default()
        };
        match path {
            Some(path) => cx
                .open_window(options, move |window, cx| {
                    let view = cx.new(|cx| Workspace::new(path, cx));
                    let (title, focus) = {
                        let ws = view.read(cx);
                        (ws.title(), ws.focus_handle().clone())
                    };
                    window.set_window_title(&title);
                    window.focus(&focus, cx);
                    view
                })
                .detach_and_log_err(cx),
            None => cx
                .open_window(options, |window, cx| {
                    let view = cx.new(launcher::Launcher::new);
                    let focus = view.read(cx).focus_handle().clone();
                    window.focus(&focus, cx);
                    view
                })
                .detach_and_log_err(cx),
        }
        cx.activate(true);
    });
}
