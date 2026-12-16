//! Reading and writing JSON, for the two places that take JSON in: saved
//! reports that are compared, and the requests of an MCP client.
//!
//! The reader is strict (RFC 8259) and bounded: it refuses nesting deeper
//! than `MAX_DEPTH`, so hostile input cannot exhaust the stack. A number
//! keeps its text, which lets a request id be sent back exactly as it came.

use std::fmt::Write as _;

/// Deeper nesting than any report or request has.
const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// The number as it was written.
    Number(String),
    Text(String),
    List(Vec<Value>),
    /// Members in the order they were written.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// The member `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => members
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// The member at the end of a chain of keys.
    pub fn at(&self, keys: &[&str]) -> Option<&Value> {
        keys.iter().try_fold(self, |value, key| value.get(key))
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    /// A whole, non-negative number.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Number(text) if text.bytes().all(|byte| byte.is_ascii_digit()) => {
                text.parse().ok()
            }
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn members(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(members) => Some(members),
            _ => None,
        }
    }

    /// Appends the value as compact JSON.
    pub fn write(&self, out: &mut String) {
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(true) => out.push_str("true"),
            Value::Bool(false) => out.push_str("false"),
            Value::Number(text) => out.push_str(text),
            Value::Text(text) => push_string(out, text),
            Value::List(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Value::Object(members) => {
                out.push('{');
                for (index, (name, value)) in members.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    push_string(out, name);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

impl Value {
    /// Appends the value as JSON indented by two spaces per level, the way
    /// `JSON.stringify(value, null, 2)` writes it.
    pub fn write_pretty(&self, out: &mut String, depth: usize) {
        let indent = |out: &mut String, depth: usize| {
            out.push('\n');
            for _ in 0..depth {
                out.push_str("  ");
            }
        };
        match self {
            Value::List(items) if !items.is_empty() => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    indent(out, depth + 1);
                    item.write_pretty(out, depth + 1);
                }
                indent(out, depth);
                out.push(']');
            }
            Value::Object(members) if !members.is_empty() => {
                out.push('{');
                for (index, (name, value)) in members.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    indent(out, depth + 1);
                    push_string(out, name);
                    out.push_str(": ");
                    value.write_pretty(out, depth + 1);
                }
                indent(out, depth);
                out.push('}');
            }
            other => other.write(out),
        }
    }

    /// The member `key` of an object, to change.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        match self {
            Value::Object(members) => members
                .iter_mut()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// Sets the member `key` of an object, keeping its place when it exists.
    pub fn set(&mut self, key: &str, value: Value) {
        if let Value::Object(members) = self {
            match members.iter_mut().find(|(name, _)| name == key) {
                Some((_, existing)) => *existing = value,
                None => members.push((key.to_string(), value)),
            }
        }
    }

    /// Removes the member `key` of an object. Says whether it was there.
    pub fn remove(&mut self, key: &str) -> bool {
        match self {
            Value::Object(members) => {
                let before = members.len();
                members.retain(|(name, _)| name != key);
                members.len() != before
            }
            _ => false,
        }
    }
}

/// Appends any text as a JSON string.
pub fn push_string(out: &mut String, value: &str) {
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control.is_control() => {
                // Every control character is in the Basic Multilingual
                // Plane, so one four-digit escape is always enough.
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

/// Parses exactly one JSON document.
pub fn parse(text: &str) -> Result<Value, &'static str> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = parser.value(0)?;
    parser.skip_whitespace();
    if parser.at == parser.bytes.len() {
        Ok(value)
    } else {
        Err("text after the JSON document")
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn skip_whitespace(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.bytes.get(self.at) == Some(&byte);
        if found {
            self.at += 1;
        }
        found
    }

    fn literal(&mut self, word: &str, value: Value) -> Result<Value, &'static str> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err("unknown JSON literal")
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, &'static str> {
        if depth > MAX_DEPTH {
            return Err("JSON nested too deeply");
        }
        self.skip_whitespace();
        match self.bytes.get(self.at) {
            None => Err("unexpected end of JSON"),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.list(depth),
            Some(b'"') => self.string().map(Value::Text),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err("unexpected character in JSON"),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, &'static str> {
        self.at += 1;
        let mut members: Vec<(String, Value)> = Vec::new();
        self.skip_whitespace();
        if self.eat(b'}') {
            return Ok(Value::Object(members));
        }
        loop {
            self.skip_whitespace();
            if self.bytes.get(self.at) != Some(&b'"') {
                return Err("a JSON member needs a name");
            }
            let name = self.string()?;
            self.skip_whitespace();
            if !self.eat(b':') {
                return Err("a JSON member needs a colon");
            }
            let value = self.value(depth + 1)?;
            if members.iter().any(|(seen, _)| *seen == name) {
                return Err("a JSON member is named twice");
            }
            members.push((name, value));
            self.skip_whitespace();
            if self.eat(b'}') {
                return Ok(Value::Object(members));
            }
            if !self.eat(b',') {
                return Err("JSON members need a comma between them");
            }
        }
    }

    fn list(&mut self, depth: usize) -> Result<Value, &'static str> {
        self.at += 1;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.eat(b']') {
            return Ok(Value::List(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.skip_whitespace();
            if self.eat(b']') {
                return Ok(Value::List(items));
            }
            if !self.eat(b',') {
                return Err("JSON items need a comma between them");
            }
        }
    }

    fn number(&mut self) -> Result<Value, &'static str> {
        let start = self.at;
        self.eat(b'-');
        let digits = |parser: &mut Self| {
            let from = parser.at;
            while matches!(parser.bytes.get(parser.at), Some(b'0'..=b'9')) {
                parser.at += 1;
            }
            parser.at - from
        };
        let whole_from = self.at;
        let whole = digits(self);
        if whole == 0 || (whole > 1 && self.bytes[whole_from] == b'0') {
            return Err("a JSON number is malformed");
        }
        if self.eat(b'.') && digits(self) == 0 {
            return Err("a JSON number is malformed");
        }
        if matches!(self.bytes.get(self.at), Some(b'e' | b'E')) {
            self.at += 1;
            if !self.eat(b'+') {
                self.eat(b'-');
            }
            if digits(self) == 0 {
                return Err("a JSON number is malformed");
            }
        }
        // Only ASCII was consumed, so the slice is valid UTF-8.
        let text = std::str::from_utf8(&self.bytes[start..self.at])
            .map_err(|_| "a JSON number is malformed")?;
        Ok(Value::Number(text.to_string()))
    }

    fn string(&mut self) -> Result<String, &'static str> {
        self.at += 1;
        let mut text = String::new();
        loop {
            let start = self.at;
            while !matches!(
                self.bytes.get(self.at),
                None | Some(b'"' | b'\\' | 0..=0x1f)
            ) {
                self.at += 1;
            }
            // The input is a `&str` and the run ends at an ASCII byte, so
            // the run is valid UTF-8.
            text.push_str(
                std::str::from_utf8(&self.bytes[start..self.at])
                    .map_err(|_| "a JSON string is not valid UTF-8")?,
            );
            match self.bytes.get(self.at) {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(text);
                }
                Some(b'\\') => {
                    self.at += 1;
                    self.escape(&mut text)?;
                }
                Some(_) => return Err("a control character inside a JSON string"),
                None => return Err("a JSON string does not end"),
            }
        }
    }

    fn escape(&mut self, text: &mut String) -> Result<(), &'static str> {
        let Some(&byte) = self.bytes.get(self.at) else {
            return Err("a JSON string does not end");
        };
        self.at += 1;
        let character = match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let first = self.four_hex_digits()?;
                let code = if (0xd800..0xdc00).contains(&first) {
                    // A high surrogate must be followed by a low one.
                    if !(self.eat(b'\\') && self.eat(b'u')) {
                        return Err("a JSON string has half a surrogate pair");
                    }
                    let second = self.four_hex_digits()?;
                    if !(0xdc00..0xe000).contains(&second) {
                        return Err("a JSON string has half a surrogate pair");
                    }
                    0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                } else {
                    first
                };
                char::from_u32(code).ok_or("a JSON string has half a surrogate pair")?
            }
            _ => return Err("an unknown escape in a JSON string"),
        };
        text.push(character);
        Ok(())
    }

    fn four_hex_digits(&mut self) -> Result<u32, &'static str> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or("a JSON string has a malformed \\u escape")?;
        self.at += 4;
        u32::from_str_radix(digits, 16).map_err(|_| "a JSON string has a malformed \\u escape")
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, parse};

    #[test]
    fn reads_every_kind_of_value() {
        let value = parse(r#" {"a":[1,-2.5e3,true,false,null],"b":{"c":"d"},"e":""} "#).unwrap();

        let list = value.get("a").and_then(Value::as_list).unwrap();
        assert_eq!(list[0].as_u64(), Some(1));
        assert_eq!(list[1], Value::Number("-2.5e3".to_string()));
        assert_eq!(list[1].as_u64(), None);
        assert_eq!(list[2], Value::Bool(true));
        assert_eq!(list[4], Value::Null);
        assert_eq!(value.at(&["b", "c"]).and_then(Value::as_str), Some("d"));
        assert_eq!(value.get("e").and_then(Value::as_str), Some(""));
        assert_eq!(value.get("missing"), None);
    }

    #[test]
    fn reads_escapes_and_surrogate_pairs() {
        let value = parse(r#""a\"b\\c\/d\n\u00e9\ud83d\ude00""#).unwrap();

        assert_eq!(value.as_str(), Some("a\"b\\c/d\n\u{e9}\u{1f600}"));
    }

    #[test]
    fn writes_back_what_it_read() {
        let text =
            r#"{"id":"x-1","n":18446744073709551615,"list":[1.50,"a\tb",null],"deep":{"k":true}}"#;

        let mut written = String::new();
        parse(text).unwrap().write(&mut written);

        assert_eq!(written, text);
    }

    #[test]
    fn refuses_what_the_standard_forbids() {
        let refused = [
            "",
            "{",
            "[1,]",
            "{\"a\":1,}",
            "{\"a\":1,\"a\":2}",
            "{a:1}",
            "01",
            "1.",
            "-",
            "\"a",
            "\"\\x\"",
            "\"\\ud83d\"",
            "\"line\nbreak\"",
            "nul",
            "1 2",
            "'a'",
        ];
        for text in refused {
            assert!(parse(text).is_err(), "accepted: {text:?}");
        }
    }

    #[test]
    fn refuses_nesting_that_is_too_deep() {
        let deep = "[".repeat(100_000);

        assert_eq!(parse(&deep), Err("JSON nested too deeply"));
    }
}
