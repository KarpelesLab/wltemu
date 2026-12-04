//! A small JSON reader for the page's requests (RFC 8259). The writer side is
//! `crate::json`; this is its counterpart for the few, flat messages the page
//! sends (`{"id":1,"call":"input","args":{"kind":"button","index":0,"down":true}}`).

use std::collections::BTreeMap;

/// A parsed JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// Any number, as a double.
    Num(f64),
    /// A string, unescaped.
    Str(String),
    /// An array.
    Arr(Vec<Value>),
    /// An object.
    Obj(BTreeMap<String, Value>),
}

impl Value {
    /// Member `k` of an object, or `Null`.
    pub fn get(&self, k: &str) -> &Value {
        match self {
            Value::Obj(m) => m.get(k).unwrap_or(&Value::Null),
            _ => &Value::Null,
        }
    }

    /// The string, if this is one.
    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The number, if this is one.
    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }

    /// Truthiness the way the page means it: `true` or a non-zero number.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0,
            _ => false,
        }
    }
}

/// Parse one JSON document; trailing garbage is an error.
pub fn parse(s: &str) -> Result<Value, &'static str> {
    let mut p = Parser {
        b: s.as_bytes(),
        i: 0,
        depth: 0,
    };
    let v = p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return Err("trailing characters");
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: u32,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn lit(&mut self, w: &str, v: Value) -> Result<Value, &'static str> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            Err("bad literal")
        }
    }

    fn value(&mut self) -> Result<Value, &'static str> {
        self.ws();
        match self.b.get(self.i) {
            None => Err("unexpected end"),
            Some(b'n') => self.lit("null", Value::Null),
            Some(b't') => self.lit("true", Value::Bool(true)),
            Some(b'f') => self.lit("false", Value::Bool(false)),
            Some(b'"') => self.string().map(Value::Str),
            Some(b'[') | Some(b'{') => {
                self.depth += 1;
                if self.depth > 64 {
                    return Err("nested too deep");
                }
                let v = if self.b[self.i] == b'[' {
                    self.array()
                } else {
                    self.object()
                };
                self.depth -= 1;
                v
            }
            Some(_) => self.number(),
        }
    }

    fn array(&mut self) -> Result<Value, &'static str> {
        self.i += 1;
        let mut v = Vec::new();
        if self.eat(b']') {
            return Ok(Value::Arr(v));
        }
        loop {
            v.push(self.value()?);
            if self.eat(b']') {
                return Ok(Value::Arr(v));
            }
            if !self.eat(b',') {
                return Err("expected , or ]");
            }
        }
    }

    fn object(&mut self) -> Result<Value, &'static str> {
        self.i += 1;
        let mut m = BTreeMap::new();
        if self.eat(b'}') {
            return Ok(Value::Obj(m));
        }
        loop {
            self.ws();
            if self.b.get(self.i) != Some(&b'"') {
                return Err("expected a key");
            }
            let k = self.string()?;
            if !self.eat(b':') {
                return Err("expected :");
            }
            m.insert(k, self.value()?);
            if self.eat(b'}') {
                return Ok(Value::Obj(m));
            }
            if !self.eat(b',') {
                return Err("expected , or }");
            }
        }
    }

    fn number(&mut self) -> Result<Value, &'static str> {
        let start = self.i;
        while self
            .b
            .get(self.i)
            .is_some_and(|c| matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'))
        {
            self.i += 1;
        }
        core::str::from_utf8(&self.b[start..self.i])
            .ok()
            .and_then(|s| s.parse().ok())
            .map(Value::Num)
            .ok_or("bad number")
    }

    fn hex4(&mut self) -> Result<u32, &'static str> {
        let h = self.b.get(self.i..self.i + 4).ok_or("short \\u escape")?;
        self.i += 4;
        core::str::from_utf8(h)
            .ok()
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .ok_or("bad \\u escape")
    }

    fn string(&mut self) -> Result<String, &'static str> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i).ok_or("unterminated string")?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).map_err(|_| "bad UTF-8"),
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or("unterminated string")?;
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut u = self.hex4()?;
                            // A UTF-16 surrogate pair (RFC 8259 §7).
                            if (0xD800..0xDC00).contains(&u) && self.b[self.i..].starts_with(b"\\u")
                            {
                                self.i += 2;
                                let lo = self.hex4()?;
                                u = 0x10000
                                    + ((u - 0xD800) << 10)
                                    + (lo.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            char::from_u32(u).unwrap_or('\u{FFFD}')
                        }
                        _ => return Err("bad escape"),
                    };
                    let mut tmp = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request() {
        let v = parse(r#" {"id":7,"call":"input","args":{"kind":"touch","x":12.5,"down":true,"s":"a\"é😀"}} "#)
            .unwrap();
        assert_eq!(v.get("id").num(), Some(7.0));
        assert_eq!(v.get("call").str(), Some("input"));
        assert!(v.get("args").get("down").truthy());
        assert_eq!(v.get("args").get("s").str(), Some("a\"é😀"));
        assert_eq!(v.get("missing"), &Value::Null);
    }

    #[test]
    fn rejects() {
        for s in ["", "{", "[1,]", "{\"a\" 1}", "tru", "1 2", "\"abc"] {
            assert!(parse(s).is_err(), "{s}");
        }
    }
}
