//! Custom Retro Palette Importer (ADR-0004).
//!
//! Parses `.hex` (Lospec), `.gpl` (GIMP), and `.pal` (JASC/RIFF) palette files
//! into compact `[u8; 3]` RGB tables for the `Quantize` FX. Strict input budget:
//! `<= 64 KiB` file size, `2..=64` colors, zero swallowed errors.

use crate::errors::{ImportError, Result, MAX_PALETTE_BYTES, MAX_PALETTE_COLORS, MIN_PALETTE_COLORS};

/// A parsed RGB palette: 2..=64 colors as compact `[u8; 3]` triples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    /// Palette display name (from file metadata or filename).
    pub name: String,
    /// RGB color table.
    pub colors: Vec<[u8; 3]>,
}

impl Palette {
    /// Number of colors in the palette.
    #[must_use]
    pub fn len(&self) -> usize {
        self.colors.len()
    }

    /// Whether the palette is empty (never true for a valid palette).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    /// Validate the palette color count is within `2..=64`.
    fn validate_count(count: usize) -> Result<()> {
        if !(MIN_PALETTE_COLORS..=MAX_PALETTE_COLORS).contains(&count) {
            return Err(ImportError::PaletteColorCountOutOfRange {
                count,
                min: MIN_PALETTE_COLORS,
                max: MAX_PALETTE_COLORS,
            });
        }
        Ok(())
    }
}

/// Detect the palette format from the file extension or content magic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteFormat {
    Hex,
    Gpl,
    Pal,
}

/// Detect format from filename extension.
fn detect_format(filename: &str) -> Result<PaletteFormat> {
    let lower = filename.to_lowercase();
    if lower.ends_with(".hex") {
        Ok(PaletteFormat::Hex)
    } else if lower.ends_with(".gpl") {
        Ok(PaletteFormat::Gpl)
    } else if lower.ends_with(".pal") {
        Ok(PaletteFormat::Pal)
    } else {
        Err(ImportError::PaletteFormatUnknown)
    }
}

/// Parse a hex string like `RRGGBB` or `#RRGGBB` into `[u8; 3]`.
/// P0.2 fix: ASCII-only check before byte slicing prevents UTF-8 panics.
fn parse_hex_color(s: &str, line: usize) -> Result<[u8; 3]> {
    let trimmed = s.trim().trim_start_matches('#');
    if trimmed.len() != 6 || !trimmed.is_ascii() {
        return Err(ImportError::PaletteEntryInvalid {
            line,
            detail: format!("expected 6 ASCII hex digits, got {trimmed:?}"),
        });
    }
    let r = u8::from_str_radix(&trimmed[0..2], 16).map_err(|_| ImportError::PaletteEntryInvalid {
        line,
        detail: format!("invalid hex red channel: {:?}", &trimmed[0..2]),
    })?;
    let g = u8::from_str_radix(&trimmed[2..4], 16).map_err(|_| ImportError::PaletteEntryInvalid {
        line,
        detail: format!("invalid hex green channel: {:?}", &trimmed[2..4]),
    })?;
    let b = u8::from_str_radix(&trimmed[4..6], 16).map_err(|_| ImportError::PaletteEntryInvalid {
        line,
        detail: format!("invalid hex blue channel: {:?}", &trimmed[4..6]),
    })?;
    Ok([r, g, b])
}

/// Parse a Lospec `.hex` palette file.
///
/// Format: one `RRGGBB` hex color per line. Lines starting with `;` or `#`
/// followed by non-hex are comments. Empty lines are skipped.
fn parse_hex_palette(content: &str, name: &str) -> Result<Palette> {
    let content = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    let mut colors = Vec::new();

    for (line_idx, line) in content.lines().enumerate() {
        let line_num = line_idx + 1;
        let trimmed = line.trim();

        if trimmed.is_empty() {
            continue;
        }
        // Skip comment lines (start with ';' or '#' followed by non-hex)
        if trimmed.starts_with(';') {
            continue;
        }
        // P0.2 fix: char-boundary-safe check for '#' comment lines
        if trimmed.starts_with('#') {
            let after_hash = trimmed.chars().skip(1).collect::<String>();
            if !after_hash.is_empty() && !after_hash.chars().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
        }

        let color = parse_hex_color(trimmed, line_num)?;
        colors.push(color);

        if colors.len() > MAX_PALETTE_COLORS {
            return Err(ImportError::PaletteColorCountOutOfRange {
                count: colors.len(),
                min: MIN_PALETTE_COLORS,
                max: MAX_PALETTE_COLORS,
            });
        }
    }

    Palette::validate_count(colors.len())?;
    Ok(Palette {
        name: name.to_string(),
        colors,
    })
}

/// Parse a GIMP `.gpl` palette file.
///
/// Format:
/// ```text
/// GIMP Palette
/// Name: My Palette
/// Columns: 4
/// # Comment
/// 255 255 255     White
/// 0   0   0       Black
/// ```
fn parse_gpl_palette(content: &str, name: &str) -> Result<Palette> {
    let content = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    let mut lines = content.lines();

    // First line must be "GIMP Palette"
    let header = lines.next().unwrap_or("").trim();
    if header != "GIMP Palette" {
        return Err(ImportError::PaletteEntryInvalid {
            line: 1,
            detail: format!("expected 'GIMP Palette' header, got {header:?}"),
        });
    }

    let mut palette_name = name.to_string();
    let mut colors = Vec::new();

    for (line_idx, line) in lines.enumerate() {
        let line_num = line_idx + 2; // +1 for 0-index, +1 for header
        let trimmed = line.trim();

        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        // Name: line
        if let Some(rest) = trimmed.strip_prefix("Name:") {
            palette_name = rest.trim().to_string();
            continue;
        }
        // Columns: line (ignored)
        if trimmed.starts_with("Columns:") {
            continue;
        }

        // Color line: "R G B\tName" or "R G B    Name"
        // P1.7 fix: use split_whitespace() for clean parsing of varying whitespace
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 3 {
            return Err(ImportError::PaletteEntryInvalid {
                line: line_num,
                detail: format!("expected at least 3 numeric fields, got {trimmed:?}"),
            });
        }

        let r = parts[0].parse::<u8>().map_err(|_| ImportError::PaletteEntryInvalid {
            line: line_num,
            detail: format!("invalid red channel: {:?}", parts[0]),
        })?;
        let g = parts[1].parse::<u8>().map_err(|_| ImportError::PaletteEntryInvalid {
            line: line_num,
            detail: format!("invalid green channel: {:?}", parts[1]),
        })?;
        let b = parts[2].parse::<u8>().map_err(|_| ImportError::PaletteEntryInvalid {
            line: line_num,
            detail: format!("invalid blue channel: {:?}", parts[2]),
        })?;

        colors.push([r, g, b]);

        if colors.len() > MAX_PALETTE_COLORS {
            return Err(ImportError::PaletteColorCountOutOfRange {
                count: colors.len(),
                min: MIN_PALETTE_COLORS,
                max: MAX_PALETTE_COLORS,
            });
        }
    }

    Palette::validate_count(colors.len())?;
    Ok(Palette {
        name: palette_name,
        colors,
    })
}

/// Parse a JASC `.pal` palette file.
///
/// Format:
/// ```text
/// JASC-PAL
/// 0100
/// 16
/// 255 255 255
/// 0 0 0
/// ...
/// ```
fn parse_pal_palette(content: &str, name: &str) -> Result<Palette> {
    let content = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    let mut lines = content.lines();

    // First line: "JASC-PAL"
    let header = lines.next().unwrap_or("").trim();
    if header != "JASC-PAL" {
        return Err(ImportError::PaletteEntryInvalid {
            line: 1,
            detail: format!("expected 'JASC-PAL' header, got {header:?}"),
        });
    }

    // Second line: version "0100"
    let version = lines.next().unwrap_or("").trim();
    if version != "0100" {
        return Err(ImportError::PaletteEntryInvalid {
            line: 2,
            detail: format!("expected version '0100', got {version:?}"),
        });
    }

    // Third line: color count
    let count_str = lines.next().unwrap_or("").trim();
    let expected_count = count_str.parse::<usize>().map_err(|_| ImportError::PaletteEntryInvalid {
        line: 3,
        detail: format!("invalid color count: {count_str:?}"),
    })?;

    if expected_count > MAX_PALETTE_COLORS {
        return Err(ImportError::PaletteColorCountOutOfRange {
            count: expected_count,
            min: MIN_PALETTE_COLORS,
            max: MAX_PALETTE_COLORS,
        });
    }

    let mut colors = Vec::with_capacity(expected_count);

    for (line_idx, line) in lines.enumerate() {
        let line_num = line_idx + 4;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 3 {
            return Err(ImportError::PaletteEntryInvalid {
                line: line_num,
                detail: format!("expected 3 numeric fields, got {trimmed:?}"),
            });
        }

        let r = parts[0].parse::<u8>().map_err(|_| ImportError::PaletteEntryInvalid {
            line: line_num,
            detail: format!("invalid red channel: {:?}", parts[0]),
        })?;
        let g = parts[1].parse::<u8>().map_err(|_| ImportError::PaletteEntryInvalid {
            line: line_num,
            detail: format!("invalid green channel: {:?}", parts[1]),
        })?;
        let b = parts[2].parse::<u8>().map_err(|_| ImportError::PaletteEntryInvalid {
            line: line_num,
            detail: format!("invalid blue channel: {:?}", parts[2]),
        })?;

        colors.push([r, g, b]);

        if colors.len() > MAX_PALETTE_COLORS {
            return Err(ImportError::PaletteColorCountOutOfRange {
                count: colors.len(),
                min: MIN_PALETTE_COLORS,
                max: MAX_PALETTE_COLORS,
            });
        }
    }

    if colors.len() != expected_count {
        return Err(ImportError::PaletteEntryInvalid {
            line: 3,
            detail: format!(
                "declared {expected_count} colors but parsed {}",
                colors.len()
            ),
        });
    }

    Palette::validate_count(colors.len())?;
    Ok(Palette {
        name: name.to_string(),
        colors,
    })
}

/// Parse a RIFF `.pal` (Microsoft RIFF palette) file.
///
/// Binary format: "RIFF" + size + "PAL " + "data" + size + version + count + entries.
fn parse_riff_pal_palette(data: &[u8], name: &str) -> Result<Palette> {
    if data.len() < 20 {
        return Err(ImportError::PaletteEntryInvalid {
            line: 0,
            detail: "RIFF .pal too short".into(),
        });
    }

    if &data[0..4] != b"RIFF" {
        return Err(ImportError::PaletteEntryInvalid {
            line: 0,
            detail: "missing RIFF magic".into(),
        });
    }
    if &data[8..12] != b"PAL " {
        return Err(ImportError::PaletteEntryInvalid {
            line: 0,
            detail: "missing PAL  fourcc".into(),
        });
    }
    if &data[12..16] != b"data" {
        return Err(ImportError::PaletteEntryInvalid {
            line: 0,
            detail: "missing data fourcc".into(),
        });
    }

    let data_size = u32::from_le_bytes([data[16], data[17], data[18], data[19]]) as usize;
    if data.len() < 20 + data_size {
        return Err(ImportError::PaletteEntryInvalid {
            line: 0,
            detail: "RIFF data chunk truncated".into(),
        });
    }

    let payload = &data[20..20 + data_size];
    if payload.len() < 6 {
        return Err(ImportError::PaletteEntryInvalid {
            line: 0,
            detail: "RIFF payload too short".into(),
        });
    }

    let version = u16::from_le_bytes([payload[0], payload[1]]);
    if version != 0x0300 {
        return Err(ImportError::PaletteEntryInvalid {
            line: 0,
            detail: format!("unsupported RIFF palette version: {version:#06x}"),
        });
    }

    let count = u16::from_le_bytes([payload[2], payload[3]]) as usize;
    if count > MAX_PALETTE_COLORS {
        return Err(ImportError::PaletteColorCountOutOfRange {
            count,
            min: MIN_PALETTE_COLORS,
            max: MAX_PALETTE_COLORS,
        });
    }

    let entries = &payload[4..];
    if entries.len() < count * 4 {
        return Err(ImportError::PaletteEntryInvalid {
            line: 0,
            detail: format!("expected {} entries, got {}", count, entries.len() / 4),
        });
    }

    let mut colors = Vec::with_capacity(count);
    for i in 0..count {
        let offset = i * 4;
        colors.push([entries[offset], entries[offset + 1], entries[offset + 2]]);
    }

    Palette::validate_count(colors.len())?;
    Ok(Palette {
        name: name.to_string(),
        colors,
    })
}

/// Import a palette from raw bytes + filename.
///
/// Detects the format from the file extension, enforces the `<= 64 KiB` size cap,
/// and dispatches to the appropriate parser. Returns a validated `Palette` with
/// `2..=64` colors as `[u8; 3]` RGB triples.
pub fn import_palette(data: &[u8], filename: &str) -> Result<Palette> {
    if data.len() > MAX_PALETTE_BYTES {
        return Err(ImportError::SourceTooLarge {
            size: data.len(),
            max: MAX_PALETTE_BYTES,
        });
    }
    if data.is_empty() {
        return Err(ImportError::EmptySource);
    }

    let format = detect_format(filename)?;
    let name = std::path::Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported")
        .to_string();

    match format {
        PaletteFormat::Hex => {
            let content = std::str::from_utf8(data).map_err(|_| ImportError::PaletteEntryInvalid {
                line: 0,
                detail: "invalid UTF-8 in .hex file".into(),
            })?;
            parse_hex_palette(content, &name)
        }
        PaletteFormat::Gpl => {
            let content = std::str::from_utf8(data).map_err(|_| ImportError::PaletteEntryInvalid {
                line: 0,
                detail: "invalid UTF-8 in .gpl file".into(),
            })?;
            parse_gpl_palette(content, &name)
        }
        PaletteFormat::Pal => {
            // Try JASC text format first (tolerating optional Windows UTF-8 BOM), then RIFF binary
            let text_bytes = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
            if text_bytes.starts_with(b"JASC-PAL") {
                let content =
                    std::str::from_utf8(text_bytes).map_err(|_| ImportError::PaletteEntryInvalid {
                        line: 0,
                        detail: "invalid UTF-8 in .pal file".into(),
                    })?;
                parse_pal_palette(content, &name)
            } else if data.starts_with(b"RIFF") {
                parse_riff_pal_palette(data, &name)
            } else {
                Err(ImportError::PaletteFormatUnknown)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_simple() {
        let content = "FF0000\n00FF00\n0000FF\n";
        let pal = parse_hex_palette(content, "test").unwrap();
        assert_eq!(pal.len(), 3);
        assert_eq!(pal.colors[0], [255, 0, 0]);
        assert_eq!(pal.colors[1], [0, 255, 0]);
        assert_eq!(pal.colors[2], [0, 0, 255]);
    }

    #[test]
    fn parse_hex_with_hash_prefix() {
        let content = "#FF0000\n#00FF00\n";
        let pal = parse_hex_palette(content, "test").unwrap();
        assert_eq!(pal.len(), 2);
        assert_eq!(pal.colors[0], [255, 0, 0]);
    }

    #[test]
    fn parse_hex_with_comments() {
        let content = "; comment\nFF0000\n; another\n00FF00\n";
        let pal = parse_hex_palette(content, "test").unwrap();
        assert_eq!(pal.len(), 2);
    }

    #[test]
    fn parse_hex_too_few_colors() {
        let content = "FF0000\n";
        let result = parse_hex_palette(content, "test");
        assert!(matches!(
            result,
            Err(ImportError::PaletteColorCountOutOfRange { count: 1, .. })
        ));
    }

    #[test]
    fn parse_hex_too_many_colors() {
        let mut content = String::new();
        for _ in 0..65 {
            content.push_str("FF0000\n");
        }
        let result = parse_hex_palette(&content, "test");
        assert!(matches!(
            result,
            Err(ImportError::PaletteColorCountOutOfRange { count: 65, .. })
        ));
    }

    #[test]
    fn parse_hex_invalid_color() {
        let content = "FF00\n00FF00\n";
        let result = parse_hex_palette(content, "test");
        assert!(matches!(result, Err(ImportError::PaletteEntryInvalid { .. })));
    }

    #[test]
    fn parse_gpl_simple() {
        let content = "GIMP Palette\nName: Test Palette\nColumns: 2\n# Comment\n255 255 255\tWhite\n0 0 0\tBlack\n";
        let pal = parse_gpl_palette(content, "test").unwrap();
        assert_eq!(pal.name, "Test Palette");
        assert_eq!(pal.len(), 2);
        assert_eq!(pal.colors[0], [255, 255, 255]);
        assert_eq!(pal.colors[1], [0, 0, 0]);
    }

    #[test]
    fn parse_gpl_bad_header() {
        let content = "NotAPalette\n255 255 255\n0 0 0\n";
        let result = parse_gpl_palette(content, "test");
        assert!(matches!(result, Err(ImportError::PaletteEntryInvalid { line: 1, .. })));
    }

    #[test]
    fn parse_gpl_invalid_channel() {
        let content = "GIMP Palette\n999 0 0\n0 0 0\n";
        let result = parse_gpl_palette(content, "test");
        assert!(matches!(result, Err(ImportError::PaletteEntryInvalid { .. })));
    }

    #[test]
    fn parse_pal_jasc_simple() {
        let content = "JASC-PAL\n0100\n2\n255 255 255\n0 0 0\n";
        let pal = parse_pal_palette(content, "test").unwrap();
        assert_eq!(pal.len(), 2);
        assert_eq!(pal.colors[0], [255, 255, 255]);
        assert_eq!(pal.colors[1], [0, 0, 0]);
    }

    #[test]
    fn parse_pal_jasc_count_mismatch() {
        let content = "JASC-PAL\n0100\n3\n255 255 255\n0 0 0\n";
        let result = parse_pal_palette(content, "test");
        assert!(matches!(result, Err(ImportError::PaletteEntryInvalid { .. })));
    }

    #[test]
    fn parse_pal_jasc_bad_version() {
        let content = "JASC-PAL\n0200\n2\n255 255 255\n0 0 0\n";
        let result = parse_pal_palette(content, "test");
        assert!(matches!(result, Err(ImportError::PaletteEntryInvalid { line: 2, .. })));
    }

    #[test]
    fn parse_riff_pal_simple() {
        // Build a minimal RIFF .pal: RIFF....PAL data....\x00\x03\x02\x00 + 2 entries
        let mut data = Vec::new();
        data.extend_from_slice(b"RIFF");
        data.extend_from_slice(&[0u8; 4]); // size (unused)
        data.extend_from_slice(b"PAL ");
        data.extend_from_slice(b"data");
        let payload_size: u32 = 4 + 2 * 4; // version+count + 2 entries * 4 bytes
        data.extend_from_slice(&payload_size.to_le_bytes());
        data.extend_from_slice(&0x0300u16.to_le_bytes()); // version
        data.extend_from_slice(&2u16.to_le_bytes()); // count
        data.extend_from_slice(&[255, 255, 255, 0]); // white + flags
        data.extend_from_slice(&[0, 0, 0, 0]); // black + flags

        let pal = parse_riff_pal_palette(&data, "test").unwrap();
        assert_eq!(pal.len(), 2);
        assert_eq!(pal.colors[0], [255, 255, 255]);
        assert_eq!(pal.colors[1], [0, 0, 0]);
    }

    #[test]
    fn import_palette_hex_file() {
        let data = b"FF0000\n00FF00\n0000FF\n";
        let pal = import_palette(data, "my_palette.hex").unwrap();
        assert_eq!(pal.name, "my_palette");
        assert_eq!(pal.len(), 3);
    }

    #[test]
    fn import_palette_gpl_file() {
        let data = b"GIMP Palette\nName: My Pal\n255 0 0\n0 255 0\n";
        let pal = import_palette(data, "test.gpl").unwrap();
        assert_eq!(pal.name, "My Pal");
        assert_eq!(pal.len(), 2);
    }

    #[test]
    fn import_palette_jasc_pal_file() {
        let data = b"JASC-PAL\n0100\n2\n255 0 0\n0 255 0\n";
        let pal = import_palette(data, "test.pal").unwrap();
        assert_eq!(pal.len(), 2);
    }

    #[test]
    fn import_palette_unknown_extension() {
        let result = import_palette(b"FF0000\n00FF00\n", "test.txt");
        assert!(matches!(result, Err(ImportError::PaletteFormatUnknown)));
    }

    #[test]
    fn import_palette_too_large() {
        let big = vec![0u8; MAX_PALETTE_BYTES + 1];
        let result = import_palette(&big, "test.hex");
        assert!(matches!(result, Err(ImportError::SourceTooLarge { .. })));
    }

    #[test]
    fn import_palette_empty() {
        let result = import_palette(&[], "test.hex");
        assert!(matches!(result, Err(ImportError::EmptySource)));
    }

    #[test]
    fn palette_len_and_is_empty() {
        let pal = Palette {
            name: "test".into(),
            colors: vec![[0, 0, 0], [255, 255, 255]],
        };
        assert_eq!(pal.len(), 2);
        assert!(!pal.is_empty());
    }

    // P0.2 regression: UTF-8 in .hex file must not panic
    #[test]
    fn import_palette_utf8_hex_no_panic() {
        let data = "€abc\nFF0000\n00FF00\n".as_bytes();
        let result = import_palette(data, "x.hex");
        // Should either parse the valid lines or return a clean error, never panic
        match result {
            Ok(pal) => assert!(pal.len() >= 2, "parsed valid colors: {:?}", pal.colors),
            Err(ImportError::PaletteEntryInvalid { .. }) => {} // clean error is fine
            Err(e) => panic!("unexpected error type: {e}"),
        }
    }

    // P0.2 regression: UTF-8 hex color value must not panic
    #[test]
    fn parse_hex_color_utf8_no_panic() {
        let result = parse_hex_color("€FFFFF", 1);
        assert!(result.is_err(), "UTF-8 hex should error cleanly");
    }

    // P1.7 regression: GIMP .gpl with multiple spaces between channels
    #[test]
    fn parse_gpl_multiple_spaces() {
        let content = "GIMP Palette\nName: Spaced\n255   0   0\n0   255   0\n";
        let pal = parse_gpl_palette(content, "test").unwrap();
        assert_eq!(pal.len(), 2);
        assert_eq!(pal.colors[0], [255, 0, 0]);
        assert_eq!(pal.colors[1], [0, 255, 0]);
    }

    // P1.7 regression: GIMP .gpl with tabs and mixed whitespace
    #[test]
    fn parse_gpl_mixed_whitespace() {
        let content = "GIMP Palette\n255\t0\t0\tRed\n0\t255\t0\tGreen\n";
        let pal = parse_gpl_palette(content, "test").unwrap();
        assert_eq!(pal.len(), 2);
        assert_eq!(pal.colors[0], [255, 0, 0]);
        assert_eq!(pal.colors[1], [0, 255, 0]);
    }

    #[test]
    fn windows_utf8_bom_and_jasc_overlong_entries_handled_cleanly() {
        let bom_hex = "\u{FEFF}ff0000\r\n00ff00\r\n";
        let p_hex = import_palette(bom_hex.as_bytes(), "win.hex").expect("BOM hex");
        assert_eq!(p_hex.colors, vec![[255, 0, 0], [0, 255, 0]]);

        let bom_gpl = "\u{FEFF}GIMP Palette\r\n255 0 0 Red\r\n0 255 0 Green\r\n";
        let p_gpl = import_palette(bom_gpl.as_bytes(), "win.gpl").expect("BOM gpl");
        assert_eq!(p_gpl.colors, vec![[255, 0, 0], [0, 255, 0]]);

        let bom_pal = "\u{FEFF}JASC-PAL\r\n0100\r\n2\r\n255 0 0\r\n0 255 0\r\n";
        let p_pal = import_palette(bom_pal.as_bytes(), "win.pal").expect("BOM jasc pal");
        assert_eq!(p_pal.colors, vec![[255, 0, 0], [0, 255, 0]]);

        let mut overlong = String::from("JASC-PAL\n0100\n2\n");
        for _ in 0..80 {
            overlong.push_str("1 2 3\n");
        }
        assert!(matches!(
            import_palette(overlong.as_bytes(), "overlong.pal"),
            Err(ImportError::PaletteColorCountOutOfRange { .. })
        ));
    }
}
