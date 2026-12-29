//! Bounded JSON parsing with exact object keys and lexical number preservation.
use crate::base::error::{Error, Kind, Result};
use serde_json::{Map, Number, Value};
struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
}
impl Parser<'_> {
    fn error<T>(&self) -> Result<T> {
        Err(Error::new(Kind::Protocol))
    }
    fn whitespace(&mut self) {
        while self
            .bytes
            .get(self.position)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        {
            self.position += 1;
        }
    }
    fn consume(&mut self, b: u8) -> bool {
        self.whitespace();
        if self.bytes.get(self.position) == Some(&b) {
            self.position += 1;
            true
        } else {
            false
        }
    }
    fn string(&mut self) -> Result<String> {
        self.whitespace();
        let start = self.position;
        if self.bytes.get(start) != Some(&b'"') {
            return self.error();
        }
        self.position += 1;
        let mut escaped = false;
        while let Some(&b) = self.bytes.get(self.position) {
            self.position += 1;
            if escaped {
                escaped = false;
                continue;
            }
            if b == b'\\' {
                escaped = true;
                continue;
            }
            if b == b'"' {
                return serde_json::from_slice(&self.bytes[start..self.position])
                    .map_err(crate::base::error::protocol);
            }
            if b < 0x20 {
                return self.error();
            }
        }
        self.error()
    }
    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth > 32 {
            return self.error();
        }
        self.whitespace();
        match self.bytes.get(self.position).copied() {
            Some(b'{') => {
                self.position += 1;
                let mut object = Map::new();
                if self.consume(b'}') {
                    return Ok(Value::Object(object));
                }
                loop {
                    if object.len() >= 4096 {
                        return self.error();
                    }
                    let key = self.string()?;
                    if object.contains_key(&key) || !self.consume(b':') {
                        return self.error();
                    }
                    let value = self.value(depth + 1)?;
                    object.insert(key, value);
                    if self.consume(b'}') {
                        return Ok(Value::Object(object));
                    }
                    if !self.consume(b',') {
                        return self.error();
                    }
                }
            }
            Some(b'[') => {
                self.position += 1;
                let mut array = Vec::new();
                if self.consume(b']') {
                    return Ok(Value::Array(array));
                }
                loop {
                    if array.len() >= 10000 {
                        return self.error();
                    }
                    array.push(self.value(depth + 1)?);
                    if self.consume(b']') {
                        return Ok(Value::Array(array));
                    }
                    if !self.consume(b',') {
                        return self.error();
                    }
                }
            }
            Some(b'"') => self.string().map(Value::String),
            Some(b't') => {
                self.keyword(b"true")?;
                Ok(Value::Bool(true))
            }
            Some(b'f') => {
                self.keyword(b"false")?;
                Ok(Value::Bool(false))
            }
            Some(b'n') => {
                self.keyword(b"null")?;
                Ok(Value::Null)
            }
            Some(b'-' | b'0'..=b'9') => {
                let start = self.position;
                while self
                    .bytes
                    .get(self.position)
                    .is_some_and(|b| matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
                {
                    self.position += 1;
                }
                let raw = std::str::from_utf8(&self.bytes[start..self.position])
                    .map_err(crate::base::error::protocol)?;
                let n = raw
                    .parse::<Number>()
                    .map_err(crate::base::error::protocol)?;
                if raw.contains(['e', 'E', '.']) && n.as_f64().is_none_or(|f| !f.is_finite()) {
                    return self.error();
                }
                Ok(Value::Number(n))
            }
            _ => self.error(),
        }
    }
    fn keyword(&mut self, word: &[u8]) -> Result<()> {
        if self.bytes.get(self.position..self.position + word.len()) != Some(word) {
            return self.error();
        }
        self.position += word.len();
        Ok(())
    }
}
pub fn parse(bytes: &[u8], maximum: usize) -> Result<Value> {
    if bytes.is_empty() || bytes.len() > maximum {
        return Err(Error::new(Kind::Protocol));
    }
    let mut parser = Parser { bytes, position: 0 };
    let value = parser.value(0)?;
    parser.whitespace();
    if parser.position != bytes.len() {
        return Err(Error::new(Kind::Protocol));
    }
    Ok(value)
}
/// The one request on stdin of a command, if it is one and not longer than this.
pub fn asked<T: serde::de::DeserializeOwned>(maximum: usize) -> Option<T> {
    use std::io::Read;
    let mut bytes = Vec::new();
    let mut input = std::io::stdin().take(maximum as u64 + 1);
    input.read_to_end(&mut bytes).ok()?;
    serde_json::from_value(parse(&bytes, maximum).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_nonfinite_and_limits() {
        assert!(parse(br#"{"v":1,"v":2}"#, 100).is_err());
        assert!(parse(br#"{"a":{"b":1,"b":2}}"#, 100).is_err());
        assert!(parse(b"NaN", 100).is_err());
        assert!(parse(b"1e1000", 100).is_err());
        assert_eq!(
            parse(br#"{"a":1.5}"#, 100).unwrap()["a"],
            serde_json::json!(1.5)
        );
        assert!(parse(b"01", 100).is_err());
    }
    #[test]
    fn reserved_serde_key_remains_an_object() {
        assert!(
            parse(br#"{"$serde_json::private::Number":"12"}"#, 100)
                .unwrap()
                .is_object()
        );
    }
    #[test]
    fn escaped_duplicate_keys_are_rejected() {
        assert!(parse(br#"{"a":1,"\u0061":2}"#, 100).is_err());
    }
}
#[cfg(test)]
mod whitespace_tests {
    use super::*;
    #[test]
    fn whitespace_is_exactly_rfc_json() {
        assert_eq!(
            parse(b" \t\r\n{} \t\r\n", 100).unwrap(),
            serde_json::json!({})
        );
        for bytes in [
            b"\x0b{}".as_slice(),
            b"{}\x0c".as_slice(),
            b"\xc2\xa0{}".as_slice(),
        ] {
            assert!(parse(bytes, 100).is_err());
        }
    }
}
