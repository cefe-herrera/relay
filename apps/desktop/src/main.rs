//! Relay: a native, local-first API client.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod highlight;
mod overlays;
mod response;
mod shot;
mod tab;
mod views;

use std::borrow::Cow;
use std::path::PathBuf;

use gpui::{
    App, AppContext as _, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions, px, size,
};
use relay_core::Relay;

use crate::app::RelayApp;
use crate::overlays as actions;

/// What the command line asked for.
#[derive(Default)]
struct Launch {
    /// A workspace folder to open instead of the last one.
    workspace: Option<PathBuf>,
    /// Write a PNG of the window here and exit (used to check the interface).
    shot: Option<PathBuf>,
    /// Open this view before taking the shot.
    shot_view: Option<String>,
}

fn parse_args() -> Launch {
    let mut launch = Launch::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--shot" => launch.shot = args.next().map(PathBuf::from),
            "--shot-view" => launch.shot_view = args.next(),
            "--version" | "-V" => {
                println!("relay {}", relay_core::VERSION);
                std::process::exit(0);
            }
            other if !other.starts_with('-') => launch.workspace = Some(PathBuf::from(other)),
            other => eprintln!("relay: ignoring unknown option {other}"),
        }
    }
    launch
}

fn bind_keys(cx: &mut App) {
    let context = Some("Relay");
    cx.bind_keys([
        KeyBinding::new("ctrl-enter", actions::Send, context),
        // Inside a text input the input's own bindings win; this later one
        // keeps Ctrl+Enter sending instead of inserting a line break.
        KeyBinding::new("ctrl-enter", actions::Send, Some("Input")),
        KeyBinding::new("escape", actions::Cancel, context),
        KeyBinding::new("ctrl-n", actions::NewRequest, context),
        KeyBinding::new("ctrl-t", actions::NewTab, context),
        KeyBinding::new("ctrl-s", actions::Save, context),
        KeyBinding::new("ctrl-w", actions::CloseTab, context),
        KeyBinding::new("ctrl-shift-t", actions::ReopenTab, context),
        KeyBinding::new("ctrl-tab", actions::NextTab, context),
        KeyBinding::new("ctrl-shift-tab", actions::PrevTab, context),
        KeyBinding::new("ctrl-k", actions::OpenPalette, context),
        KeyBinding::new("ctrl-p", actions::QuickOpen, context),
        KeyBinding::new("ctrl-b", actions::ToggleSidebar, context),
        KeyBinding::new("ctrl-j", actions::ToggleBottom, context),
        KeyBinding::new("ctrl-f", actions::Find, context),
        KeyBinding::new("ctrl-shift-f", actions::GlobalSearch, context),
        KeyBinding::new("ctrl-d", actions::Duplicate, context),
        KeyBinding::new("ctrl-,", actions::OpenSettings, context),
        KeyBinding::new("alt-shift-f", actions::FormatBody, context),
        KeyBinding::new("ctrl-l", actions::FocusUrl, context),
    ]);
}

fn main() {
    let launch = parse_args();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("RELAY_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let data_dir = Relay::default_data_dir();
    if let Err(error) = std::fs::create_dir_all(&data_dir) {
        eprintln!("relay: the data folder {} could not be created: {error}", data_dir.display());
        std::process::exit(1);
    }
    let relay = match Relay::open(&data_dir) {
        Ok(relay) => relay,
        Err(error) => {
            eprintln!("relay: could not start: {error:#}");
            std::process::exit(1);
        }
    };

    gpui_platform::application().run(move |cx| {
        gpui_base::init(cx);
        let fonts = vec![
            Cow::Borrowed(&include_bytes!("../../../assets/fonts/Geist.ttf")[..]),
            Cow::Borrowed(&include_bytes!("../../../assets/fonts/JetBrainsMono-Variable.ttf")[..]),
            Cow::Borrowed(
                &include_bytes!("../../../assets/fonts/JetBrainsMono-Italic-Variable.ttf")[..],
            ),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            tracing::warn!("bundled fonts not loaded: {error:#}");
        }
        relay_ui::set_theme(relay_ui::Theme::dark(), cx);
        bind_keys(cx);

        let bounds = Bounds::centered(None, size(px(1320.0), px(840.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(760.0), px(480.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("Relay".into()),
                appears_transparent: cfg!(any(target_os = "macos", windows)),
                traffic_light_position: None,
            }),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("relay".into()),
            ..Default::default()
        };
        let recent = relay.recent_workspaces().into_iter().next().map(|recent| recent.root);
        let workspace = launch.workspace.clone().or(recent).filter(|root| root.is_dir());
        let shot = launch.shot.clone();
        let shot_view = launch.shot_view.clone();
        let opened = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| {
                let mut app = RelayApp::new(relay.clone(), window, cx);
                if let Some(root) = workspace.clone() {
                    app.open_workspace(root, window, cx);
                }
                app
            });
            let closing = view.clone();
            window.on_window_should_close(cx, move |_, cx| {
                closing.update(cx, |app, cx| app.save_session(cx));
                true
            });
            view
        });
        match opened {
            Ok(handle) => {
                if let Some(path) = shot {
                    shot::schedule(handle, path, shot_view, cx);
                }
            }
            Err(error) => {
                eprintln!("relay: the window could not be opened: {error:#}");
                cx.quit();
            }
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
