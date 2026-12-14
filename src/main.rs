// Windows: a GUI app, so no console window opens behind it. The CLI
// subcommands reattach to the terminal they were started from.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod agent;
mod ai;
mod assets;
mod chrome;
mod doc;
mod find;
mod fonts;
mod git;
mod highlight;
mod jsonc;
mod launcher;
mod markdown;
mod paths;
mod pr;
mod recent;
mod settings;
#[cfg(feature = "snapshot")]
mod snapshot;
mod summarize;
mod syntax;
mod theme;
mod tree;
mod usages;
mod vscode_theme;
mod workspace;

use std::path::PathBuf;

use gpui::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, prelude::*, px,
    size,
};
use gpui_platform::application;

use workspace::Workspace;

fn main() {
    #[cfg(windows)]
    unsafe {
        // No-op when launched from Explorer; gives `codelens --help` etc. output.
        windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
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
            let project = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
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
        // For any AI tool with hooks: mark where its turns start and end.
        Some("turn") => {
            let rest: Vec<String> = args[1..]
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if let Err(err) = agent::run_turn_command(&rest) {
                eprintln!("codelens: {err:#}");
                std::process::exit(1);
            }
            return;
        }
        Some("install-theme") => {
            let Some(file) = args.get(1) else {
                eprintln!("usage: codelens install-theme FILE.vsix");
                std::process::exit(2);
            };
            match vscode_theme::install_vsix(std::path::Path::new(file)) {
                Ok(themes) => {
                    println!("codelens: installed");
                    for t in &themes {
                        println!("  {}", t.label);
                    }
                    println!(
                        "Choose one with Ctrl+K Ctrl+T in codelens, or set \"workbench.colorTheme\" in {}",
                        settings::path().display()
                    );
                }
                Err(err) => {
                    eprintln!("codelens: {err:#}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Some("themes") => {
            println!("{}  (built-in, dark)", settings::MIDNIGHT);
            println!("{}  (built-in, light)", settings::DAYLIGHT);
            for t in vscode_theme::discover() {
                let kind = if t.light { "light" } else { "dark" };
                println!("{}  ({}, {kind})", t.label, t.source);
            }
            return;
        }
        Some("--version" | "-V") => {
            println!("codelens {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            println!(
                "usage: codelens [FOLDER]\n       codelens install-hooks [FOLDER]\n       \
                 codelens turn start [PROMPT] | codelens turn end\n       \
                 codelens install-theme FILE.vsix\n       codelens themes\n\n\
                 Without FOLDER, codelens shows recent projects and a folder picker.\n\
                 Settings: {}",
                settings::path().display()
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

    application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            // GPUI silently falls back to headless (invisible) mode when it can't
            // reach a display server. A viewer with no window is useless: fail loudly.
            if cx.displays().is_empty() {
                eprintln!(
                    "codelens: no display found. Run it from a desktop session \
                 (WAYLAND_DISPLAY or DISPLAY must be set)."
                );
                std::process::exit(1);
            }
            #[cfg(target_os = "macos")]
            set_dock_icon();
            fonts::load(cx);
            settings::reload();
            theme::settings_changed(cx);
            watch_settings(cx);
            // The theme picker opens from this list; read it before it is needed.
            std::thread::spawn(vscode_theme::discover);
            workspace::bind_keys(cx);
            cx.on_action(|_: &workspace::Quit, cx| cx.quit());
            // Outside a project window (start screen), Settings opens the file.
            cx.on_action(|_: &workspace::OpenSettings, _| settings::open_in_editor());
            cx.on_action(|_: &workspace::InstallTheme, cx| install_theme_prompt(cx));
            // macOS shows an app menu; elsewhere this is a no-op.
            cx.set_menus([gpui::Menu {
                name: "codelens".into(),
                items: vec![
                    gpui::MenuItem::action("Open Folder…", workspace::OpenFolder),
                    gpui::MenuItem::separator(),
                    gpui::MenuItem::action("Settings…", workspace::OpenSettings),
                    gpui::MenuItem::action("Color Theme…", workspace::SelectTheme),
                    gpui::MenuItem::action("Install Theme from VSIX…", workspace::InstallTheme),
                    gpui::MenuItem::separator(),
                    gpui::MenuItem::action("Quit codelens", workspace::Quit),
                ],
                disabled: false,
            }]);
            // Closing the last window quits, on every platform (macOS would keep
            // a windowless app running otherwise).
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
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

/// Applies `settings.json` edits and system light/dark switches as they happen.
fn watch_settings(cx: &mut App) {
    let modified = || {
        std::fs::metadata(settings::path())
            .and_then(|m| m.modified())
            .ok()
    };
    let mut last = modified();
    let mut appearance = cx.window_appearance();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(700))
                .await;
            let now = modified();
            let file_changed = now != last;
            last = now;
            cx.update(|cx| {
                let current = cx.window_appearance();
                let appearance_changed = current != appearance;
                appearance = current;
                if (file_changed && settings::reload())
                    || (appearance_changed && settings::get().auto_detect)
                {
                    theme::settings_changed(cx);
                } else if theme::notice().is_some() {
                    // Let an expiring status-bar notice disappear.
                    cx.refresh_windows();
                }
            });
        }
    })
    .detach();
}

/// "Install Theme from VSIX…": unpacks the chosen file and switches to its
/// first theme.
fn install_theme_prompt(cx: &mut App) {
    let picked = cx.prompt_for_paths(gpui::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Install Theme".into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = picked.await else {
            return;
        };
        let Some(file) = paths.into_iter().next() else {
            return;
        };
        let result = cx
            .background_executor()
            .spawn(async move { vscode_theme::install_vsix(&file) })
            .await;
        cx.update(|cx| {
            match result.and_then(|themes| {
                let first = themes[0].label.clone();
                settings::write_string("workbench.colorTheme", &first)?;
                Ok((first, themes.len()))
            }) {
                Ok((first, n)) => theme::set_notice(if n > 1 {
                    format!("Installed {n} themes \u{b7} now using {first}")
                } else {
                    format!("Installed and switched to {first}")
                }),
                Err(err) => theme::set_notice(format!("Theme not installed: {err:#}")),
            }
            theme::settings_changed(cx);
        });
    })
    .detach();
}

/// Gives the Dock a codelens icon. A plain binary (Homebrew, `cargo install`)
/// has no app bundle for macOS to take an icon from, so set it directly.
#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    static ICON: &[u8] = include_bytes!("../packaging/macos/icon-512.png");
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(ICON);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        log::warn!("could not load the Dock icon");
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: called on the main thread with a valid image.
    unsafe { app.setApplicationIconImage(Some(&image)) };
}
