//! The few JavaScript built-ins whose exact semantics the ported code relies on.
//! Rust's `str::trim` and `str::parse` differ from `String.prototype.trim` and
//! `parseInt` at the edges (U+FEFF, U+0085, numeric prefixes), so the port
//! uses these instead.

/// ECMAScript WhiteSpace + LineTerminator: what `String.prototype.trim` and
/// `parseInt` strip. Differs from Rust's `char::is_whitespace`: includes
/// U+FEFF, excludes U+0085.
pub fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{A}' | '\u{B}' | '\u{C}' | '\u{D}' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// `String.prototype.trim`.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_whitespace)
}

/// `parseInt(s, 10)`: leading JS whitespace, optional sign, then the longest
/// run of ASCII digits; anything after is ignored. `None` is `NaN`. Values
/// past `i64` saturate (the caller only compares them against byte counts
/// capped far lower, so a saturated value behaves like JS's huge double).
pub fn js_parse_int10(s: &str) -> Option<i64> {
    let s = s.trim_start_matches(is_js_whitespace);
    let (negative, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit);
    let mut value: i64 = 0;
    let mut seen = false;
    for d in digits {
        seen = true;
        value = value.saturating_mul(10).saturating_add(i64::from(d - b'0'));
    }
    seen.then_some(if negative { -value } else { value })
}

/// Node decodes HTTP header bytes as latin1 (one byte -> one code point), so a
/// UTF-8 `icy-name` arrives as mojibake. Kept for parity.
pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// `Buffer.prototype.subarray(start)` for a possibly negative `start`.
pub fn subarray_from(len: usize, start: i64) -> usize {
    if start >= 0 {
        usize::try_from(start).map_or(len, |s| s.min(len))
    } else {
        let back = usize::try_from(start.unsigned_abs()).unwrap_or(usize::MAX);
        len.saturating_sub(back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_matches_js() {
        assert_eq!(js_trim("\u{feff}\u{a0} x \u{2028}\u{3000}"), "x");
        // U+0085 (NEL) is whitespace to Rust but not to JS.
        assert_eq!(js_trim("\u{85}x\u{85}"), "\u{85}x\u{85}");
        assert_eq!(js_trim(" \t\r\n"), "");
        assert_eq!(js_trim("a b"), "a b");
    }

    #[test]
    fn parse_int_matches_js() {
        assert_eq!(js_parse_int10("16000"), Some(16000));
        assert_eq!(js_parse_int10("  16000"), Some(16000));
        assert_eq!(js_parse_int10("\u{feff}8"), Some(8));
        assert_eq!(js_parse_int10("8xyz"), Some(8));
        assert_eq!(js_parse_int10("+8"), Some(8));
        assert_eq!(js_parse_int10("-17"), Some(-17));
        assert_eq!(js_parse_int10("0x10"), Some(0));
        assert_eq!(js_parse_int10("1e3"), Some(1));
        assert_eq!(js_parse_int10("16000.9"), Some(16000));
        assert_eq!(js_parse_int10("abc"), None);
        assert_eq!(js_parse_int10(""), None);
        assert_eq!(js_parse_int10("-"), None);
        assert_eq!(js_parse_int10("+-1"), None);
        assert_eq!(js_parse_int10("Infinity"), None);
        assert_eq!(js_parse_int10("99999999999999999999999"), Some(i64::MAX));
    }

    #[test]
    fn latin1_is_byte_per_char() {
        assert_eq!(latin1("Café".as_bytes()), "CafÃ©");
        assert_eq!(latin1(&[0x41, 0xff]), "A\u{ff}");
    }

    #[test]
    fn subarray_from_matches_buffer() {
        assert_eq!(subarray_from(10, 4), 4);
        assert_eq!(subarray_from(10, 40), 10);
        assert_eq!(subarray_from(10, -3), 7);
        assert_eq!(subarray_from(10, -30), 0);
        assert_eq!(subarray_from(0, -1), 0);
        assert_eq!(subarray_from(5, i64::MIN), 0);
    }
}
