//! Protocol Buffers, as much of them as a wallet's wire protocol needs: a
//! schema given as data, messages as [`Value`] trees, and the binary
//! encoding of the Protocol Buffers language guide ("Encoding": varints,
//! wire types 0/1/2/5, zig-zag for `sint`, packed repeated scalars).
//!
//! No code generation and no dependency: the Trezor schema
//! ([`super::trezor`]) is a table learned black-box from a published image,
//! and the same table drives encoding, decoding and the text a scenario or
//! the web UI shows. Fields the schema does not know are kept by number,
//! so nothing a device sends is lost on the way to a log.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// A field's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    /// `uint32`, `uint64`, `int32`, `int64` (varint, two's complement).
    Uint,
    /// `sint32`, `sint64` (zig-zag varint).
    Sint,
    /// `bool`.
    Bool,
    /// `string` (UTF-8).
    Str,
    /// `bytes`.
    Bytes,
    /// An enum, by name in the schema's enums.
    Enum(&'static str),
    /// A message, by name.
    Msg(&'static str),
}

/// One field of a message.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    /// Its name.
    pub name: &'static str,
    /// Its number.
    pub tag: u32,
    /// Its type.
    pub ty: Ty,
    /// `repeated`.
    pub repeated: bool,
}

/// A message type.
#[derive(Clone, Copy, Debug)]
pub struct Message {
    /// Its name.
    pub name: &'static str,
    /// The wire's message-type number, when it travels on its own.
    pub wire_id: Option<u16>,
    /// Its fields.
    pub fields: &'static [Field],
}

/// An enum type.
#[derive(Clone, Copy, Debug)]
pub struct Enum {
    /// Its name.
    pub name: &'static str,
    /// Its values.
    pub values: &'static [(&'static str, i64)],
}

/// A schema: messages and enums.
#[derive(Clone, Copy, Debug)]
pub struct Schema {
    /// The messages.
    pub messages: &'static [Message],
    /// The enums.
    pub enums: &'static [Enum],
}

impl Schema {
    /// The message called `name`.
    pub fn message(&self, name: &str) -> Option<&'static Message> {
        self.messages.iter().find(|m| m.name == name)
    }

    /// The message that travels as wire type `id`.
    pub fn by_wire_id(&self, id: u16) -> Option<&'static Message> {
        self.messages.iter().find(|m| m.wire_id == Some(id))
    }

    /// The enum called `name`.
    pub fn enumeration(&self, name: &str) -> Option<&'static Enum> {
        self.enums.iter().find(|e| e.name == name)
    }
}

/// A decoded value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A varint (or fixed) integer.
    Int(i64),
    /// A `bool`.
    Bool(bool),
    /// A `string`.
    Str(String),
    /// `bytes`.
    Bytes(Vec<u8>),
    /// An enum value: its name when the schema has one, and the number.
    Enum(Option<&'static str>, i64),
    /// A message: its fields in wire order (a repeated field appears once
    /// per element).
    Msg(Fields),
}

/// A message's fields, by name (or `#<tag>` for a field the schema lacks).
pub type Fields = Vec<(String, Value)>;

impl Value {
    /// The integer in it, if any (an enum gives its number).
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(n) | Value::Enum(_, n) => Some(*n),
            Value::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }

    /// The text of a string field.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The value as one line of text: numbers in decimal, bytes in hex,
    /// strings as they are, enums by name, messages as `{a: 1, b: x}`.
    pub fn text(&self) -> String {
        match self {
            Value::Int(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Str(s) => s.clone(),
            Value::Bytes(b) => hex(b),
            Value::Enum(Some(n), _) => (*n).to_string(),
            Value::Enum(None, v) => v.to_string(),
            Value::Msg(f) => {
                let parts: Vec<String> = f
                    .iter()
                    .map(|(k, v)| match v {
                        Value::Str(s) => format!("{k}: {s:?}"),
                        v => format!("{k}: {}", v.text()),
                    })
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
        }
    }
}

/// Lower-case hex.
pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

/// The value of the field `path` (`a.b.c`; `a[2]` for the third element of
/// a repeated field) in a message's fields.
pub fn get<'a>(fields: &'a Fields, path: &str) -> Option<&'a Value> {
    let (head, rest) = match path.split_once('.') {
        Some((h, r)) => (h, Some(r)),
        None => (path, None),
    };
    let (name, index) = match head.split_once('[') {
        Some((n, i)) => (n, i.strip_suffix(']')?.parse::<usize>().ok()?),
        None => (head, 0),
    };
    let v = fields
        .iter()
        .filter(|(k, _)| k == name)
        .nth(index)
        .map(|(_, v)| v)?;
    match (rest, v) {
        (None, v) => Some(v),
        (Some(r), Value::Msg(f)) => get(f, r),
        _ => None,
    }
}

/// Every element of the field `name` (a repeated field's, in order).
pub fn all<'a>(fields: &'a Fields, name: &str) -> Vec<&'a Value> {
    fields
        .iter()
        .filter(|(k, _)| k == name)
        .map(|(_, v)| v)
        .collect()
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn get_varint(b: &[u8], at: &mut usize) -> Result<u64, String> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let x = *b.get(*at).ok_or("truncated varint")?;
        *at += 1;
        v |= u64::from(x & 0x7f) << shift;
        if x & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err("varint longer than 10 bytes".into())
}

fn key(out: &mut Vec<u8>, tag: u32, wire: u8) {
    put_varint(out, (u64::from(tag) << 3) | u64::from(wire));
}

/// Encode `fields` as message `msg`. Every name must be one of the
/// message's fields; a value must fit the field's type (an enum may be given
/// by name or number, a string field takes [`Value::Str`] only).
pub fn encode(schema: &Schema, msg: &Message, fields: &Fields) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for (name, v) in fields {
        let f = msg
            .fields
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| format!("{} has no field {name}", msg.name))?;
        match (f.ty, v) {
            (Ty::Uint, v) => {
                let n = v.as_int().ok_or_else(|| format!("{name}: not a number"))?;
                key(&mut out, f.tag, 0);
                put_varint(&mut out, n as u64);
            }
            (Ty::Sint, v) => {
                let n = v.as_int().ok_or_else(|| format!("{name}: not a number"))?;
                key(&mut out, f.tag, 0);
                put_varint(&mut out, ((n << 1) ^ (n >> 63)) as u64);
            }
            (Ty::Bool, v) => {
                let n = v.as_int().ok_or_else(|| format!("{name}: not a bool"))?;
                key(&mut out, f.tag, 0);
                put_varint(&mut out, u64::from(n != 0));
            }
            (Ty::Enum(e), v) => {
                let n = match v {
                    Value::Str(s) => schema
                        .enumeration(e)
                        .and_then(|en| en.values.iter().find(|(k, _)| k == s))
                        .map(|(_, n)| *n)
                        .ok_or_else(|| format!("{name}: {e} has no value {s}"))?,
                    v => v
                        .as_int()
                        .ok_or_else(|| format!("{name}: not an enum value"))?,
                };
                key(&mut out, f.tag, 0);
                put_varint(&mut out, n as u64);
            }
            (Ty::Str, Value::Str(s)) => {
                key(&mut out, f.tag, 2);
                put_varint(&mut out, s.len() as u64);
                out.extend_from_slice(s.as_bytes());
            }
            (Ty::Bytes, Value::Bytes(b)) => {
                key(&mut out, f.tag, 2);
                put_varint(&mut out, b.len() as u64);
                out.extend_from_slice(b);
            }
            (Ty::Msg(m), Value::Msg(sub)) => {
                let def = schema
                    .message(m)
                    .ok_or_else(|| format!("schema lacks message {m}"))?;
                let body = encode(schema, def, sub)?;
                key(&mut out, f.tag, 2);
                put_varint(&mut out, body.len() as u64);
                out.extend_from_slice(&body);
            }
            (ty, _) => return Err(format!("{name}: value does not fit {ty:?}")),
        }
    }
    Ok(out)
}

/// Decode `bytes` as message `msg`.
pub fn decode(schema: &Schema, msg: &Message, bytes: &[u8]) -> Result<Fields, String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let k = get_varint(bytes, &mut at)?;
        let tag = (k >> 3) as u32;
        let wire = (k & 7) as u8;
        let field = msg.fields.iter().find(|f| f.tag == tag);
        let name = field.map_or_else(|| format!("#{tag}"), |f| f.name.to_string());
        let raw: Raw = match wire {
            0 => Raw::Varint(get_varint(bytes, &mut at)?),
            1 => Raw::Fixed(fixed(bytes, &mut at, 8)?),
            5 => Raw::Fixed(fixed(bytes, &mut at, 4)?),
            2 => {
                let n = get_varint(bytes, &mut at)? as usize;
                let end = at.checked_add(n).filter(|&e| e <= bytes.len());
                let end = end.ok_or("length past the end")?;
                let s = &bytes[at..end];
                at = end;
                Raw::Len(s)
            }
            w => return Err(format!("wire type {w} (field {tag})")),
        };
        match (field.map(|f| f.ty), raw) {
            // A packed repeated scalar: a run of varints.
            (Some(ty @ (Ty::Uint | Ty::Sint | Ty::Bool | Ty::Enum(_))), Raw::Len(s)) => {
                let mut i = 0;
                while i < s.len() {
                    let v = get_varint(s, &mut i)?;
                    out.push((name.clone(), scalar(schema, ty, v)));
                }
            }
            (Some(ty @ (Ty::Uint | Ty::Sint | Ty::Bool | Ty::Enum(_))), Raw::Varint(v)) => {
                out.push((name, scalar(schema, ty, v)))
            }
            (Some(Ty::Str), Raw::Len(s)) => out.push((
                name,
                match core::str::from_utf8(s) {
                    Ok(t) => Value::Str(t.to_string()),
                    Err(_) => Value::Bytes(s.to_vec()),
                },
            )),
            (Some(Ty::Msg(m)), Raw::Len(s)) => {
                let def = schema
                    .message(m)
                    .ok_or_else(|| format!("schema lacks message {m}"))?;
                out.push((name, Value::Msg(decode(schema, def, s)?)));
            }
            (_, Raw::Len(s)) => out.push((name, Value::Bytes(s.to_vec()))),
            (_, Raw::Varint(v) | Raw::Fixed(v)) => out.push((name, Value::Int(v as i64))),
        }
    }
    Ok(out)
}

enum Raw<'a> {
    Varint(u64),
    Fixed(u64),
    Len(&'a [u8]),
}

fn fixed(b: &[u8], at: &mut usize, n: usize) -> Result<u64, String> {
    let s = b.get(*at..*at + n).ok_or("truncated fixed field")?;
    *at += n;
    Ok(s.iter().rev().fold(0u64, |a, &x| (a << 8) | u64::from(x)))
}

fn scalar(schema: &Schema, ty: Ty, v: u64) -> Value {
    match ty {
        Ty::Sint => Value::Int(((v >> 1) as i64) ^ -((v & 1) as i64)),
        Ty::Bool => Value::Bool(v != 0),
        Ty::Enum(e) => {
            let n = v as i64;
            let name = schema
                .enumeration(e)
                .and_then(|en| en.values.iter().find(|(_, x)| *x == n))
                .map(|(k, _)| *k);
            Value::Enum(name, n)
        }
        _ => Value::Int(v as i64),
    }
}

/// Parse `name=value` assignments into fields of `msg`, the way a scenario
/// writes them: numbers, `true`/`false`, enum value names, strings (quoted
/// or bare), bytes as text or `hex:...`, a BIP-32 path (`m/84h/0h/0h/0/0`) for a
/// repeated integer field, `a.b=v` for a field of a sub-message.
pub fn parse_fields(schema: &Schema, msg: &Message, args: &[String]) -> Result<Fields, String> {
    let mut out: Fields = Vec::new();
    for a in args {
        let (k, v) = a
            .split_once('=')
            .ok_or_else(|| format!("{a}: want name=value"))?;
        set(schema, msg, &mut out, k, v)?;
    }
    Ok(out)
}

fn set(schema: &Schema, msg: &Message, out: &mut Fields, k: &str, v: &str) -> Result<(), String> {
    if let Some((head, rest)) = k.split_once('.') {
        let f = field(msg, head)?;
        let Ty::Msg(m) = f.ty else {
            return Err(format!("{head} is not a message"));
        };
        let def = schema
            .message(m)
            .ok_or_else(|| format!("schema lacks {m}"))?;
        let at = match out.iter().position(|(n, _)| n == head) {
            Some(i) => i,
            None => {
                out.push((head.to_string(), Value::Msg(Vec::new())));
                out.len() - 1
            }
        };
        let Value::Msg(sub) = &mut out[at].1 else {
            unreachable!()
        };
        return set(schema, def, sub, rest, v);
    }
    let f = field(msg, k)?;
    let bad = || format!("{k}={v}: does not fit {:?}", f.ty);
    match f.ty {
        Ty::Uint | Ty::Sint if f.repeated && v.starts_with('m') => {
            for n in path(v)? {
                out.push((k.to_string(), Value::Int(i64::from(n))));
            }
        }
        Ty::Uint | Ty::Sint => out.push((k.to_string(), Value::Int(int(v).ok_or_else(bad)?))),
        Ty::Bool => out.push((
            k.to_string(),
            Value::Bool(match v {
                "true" | "1" => true,
                "false" | "0" => false,
                _ => return Err(bad()),
            }),
        )),
        Ty::Enum(_) => out.push((
            k.to_string(),
            match int(v) {
                Some(n) => Value::Int(n),
                None => Value::Str(v.to_string()),
            },
        )),
        Ty::Str => out.push((k.to_string(), Value::Str(v.to_string()))),
        Ty::Bytes => {
            let b = match v.strip_prefix("hex:") {
                Some(h) => unhex(h).ok_or_else(bad)?,
                None => v.as_bytes().to_vec(),
            };
            out.push((k.to_string(), Value::Bytes(b)))
        }
        Ty::Msg(_) => return Err(format!("{k}: set its fields as {k}.name=value")),
    }
    Ok(())
}

fn field(msg: &Message, name: &str) -> Result<&'static Field, String> {
    msg.fields
        .iter()
        .find(|f| f.name == name)
        .ok_or_else(|| format!("{} has no field {name}", msg.name))
}

fn int(v: &str) -> Option<i64> {
    match v.strip_prefix("0x") {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => v.parse().ok(),
    }
}

/// A BIP-32 path, `m/84h/0'/0/1`: hardened elements have bit 31 set
/// (BIP-32, "Child key derivation functions").
pub fn path(p: &str) -> Result<Vec<u32>, String> {
    let mut out = Vec::new();
    for (i, part) in p.split('/').enumerate() {
        if i == 0 {
            if part != "m" {
                return Err(format!("{p}: a path starts with m"));
            }
            continue;
        }
        let (num, hard) = match part.strip_suffix(['h', 'H', '\'']) {
            Some(n) => (n, true),
            None => (part, false),
        };
        let n: u32 = num
            .parse()
            .map_err(|_| format!("{p}: bad element {part}"))?;
        if n >= 0x8000_0000 {
            return Err(format!("{p}: element {part} too large"));
        }
        out.push(if hard { n | 0x8000_0000 } else { n });
    }
    Ok(out)
}

/// Bytes from hex.
pub fn unhex(h: &str) -> Option<Vec<u8>> {
    if !h.len().is_multiple_of(2) {
        return None;
    }
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(h.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Shorthand for building [`Fields`] in code.
pub fn fields<const N: usize>(f: [(&str, Value); N]) -> Fields {
    f.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const INNER: &[Field] = &[Field {
        name: "n",
        tag: 1,
        ty: Ty::Sint,
        repeated: false,
    }];
    const OUTER: &[Field] = &[
        Field {
            name: "path",
            tag: 1,
            ty: Ty::Uint,
            repeated: true,
        },
        Field {
            name: "name",
            tag: 2,
            ty: Ty::Str,
            repeated: false,
        },
        Field {
            name: "on",
            tag: 3,
            ty: Ty::Bool,
            repeated: false,
        },
        Field {
            name: "kind",
            tag: 4,
            ty: Ty::Enum("Kind"),
            repeated: false,
        },
        Field {
            name: "inner",
            tag: 5,
            ty: Ty::Msg("Inner"),
            repeated: false,
        },
        Field {
            name: "blob",
            tag: 6,
            ty: Ty::Bytes,
            repeated: false,
        },
    ];
    const S: Schema = Schema {
        messages: &[
            Message {
                name: "Outer",
                wire_id: Some(7),
                fields: OUTER,
            },
            Message {
                name: "Inner",
                wire_id: None,
                fields: INNER,
            },
        ],
        enums: &[Enum {
            name: "Kind",
            values: &[("A", 0), ("B", 2)],
        }],
    };

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn encodes_the_language_guides_examples() {
        // "Encoding", Base 128 Varints: field 1 = 150 is 08 96 01; a string
        // "testing" in field 2 is 12 07 74 65 73 74 69 6e 67.
        let m = S.message("Outer").unwrap();
        let f = parse_fields(&S, m, &args(&["name=testing"])).unwrap();
        assert_eq!(hex(&encode(&S, m, &f).unwrap()), "120774657374696e67");
        let f = fields([("path", Value::Int(150))]);
        assert_eq!(hex(&encode(&S, m, &f).unwrap()), "089601");
    }

    #[test]
    fn round_trips_paths_enums_messages_and_bytes() {
        let m = S.message("Outer").unwrap();
        let f = parse_fields(
            &S,
            m,
            &args(&[
                "path=m/84h/0h/1",
                "on=true",
                "kind=B",
                "inner.n=-3",
                "blob=hex:00ff",
            ]),
        )
        .unwrap();
        let bytes = encode(&S, m, &f).unwrap();
        let back = decode(&S, m, &bytes).unwrap();
        let p: Vec<i64> = all(&back, "path")
            .iter()
            .filter_map(|v| v.as_int())
            .collect();
        assert_eq!(p, [0x8000_0054, 0x8000_0000, 1]);
        assert_eq!(get(&back, "kind"), Some(&Value::Enum(Some("B"), 2)));
        assert_eq!(get(&back, "inner.n"), Some(&Value::Int(-3)));
        assert_eq!(get(&back, "on"), Some(&Value::Bool(true)));
        assert_eq!(
            get(&back, "blob"),
            Some(&Value::Bytes(alloc::vec![0, 0xff]))
        );
        assert_eq!(
            get(&back, "path[1]").and_then(Value::as_int),
            Some(0x8000_0000)
        );
    }

    #[test]
    fn decodes_packed_repeated_and_keeps_unknown_fields() {
        let m = S.message("Outer").unwrap();
        // path packed: 0a 03 01 02 03; unknown field 9 varint 5: 48 05.
        let back = decode(&S, m, &[0x0a, 3, 1, 2, 3, 0x48, 5]).unwrap();
        assert_eq!(all(&back, "path").len(), 3);
        assert_eq!(get(&back, "#9"), Some(&Value::Int(5)));
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let m = S.message("Outer").unwrap();
        assert!(parse_fields(&S, m, &args(&["nope=1"])).is_err());
        assert!(parse_fields(&S, m, &args(&["on=maybe"])).is_err());
        assert!(path("84h/0").is_err());
        assert!(decode(&S, m, &[0x12, 9, 1]).is_err());
    }
}
