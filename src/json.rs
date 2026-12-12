// SPDX-License-Identifier: MIT
//! A small JSON reader and writer, for what omui reads and writes as JSON: a translation catalog, Omarchy's registry
//! of languages, `hyprctl -j`, and scripted QA (`qa`). omui depends on nothing beyond GTK, so a tiny JSON module of
//! its own avoids pulling `serde_json` into every app's tree.

#[cfg(any(feature = "qa", test))]
use std::{collections::BTreeMap, fmt};

/// A JSON value. An object keeps its members in the order they were written, and the last of two with one name wins
/// in [`Value::get`].
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// A member of an object; None for any other value, or when there is no such member.
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => members
                .iter()
                .rev()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn members(&self) -> &[(String, Value)] {
        match self {
            Value::Object(members) => members,
            _ => &[],
        }
    }

    #[cfg(feature = "qa")]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    #[cfg(any(feature = "qa", test))]
    pub fn as_i64(&self) -> Option<i64> {
        let number = self.as_f64()?;
        (number.is_finite() && number.fract() == 0.0 && (i64::MIN as f64..9223372036854775808.0).contains(&number))
            .then_some(number as i64)
    }

    #[cfg(feature = "qa")]
    pub fn as_u64(&self) -> Option<u64> {
        let number = self.as_f64()?;
        (number.is_finite() && number.fract() == 0.0 && (0.0..18446744073709551616.0).contains(&number))
            .then_some(number as u64)
    }

    #[cfg(feature = "qa")]
    pub fn is_number(&self) -> bool {
        matches!(self, Value::Number(_))
    }

    #[cfg(feature = "qa")]
    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(members) => Some(members),
            _ => None,
        }
    }
}

#[cfg(any(feature = "qa", test))]
impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

#[cfg(any(feature = "qa", test))]
impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Value::Number(f64::from(value))
    }
}

#[cfg(any(feature = "qa", test))]
impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::String(value.to_owned())
    }
}

#[cfg(any(feature = "qa", test))]
impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::String(value)
    }
}

#[cfg(any(feature = "qa", test))]
impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Value::Array(value)
    }
}

#[cfg(any(feature = "qa", test))]
impl From<Vec<String>> for Value {
    fn from(value: Vec<String>) -> Self {
        Value::Array(value.into_iter().map(Value::String).collect())
    }
}

#[cfg(any(feature = "qa", test))]
impl From<BTreeMap<String, Value>> for Value {
    fn from(value: BTreeMap<String, Value>) -> Self {
        Value::Object(value.into_iter().collect())
    }
}

#[cfg(any(feature = "qa", test))]
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => f.write_str("null"),
            Value::Bool(true) => f.write_str("true"),
            Value::Bool(false) => f.write_str("false"),
            Value::Number(number) => {
                if !number.is_finite() {
                    f.write_str("null")
                } else if let Some(int) = self.as_i64() {
                    write!(f, "{int}")
                } else {
                    write!(f, "{number}")
                }
            }
            Value::String(text) => write_quoted(f, text),
            Value::Array(items) => {
                f.write_str("[")?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        f.write_str(",")?;
                    }
                    fmt::Display::fmt(item, f)?;
                }
                f.write_str("]")
            }
            Value::Object(members) => {
                f.write_str("{")?;
                for (index, (key, value)) in members.iter().enumerate() {
                    if index > 0 {
                        f.write_str(",")?;
                    }
                    write_quoted(f, key)?;
                    f.write_str(":")?;
                    fmt::Display::fmt(value, f)?;
                }
                f.write_str("}")
            }
        }
    }
}

#[cfg(any(feature = "qa", test))]
fn write_quoted(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_str("\"")?;
    for c in text.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            '\u{8}' => f.write_str("\\b")?,
            '\u{c}' => f.write_str("\\f")?,
            c if (c as u32) < 0x20 => write!(f, "\\u{:04x}", c as u32)?,
            c => write!(f, "{c}")?,
        }
    }
    f.write_str("\"")
}

/// Reads one JSON value, which must be the whole of `source`. The error says where reading stopped.
pub fn parse(source: &str) -> Result<Value, String> {
    let mut reader = Reader {
        source,
        bytes: source.as_bytes(),
        at: 0,
        depth: 0,
    };
    let value = reader.value()?;
    reader.space();
    if reader.at < reader.bytes.len() {
        return Err(reader.error("something follows the value"));
    }
    Ok(value)
}

/// Deeper than any file omui reads; a file nested further is refused rather than overflowing the stack.
const MAX_DEPTH: usize = 64;

struct Reader<'a> {
    source: &'a str,
    bytes: &'a [u8],
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn error(&self, what: &str) -> String {
        format!("JSON: {what} at byte {}", self.at)
    }

    fn space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn take(&mut self, byte: u8) -> bool {
        self.space();
        if self.bytes.get(self.at) == Some(&byte) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn word(&mut self, word: &str, value: Value) -> Result<Value, String> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("an unknown word"))
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.space();
        match self.bytes.get(self.at) {
            Some(b'{') => self.nested(Self::object),
            Some(b'[') => self.nested(Self::array),
            Some(b'"') => self.string().map(Value::String),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("not a value")),
            None => Err(self.error("the text ends where a value should be")),
        }
    }

    fn nested(&mut self, read: fn(&mut Self) -> Result<Value, String>) -> Result<Value, String> {
        if self.depth == MAX_DEPTH {
            return Err(self.error("nested too deeply"));
        }
        self.depth += 1;
        self.at += 1;
        let value = read(self);
        self.depth -= 1;
        value
    }

    fn object(&mut self) -> Result<Value, String> {
        let mut members = Vec::new();
        if self.take(b'}') {
            return Ok(Value::Object(members));
        }
        loop {
            self.space();
            if self.bytes.get(self.at) != Some(&b'"') {
                return Err(self.error("a member needs a name in quotes"));
            }
            let name = self.string()?;
            if !self.take(b':') {
                return Err(self.error("a member needs a colon after its name"));
            }
            members.push((name, self.value()?));
            if self.take(b'}') {
                return Ok(Value::Object(members));
            }
            if !self.take(b',') {
                return Err(self.error("an object's members are separated by commas"));
            }
        }
    }

    fn array(&mut self) -> Result<Value, String> {
        let mut items = Vec::new();
        if self.take(b']') {
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            if self.take(b']') {
                return Ok(Value::Array(items));
            }
            if !self.take(b',') {
                return Err(self.error("an array's items are separated by commas"));
            }
        }
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.at;
        while matches!(
            self.bytes.get(self.at),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.at += 1;
        }
        // The bytes are ASCII, so they are a string.
        std::str::from_utf8(&self.bytes[start..self.at])
            .ok()
            .and_then(|text| text.parse::<f64>().ok())
            .filter(|number| number.is_finite())
            .map(Value::Number)
            .ok_or_else(|| self.error("not a number"))
    }

    /// Four hex digits of a `\u` escape.
    fn unit(&mut self) -> Result<u32, String> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .ok_or_else(|| self.error("a \\u escape needs four hex digits"))?;
        self.at += 4;
        Ok(digits)
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let start = self.at;
        while let Some(&byte) = self.bytes.get(self.at) {
            if byte == b'"' {
                let text = self.source[start..self.at].to_owned();
                self.at += 1;
                return Ok(text);
            }
            if byte == b'\\' {
                break;
            }
            self.at += 1;
        }
        if self.at >= self.bytes.len() {
            return Err(self.error("the text ends inside a string"));
        }
        // Slow path: seed with the unescaped prefix we already scanned.
        let mut text = String::from(&self.source[start..self.at]);
        loop {
            let chunk = self.at;
            while let Some(&byte) = self.bytes.get(self.at) {
                if byte == b'"' || byte == b'\\' {
                    break;
                }
                self.at += 1;
            }
            let Some(&byte) = self.bytes.get(self.at) else {
                return Err(self.error("the text ends inside a string"));
            };
            text.push_str(&self.source[chunk..self.at]);
            self.at += 1;
            if byte == b'"' {
                return Ok(text);
            }
            let Some(&escaped) = self.bytes.get(self.at) else {
                return Err(self.error("the text ends inside a string"));
            };
            self.at += 1;
            let character = match escaped {
                b'"' | b'\\' | b'/' => char::from(escaped),
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'u' => {
                    let mut code = self.unit()?;
                    // A character outside the first plane is written as two escapes, a surrogate pair.
                    if (0xd800..0xdc00).contains(&code) && self.bytes[self.at..].starts_with(b"\\u") {
                        let saved = self.at;
                        self.at += 2;
                        let low = self.unit()?;
                        if (0xdc00..0xe000).contains(&low) {
                            code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                        } else {
                            // A lone high surrogate followed by an ordinary escape leaves the next escape intact.
                            self.at = saved;
                        }
                    }
                    char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
                }
                _ => return Err(self.error("an unknown escape")),
            };
            text.push(character);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalog_and_hyprctls_answer_are_read() {
        let catalog = parse(
            "{\n  \"Save\": \"Gem\",\n  \"{n} clips\": { \"one\": \"{n} klip\", \"other\": \"{n} klip\" },\n  \
             \"Quote \\\"it\\\"\": \"Citér \\u00e9 \\ud83d\\ude00\\n\"\n}",
        )
        .unwrap();
        assert_eq!(catalog.get("Save").and_then(Value::as_str), Some("Gem"));
        assert_eq!(
            catalog
                .get("{n} clips")
                .and_then(|forms| forms.get("one"))
                .and_then(Value::as_str),
            Some("{n} klip")
        );
        assert_eq!(
            catalog.get("Quote \"it\"").and_then(Value::as_str),
            Some("Citér é 😀\n")
        );
        assert_eq!(catalog.members().len(), 3);
        let answer = parse(r#"{"option": "decoration:rounding", "int": 4, "set": true }"#).unwrap();
        assert_eq!(answer.get("int").and_then(Value::as_f64), Some(4.0));
        assert_eq!(answer.get("set"), Some(&Value::Bool(true)));
    }

    #[test]
    fn every_kind_of_value_is_read_and_what_is_not_json_is_refused() {
        assert_eq!(
            parse(" [1, -2.5e1, null, false, [], {}] ").unwrap(),
            Value::Array(vec![
                Value::Number(1.0),
                Value::Number(-25.0),
                Value::Null,
                Value::Bool(false),
                Value::Array(Vec::new()),
                Value::Object(Vec::new()),
            ])
        );
        for broken in [
            "",
            "{",
            "{\"a\" 1}",
            "{\"a\": 1,}",
            "[1 2]",
            "\"open",
            "tru",
            "{} x",
            "\"\\q\"",
            "1.2.3",
            "1e500",
        ] {
            assert!(parse(broken).is_err(), "{broken:?}");
        }
        assert!(
            parse(&"[".repeat(10_000)).is_err(),
            "deep nesting is refused, not followed"
        );
        // A lone high surrogate before an ordinary escape does not swallow the next character.
        assert_eq!(parse(r#""\ud800\u0041""#).unwrap().as_str(), Some("\u{fffd}A"));
        // The later of two members with one name is the one read.
        assert_eq!(
            parse(r#"{"a": 1, "a": 2}"#).unwrap().get("a"),
            Some(&Value::Number(2.0))
        );
        // Round-trip serialization: integers, escapes, nested values.
        let written = Value::from(BTreeMap::from([
            ("a".to_owned(), Value::from(42)),
            ("b".to_owned(), Value::from("line1\n\"q\"\x01")),
            ("c".to_owned(), Value::Array(vec![Value::Null, Value::from(true)])),
        ]));
        let text = written.to_string();
        assert_eq!(text, r#"{"a":42,"b":"line1\n\"q\"\u0001","c":[null,true]}"#);
        assert_eq!(parse(&text).unwrap(), written);
    }
}
