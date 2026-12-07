//! Detached panels (FL Studio's "Detached" window option): the Channel Rack, the Piano roll or the
//! Mixer in a window of its own that can sit on another monitor.
//!
//! The UI opens one with `window.open("about:blank#<panel>", name, features)`. The new webview
//! shares the main webview's web process and starts at `about:blank` of the same origin, so the
//! main window's script renders the panel straight into it: one UI state, one store, no second app
//! to keep in sync. This module only creates that OS window and closes it again
//! (`close_detached`: a page's own `window.close()` only tears down the webview on Windows, the
//! window would stay). Anything else a page tries to open is refused (links go out through
//! `open_url`).

use std::sync::atomic::{AtomicU32, Ordering};

use tauri::webview::{NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, Manager, Runtime, Url, WebviewUrl, WebviewWindowBuilder};

static NEXT: AtomicU32 = AtomicU32::new(1);

/// The panels that can be detached (the UI's `PaneId`).
const PANELS: [&str; 3] = ["rack", "roll", "mix"];

/// The panel a `window.open` asks a window for: only the blank page of a known panel becomes one.
fn panel_of(url: &Url) -> Option<&'static str> {
    if url.scheme() != "about" || url.path() != "blank" || url.query().is_some() {
        return None;
    }
    let f = url.fragment()?;
    PANELS.into_iter().find(|p| *p == f)
}

/// The label prefix of a panel's windows (a counter follows: a window being destroyed still holds its label).
fn label_prefix(panel: &str) -> String {
    format!("detached-{panel}-")
}

/// Close a detached panel's window (the UI closes the panel or brings it back into the main window).
#[tauri::command]
pub fn close_detached(app: AppHandle, id: String) {
    let prefix = label_prefix(&id);
    for (label, w) in app.webview_windows() {
        if label.starts_with(&prefix) {
            let _ = w.destroy();
        }
    }
}

/// The `on_new_window` handler of the main webview.
pub fn new_window<R: Runtime>(app: &AppHandle<R>, url: Url, features: NewWindowFeatures) -> NewWindowResponse<R> {
    let Some(panel) = panel_of(&url) else {
        log::warn!("refused to open a window for {url}");
        return NewWindowResponse::Deny;
    };
    let label = format!("{}{}", label_prefix(panel), NEXT.fetch_add(1, Ordering::Relaxed));
    // the page's own corner on screen (`screenX` / `screenY` of the window it remembers): the
    // window goes where that corner lands, so it reopens exactly where it was instead of
    // drifting by its frame each time
    let page_at = features.position();
    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .window_features(features)
        .title("Synkopa")
        .min_inner_size(360.0, 220.0)
        .background_color(tauri::window::Color(14, 16, 19, 255))
        .on_document_title_changed(|w, title| {
            let _ = w.set_title(&title);
        });
    // Windows / Linux: owned by the main window, so it minimizes and restores with it and stays
    // in front of it on the same monitor. Not on macOS, where a child window is dragged along
    // with its parent and could not be left on another screen.
    #[cfg(not(target_os = "macos"))]
    let builder = match app.get_webview_window("main") {
        Some(main) => match builder.parent(&main) {
            Ok(b) => b,
            Err(e) => {
                log::warn!("detached window without owner: {e}");
                return NewWindowResponse::Deny;
            }
        },
        None => builder,
    };
    match builder.build() {
        Ok(window) => {
            if let Some(p) = page_at {
                place_page_corner(&window, p);
            }
            NewWindowResponse::Create { window }
        }
        Err(e) => {
            log::warn!("could not open a detached window: {e}");
            NewWindowResponse::Deny
        }
    }
}

/// Move `window` so its client area's corner (what the page reads as `screenX` / `screenY`) is at `p`.
fn place_page_corner<R: Runtime>(window: &tauri::WebviewWindow<R>, p: tauri::LogicalPosition<f64>) {
    let (Ok(inner), Ok(outer), Ok(scale)) = (window.inner_position(), window.outer_position(), window.scale_factor()) else {
        return;
    };
    let want = p.to_physical::<i32>(scale);
    let at = tauri::PhysicalPosition::new(want.x - (inner.x - outer.x), want.y - (inner.y - outer.y));
    if at != outer {
        let _ = window.set_position(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_known_panels_blank_page_opens_a_window() {
        let p = |s: &str| panel_of(&Url::parse(s).unwrap());
        assert_eq!(p("about:blank#rack"), Some("rack"));
        assert_eq!(p("about:blank#roll"), Some("roll"));
        assert_eq!(p("about:blank#mix"), Some("mix"));
        assert_eq!(p("about:blank"), None);
        assert_eq!(p("about:blank#x"), None);
        assert_eq!(p("about:blank?a=1#mix"), None);
        assert_eq!(p("https://example.com/#mix"), None);
        assert_eq!(p("http://tauri.localhost/index.html#rack"), None);
    }

    #[test]
    fn labels_of_one_panel_do_not_match_another() {
        assert!(!format!("{}7", label_prefix("rack")).starts_with(&label_prefix("roll")));
        assert!(format!("{}12", label_prefix("mix")).starts_with(&label_prefix("mix")));
    }
}
