//! Data-only faceplate theme model, WCAG 2.1 contrast validation, and static PNG texture check.
//!
//! Authors choose a built-in faceplate (`studio`, `blackface`, `vocoder`) or declare a custom
//! data-only theme with opaque `#RRGGBB` `plate`, `ink`, and `accent`, plus allowlisted `knob`
//! and `font` tokens and an optional static PNG texture (<= 256 KiB compressed, <= 256x256).
//!
//! Contrast requirements (WCAG 2.1):
//! - Text (`ink` on `plate`): >= 4.5:1
//! - Meaningful indicators (`accent` on `plate`): >= 3.0:1

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MIN_TEXT_CONTRAST: f64 = 4.5;
pub const MIN_INDICATOR_CONTRAST: f64 = 3.0;
pub const MAX_TEXTURE_BYTES: usize = 256 * 1024;
pub const MAX_TEXTURE_DIM: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuiltinFace {
    Studio,
    Blackface,
    Vocoder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KnobStyle {
    Studio,
    Vintage,
    Minimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontChoice {
    Sans,
    Mono,
    Display,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ThemeSpec {
    Builtin {
        preset: BuiltinFace,
    },
    Custom {
        plate: String,
        ink: String,
        accent: String,
        knob: KnobStyle,
        font: FontChoice,
        #[serde(default)]
        texture: bool,
    },
}

/// Resolved, host-safe faceplate theme descriptor (expressed in the same shape for both built-in
/// and community themes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTheme {
    pub builtin: Option<BuiltinFace>,
    pub plate: String,
    pub ink: String,
    pub accent: String,
    pub knob: KnobStyle,
    pub font: FontChoice,
    pub has_texture: bool,
}

#[derive(Debug, Error, PartialEq)]
pub enum ThemeError {
    #[error("invalid opaque #RRGGBB color for {field}: {value}")]
    InvalidHex { field: &'static str, value: String },
    #[error("text contrast {ratio:.2}:1 between ink ({ink}) and plate ({plate}) is below 4.5:1")]
    LowTextContrast { ink: String, plate: String, ratio: f64 },
    #[error("indicator contrast {ratio:.2}:1 between accent ({accent}) and plate ({plate}) is below 3.0:1")]
    LowIndicatorContrast { accent: String, plate: String, ratio: f64 },
    #[error("texture exceeds {MAX_TEXTURE_BYTES} bytes ({size} bytes)")]
    TextureTooLarge { size: usize },
    #[error("texture is not a valid PNG: {0}")]
    InvalidPng(&'static str),
    #[error("animated PNG (APNG acTL chunk) is not allowed")]
    AnimatedPng,
    #[error("texture dimensions {width}x{height} exceed {MAX_TEXTURE_DIM}x{MAX_TEXTURE_DIM}")]
    TextureDimensions { width: u32, height: u32 },
}

/// Parse an opaque `#RRGGBB` hex color. Rejects alpha (`#RRGGBBAA`), shorthand (`#RGB`), or invalid chars.
pub fn parse_hex_rgb(field: &'static str, s: &str) -> Result<(u8, u8, u8), ThemeError> {
    let bytes = s.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return Err(ThemeError::InvalidHex { field, value: s.to_string() });
    }
    let hex_byte = |hi: u8, lo: u8| -> Option<u8> {
        let h = (hi as char).to_digit(16)?;
        let l = (lo as char).to_digit(16)?;
        Some(((h << 4) | l) as u8)
    };
    let r = hex_byte(bytes[1], bytes[2]).ok_or_else(|| ThemeError::InvalidHex { field, value: s.to_string() })?;
    let g = hex_byte(bytes[3], bytes[4]).ok_or_else(|| ThemeError::InvalidHex { field, value: s.to_string() })?;
    let b = hex_byte(bytes[5], bytes[6]).ok_or_else(|| ThemeError::InvalidHex { field, value: s.to_string() })?;
    Ok((r, g, b))
}

fn srgb_to_linear(c: u8) -> f64 {
    let v = c as f64 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.1 relative luminance (0.0 ..= 1.0).
pub fn relative_luminance(rgb: (u8, u8, u8)) -> f64 {
    0.2126 * srgb_to_linear(rgb.0) + 0.7152 * srgb_to_linear(rgb.1) + 0.0722 * srgb_to_linear(rgb.2)
}

/// WCAG 2.1 contrast ratio (1.0 ..= 21.0).
pub fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn builtin_theme(face: BuiltinFace) -> ResolvedTheme {
    match face {
        BuiltinFace::Studio => ResolvedTheme {
            builtin: Some(BuiltinFace::Studio),
            plate: "#1b1f26".into(),
            ink: "#e4e8f0".into(),
            accent: "#5aa9e6".into(),
            knob: KnobStyle::Studio,
            font: FontChoice::Sans,
            has_texture: false,
        },
        BuiltinFace::Blackface => ResolvedTheme {
            builtin: Some(BuiltinFace::Blackface),
            plate: "#141619".into(),
            ink: "#e8ecf2".into(),
            accent: "#d6a44b".into(),
            knob: KnobStyle::Vintage,
            font: FontChoice::Mono,
            has_texture: false,
        },
        BuiltinFace::Vocoder => ResolvedTheme {
            builtin: Some(BuiltinFace::Vocoder),
            plate: "#1d1b18".into(),
            ink: "#f0e6d2".into(),
            accent: "#f0a43b".into(),
            knob: KnobStyle::Vintage,
            font: FontChoice::Mono,
            has_texture: false,
        },
    }
}

pub fn validate_theme(spec: &ThemeSpec, has_texture_file: bool) -> Result<ResolvedTheme, ThemeError> {
    match spec {
        ThemeSpec::Builtin { preset } => Ok(builtin_theme(*preset)),
        ThemeSpec::Custom { plate, ink, accent, knob, font, texture } => {
            let p_rgb = parse_hex_rgb("plate", plate)?;
            let i_rgb = parse_hex_rgb("ink", ink)?;
            let a_rgb = parse_hex_rgb("accent", accent)?;

            let text_ratio = contrast_ratio(i_rgb, p_rgb);
            if text_ratio < MIN_TEXT_CONTRAST {
                return Err(ThemeError::LowTextContrast { ink: ink.clone(), plate: plate.clone(), ratio: text_ratio });
            }
            let ind_ratio = contrast_ratio(a_rgb, p_rgb);
            if ind_ratio < MIN_INDICATOR_CONTRAST {
                return Err(ThemeError::LowIndicatorContrast { accent: accent.clone(), plate: plate.clone(), ratio: ind_ratio });
            }

            Ok(ResolvedTheme {
                builtin: None,
                plate: plate.to_ascii_lowercase(),
                ink: ink.to_ascii_lowercase(),
                accent: accent.to_ascii_lowercase(),
                knob: *knob,
                font: *font,
                has_texture: *texture && has_texture_file,
            })
        }
    }
}

/// Validate a static PNG texture without requiring an external image decoder:
/// - Size <= 256 KiB
/// - Valid 8-byte PNG signature
/// - Valid `IHDR` first chunk with `1 <= width <= 256` and `1 <= height <= 256`
/// - Contains `IDAT` and `IEND`, no truncated chunks
/// - Rejects animated PNGs (`acTL` chunk)
pub fn validate_static_png(bytes: &[u8]) -> Result<(u32, u32), ThemeError> {
    if bytes.len() > MAX_TEXTURE_BYTES {
        return Err(ThemeError::TextureTooLarge { size: bytes.len() });
    }
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 33 || &bytes[..8] != PNG_SIG {
        return Err(ThemeError::InvalidPng("missing PNG signature"));
    }

    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut saw_ihdr = false;
    let mut saw_idat = false;
    let mut saw_iend = false;

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let ctype = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len).ok_or(ThemeError::InvalidPng("chunk length overflow"))?;
        let crc_end = data_end.checked_add(4).ok_or(ThemeError::InvalidPng("chunk CRC overflow"))?;
        if crc_end > bytes.len() {
            return Err(ThemeError::InvalidPng("truncated chunk"));
        }

        if !saw_ihdr {
            if ctype != b"IHDR" || len != 13 {
                return Err(ThemeError::InvalidPng("IHDR must be the first chunk with 13 bytes"));
            }
            width = u32::from_be_bytes([bytes[data_start], bytes[data_start + 1], bytes[data_start + 2], bytes[data_start + 3]]);
            height = u32::from_be_bytes([bytes[data_start + 4], bytes[data_start + 5], bytes[data_start + 6], bytes[data_start + 7]]);
            if width == 0 || height == 0 || width > MAX_TEXTURE_DIM || height > MAX_TEXTURE_DIM {
                return Err(ThemeError::TextureDimensions { width, height });
            }
            saw_ihdr = true;
        } else {
            if ctype == b"acTL" {
                return Err(ThemeError::AnimatedPng);
            }
            if ctype == b"IDAT" {
                saw_idat = true;
            }
            if ctype == b"IEND" {
                saw_iend = true;
                break;
            }
        }
        pos = crc_end;
    }

    if !saw_ihdr || !saw_idat || !saw_iend {
        return Err(ThemeError::InvalidPng("missing required IHDR/IDAT/IEND chunks"));
    }
    Ok((width, height))
}
