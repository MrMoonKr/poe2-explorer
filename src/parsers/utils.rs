use anyhow::{anyhow, Context, Result};
use regex::Regex;

/// Parse UTF-16 with BOM (Byte Order Mark) detection
/// Returns the string with automatic endianness detection
pub fn utf16_bom_to_string(bytes: &[u8]) -> Result<String> {
    if bytes.len() < 2 {
        return Err(anyhow!("Not enough bytes for BOM"));
    }

    let (first, rest) = bytes.split_at(2);

    match first {
        [0xff, 0xfe] => {
            // UTF-16 LE
            let bytes_u16: Vec<u16> = rest
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            String::from_utf16(&bytes_u16).context("Failed to decode UTF-16 LE")
        }
        [0xfe, 0xff] => {
            // UTF-16 BE
            let bytes_u16: Vec<u16> = rest
                .chunks_exact(2)
                .map(|b| u16::from_be_bytes([b[0], b[1]]))
                .collect();
            String::from_utf16(&bytes_u16).context("Failed to decode UTF-16 BE")
        }
        _ => Err(anyhow!(
            "Invalid UTF-16 BOM: {:02x} {:02x}",
            first[0],
            first[1]
        )),
    }
}

/// Remove trailing commas before closing brackets (for JSON-like formats)
pub fn remove_trailing_commas(content: &str) -> String {
    if let Ok(re) = Regex::new(r",\s*([\]}\)])") {
        re.replace_all(content, "$1").to_string()
    } else {
        content.to_string()
    }
}

/// Parse a UTF-16 LE string from bytes without BOM
pub fn utf16le_to_string(bytes: &[u8]) -> Result<String> {
    if bytes.len() % 2 != 0 {
        return Err(anyhow!("UTF-16 bytes must be even length"));
    }

    let bytes_u16: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();

    String::from_utf16(&bytes_u16).context("Failed to decode UTF-16 LE")
}

/// Little-endian u32 parsing
pub fn read_le_u32(bytes: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*bytes)
}

/// Little-endian f32 parsing
pub fn read_le_f32(bytes: &[u8; 4]) -> f32 {
    f32::from_le_bytes(*bytes)
}

/// Little-endian f16 parsing
pub fn read_le_f16(bytes: &[u8; 2]) -> f32 {
    // Convert f16 to f32 (approximation)
    let bits = u16::from_le_bytes(*bytes);
    f16_to_f32(bits)
}

/// Convert f16 (half-precision float) to f32
/// This is a simple approximation; a proper implementation would use the half crate
fn f16_to_f32(f16_bits: u16) -> f32 {
    let sign = (f16_bits >> 15) & 1;
    let exponent = (f16_bits >> 10) & 0x1f;
    let mantissa = f16_bits & 0x3ff;

    let sign_f = if sign == 1 { -1.0 } else { 1.0 };

    if exponent == 0 {
        if mantissa == 0 {
            sign_f * 0.0
        } else {
            sign_f * (mantissa as f32 / 1024.0) * (2.0_f32).powi(-14)
        }
    } else if exponent == 31 {
        if mantissa == 0 {
            sign_f * f32::INFINITY
        } else {
            f32::NAN
        }
    } else {
        let exp = exponent as i32 - 15;
        sign_f * (1.0 + (mantissa as f32 / 1024.0)) * (2.0_f32).powi(exp)
    }
}

/// Read a null-terminated UTF-16 LE string
pub fn read_utf16le_cstring(bytes: &[u8]) -> Result<(String, usize)> {
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == 0 && bytes[i + 1] == 0 {
            let string = utf16le_to_string(&bytes[0..i])?;
            return Ok((string, i + 2));
        }
        i += 2;
    }
    Err(anyhow!("Null-terminated UTF-16 string not found"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_utf16_bom_le() {
        let data = b"\xff\xfeH\x00e\x00l\x00l\x00o\x00"; // "Hello" in UTF-16 LE with BOM
        let result = utf16_bom_to_string(data).unwrap();
        assert_eq!(result, "Hello");
    }

    #[test]
    fn test_remove_trailing_commas() {
        let input = r#"{"key": "value",}"#;
        let output = remove_trailing_commas(input);
        assert_eq!(output, r#"{"key": "value"}"#);
    }
}

/// A file's plain-text header lines (`version 5`, ...) and the JSON document after them.
pub fn split_json_body(text: &str) -> Option<(Vec<String>, &str)> {
    let mut header = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with('{') || t.starts_with('[') {
            break;
        }
        header.push(line.trim().to_string());
        offset += line.len();
    }
    if offset >= text.len() {
        return None;
    }
    Some((header.into_iter().filter(|h| !h.is_empty()).collect(), &text[offset..]))
}

/// Text of a game file: BOM-marked UTF-16 (either endian) or UTF-8, and BOM-less
/// UTF-16LE (many `.mat` files) recognised by the zero high bytes of ASCII.
pub fn decode_text_lossy(data: &[u8]) -> String {
    if let Some(text) = data.strip_prefix(&[0xFF, 0xFE]) {
        return utf16le_lossy(text);
    }
    if let Some(text) = data.strip_prefix(&[0xFE, 0xFF]) {
        let u: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    if let Some(text) = data.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(text).to_string();
    }
    let probe = &data[..data.len().min(256)];
    if probe.len() >= 4 && probe.len().is_multiple_of(2) {
        let odd_zero = probe.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
        let even_zero = probe.iter().step_by(2).filter(|b| **b == 0).count();
        if odd_zero * 10 >= probe.len() * 4 && even_zero == 0 {
            return utf16le_lossy(data);
        }
    }
    String::from_utf8_lossy(data).to_string()
}

/// UTF-16LE text, with U+FFFD for each unpaired surrogate; a last odd byte is left out.
pub fn utf16le_lossy(data: &[u8]) -> String {
    decode_utf16le(data, true).unwrap_or_default()
}

/// UTF-16LE text, or `None` where a surrogate is unpaired; a last odd byte is left out.
pub fn utf16le_strict(data: &[u8]) -> Option<String> {
    decode_utf16le(data, false)
}

fn decode_utf16le(data: &[u8], lossy: bool) -> Option<String> {
    let (blocks, _) = data.as_chunks::<16>();
    let mut out = String::with_capacity(data.len() / 2 + data.len() / 16);
    let mut at = 0;
    while at < data.len() / 2 {
        // Most game text is ASCII, taken eight letters at a time.
        if at.is_multiple_of(8) {
            let ascii = blocks[(at / 8).min(blocks.len())..].iter().take_while(|b| u128::from_le_bytes(**b) & 0xFF80_FF80_FF80_FF80_FF80_FF80_FF80_FF80 == 0);
            for block in ascii {
                let letters: [u8; 8] = std::array::from_fn(|i| block[i * 2]);
                out.push_str(std::str::from_utf8(&letters).ok()?);
                at += 8;
            }
        }
        let end = ((at / 8 + 1) * 8).min(data.len() / 2);
        while at < end {
            let unit = |at: usize| data.get(at * 2..at * 2 + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
            let Some(first) = unit(at) else { break };
            at += 1;
            match char::from_u32(u32::from(first)) {
                Some(c) => out.push(c),
                None => match unit(at).and_then(|second| char::decode_utf16([first, second]).next()?.ok()) {
                    Some(c) => {
                        out.push(c);
                        at += 1;
                    }
                    None if lossy => out.push(char::REPLACEMENT_CHARACTER),
                    None => return None,
                },
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod decode_tests {
    use super::{decode_text_lossy, utf16le_lossy, utf16le_strict};

    #[test]
    fn utf16_decodes_as_the_standard_library_does() {
        let mut noise = 7u32;
        let mut next = |below: u32| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 8) % below
        };
        for round in 0..4000 {
            let units: Vec<u16> = (0..next(60))
                .map(|_| match next(if round % 2 == 0 { 40 } else { 6 }) {
                    0 => 0xD800 + next(0x800) as u16,
                    1 => 0xD83D,
                    2 => 0xDE00,
                    3 => next(0x10000) as u16,
                    _ => next(0x80) as u16,
                })
                .collect();
            let mut bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
            if round % 3 == 0 {
                bytes.push(b'x');
            }
            assert_eq!(utf16le_lossy(&bytes), String::from_utf16_lossy(&units));
            assert_eq!(utf16le_strict(&bytes), String::from_utf16(&units).ok());
        }
    }


    #[test]
    fn decodes_bomless_utf16le() {
        let text = "{\"version\":4}";
        let bytes: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(decode_text_lossy(&bytes), text);
        let mut with_bom = vec![0xFF, 0xFE];
        with_bom.extend(&bytes);
        assert_eq!(decode_text_lossy(&with_bom), text);
        assert_eq!(decode_text_lossy(b"plain utf8"), "plain utf8");
    }
}
