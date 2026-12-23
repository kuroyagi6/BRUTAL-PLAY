//! The few JavaScript coercions the ported code depends on, so values that
//! arrive as loose JSON (a Drive file object, a token response) behave the way
//! they did in googleAuth.cjs / googleDrive.cjs. `None` stands for `undefined`.

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::{Number, Value};

/// JS truthiness (`!!v`).
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

/// `String(v)`.
pub(crate) fn string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => number_string(n),
        Some(Value::String(s)) => s.clone(),
        // Array.prototype.join: null/undefined elements become "".
        Some(Value::Array(a)) => a
            .iter()
            .map(|e| if e.is_null() { String::new() } else { string(Some(e)) })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".into(),
    }
}

fn number_string(n: &Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().unwrap_or(f64::NAN);
    if f == 0.0 {
        "0".into()
    } else if f.fract() == 0.0 && f.abs() < 1e21 {
        format!("{f:.0}")
    } else {
        f.to_string()
    }
}

/// `Number(v)`.
pub(crate) fn number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => string_to_number(s),
        Some(a @ Value::Array(_)) => string_to_number(&string(Some(a))),
        Some(Value::Object(_)) => f64::NAN,
    }
}

fn string_to_number(s: &str) -> f64 {
    let t = trim(s);
    if t.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = t.strip_prefix(prefix) {
            return u128::from_str_radix(digits, radix).map_or(f64::NAN, |n| n as f64);
        }
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    // Rust also accepts "inf"/"nan"; JS does not, so only digits and the
    // decimal/exponent punctuation get this far.
    if !t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-')) {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// The characters `String.prototype.trim` removes (WhiteSpace + LineTerminator).
/// Not `char::is_whitespace`: that includes U+0085 and misses U+FEFF.
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{0009}' | '\u{000A}' | '\u{000B}' | '\u{000C}' | '\u{000D}' | '\u{0020}' | '\u{00A0}'
            | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}'
            | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// `s.trim()`.
pub(crate) fn trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// `encodeURIComponent`: everything but A-Z a-z 0-9 - _ . ! ~ * ' ( ).
const URI_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub(crate) fn encode_uri_component(s: &str) -> String {
    utf8_percent_encode(s, URI_COMPONENT).to_string()
}

/// `new URLSearchParams(pairs).toString()` (WHATWG urlencoded serializer).
pub(crate) fn search_params(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

/// `s.slice(0, n)` counted in UTF-16 code units, never splitting a pair (JS
/// would leave a lone surrogate; a Rust String can't hold one).
pub(crate) fn slice_utf16(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > n {
            return &s[..i];
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truthiness_matches_js() {
        for v in [json!(null), json!(false), json!(0), json!(0.0), json!("")] {
            assert!(!truthy(Some(&v)), "{v} should be falsy");
        }
        for v in [json!(true), json!(1), json!(-1.5), json!("0"), json!(" "), json!([]), json!({})] {
            assert!(truthy(Some(&v)), "{v} should be truthy");
        }
        assert!(!truthy(None));
    }

    #[test]
    fn string_matches_js() {
        assert_eq!(string(None), "undefined");
        assert_eq!(string(Some(&json!(null))), "null");
        assert_eq!(string(Some(&json!(123))), "123");
        assert_eq!(string(Some(&json!(1.5))), "1.5");
        assert_eq!(string(Some(&json!(2.0))), "2");
        assert_eq!(string(Some(&json!(-0.0))), "0");
        assert_eq!(string(Some(&json!(true))), "true");
        assert_eq!(string(Some(&json!(["a", null, 1]))), "a,,1");
        assert_eq!(string(Some(&json!({"a": 1}))), "[object Object]");
    }

    #[test]
    fn number_matches_js() {
        assert_eq!(number(Some(&json!("12345"))), 12345.0);
        assert_eq!(number(Some(&json!(" 12 "))), 12.0);
        assert_eq!(number(Some(&json!(""))), 0.0);
        assert_eq!(number(Some(&json!("0x10"))), 16.0);
        assert_eq!(number(Some(&json!("1e3"))), 1000.0);
        assert_eq!(number(Some(&json!(3599))), 3599.0);
        assert_eq!(number(Some(&json!(null))), 0.0);
        assert!(number(Some(&json!("abc"))).is_nan());
        assert!(number(Some(&json!("inf"))).is_nan());
        assert!(number(Some(&json!("nan"))).is_nan());
        assert!(number(None).is_nan());
        assert!(number(Some(&json!({}))).is_nan());
    }

    #[test]
    fn trim_matches_js() {
        assert_eq!(trim("\u{feff} a \u{3000}"), "a");
        assert_eq!(trim("\u{0085}a"), "\u{0085}a", "JS does not trim NEL");
    }

    // Golden strings below were produced by node from the same inputs.
    #[test]
    fn encode_uri_component_matches_node() {
        assert_eq!(
            encode_uri_component("a b/c?d#e&f=g+h~i*j'k(l)m!n.o_p-q é"),
            "a%20b%2Fc%3Fd%23e%26f%3Dg%2Bh~i*j'k(l)m!n.o_p-q%20%C3%A9"
        );
    }

    #[test]
    fn search_params_matches_node() {
        assert_eq!(
            search_params(&[("pageToken", "tok/+= ~*"), ("q", "a 'b' (c)")]),
            "pageToken=tok%2F%2B%3D+%7E*&q=a+%27b%27+%28c%29"
        );
    }

    #[test]
    fn slice_utf16_counts_code_units() {
        assert_eq!(slice_utf16("abc", 2), "ab");
        assert_eq!(slice_utf16("abc", 5), "abc");
        // Each emoji is 2 code units: 3 units fit one emoji, not one and a half.
        assert_eq!(slice_utf16("😀😀", 3), "😀");
    }
}
