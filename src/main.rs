mod doc;
mod git;
#[cfg(feature = "snapshot")]
mod snapshot;
mod syntax;
mod theme;
mod tree;
mod workspace;

use std::path::PathBuf;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;

use workspace::Workspace;

fn main() {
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

    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().expect("no current directory"));
    let path = match path.canonicalize() {
        Ok(p) => p,
        Err(err) => {
            eprintln!("codelens: {}: {err}", path.display());
            std::process::exit(1);
        }
    };

    application().run(move |cx: &mut App| {
        workspace::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("codelens".into()),
                    ..Default::default()
                }),
                app_id: Some("codelens".into()),
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| Workspace::new(path, cx));
                let (title, focus) = {
                    let ws = view.read(cx);
                    (ws.title(), ws.focus_handle().clone())
                };
                window.set_window_title(&title);
                window.focus(&focus, cx);
                view
            },
        );
        window.detach_and_log_err(cx);
        cx.activate(true);
    });
}
