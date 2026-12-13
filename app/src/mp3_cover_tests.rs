//! The MP3 cover image: a small JPEG or PNG rides byte for byte, a big one is scaled to fit
//! and re-encoded as JPEG (transparency on white), and anything else is refused up front.

use std::path::PathBuf;

use super::{cover_thumb, read_mp3_cover, COVER_MAX_SIDE};

fn temp(name: &str, bytes: &[u8]) -> PathBuf {
    let p = std::env::temp_dir().join(format!("wave-mp3-cover-{}-{name}", std::process::id()));
    std::fs::write(&p, bytes).unwrap();
    p
}

fn encode(img: image::DynamicImage, fmt: image::ImageFormat) -> Vec<u8> {
    let mut bytes = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut bytes), fmt).unwrap();
    bytes
}

#[test]
fn a_small_cover_rides_unchanged() {
    for (fmt, mime, name) in [(image::ImageFormat::Png, "image/png", "s.png"), (image::ImageFormat::Jpeg, "image/jpeg", "s.jpg")] {
        let bytes = encode(image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(600, 600, image::Rgb([200, 40, 90]))), fmt);
        let p = temp(name, &bytes);
        let c = read_mp3_cover(&p).unwrap();
        assert_eq!(c.mime, mime);
        assert_eq!(c.data, bytes, "no second JPEG generation for an image that already fits");
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn a_big_cover_is_scaled_to_fit_and_transparency_lands_on_white() {
    // 3000×1500 transparent PNG: scaled to 1400 wide, kept 2:1, flattened onto white
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(3000, 1500, image::Rgba([0, 0, 0, 0])));
    let p = temp("big.png", &encode(img, image::ImageFormat::Png));
    let c = read_mp3_cover(&p).unwrap();
    assert_eq!(c.mime, "image/jpeg");
    let back = image::load_from_memory(&c.data).unwrap().to_rgb8();
    assert_eq!((back.width(), back.height()), (COVER_MAX_SIDE, COVER_MAX_SIDE / 2));
    let px = back.get_pixel(700, 350);
    assert!(px.0.iter().all(|&v| v > 245), "transparent → white, got {px:?}");
    let _ = std::fs::remove_file(p);
}

#[test]
fn a_file_that_is_not_a_jpeg_or_png_is_refused_with_its_name() {
    let p = temp("notes.txt", b"definitely not an image");
    let e = read_mp3_cover(&p).unwrap_err();
    assert!(e.contains("notes.txt"), "{e}");
    assert!(cover_thumb(&p).is_err(), "the thumbnail refuses what the export would");
    let missing = std::env::temp_dir().join("wave-mp3-cover-missing.png");
    assert!(read_mp3_cover(&missing).is_err());
    let _ = std::fs::remove_file(p);
}

#[test]
fn the_thumbnail_is_a_small_jpeg_data_url() {
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(800, 400, image::Rgb([10, 120, 200])));
    let p = temp("thumb.png", &encode(img, image::ImageFormat::Png));
    let url = cover_thumb(&p).unwrap();
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::STANDARD.decode(url.strip_prefix("data:image/jpeg;base64,").unwrap()).unwrap();
    let t = image::load_from_memory(&raw).unwrap();
    assert_eq!((t.width(), t.height()), (96, 48));
    let _ = std::fs::remove_file(p);
}

#[test]
fn a_small_cover_with_damaged_pixels_is_refused_before_the_render() {
    let mut png =
        encode(image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 64, image::Rgb([1, 2, 3]))), image::ImageFormat::Png);
    // keep the header readable, break the compressed pixels
    let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
    for b in &mut png[idat + 6..idat + 30] {
        *b ^= 0xA5;
    }
    let p = temp("damaged.png", &png);
    assert!(read_mp3_cover(&p).is_err(), "a header alone does not make a cover");
    let _ = std::fs::remove_file(p);
}

#[test]
fn a_transparent_cover_previews_on_white() {
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0])));
    let p = temp("clear.png", &encode(img, image::ImageFormat::Png));
    let url = cover_thumb(&p).unwrap();
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::STANDARD.decode(url.strip_prefix("data:image/jpeg;base64,").unwrap()).unwrap();
    let px = *image::load_from_memory(&raw).unwrap().to_rgb8().get_pixel(32, 32);
    assert!(px.0.iter().all(|&v| v > 245), "transparent → white, got {px:?}");
    let _ = std::fs::remove_file(p);
}
