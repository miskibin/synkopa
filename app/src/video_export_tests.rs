//! The video export's input boundaries: cover art is measured before its pixels are allocated,
//! and a real image decodes.

use super::read_cover;
use std::path::PathBuf;

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// A real tiny PNG whose IHDR is rewritten to claim `width`×`height` — the file is structurally
/// valid (so the header read succeeds), but its pixels were never allocated, so a refusal must
/// happen on the header alone.
fn png_claiming(width: u32, height: u32) -> Vec<u8> {
    let mut png = {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image::ImageBuffer::from_pixel(4, 2, image::Rgb([90, 140, 240])))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode");
        bytes
    };
    // the IHDR's data starts after the signature, the length and the type: 8 + 4 + 4 = 16
    png[16..20].copy_from_slice(&width.to_be_bytes());
    png[20..24].copy_from_slice(&height.to_be_bytes());
    let ihdr_crc_at = 16 + 13;
    let crc = crc32(&png[12..ihdr_crc_at]);
    png[ihdr_crc_at..ihdr_crc_at + 4].copy_from_slice(&crc.to_be_bytes());
    png
}

fn temp(name: &str, bytes: &[u8]) -> PathBuf {
    let p = std::env::temp_dir().join(format!("wave-video-cover-{}-{name}", std::process::id()));
    std::fs::write(&p, bytes).expect("write fixture");
    p
}

#[test]
fn an_oversized_cover_is_refused_on_its_header() {
    let p = temp("huge.png", &png_claiming(20_000, 10_000));
    let err = read_cover(&p).unwrap_err();
    assert!(err.contains("too large"), "{err}");
    assert!(err.contains("20000×10000"), "{err}");
    let _ = std::fs::remove_file(&p);
}

#[test]
fn a_cover_within_the_limit_decodes() {
    let small = temp("small.png", &png_claiming(64, 64));
    // a header-only PNG is not decodable, but 64×64 passes the size gate: the error is a decode
    // error, not the size refusal
    let err = read_cover(&small).unwrap_err();
    assert!(!err.contains("too large"), "{err}");
    let _ = std::fs::remove_file(&small);

    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image::ImageBuffer::from_pixel(4, 2, image::Rgb([90, 140, 240])))
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode");
    let real = temp("real.png", &bytes);
    let art = read_cover(&real).expect("a real small cover decodes");
    assert_eq!((art.width, art.height), (4, 2));
    assert_eq!(art.rgba.len(), 4 * 2 * 4);
    let _ = std::fs::remove_file(&real);
}
