//! `--shot <file>`: draw the window, write it as a PNG and exit. Used to
//! check the interface without a person at the screen.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{App, WindowHandle};

use crate::app::RelayApp;
use crate::overlays::PaletteMode;

fn encode(image: &image::RgbaImage) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, image.width(), image.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(image.as_raw())?;
    }
    Ok(bytes)
}

pub fn schedule(window: WindowHandle<RelayApp>, path: PathBuf, view: Option<String>, cx: &mut App) {
    cx.spawn(async move |cx| {
        // Let the workspace load and the first frames settle.
        cx.background_executor().timer(Duration::from_millis(1200)).await;
        if let Some(view) = view {
            let _ = window.update(cx, |app, window, cx| {
                for step in view.split(',') {
                    match step {
                        "palette" => app.open_palette(PaletteMode::Commands, window, cx),
                        "send" => app.send(window, cx),
                        "first" => {
                            let first = app.workspace.as_ref().and_then(|workspace| {
                                let mut found = None;
                                workspace.tree.walk_requests(&mut |entry, _| {
                                    found.get_or_insert(entry.definition.id);
                                });
                                found
                            });
                            if let Some(id) = first {
                                app.open_request(id, window, cx);
                            }
                        }
                        "light" => app.apply_theme("relay-light", cx),
                        "expand" => {
                            if let Some(workspace) = app.workspace.clone() {
                                fn all(folder: &relay_core::domain::Folder, out: &mut Vec<String>) {
                                    out.push(folder.path.clone());
                                    folder.folders.iter().for_each(|child| all(child, out));
                                }
                                let mut paths = Vec::new();
                                all(&workspace.tree, &mut paths);
                                app.expanded.extend(paths);
                            }
                        }
                        other if other.starts_with("editor=") => {
                            let wanted = &other[7..];
                            if let Some(tab) = app.tab_mut()
                                && let Some(found) = crate::tab::EditorTab::ALL
                                    .into_iter()
                                    .find(|t| t.label().eq_ignore_ascii_case(wanted))
                            {
                                tab.editor_tab = found;
                            }
                        }
                        "tree" => {
                            if let Some(tab) = app.tab_mut() {
                                tab.body_view = crate::tab::BodyView::Tree;
                            }
                        }
                        "timeline" => {
                            if let Some(tab) = app.tab_mut() {
                                tab.response_tab = crate::tab::ResponseTab::Timeline;
                            }
                        }
                        other if other.starts_with("url=") => {
                            if let Some(tab) = app.tab() {
                                let key = tab.key;
                                tab.url.set(&other[4..], window, cx);
                                app.input_changed(crate::tab::Owner::Url(key), window, cx);
                            }
                        }
                        other if other.starts_with("env=") => {
                            app.select_environment(Some(other[4..].to_string()), cx)
                        }
                        other if other.starts_with("open=") => {
                            let wanted = &other[5..];
                            let found = app.workspace.as_ref().and_then(|workspace| {
                                let mut found = None;
                                workspace.tree.walk_requests(&mut |entry, _| {
                                    if entry.definition.name == wanted {
                                        found = Some(entry.definition.id);
                                    }
                                });
                                found
                            });
                            if let Some(id) = found {
                                app.open_request(id, window, cx);
                            }
                        }
                        other => app.run_command(other, window, cx),
                    }
                }
            });
            cx.background_executor().timer(Duration::from_millis(2500)).await;
        }
        let result = window.render_current_to_image(cx).and_then(|image| {
            let bytes = encode(&image)?;
            std::fs::write(&path, bytes)?;
            Ok(())
        });
        if let Err(error) = result {
            eprintln!("relay: the screenshot was not written: {error:#}");
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}
