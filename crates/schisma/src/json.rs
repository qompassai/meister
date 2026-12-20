//! A bounded JSON value, serializer, and parser — the only data
//! model the instrument needs, implemented on `std` alone so the
//! crate keeps zero dependencies (DESIGN.md §5).
//!
//! Determinism is a contract: object keys are stored in a
//! [`BTreeMap`], so serialisation order is sorted and stable, and two
//! encodings of the same value are byte-identical. The parser is
//! bounded (input bytes, nesting depth) and strict: duplicate object
//! keys, trailing content, lone surrogates, unescaped control
//! characters, and non-finite numbers are all rejected.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::{Error, Result};

/// Maximum bytes accepted by [`JsonValue::parse`].
pub const MAX_JSON_BYTES: usize = 1024 * 1024;
/// Maximum nesting depth accepted by [`JsonValue::parse`].
pub const MAX_JSON_DEPTH: usize = 32;

/// A JSON value. Numbers are `f64`; a non-finite number (NaN,
/// infinities) serialises as `null` — parse never produces one, and
/// [`JsonValue::number`] refuses to construct one, so the `null`
/// rendering is reachable only through the raw `Num` variant.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JsonValue>),
    Obj(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    /// A finite number, or [`Error::Invalid`]. Integers keep their
    /// exact value: any `i64`/`u64` that fits in `f64`'s 53-bit
    /// mantissa is exact, and counts/timestamps in this instrument
    /// are far below that bound.
    pub fn number(n: f64) -> Result<JsonValue> {
        if n.is_finite() {
            Ok(JsonValue::Num(n))
        } else {
            Err(Error::Invalid(format!(
                "non-finite number {n} has no JSON form"
            )))
        }
    }

    /// An object from key/value pairs; later duplicates overwrite
    /// earlier ones (construction is the caller's contract — the
    /// parser, which faces untrusted text, rejects duplicates).
    pub fn object(pairs: Vec<(&str, JsonValue)>) -> JsonValue {
        let mut map = BTreeMap::new();
        for (k, v) in pairs {
            map.insert(k.to_string(), v);
        }
        JsonValue::Obj(map)
    }

    /// Serialise deterministically: sorted object keys, no
    /// insignificant whitespace, minimal string escaping.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_into(&mut out);
        out
    }

    fn write_into(&self, out: &mut String) {
        match self {
            JsonValue::Null => out.push_str("null"),
            JsonValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            JsonValue::Num(n) => write_number(*n, out),
            JsonValue::Str(s) => write_string(s, out),
            JsonValue::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_into(out);
                }
                out.push(']');
            }
            JsonValue::Obj(map) => {
                out.push('{');
                for (i, (k, v)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(k, out);
                    out.push(':');
                    v.write_into(out);
                }
                out.push('}');
            }
        }
    }

    /// Parse one complete JSON document. Bounded and strict; see the
    /// module docs for what is rejected.
    pub fn parse(text: &str) -> Result<JsonValue> {
        if text.len() > MAX_JSON_BYTES {
            return Err(Error::Limit(format!(
                "JSON input {} bytes exceeds {MAX_JSON_BYTES}",
                text.len()
            )));
        }
        let mut p = Parser {
            bytes: text.as_bytes(),
            pos: 0,
        };
        p.skip_ws();
        let value = p.parse_value(0)?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return Err(Error::Invalid(format!(
                "trailing content after JSON value at byte {}",
                p.pos
            )));
        }
        Ok(value)
    }
}

impl From<bool> for JsonValue {
    fn from(b: bool) -> JsonValue {
        JsonValue::Bool(b)
    }
}

impl From<i64> for JsonValue {
    fn from(n: i64) -> JsonValue {
        JsonValue::Num(n as f64)
    }
}

impl From<u64> for JsonValue {
    fn from(n: u64) -> JsonValue {
        JsonValue::Num(n as f64)
    }
}

impl From<usize> for JsonValue {
    fn from(n: usize) -> JsonValue {
        JsonValue::Num(n as f64)
    }
}

impl From<&str> for JsonValue {
    fn from(s: &str) -> JsonValue {
        JsonValue::Str(s.to_string())
    }
}

impl From<String> for JsonValue {
    fn from(s: String) -> JsonValue {
        JsonValue::Str(s)
    }
}

impl From<Vec<JsonValue>> for JsonValue {
    fn from(items: Vec<JsonValue>) -> JsonValue {
        JsonValue::Arr(items)
    }
}

fn write_number(n: f64, out: &mut String) {
    if !n.is_finite() {
        out.push_str("null");
        return;
    }
    if n == n.trunc() && n.abs() < 9_007_199_254_740_992.0 {
        // Integral and exactly representable: print without a fraction.
        let _ = write!(out, "{}", n as i64);
    } else {
        let _ = write!(out, "{n}");
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue> {
        if depth > MAX_JSON_DEPTH {
            return Err(Error::Limit(format!(
                "JSON nesting exceeds {MAX_JSON_DEPTH} levels"
            )));
        }
        match self.peek() {
            Some(b'n') => self.literal("null", JsonValue::Null),
            Some(b't') => self.literal("true", JsonValue::Bool(true)),
            Some(b'f') => self.literal("false", JsonValue::Bool(false)),
            Some(b'"') => Ok(JsonValue::Str(self.parse_string()?)),
            Some(b'[') => self.parse_array(depth),
            Some(b'{') => self.parse_object(depth),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            other => Err(Error::Invalid(format!(
                "unexpected byte {other:?} at {} while parsing a JSON value",
                self.pos
            ))),
        }
    }

    fn literal(&mut self, text: &str, value: JsonValue) -> Result<JsonValue> {
        if self.bytes[self.pos..].starts_with(text.as_bytes()) {
            self.pos += text.len();
            Ok(value)
        } else {
            Err(Error::Invalid(format!(
                "invalid literal at byte {}",
                self.pos
            )))
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue> {
        let start = self.pos;
        while matches!(
            self.peek(),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.pos += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| Error::Invalid(format!("invalid number at byte {start}")))?;
        let n: f64 = text
            .parse()
            .map_err(|_| Error::Invalid(format!("invalid number {text:?} at byte {start}")))?;
        if !n.is_finite() {
            return Err(Error::Invalid(format!(
                "number {text:?} at byte {start} is not finite"
            )));
        }
        Ok(JsonValue::Num(n))
    }

    fn parse_string(&mut self) -> Result<String> {
        // Caller has seen the opening quote.
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(b) = self.peek() else {
                return Err(Error::Invalid("unterminated string".to_string()));
            };
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => self.parse_escape(&mut out)?,
                0x00..=0x1f => {
                    return Err(Error::Invalid(
                        "unescaped control character in string".to_string(),
                    ));
                }
                _ => {
                    // Copy one whole UTF-8 char. The input arrived as
                    // &str, so it is valid UTF-8 by construction; the
                    // leading byte gives the sequence length.
                    self.pos -= 1;
                    let lead = self.bytes[self.pos];
                    let len = match lead {
                        0x00..=0x7f => 1,
                        0xc0..=0xdf => 2,
                        0xe0..=0xef => 3,
                        _ => 4,
                    };
                    let end = self.pos + len;
                    let s = std::str::from_utf8(&self.bytes[self.pos..end])
                        .map_err(|_| Error::Invalid("invalid UTF-8 in string".to_string()))?;
                    let c = s
                        .chars()
                        .next()
                        .ok_or_else(|| Error::Invalid("empty string tail".to_string()))?;
                    out.push(c);
                    self.pos = end;
                }
            }
        }
    }

    fn parse_escape(&mut self, out: &mut String) -> Result<()> {
        let Some(b) = self.peek() else {
            return Err(Error::Invalid("unterminated escape".to_string()));
        };
        self.pos += 1;
        match b {
            b'"' => out.push('"'),
            b'\\' => out.push('\\'),
            b'/' => out.push('/'),
            b'b' => out.push('\u{0008}'),
            b'f' => out.push('\u{000c}'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'u' => {
                let hi = self.parse_hex4()?;
                if (0xd800..0xdc00).contains(&hi) {
                    // High surrogate: a low surrogate must follow.
                    if self.peek() == Some(b'\\') {
                        self.pos += 1;
                    } else {
                        return Err(Error::Invalid("lone high surrogate in string".to_string()));
                    }
                    if self.peek() == Some(b'u') {
                        self.pos += 1;
                    } else {
                        return Err(Error::Invalid("lone high surrogate in string".to_string()));
                    }
                    let lo = self.parse_hex4()?;
                    if !(0xdc00..0xe000).contains(&lo) {
                        return Err(Error::Invalid(
                            "invalid low surrogate in string".to_string(),
                        ));
                    }
                    let cp = 0x1_0000 + (((hi as u32 - 0xd800) << 10) | (lo as u32 - 0xdc00));
                    out.push(
                        char::from_u32(cp)
                            .ok_or_else(|| Error::Invalid("invalid code point".to_string()))?,
                    );
                } else if (0xdc00..0xe000).contains(&hi) {
                    return Err(Error::Invalid("lone low surrogate in string".to_string()));
                } else {
                    out.push(
                        char::from_u32(hi as u32)
                            .ok_or_else(|| Error::Invalid("invalid code point".to_string()))?,
                    );
                }
            }
            _ => return Err(Error::Invalid(format!("invalid escape byte {b:#x}"))),
        }
        Ok(())
    }

    fn parse_hex4(&mut self) -> Result<u16> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let Some(b) = self.peek() else {
                return Err(Error::Invalid("truncated \\u escape".to_string()));
            };
            self.pos += 1;
            let digit = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => {
                    return Err(Error::Invalid(
                        "invalid hex digit in \\u escape".to_string(),
                    ));
                }
            };
            value = (value << 4) | digit as u16;
        }
        Ok(value)
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Arr(items));
        }
        loop {
            self.skip_ws();
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Arr(items));
                }
                _ => {
                    return Err(Error::Invalid(format!(
                        "expected ',' or ']' at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Obj(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(Error::Invalid(format!(
                    "expected object key at byte {}",
                    self.pos
                )));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(Error::Invalid(format!("expected ':' at byte {}", self.pos)));
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.parse_value(depth + 1)?;
            if map.insert(key.clone(), value).is_some() {
                return Err(Error::Invalid(format!("duplicate object key {key:?}")));
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Obj(map));
                }
                _ => {
                    return Err(Error::Invalid(format!(
                        "expected ',' or '}}' at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }
}
