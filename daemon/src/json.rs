//! Small robust JSON parser/serializer used by the control protocol.
//! Handles strings with escapes and \uXXXX (including surrogate pairs),
//! numbers, booleans, null, arrays and nested objects (nested unknown data is
//! parsed and ignored by the protocol layer).

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(map) => map.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Number(n) => {
                // Go encoding/json only accepts integer syntax for int fields.
                if n.contains('.') || n.contains('e') || n.contains('E') {
                    return None;
                }
                n.parse::<i64>().ok()
            }
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Number(n) => {
                if n.contains('.') || n.contains('e') || n.contains('E') {
                    return None;
                }
                n.parse::<u64>().ok()
            }
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => {
                let f = n.parse::<f64>().ok()?;
                // Go encoding/json rejects float64 overflow (1e999 -> +Inf).
                if f.is_finite() {
                    Some(f)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
}

const MAX_DEPTH: usize = 64;

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            bytes: s.as_bytes(),
            pos: 0,
            depth: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<Value, String> {
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err("unexpected end of JSON input".to_string());
        };
        match b {
            b'n' => {
                self.expect_literal("null")?;
                Ok(Value::Null)
            }
            b't' => {
                self.expect_literal("true")?;
                Ok(Value::Bool(true))
            }
            b'f' => {
                self.expect_literal("false")?;
                Ok(Value::Bool(false))
            }
            b'"' => Ok(Value::String(self.parse_string()?)),
            b'[' => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err("JSON nesting too deep".to_string());
                }
                self.pos += 1;
                let mut arr = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Value::Array(arr));
                }
                loop {
                    arr.push(self.parse_value()?);
                    self.skip_ws();
                    match self.bump() {
                        Some(b',') => continue,
                        Some(b']') => break,
                        _ => return Err("invalid character in array".to_string()),
                    }
                }
                self.depth -= 1;
                Ok(Value::Array(arr))
            }
            b'{' => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err("JSON nesting too deep".to_string());
                }
                self.pos += 1;
                let mut map = BTreeMap::new();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Value::Object(map));
                }
                loop {
                    self.skip_ws();
                    if self.peek() != Some(b'"') {
                        return Err("invalid object key".to_string());
                    }
                    let key = self.parse_string()?;
                    self.skip_ws();
                    if self.bump() != Some(b':') {
                        return Err("missing colon in object".to_string());
                    }
                    let val = self.parse_value()?;
                    map.insert(key, val);
                    self.skip_ws();
                    match self.bump() {
                        Some(b',') => continue,
                        Some(b'}') => break,
                        _ => return Err("invalid character in object".to_string()),
                    }
                }
                self.depth -= 1;
                Ok(Value::Object(map))
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(format!("invalid character '{}'", b as char)),
        }
    }

    fn expect_literal(&mut self, lit: &str) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(lit.as_bytes()) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(format!("invalid literal, expected {lit}"))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bump() != Some(b'"') {
            return Err("expected string".to_string());
        }
        let mut out = String::new();
        loop {
            let Some(b) = self.bump() else {
                return Err("unterminated string".to_string());
            };
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(esc) = self.bump() else {
                        return Err("unterminated escape".to_string());
                    };
                    match esc {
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
                            if (0xD800..=0xDBFF).contains(&hi) {
                                if self.bump() != Some(b'\\') || self.bump() != Some(b'u') {
                                    return Err("invalid surrogate pair".to_string());
                                }
                                let lo = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&lo) {
                                    return Err("invalid surrogate pair".to_string());
                                }
                                let code = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                                out.push(char::from_u32(code).ok_or("invalid unicode escape")?);
                            } else if (0xDC00..=0xDFFF).contains(&hi) {
                                return Err("invalid surrogate pair".to_string());
                            } else {
                                out.push(char::from_u32(hi).ok_or("invalid unicode escape")?);
                            }
                        }
                        _ => return Err("invalid escape character".to_string()),
                    }
                }
                b if b < 0x20 => return Err("control character in string".to_string()),
                _ => {
                    // Decode UTF-8 sequence starting at pos-1.
                    let start = self.pos - 1;
                    let s = std::str::from_utf8(&self.bytes[start..])
                        .map_err(|_| "invalid UTF-8 in string".to_string())?;
                    let ch = s.chars().next().ok_or("invalid string")?;
                    out.push(ch);
                    self.pos = start + ch.len_utf8();
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u32, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err("short unicode escape".to_string());
        }
        let s = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| "invalid unicode escape".to_string())?;
        let v = u32::from_str_radix(s, 16).map_err(|_| "invalid unicode escape".to_string())?;
        self.pos += 4;
        Ok(v)
    }

    fn parse_number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err("invalid number".to_string());
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err("invalid number".to_string()),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err("invalid number".to_string());
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err("invalid number".to_string());
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid number".to_string())?;
        Ok(Value::Number(text.to_string()))
    }

    fn finish(&mut self) -> Result<(), String> {
        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err(format!("invalid character at byte {}", self.pos));
        }
        Ok(())
    }
}

pub fn parse(input: &str) -> Result<Value, String> {
    let mut parser = Parser::new(input);
    let value = parser.parse_value()?;
    parser.finish()?;
    Ok(value)
}

pub fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Builds a compact JSON string for a message from ordered (key, value)
/// pairs. Empty strings, false booleans and zero numbers are skipped like
/// Go's `,omitempty`; `kind` is always emitted by the caller.
pub fn encode_object(fields: &[(&str, Encodable)]) -> String {
    let mut out = String::new();
    // Caller supplies fields in Go struct order.
    out.push('{');
    let mut first = true;
    for (key, value) in fields {
        let rendered = match value {
            Encodable::Str(s) => {
                if s.is_empty() {
                    None
                } else {
                    Some(format!("\"{}\"", escape_string(s)))
                }
            }
            Encodable::Int(n) => {
                if *n == 0 {
                    None
                } else {
                    Some(n.to_string())
                }
            }
            Encodable::Int64(n) => {
                if *n == 0 {
                    None
                } else {
                    Some(n.to_string())
                }
            }
            Encodable::U64(n) => {
                if *n == 0 {
                    None
                } else {
                    Some(n.to_string())
                }
            }
            Encodable::Float(f) => {
                if *f == 0.0 {
                    None
                } else {
                    Some(format_json_float(*f))
                }
            }
            Encodable::Bool(b) => {
                if *b {
                    Some("true".to_string())
                } else {
                    None
                }
            }
            Encodable::AlwaysStr(s) => Some(format!("\"{}\"", escape_string(s))),
        };
        if let Some(rendered) = rendered {
            if !first {
                out.push(',');
            }
            first = false;
            out.push('"');
            out.push_str(&escape_string(key));
            out.push_str("\":");
            out.push_str(&rendered);
        }
    }
    out.push('}');
    out
}

pub enum Encodable<'a> {
    Str(&'a str),
    AlwaysStr(&'a str),
    Int(i64),
    Int64(i64),
    U64(u64),
    Float(f64),
    Bool(bool),
}

pub fn format_json_float(f: f64) -> String {
    if f.is_nan() || f.is_infinite() {
        // Go encoding/json rejects these; callers validate gain so this is
        // only a defensive fallback.
        return "0".to_string();
    }
    let mut s = format!("{f}");
    // Match Go's strconv.FormatFloat('g', -1) style: integer floats have no
    // trailing ".0" (Rust already prints `1`), exponents are normalized.
    if s.contains('e') && !s.contains("e-") && !s.contains("e+") {
        s = s.replace('e', "e+");
    }
    s
}

/// Ordered JSON value used for Go-compatible compact/indented encoding
/// (encoding/json / MarshalIndent field order and 2-space indentation).
#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    pub fn str(s: impl Into<String>) -> J {
        J::Str(s.into())
    }

    fn compact_into(&self, out: &mut String) {
        match self {
            J::Null => out.push_str("null"),
            J::Bool(true) => out.push_str("true"),
            J::Bool(false) => out.push_str("false"),
            J::Int(n) => out.push_str(&n.to_string()),
            J::UInt(n) => out.push_str(&n.to_string()),
            J::Float(f) => out.push_str(&format_json_float(*f)),
            J::Str(s) => {
                out.push('"');
                out.push_str(&escape_string(s));
                out.push('"');
            }
            J::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.compact_into(out);
                }
                out.push(']');
            }
            J::Obj(entries) => {
                out.push('{');
                for (i, (key, value)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('"');
                    out.push_str(&escape_string(key));
                    out.push_str("\":");
                    value.compact_into(out);
                }
                out.push('}');
            }
        }
    }

    pub fn compact(&self) -> String {
        let mut out = String::new();
        self.compact_into(&mut out);
        out
    }

    fn pretty_into(&self, out: &mut String, indent: usize) {
        match self {
            J::Arr(items) if !items.is_empty() => {
                out.push_str("[\n");
                let pad = "  ".repeat(indent + 1);
                for (i, item) in items.iter().enumerate() {
                    out.push_str(&pad);
                    item.pretty_into(out, indent + 1);
                    if i + 1 < items.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&"  ".repeat(indent));
                out.push(']');
            }
            J::Obj(entries) if !entries.is_empty() => {
                out.push_str("{\n");
                let pad = "  ".repeat(indent + 1);
                for (i, (key, value)) in entries.iter().enumerate() {
                    out.push_str(&pad);
                    out.push('"');
                    out.push_str(&escape_string(key));
                    out.push_str("\": ");
                    value.pretty_into(out, indent + 1);
                    if i + 1 < entries.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&"  ".repeat(indent));
                out.push('}');
            }
            _ => self.compact_into(out),
        }
    }

    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.pretty_into(&mut out, 0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_objects_arrays_and_ignores_nested() {
        let v = parse(r#"{"type":"ready","version":1,"nested":{"a":[1,true,null,"x"]},"gain":1.5,"name":"Sawt \u0645\u0631\u062d\u0628\u0627","escaped":"a\"b\\c\n"}"#).unwrap();
        assert_eq!(v.get("type").unwrap().as_str(), Some("ready"));
        assert_eq!(v.get("version").unwrap().as_i64(), Some(1));
        assert_eq!(v.get("gain").unwrap().as_f64(), Some(1.5));
        assert!(v.get("nested").unwrap().get("a").is_some());
        assert_eq!(v.get("name").unwrap().as_str(), Some("Sawt مرحبا"));
        assert_eq!(v.get("escaped").unwrap().as_str(), Some("a\"b\\c\n"));
    }

    #[test]
    fn handles_surrogate_pairs() {
        let v = parse(r#"{"s":"\ud83d\ude00"}"#).unwrap();
        assert_eq!(v.get("s").unwrap().as_str(), Some("😀"));
    }

    #[test]
    fn rejects_malformed() {
        for bad in [
            "",
            "{",
            "{\"a\":}",
            "[1,]",
            "tru",
            "{\"a\":1}x",
            "\"unterminated",
        ] {
            assert!(parse(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn encodes_omitting_empty_values() {
        let fields = [
            ("type", Encodable::AlwaysStr("ping")),
            ("version", Encodable::Int(0)),
            ("name", Encodable::Str("")),
            ("pairing", Encodable::Bool(false)),
            ("mute", Encodable::Bool(true)),
            ("gain", Encodable::Float(0.0)),
            ("t", Encodable::Int64(123)),
        ];
        assert_eq!(
            encode_object(&fields),
            "{\"type\":\"ping\",\"mute\":true,\"t\":123}"
        );
    }
}
