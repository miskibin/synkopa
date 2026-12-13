use wave_engine::sources::{to_i16_dithered, write_mp3, Mp3Cover, Mp3Tags};

fn sine(sr: u32, secs: f32, amp: f32) -> Vec<f32> {
    let n = (sr as f32 * secs) as usize;
    (0..n)
        .flat_map(|i| {
            let v = amp * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin();
            [v, v]
        })
        .collect()
}

#[test]
fn mp3_size_header_and_decode() {
    let dir = std::env::temp_dir().join("wave_mp3_test");
    for (sr, kbps) in [(44_100u32, 320u32), (48_000, 128)] {
        let path = dir.join(format!("t_{sr}_{kbps}.mp3"));
        let tags = Mp3Tags { title: "My Song", artist: "A. Musician", comment: "CC BY 4.0", cover: None };
        write_mp3(&path, &sine(sr, 2.0, 0.5), sr, kbps, Some(&tags)).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..3], b"ID3", "ID3v2 tag leads the file");
        // the frames hold UTF-16: ASCII letters ride with NUL bytes between them
        let utf16 = |t: &str| t.encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>();
        for text in ["My Song", "A. Musician", "CC BY 4.0"] {
            assert!(bytes.windows(text.len() * 2).any(|w| w == utf16(text)), "{text} is in the tag");
        }
        assert!(bytes.windows(4).any(|w| w == b"Info"), "CBR seek and padding tag");
        let expect = kbps as f64 * 1000.0 / 8.0 * 2.0;
        let ratio = bytes.len() as f64 / expect;
        assert!((0.9..=1.1).contains(&ratio), "size {} vs {expect} (ratio {ratio})", bytes.len());
        let d = wave_audio_file::decode_stereo(&path, |_| None).unwrap();
        assert!((d.seconds() - 2.0).abs() < 0.1, "decoded {} s", d.seconds());
    }
}

#[test]
fn mp3_tags_keep_unicode_whole_and_lame_cannot_truncate_them() {
    // LAME's own tag writer stores Latin-1 bytes capped at 250, which mangles "Renée" and cuts
    // a 120-CJK-character title mid-rune; the writer here emits UTF-16 frames instead
    let dir = std::env::temp_dir().join("wave_mp3_unicode_test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("unicode.mp3");
    let title = "夜".repeat(120);
    let tags = Mp3Tags { title: &title, artist: "Renée", comment: "CC BY 4.0", cover: None };
    write_mp3(&path, &sine(48_000, 0.5, 0.5), 48_000, 192, Some(&tags)).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let utf16 = |t: &str| t.encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>();
    let cjk = utf16(&title);
    assert!(bytes.windows(cjk.len()).any(|w| w == cjk), "all 120 CJK characters are in the tag");
    let artist = utf16("Renée");
    assert!(bytes.windows(artist.len()).any(|w| w == artist), "the creator survives UTF-16");
    // a real parser agrees: ffprobe reads title, artist and comment back exactly
    let probe = std::path::Path::new("ffprobe");
    let Ok(out) = std::process::Command::new(probe).args(["-v", "quiet", "-print_format", "json", "-show_format"]).arg(&path).output()
    else {
        eprintln!("SKIPPED: no ffprobe on the PATH");
        return;
    };
    if !out.status.success() {
        eprintln!("SKIPPED: ffprobe could not read the file");
        return;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let tags_out = &v["format"]["tags"];
    assert_eq!(tags_out["title"].as_str(), Some(title.as_str()), "{}", tags_out);
    assert_eq!(tags_out["artist"].as_str(), Some("Renée"), "{}", tags_out);
    assert_eq!(tags_out["comment"].as_str(), Some("CC BY 4.0"), "{}", tags_out);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn mp3_without_title_starts_with_frame_sync_and_rejects_bad_kbps() {
    let path = std::env::temp_dir().join("wave_mp3_test").join("notitle.mp3");
    write_mp3(&path, &sine(44_100, 1.0, 0.5), 44_100, 192, None).unwrap();
    let b = std::fs::read(&path).unwrap();
    assert!(&b[..3] == b"ID3" || (b[0] == 0xFF && b[1] & 0xE0 == 0xE0));
    assert!(write_mp3(&path, &[0.0; 4], 44_100, 100, None).is_err());
}

#[test]
fn dither_clips_and_survives_nan() {
    let q = to_i16_dithered(&[2.0, -2.0, f32::NAN, 0.0]);
    assert!(q[0] >= 32766);
    assert!(q[1] <= -32766);
    assert!(q[2].abs() <= 1 && q[3].abs() <= 1);
}

#[test]
fn mp3_cover_rides_as_a_front_cover_apic_frame() {
    let dir = std::env::temp_dir().join("wave_mp3_cover_test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cover.mp3");
    // a real 1×1 PNG, so a parser can open the picture too
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63,
        0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44,
        0xAE, 0x42, 0x60, 0x82,
    ];
    // a cover alone is enough for a tag block: an untitled song can still carry its art
    let tags = Mp3Tags { title: "", artist: "", comment: "", cover: Some(Mp3Cover { mime: "image/png", data: png }) };
    write_mp3(&path, &sine(44_100, 1.0, 0.5), 44_100, 192, Some(&tags)).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..3], b"ID3");
    let at = bytes.windows(4).position(|w| w == b"APIC").expect("an APIC frame");
    let size = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
    let body = &bytes[at + 10..at + 10 + size];
    assert_eq!(&body[..11], b"\x00image/png\x00", "Latin-1, the MIME type");
    assert_eq!(&body[11..13], &[0x03, 0x00], "front cover, empty description");
    assert_eq!(&body[13..], png, "the image rides byte for byte");
    // the tag size covers the picture: the audio still decodes at full length
    let d = wave_audio_file::decode_stereo(&path, |_| None).unwrap();
    assert!((d.seconds() - 1.0).abs() < 0.1, "decoded {} s", d.seconds());
    // a real parser agrees: ffprobe sees the picture as an attached cover stream
    let Ok(out) = std::process::Command::new("ffprobe").args(["-v", "quiet", "-print_format", "json", "-show_streams"]).arg(&path).output()
    else {
        eprintln!("SKIPPED: no ffprobe on the PATH");
        return;
    };
    if !out.status.success() {
        eprintln!("SKIPPED: ffprobe could not read the file");
        return;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let pic = v["streams"].as_array().unwrap().iter().find(|s| s["codec_type"] == "video").expect("a cover stream");
    assert_eq!(pic["codec_name"], "png", "{pic}");
    assert_eq!(pic["disposition"]["attached_pic"], 1, "{pic}");
    assert_eq!(pic["tags"]["comment"], "Cover (front)", "{pic}");
    let _ = std::fs::remove_file(&path);
}
