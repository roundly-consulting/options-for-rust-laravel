//! The PHP behaviours the stored format depends on, reproduced exactly: number and float
//! strings, the scalar casts Eloquent applies on read, `json_encode` with default flags, and the
//! `Str::kebab` / `Str::title` rules behind the presentation labels. Each is pinned by a golden
//! from the PHP twin (`casts.json`, `presentation.json`).

use std::fmt::Write as _;

use icu_properties::CodePointSetData;
use icu_properties::props::{CaseIgnorable, Cased};
use serde_json::Value;

/// `(string) $float`: 14 significant digits (`precision = 14`), PHP's `E` notation outside
/// `1e-4 ..= 1e15`.
pub(crate) fn float_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NAN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "INF" } else { "-INF" }.to_owned();
    }
    let (digits, decpt) = decimal_digits(&format!("{:.13e}", value.abs()));
    gcvt(value.is_sign_negative(), &digits, decpt, 14, 'E')
}

/// A float as `json_encode` writes it (`serialize_precision = -1`): the shortest digits that
/// read back the same, PHP's `e` notation outside `1e-4 ..= 1e17`.
pub(crate) fn json_float(value: f64) -> String {
    let (digits, decpt) = decimal_digits(&format!("{:e}", value.abs()));
    gcvt(value.is_sign_negative(), &digits, decpt, 17, 'e')
}

/// The significant digits of a `{:e}`-formatted float, trailing zeros removed, and the position
/// of the decimal point (`0.d1d2… × 10^decpt`).
fn decimal_digits(formatted: &str) -> (String, i32) {
    let (mantissa, exponent) = formatted.split_once('e').unwrap_or((formatted, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    if digits.is_empty() {
        return ("0".to_owned(), 1);
    }
    (digits.to_owned(), exponent + 1)
}

/// `php_gcvt`: the digits in fixed notation, or exponential when the point is too far out.
fn gcvt(negative: bool, digits: &str, decpt: i32, ndigit: i32, exponent_char: char) -> String {
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if digits == "0" {
        out.push('0');
        return out;
    }
    if decpt < -3 || (decpt >= 0 && decpt > ndigit) {
        let exponent = decpt - 1;
        let mut chars = digits.chars();
        if let Some(first) = chars.next() {
            out.push(first);
        }
        out.push('.');
        let rest: String = chars.collect();
        out.push_str(if rest.is_empty() { "0" } else { &rest });
        out.push(exponent_char);
        out.push(if exponent < 0 { '-' } else { '+' });
        out.push_str(&exponent.unsigned_abs().to_string());
    } else if decpt < 0 {
        out.push_str("0.");
        for _ in decpt..0 {
            out.push('0');
        }
        out.push_str(digits);
    } else {
        let point = usize::try_from(decpt).unwrap_or(0);
        let integer: String = digits.chars().take(point).collect();
        if integer.is_empty() {
            out.push('0');
        } else {
            out.push_str(&integer);
            for _ in integer.len()..point {
                out.push('0');
            }
        }
        let fraction: String = digits.chars().skip(point).collect();
        if !fraction.is_empty() {
            out.push('.');
            out.push_str(&fraction);
        }
    }
    out
}

/// The leading numeric part of a string as PHP reads it (`is_numeric_string` allowing errors):
/// optional whitespace and sign, digits, a fraction and an exponent. `None` when no digit leads.
fn numeric_prefix(raw: &str) -> Option<(&str, bool)> {
    let trimmed = raw.trim_start_matches([' ', '\t', '\n', '\r', '\u{0b}', '\u{0c}']);
    let bytes = trimmed.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end = 1;
    }
    let digits_start = end;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    let mut integer = true;
    let mut seen_digit = end > digits_start;
    if bytes.get(end) == Some(&b'.') {
        let mut fraction_end = end + 1;
        while bytes.get(fraction_end).is_some_and(u8::is_ascii_digit) {
            fraction_end += 1;
        }
        if fraction_end > end + 1 || seen_digit {
            seen_digit |= fraction_end > end + 1;
            integer = false;
            end = fraction_end;
        }
    }
    if !seen_digit {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent_end = end + 1;
        if matches!(bytes.get(exponent_end), Some(b'+' | b'-')) {
            exponent_end += 1;
        }
        let exponent_digits = exponent_end;
        while bytes.get(exponent_end).is_some_and(u8::is_ascii_digit) {
            exponent_end += 1;
        }
        if exponent_end > exponent_digits {
            integer = false;
            end = exponent_end;
        }
    }
    trimmed.get(..end).map(|prefix| (prefix, integer))
}

/// `(int) $string`: the leading number, truncated; `0` when none leads. Out-of-range values
/// saturate.
pub(crate) fn int_cast(raw: &str) -> i64 {
    match numeric_prefix(raw) {
        None => 0,
        Some((prefix, true)) => prefix
            .parse::<i64>()
            .unwrap_or_else(|_| if prefix.starts_with('-') { i64::MIN } else { i64::MAX }),
        Some((prefix, false)) => {
            let value = prefix.parse::<f64>().unwrap_or(0.0);
            if value.is_nan() {
                0
            } else {
                // Saturating, as PHP caps a numeric string's out-of-range value.
                #[allow(clippy::cast_possible_truncation)]
                let truncated = value.trunc() as i64;
                truncated
            }
        }
    }
}

/// Eloquent's `float` cast on read: `Infinity`, `-Infinity` and `NaN` by name, else
/// `(float) $string`.
pub(crate) fn float_cast(raw: &str) -> f64 {
    match raw {
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        "NaN" => f64::NAN,
        _ => numeric_prefix(raw)
            .and_then(|(prefix, _)| prefix.parse::<f64>().ok())
            .unwrap_or(0.0),
    }
}

/// `(bool) $string`: only `""` and `"0"` are false.
pub(crate) fn bool_cast(raw: &str) -> bool {
    !(raw.is_empty() || raw == "0")
}

/// `json_encode($value)` with default flags: slashes and non-ASCII escaped, integral floats
/// without a fraction.
pub(crate) fn json_encode(value: &Value) -> String {
    let mut out = String::new();
    write_json(value, &mut out);
    out
}

fn write_json(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => {
            if number.is_f64() {
                out.push_str(&json_float(number.as_f64().unwrap_or(0.0)));
            } else {
                out.push_str(&number.to_string());
            }
        }
        Value::String(text) => write_json_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json_string(key, out);
                out.push(':');
                write_json(item, out);
            }
            out.push('}');
        }
    }
}

fn write_json_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if u32::from(character) < 0x20 || u32::from(character) > 0x7f => {
                let mut units = [0_u16; 2];
                for unit in character.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

/// `Str::kebab($key)`: words split at capitals, lower-cased, joined with `-`.
pub(crate) fn kebab(value: &str) -> String {
    if value.chars().all(|character| character.is_ascii_lowercase()) && !value.is_empty() {
        return value.to_owned();
    }
    // `ucwords` (ASCII, space-delimited), then the whitespace goes.
    let mut words = String::new();
    let mut at_word_start = true;
    for character in value.chars() {
        if matches!(character, ' ' | '\t' | '\r' | '\n' | '\u{0b}' | '\u{0c}') {
            at_word_start = true;
            continue;
        }
        words.push(if at_word_start {
            character.to_ascii_uppercase()
        } else {
            character
        });
        at_word_start = false;
    }
    let mut out = String::new();
    for (index, character) in words.chars().enumerate() {
        if index > 0 && character.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(character);
    }
    out.to_lowercase()
}

/// `Str::title($value)` (`mb_convert_case(MB_CASE_TITLE)`): a cased letter starts a word unless
/// a cased letter came before it, with case-ignorable characters (`.`, `'`, …) in between.
pub(crate) fn title(value: &str) -> String {
    let cased = CodePointSetData::new::<Cased>();
    let ignorable = CodePointSetData::new::<CaseIgnorable>();
    let mut out = String::new();
    let mut in_word = false;
    for character in value.chars() {
        if cased.contains(character) {
            if in_word {
                out.extend(character.to_lowercase());
            } else {
                out.extend(character.to_uppercase());
                in_word = true;
            }
        } else {
            out.push(character);
            if !ignorable.contains(character) {
                in_word = false;
            }
        }
    }
    out
}

/// An option's default `readable()`: kebab, title-cased, dashes as spaces.
pub(crate) fn readable(key: &str) -> String {
    title(&kebab(key)).replace('-', " ")
}

/// A group's default `label()`: dashes as spaces, title-cased.
pub(crate) fn group_label(key: &str) -> String {
    title(&key.replace('-', " "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_follow_php() {
        assert_eq!(float_to_string(1.0), "1");
        assert_eq!(float_to_string(0.1 + 0.2), "0.3");
        assert_eq!(float_to_string(1e20), "1.0E+20");
        assert_eq!(float_to_string(1e-7), "1.0E-7");
        assert_eq!(float_to_string(0.0001), "0.0001");
        assert_eq!(float_to_string(-0.0), "-0");
        assert_eq!(float_to_string(f64::NAN), "NAN");
        assert_eq!(float_to_string(f64::NEG_INFINITY), "-INF");
        assert_eq!(float_to_string(1e14), "1.0E+14");
        assert_eq!(float_to_string(12_345.678), "12345.678");
        assert_eq!(json_float(1.0), "1");
        assert_eq!(json_float(1e20), "1.0e+20");
        assert_eq!(json_float(0.1 + 0.2), "0.30000000000000004");
    }

    #[test]
    fn scalar_casts_follow_php() {
        assert_eq!(int_cast("12abc"), 12);
        assert_eq!(int_cast(" 5"), 5);
        assert_eq!(int_cast("1e3"), 1000);
        assert_eq!(int_cast(".5"), 0);
        assert_eq!(int_cast("-"), 0);
        assert_eq!(int_cast("99999999999999999999"), i64::MAX);
        assert_eq!(int_cast("-99999999999999999999"), i64::MIN);
        assert!((float_cast("1.e2") - 100.0).abs() < f64::EPSILON);
        assert!(float_cast("Infinity").is_infinite());
        assert!(float_cast("-Infinity").is_sign_negative());
        assert!(float_cast("NaN").is_nan());
        assert!((float_cast("2e") - 2.0).abs() < f64::EPSILON);
    }

    #[test]
    fn json_escapes_like_php() {
        let value = serde_json::json!({"a": "\u{1}\u{8}\u{c}\n\r\t\\\"", "b": [1.5, -2, null, false]});
        assert_eq!(
            json_encode(&value),
            r#"{"a":"\u0001\b\f\n\r\t\\\"","b":[1.5,-2,null,false]}"#
        );
    }
}
