//! Port of `bethesda_strings/encoding.py` — encoding utilities for
//! Bethesda string files.

use encoding_rs::Encoding;

/// Map a Python codec name (as used by the original project) to an
/// `encoding_rs::Encoding`.
pub fn encoding_by_name(name: &str) -> Option<&'static Encoding> {
    let n = name.trim().to_ascii_lowercase();
    // Python's "utf-8-sig" strips the BOM when decoding; encoding_rs's utf_8
    // keeps it, so handle BOM stripping manually where it matters. For our
    // use (string-table text) mapping to plain UTF-8 is the sane choice and
    // the BOM is not part of any stored string.
    match n.as_str() {
        "utf-8" | "utf8" | "utf-8-sig" | "ascii" => Some(encoding_rs::UTF_8),
        "windows-1250" | "cp1250" => Some(encoding_rs::WINDOWS_1250),
        "windows-1251" | "cp1251" => Some(encoding_rs::WINDOWS_1251),
        "windows-1252" | "cp1252" => Some(encoding_rs::WINDOWS_1252),
        "gbk" | "gb2312" | "cp936" => Some(encoding_rs::GBK),
        // Python's "euc-kr" ≈ W3C windows-949 (superset, what browsers use).
        "euc-kr" | "cp949" | "windows-949" => Some(encoding_rs::EUC_KR),
        "utf-16le" | "utf-16-le" => Some(encoding_rs::UTF_16LE),
        "utf-16be" | "utf-16-be" => Some(encoding_rs::UTF_16BE),
        "latin-1" | "iso-8859-1" => Some(encoding_rs::WINDOWS_1252),
        _ => Encoding::for_label(name.as_bytes()),
    }
}

/// Decode bytes with a Python codec name, replacing undecodable bytes
/// (Python `errors="replace"` semantics).
pub fn decode_lossy(data: &[u8], encoding: &str) -> String {
    match encoding_by_name(encoding) {
        Some(enc) => {
            let (text, _used, had_errors) = enc.decode(data);
            if had_errors {
                // encoding_rs already substitutes U+FFFD, matching "replace".
                return text.into_owned();
            }
            text.into_owned()
        }
        None => String::from_utf8_lossy(data).into_owned(),
    }
}

/// Encode text with a Python codec name. Characters the encoding cannot
/// represent become `?` (close enough to Python's default "strict" failure
/// for our callers, without panicking).
pub fn encode(text: &str, encoding: &str) -> Vec<u8> {
    match encoding_by_name(encoding) {
        Some(enc) => {
            let (bytes, _used, had_errors) = enc.encode(text);
            if had_errors {
                // encoding_rs substitutes numeric character references for
                // non-representable chars; replace any leftover "&#" junk with
                // "?" like a lossy encoder would.
                let mut out = Vec::with_capacity(bytes.len());
                let mut i = 0;
                let b = &bytes[..];
                while i < b.len() {
                    if b[i] == b'&' && i + 1 < b.len() && b[i + 1] == b'#' {
                        out.push(b'?');
                        // skip to ';' or end
                        while i < b.len() && b[i] != b';' {
                            i += 1;
                        }
                        if i < b.len() {
                            i += 1;
                        }
                    } else {
                        out.push(b[i]);
                        i += 1;
                    }
                }
                return out;
            }
            bytes.into_owned()
        }
        None => text.as_bytes().to_vec(),
    }
}

/// The known encoding pairs by language/locale. Keys are lowercased display
/// names AND Starfield locale codes so both look-up styles work.
pub fn encoding_pair_for_key(key: &str) -> Option<(&'static str, Option<&'static str>)> {
    const W1252: Option<&str> = Some("windows-1252");
    match key {
        "english" | "en" | "french" | "fr" | "german" | "de" | "italian" | "it" | "spanish"
        | "es" | "portuguese (brazil)" | "ptbr" => Some(("utf-8", W1252)),
        "polish" | "pl" | "czech" | "cs" => Some(("utf-8", Some("windows-1250"))),
        "russian" | "ru" | "ukrainian" | "uk" | "belarusian" | "bulgarian" | "serbian" => {
            Some(("utf-8", Some("windows-1251")))
        }
        "japanese" | "ja" => Some(("utf-8", None)),
        "chinese (simplified)" | "zhhans" => Some(("utf-8", Some("gbk"))),
        "korean" | "ko" => Some(("utf-8", Some("euc-kr"))),
        _ => None,
    }
}

/// Handle encoding conversion between Bethesda-supported encodings.
///
/// Skyrim uses primary (UTF-8) and secondary (e.g., Windows-1252) encodings.
pub struct EncodingConverter;

impl EncodingConverter {
    /// Decode bytes trying primary encoding first, then secondary if needed.
    ///
    /// Returns `(decoded_string, encoding_used)`.
    pub fn decode_smart(
        data: &[u8],
        primary: &str,
        secondary: Option<&str>,
        locale: Option<&str>,
    ) -> (String, String) {
        let (primary, secondary) = if let Some(locale) = locale.filter(|_| secondary.is_none()) {
            let (p, s) = Self::get_encodings_for_locale(locale);
            (p, s)
        } else {
            (primary.to_string(), secondary.map(str::to_string))
        };

        // Strict decode: only accept when it succeeds without errors.
        if let Some(enc) = encoding_by_name(&primary) {
            let (text, _used, had_errors) = enc.decode(data);
            if !had_errors {
                return (text.into_owned(), primary);
            }
        }
        if let Some(sec) = &secondary {
            if let Some(enc) = encoding_by_name(sec) {
                let (text, _used, had_errors) = enc.decode(data);
                if !had_errors {
                    return (text.into_owned(), sec.clone());
                }
            }
        }
        // Fallback to UTF-8 with replacement.
        (
            String::from_utf8_lossy(data).into_owned(),
            "utf-8".to_string(),
        )
    }

    /// Convert encoded bytes from one encoding to another.
    /// Mirrors `convert_encoding`: strips trailing NULs before decode,
    /// appends one NUL after encode.
    pub fn convert_encoding(data: &[u8], from_enc: &str, to_enc: &str) -> Vec<u8> {
        let trimmed = match data.iter().rposition(|&b| b != 0) {
            Some(last) => &data[..=last],
            None => &[],
        };
        let text = decode_lossy(trimmed, from_enc);
        let mut out = encode(&text, to_enc);
        out.push(0);
        out
    }

    /// Detect the character encoding of raw string-data bytes sampled from a
    /// Bethesda string file.
    ///
    /// Detection order:
    /// 1. Byte-order marks (BOM) — 100% confidence.
    /// 2. Strict UTF-8 decode — very high confidence when successful.
    /// 3. UTF-8 lead-byte pattern analysis vs CP1251 standalone-byte analysis.
    /// 4. CP1251 validation (decode + count resulting Cyrillic codepoints).
    /// 5. Mostly-ASCII check — fewer than 1% replacement chars → UTF-8.
    /// 6. CP1252 as final fallback for non-Cyrillic Western files.
    ///
    /// Returns `(encoding_name, confidence_0_to_1, human_readable_method)`.
    pub fn detect_encoding(text_bytes: &[u8]) -> (String, f32, String) {
        if text_bytes.is_empty() {
            return ("utf-8".into(), 1.0, "default (no string data)".into());
        }

        // 1. BOM
        if text_bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            return ("utf-8-sig".into(), 1.0, "UTF-8 BOM".into());
        }
        if text_bytes.starts_with(&[0xFF, 0xFE]) {
            return ("utf-16-le".into(), 1.0, "UTF-16 LE BOM".into());
        }
        if text_bytes.starts_with(&[0xFE, 0xFF]) {
            return ("utf-16-be".into(), 1.0, "UTF-16 BE BOM".into());
        }

        let total = text_bytes.len();
        let high_bytes = text_bytes.iter().filter(|&&b| b > 0x7F).count();

        if high_bytes == 0 {
            return ("utf-8".into(), 0.95, "ASCII-only content".into());
        }

        // 2. Strict UTF-8 decode
        if std::str::from_utf8(text_bytes).is_ok() {
            let utf8_cyrillic_pairs = (0..total - 1)
                .filter(|&i| {
                    matches!(text_bytes[i], 0xD0..=0xD3) && (0x80..=0xBF).contains(&text_bytes[i + 1])
                })
                .count();
            let utf8_pairs = (0..total - 1)
                .filter(|&i| {
                    (0xC2..=0xDF).contains(&text_bytes[i])
                        && (0x80..=0xBF).contains(&text_bytes[i + 1])
                })
                .count();
            let utf8_3byte = (0..total.saturating_sub(2))
                .filter(|&i| {
                    (0xE0..=0xEF).contains(&text_bytes[i])
                        && (0x80..=0xBF).contains(&text_bytes[i + 1])
                        && (0x80..=0xBF).contains(&text_bytes[i + 2])
                })
                .count();
            let confirmed_pairs = utf8_cyrillic_pairs + utf8_pairs + utf8_3byte;
            if confirmed_pairs > 0 {
                let conf = (0.85 + (confirmed_pairs as f32 / high_bytes.max(1) as f32) * 0.15).min(0.97);
                return (
                    "utf-8".into(),
                    conf,
                    format!("strict UTF-8 (Cyrillic pairs: {utf8_cyrillic_pairs})"),
                );
            }
            return (
                "utf-8".into(),
                0.80,
                "strict UTF-8 decode (no multi-byte sequences confirmed)".into(),
            );
        }

        // 3. UTF-8 failed — byte-pattern analysis
        let cp1251_range = text_bytes.iter().filter(|&&b| (0xC0..=0xFF).contains(&b)).count();
        let cp1251_ratio = cp1251_range as f32 / total as f32;

        let lossy = String::from_utf8_lossy(text_bytes);
        let replacement_count = lossy.matches('\u{FFFD}').count();
        let replacement_ratio = replacement_count as f32 / lossy.len().max(1) as f32;

        // 4. CP1251 validation
        if replacement_ratio > 0.03 || cp1251_ratio > 0.10 {
            let (decoded, _used, had_errors) = encoding_rs::WINDOWS_1251.decode(text_bytes);
            if !had_errors {
                let cyrillic_chars = decoded
                    .chars()
                    .filter(|&c| ('\u{0400}'..='\u{04FF}').contains(&c))
                    .count();
                let cyrillic_ratio = cyrillic_chars as f32 / decoded.chars().count().max(1) as f32;
                if cyrillic_ratio > 0.08 {
                    let conf = (0.55 + cyrillic_ratio * 0.55).min(0.92);
                    return (
                        "windows-1251".into(),
                        conf,
                        format!(
                            "Cyrillic byte patterns ({:.0}% Cyrillic, {:.0}% UTF-8 errors)",
                            cyrillic_ratio * 100.0,
                            replacement_ratio * 100.0
                        ),
                    );
                }
            }
        }

        // 5. Mostly-ASCII UTF-8 check
        if replacement_ratio < 0.01 {
            return (
                "utf-8".into(),
                0.65,
                format!(
                    "UTF-8 (ASCII-dominant; {:.2}% undecodable bytes ignored)",
                    replacement_ratio * 100.0
                ),
            );
        }

        // 6. CP1252 fallback
        {
            let (_text, _used, had_errors) = encoding_rs::WINDOWS_1252.decode(text_bytes);
            if !had_errors {
                return (
                    "windows-1252".into(),
                    0.45,
                    "CP1252 fallback (non-Cyrillic high bytes)".into(),
                );
            }
        }

        ("utf-8".into(), 0.30, "fallback (inconclusive)".into())
    }

    /// Get primary and secondary encodings for a locale. Accepts both
    /// Starfield locale codes and full display names; BCP-47 variants like
    /// `"uk_UA"` / `"uk-UA"` are also handled.
    pub fn get_encodings_for_locale(locale: &str) -> (String, Option<String>) {
        let key = locale.trim().to_lowercase();

        if let Some(pair) = encoding_pair_for_key(&key) {
            return (pair.0.to_string(), pair.1.map(str::to_string));
        }

        // BCP-47 separator normalisation: "uk_UA" → "uk", "zh-Hans" → "zhhans"
        let base: String = key
            .replace(['-', '_'], "")
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string();
        if let Some(pair) = encoding_pair_for_key(&base) {
            return (pair.0.to_string(), pair.1.map(str::to_string));
        }

        let short = key
            .split(['_', '-'])
            .next()
            .unwrap_or("")
            .to_string();
        if let Some(pair) = encoding_pair_for_key(&short) {
            return (pair.0.to_string(), pair.1.map(str::to_string));
        }

        ("utf-8".to_string(), Some("windows-1252".to_string()))
    }

    /// Validate Ukrainian text for common issues.
    /// Returns `(is_valid, list_of_issues)`.
    pub fn validate_ukrainian_text(text: &str) -> (bool, Vec<String>) {
        let mut issues = Vec::new();
        const RUSSIAN_ONLY: [(&str, &str); 6] = [
            ("ё", "ьо/е"),
            ("Ё", "ЬО/Е"),
            ("ы", "и"),
            ("Ы", "И"),
            ("э", "е"),
            ("Э", "Е"),
        ];
        for (ru_char, ua_suggestion) in RUSSIAN_ONLY {
            if text.contains(ru_char) {
                issues.push(format!(
                    "Russian character '{ru_char}' found, consider Ukrainian '{ua_suggestion}'"
                ));
            }
        }
        (issues.is_empty(), issues)
    }

    /// Fix common Ukrainian text issues (Russian character substitutions).
    pub fn fix_common_ukrainian_issues(text: &str) -> String {
        text.replace('ё', "ьо")
            .replace('ы', "и")
            .replace('э', "е")
            .replace('ъ', "")
    }
}


