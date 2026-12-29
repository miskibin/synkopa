//! Help → Report a bug. WebKit's snapshot misses separate plugin windows. On a
//! composited X11 desktop use only the app's own window pixmaps, never root pixels.
//! Missing compositor, stacking information or an unsupported visual: keep WebKit.
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{imageops, RgbaImage};
use x11rb::connection::Connection;
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, MapState, Window};

// EWMH lists clients from bottom to top. Ignore foreign windows, even when they
// overlap a plugin. Never include a hidden editor underneath the main window.
fn layers(mut order: impl Iterator<Item = Window>, main: Window, editors: &[Window]) -> Option<Vec<Window>> {
    order.position(|id| id == main)?;
    let above: Vec<_> = order.filter(|id| editors.contains(id)).collect();
    (1..=16).contains(&above.len()).then_some(above)
}

pub fn capture(main: Window, editors: &[Window]) -> Option<String> {
    if main == 0 || editors.is_empty() {
        return None;
    }
    let (x, screen) = x11rb::connect(None).ok()?;
    let root = &x.setup().roots[screen];
    if x.setup().image_byte_order != ImageOrder::LSB_FIRST {
        return None;
    }
    let atom = x.intern_atom(true, b"_NET_CLIENT_LIST_STACKING").ok()?.reply().ok()?.atom;
    let stack = x.get_property(false, root.root, atom, AtomEnum::WINDOW, 0, 4096).ok()?.reply().ok()?;
    let above = layers(stack.value32()?, main, editors)?;
    x.composite_query_version(0, 4).ok()?.reply().ok()?;
    let pixels = |id| -> Option<RgbaImage> {
        let attr = x.get_window_attributes(id).ok()?.reply().ok()?;
        let visual = root.allowed_depths.iter().flat_map(|d| &d.visuals).find(|v| v.visual_id == attr.visual)?;
        if attr.map_state != MapState::VIEWABLE || (visual.red_mask, visual.green_mask, visual.blue_mask) != (0xff0000, 0xff00, 0xff) {
            return None;
        }
        let pixmap = x.generate_id().ok()?;
        if x.composite_name_window_pixmap(id, pixmap).ok()?.check().is_err() {
            // A reparenting WM redirects the decoration window. Give just our client its
            // own pixmap for this connection, so we never read the WM frame or its siblings.
            let parent = x.query_tree(id).ok()?.reply().ok()?.parent;
            if parent == root.root {
                return None;
            }
            // Without a compositor the obscured region may not have been painted.
            // Check that the parent is redirected, without fetching any pixels from it.
            let probe = x.generate_id().ok()?;
            x.composite_name_window_pixmap(parent, probe).ok()?.check().ok()?;
            x.free_pixmap(probe).ok()?;
            x.composite_redirect_window(id, Redirect::AUTOMATIC).ok()?.check().ok()?;
            x.composite_name_window_pixmap(id, pixmap).ok()?.check().ok()?;
        }
        let g = x.get_geometry(pixmap).ok()?.reply().ok()?;
        let (w, h) = (u32::from(g.width), u32::from(g.height));
        if w * h > 16_777_216 || !x.setup().pixmap_formats.iter().any(|f| f.depth == g.depth && f.bits_per_pixel == 32) {
            return None;
        }
        let mut data = x.get_image(ImageFormat::Z_PIXMAP, pixmap, 0, 0, g.width, g.height, u32::MAX).ok()?.reply().ok()?.data;
        let _ = x.free_pixmap(pixmap);
        // Standard little-endian XRGB. The unused byte is often zero.
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        RgbaImage::from_raw(w, h, data)
    };
    let mut shot = pixels(main)?;
    for id in above {
        // A frame may have closed (and its XID been reused) during the host round trip.
        let class = x.get_property(false, id, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64).ok()?.reply().ok()?;
        if class.value != b"wave-plugin\0WAVE\0" {
            return None;
        }
        let at = x.translate_coordinates(id, main, 0, 0).ok()?.reply().ok()?;
        let editor = pixels(id)?;
        imageops::overlay(&mut shot, &editor, i64::from(at.dst_x), i64::from(at.dst_y));
    }
    let mut picture = image::DynamicImage::ImageRgba8(shot);
    if picture.width() > 1920 {
        picture = picture.resize(1920, u32::MAX, imageops::FilterType::Triangle);
    }
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&picture.into_rgb8()).ok()?;
    Some(format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_registered_editors_above_main_in_desktop_order() {
        let stack = [11, 42, 33, 99, 22];
        let editors = [11, 22, 33];
        assert_eq!(layers(stack.into_iter(), 42, &editors), Some(vec![33, 22]));
        assert_eq!(layers(stack.into_iter(), 42, &[11]), None);
        assert_eq!(layers(stack.into_iter(), 77, &editors), None);
    }
}
