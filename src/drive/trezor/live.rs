//! A Trezor host session for a front end: the web UI's "Trezor host" panel,
//! over the local server and in the browser alike.
//!
//! Everything a page needs is one JSON-in, JSON-out [`call`] on the
//! [`Driver`] that runs the interactive wallet, so `wltemu serve`
//! (`trezor*` WebSocket calls) and the wasm build (`wltemu_trezor`) are two
//! transports over the same code: start a [`Session`] on the wallet, send any
//! wire message with fields given as JSON, read the history back. The schema
//! goes out as JSON too ([`schema_json`]), for the page to build its forms
//! from. docs/automation.md, "The Trezor host panel", is the protocol.
//!
//! The JSON shapes:
//!
//! - fields in ([`fields_from_json`]): an object by field name. Integers as
//!   numbers or decimal / `0x` strings (a `uint64` beyond 2^53 needs a
//!   string); `true`/`false`; enums by value name or number; strings;
//!   bytes as hex (an optional `hex:` prefix) or `{"text": "..."}` for
//!   UTF-8; a repeated field as an array, or a BIP-32 path string
//!   (`m/84h/0h/0h/0/0`) for a repeated integer; a message as an object.
//! - fields out ([`fields_json`]): an array of `{name, type, value}` in wire
//!   order (a repeated field once per element), `type` one of `int`, `bool`,
//!   `string`, `bytes` (value in hex), `enum` (value its name or `null`,
//!   plus `number`), `message` (value the sub-message's fields).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::schema::SCHEMA;
use super::{Dir, Logged, Session};
use crate::drive::Driver;
use crate::drive::proto::{self, Fields, Message, Schema, Ty, Value};
use crate::json::{self, Value as Json};

/// The schema as JSON:
/// `{"messages":[{"name","wireId","fields":[{"name","tag","type","ref"?,
/// "repeated"}]}],"enums":[{"name","values":[["NAME",n],...]}]}`. `type` is
/// `uint`, `sint`, `bool`, `string`, `bytes`, `enum` or `message`; `ref`
/// names the enum or message. `wireId` is `null` for a message that only
/// travels inside another.
pub fn schema_json(schema: &Schema) -> String {
    let mut o = String::from("{\"messages\":[");
    for (i, m) in schema.messages.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str("{\"name\":");
        json::string(&mut o, m.name);
        match m.wire_id {
            Some(id) => o.push_str(&format!(",\"wireId\":{id}")),
            None => o.push_str(",\"wireId\":null"),
        }
        o.push_str(",\"fields\":[");
        for (j, f) in m.fields.iter().enumerate() {
            if j > 0 {
                o.push(',');
            }
            let (ty, r) = match f.ty {
                Ty::Uint => ("uint", None),
                Ty::Sint => ("sint", None),
                Ty::Bool => ("bool", None),
                Ty::Str => ("string", None),
                Ty::Bytes => ("bytes", None),
                Ty::Enum(e) => ("enum", Some(e)),
                Ty::Msg(m) => ("message", Some(m)),
            };
            o.push_str("{\"name\":");
            json::string(&mut o, f.name);
            o.push_str(&format!(",\"tag\":{},\"type\":\"{ty}\"", f.tag));
            if let Some(r) = r {
                o.push_str(",\"ref\":");
                json::string(&mut o, r);
            }
            o.push_str(&format!(",\"repeated\":{}}}", f.repeated));
        }
        o.push_str("]}");
    }
    o.push_str("],\"enums\":[");
    for (i, e) in schema.enums.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push_str("{\"name\":");
        json::string(&mut o, e.name);
        o.push_str(",\"values\":[");
        for (j, (k, v)) in e.values.iter().enumerate() {
            if j > 0 {
                o.push(',');
            }
            o.push('[');
            json::string(&mut o, k);
            o.push_str(&format!(",{v}]"));
        }
        o.push_str("]}");
    }
    o.push_str("]}");
    o
}

/// Fields of `msg` from a JSON object (the module's "fields in"), in the
/// schema's field order.
pub fn fields_from_json(schema: &Schema, msg: &Message, v: &Json) -> Result<Fields, String> {
    let obj = match v {
        Json::Null => return Ok(Vec::new()),
        Json::Obj(m) => m,
        _ => return Err(format!("{}: fields must be an object", msg.name)),
    };
    if let Some(k) = obj
        .keys()
        .find(|k| !msg.fields.iter().any(|f| f.name == *k))
    {
        return Err(format!("{} has no field {k}", msg.name));
    }
    let mut out = Vec::new();
    for f in msg.fields {
        let Some(x) = obj.get(f.name) else {
            continue;
        };
        let items: Vec<Value> = match x {
            Json::Null => continue,
            Json::Arr(a) if f.repeated => a
                .iter()
                .map(|e| element(schema, f.name, f.ty, e))
                .collect::<Result<_, _>>()?,
            Json::Arr(_) => return Err(format!("{}: not a repeated field", f.name)),
            Json::Str(s) if f.repeated && matches!(f.ty, Ty::Uint) && s.starts_with('m') => {
                proto::path(s)?
                    .into_iter()
                    .map(|n| Value::Int(i64::from(n)))
                    .collect()
            }
            x => alloc::vec![element(schema, f.name, f.ty, x)?],
        };
        for v in items {
            out.push((f.name.to_string(), v));
        }
    }
    Ok(out)
}

/// One value of field `name`, of type `ty`, from JSON.
fn element(schema: &Schema, name: &str, ty: Ty, v: &Json) -> Result<Value, String> {
    let bad = |want: &str| format!("{name}: want {want}, not {}", short(v));
    match ty {
        Ty::Uint | Ty::Sint => integer(v).map(Value::Int).ok_or_else(|| bad("an integer")),
        Ty::Bool => match v {
            Json::Bool(b) => Ok(Value::Bool(*b)),
            Json::Num(n) if *n == 0.0 || *n == 1.0 => Ok(Value::Bool(*n != 0.0)),
            _ => Err(bad("true or false")),
        },
        Ty::Enum(e) => {
            let en = schema.enumeration(e);
            let by_name = |s: &str| {
                en.and_then(|en| en.values.iter().find(|(k, _)| *k == s))
                    .map(|(k, n)| Value::Enum(Some(k), *n))
            };
            match v {
                Json::Str(s) => match by_name(s) {
                    Some(x) => Ok(x),
                    None => integer(v)
                        .map(|n| enum_number(schema, e, n))
                        .ok_or_else(|| format!("{name}: {e} has no value {s}")),
                },
                _ => integer(v)
                    .map(|n| enum_number(schema, e, n))
                    .ok_or_else(|| bad("an enum value name or number")),
            }
        }
        Ty::Str => v
            .str()
            .map(|s| Value::Str(s.into()))
            .ok_or_else(|| bad("a string")),
        Ty::Bytes => match v {
            Json::Str(s) => {
                let h = s.strip_prefix("hex:").unwrap_or(s);
                let h: String = h.chars().filter(|c| !c.is_whitespace()).collect();
                proto::unhex(&h)
                    .map(Value::Bytes)
                    .ok_or_else(|| bad("hex (or {\"text\": ...})"))
            }
            Json::Obj(_) => v
                .get("text")
                .str()
                .map(|t| Value::Bytes(t.as_bytes().to_vec()))
                .ok_or_else(|| bad("hex or {\"text\": ...}")),
            _ => Err(bad("hex (or {\"text\": ...})")),
        },
        Ty::Msg(m) => {
            let def = schema
                .message(m)
                .ok_or_else(|| format!("schema lacks message {m}"))?;
            if !matches!(v, Json::Obj(_)) {
                return Err(bad("an object"));
            }
            fields_from_json(schema, def, v)
                .map(Value::Msg)
                .map_err(|e| format!("{name}.{e}"))
        }
    }
}

fn enum_number(schema: &Schema, e: &str, n: i64) -> Value {
    let k = schema
        .enumeration(e)
        .and_then(|en| en.values.iter().find(|(_, x)| *x == n))
        .map(|(k, _)| *k);
    Value::Enum(k, n)
}

/// An integer from a JSON number (whole) or a decimal / `0x` string; a
/// `uint64` above `i64::MAX` wraps, as the encoder writes it back.
fn integer(v: &Json) -> Option<i64> {
    match v {
        // Whole and exact (below 2^53); `fract` is not in `core`.
        Json::Num(n) if (*n as i64) as f64 == *n && *n < 9.0e15 && *n > -9.0e15 => Some(*n as i64),
        Json::Str(s) => {
            let s = s.trim();
            if let Some(h) = s.strip_prefix("0x") {
                return u64::from_str_radix(h, 16).ok().map(|n| n as i64);
            }
            s.parse::<i64>()
                .ok()
                .or_else(|| s.parse::<u64>().ok().map(|n| n as i64))
        }
        _ => None,
    }
}

fn short(v: &Json) -> &'static str {
    match v {
        Json::Null => "null",
        Json::Bool(_) => "a bool",
        Json::Num(_) => "a number",
        Json::Str(_) => "a string",
        Json::Arr(_) => "an array",
        Json::Obj(_) => "an object",
    }
}

/// Fields as JSON (the module's "fields out").
pub fn fields_json(out: &mut String, fields: &Fields) {
    out.push('[');
    for (i, (k, v)) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        json::string(out, k);
        match v {
            Value::Int(n) => {
                out.push_str(",\"type\":\"int\",\"value\":");
                // Past 2^53 a JavaScript number loses digits: a string.
                if n.unsigned_abs() < 1 << 53 {
                    out.push_str(&n.to_string());
                } else {
                    out.push_str(&format!("\"{n}\""));
                }
            }
            Value::Bool(b) => out.push_str(&format!(",\"type\":\"bool\",\"value\":{b}")),
            Value::Str(s) => {
                out.push_str(",\"type\":\"string\",\"value\":");
                json::string(out, s);
            }
            Value::Bytes(b) => {
                out.push_str(",\"type\":\"bytes\",\"value\":\"");
                out.push_str(&proto::hex(b));
                out.push('"');
            }
            Value::Enum(name, n) => {
                out.push_str(",\"type\":\"enum\",\"value\":");
                match name {
                    Some(s) => json::string(out, s),
                    None => out.push_str("null"),
                }
                out.push_str(&format!(",\"number\":{n}"));
            }
            Value::Msg(f) => {
                out.push_str(",\"type\":\"message\",\"value\":");
                fields_json(out, f);
            }
        }
        out.push('}');
    }
    out.push(']');
}

/// One history entry as JSON: `{"index","dir":"out"|"in","atNs","name",
/// "wireId","auto","text","fields"}`; `auto` marks what the session sent
/// or took by itself (`ButtonAck`, `PassphraseAck`, the `TxRequest` dance).
pub fn logged_json(out: &mut String, index: usize, l: &Logged) {
    out.push_str(&format!(
        "{{\"index\":{index},\"dir\":\"{}\",\"atNs\":{},\"name\":",
        if l.dir == Dir::Out { "out" } else { "in" },
        l.at_ns
    ));
    json::string(out, &l.name);
    out.push_str(&format!(
        ",\"wireId\":{},\"auto\":{},\"text\":",
        l.wire_id, l.auto
    ));
    json::string(out, &Value::Msg(l.fields.clone()).text());
    out.push_str(",\"fields\":");
    fields_json(out, &l.fields);
    out.push('}');
}

/// `{"session":true,"autoAck":b,"passphrase":s|null,"next":n,"entries":[...]}`:
/// the history from entry `from` on.
pub fn history_json(s: &Session, from: usize) -> String {
    let mut o = format!(
        "{{\"session\":true,\"autoAck\":{},\"passphrase\":",
        s.auto_button_ack
    );
    match &s.passphrase {
        Some(p) => json::string(&mut o, p),
        None => o.push_str("null"),
    }
    o.push_str(&format!(",\"next\":{},\"entries\":[", s.history.len()));
    for (i, l) in s.history.iter().enumerate().skip(from) {
        if i > from {
            o.push(',');
        }
        logged_json(&mut o, i, l);
    }
    o.push_str("]}");
    o
}

/// Answer one front-end call on the interactive wallet's driver (`None`
/// while no wallet runs). `call` is one of:
///
/// - `schema`: [`schema_json`] of the Trezor schema (needs no wallet).
/// - `start {autoAck?, passphrase?}`: attach a [`Session`] (or change the
///   running one's settings); `passphrase: null` stops answering
///   `PassphraseRequest`. Answers as `history` from its end.
/// - `stop`: detach it; `null`.
/// - `send {name, fields?}`: queue a message; `{"index": n}`, its place in
///   the history.
/// - `history {from?}`: [`history_json`]; `{"session":false}` without a
///   session.
///
/// Messages the device sends are kept only in the history: nothing here
/// consumes them, so the inbox is emptied (and the log lines a scenario
/// would print are dropped) on every call.
pub fn call(d: Option<&mut Driver>, call: &str, args: &Json) -> Result<String, String> {
    if call == "schema" {
        let kk = d
            .as_ref()
            .and_then(|d| crate::drive::keepkey::schema_for(d.wallet().model()));
        return Ok(schema_json(kk.unwrap_or(&SCHEMA)));
    }
    let Some(d) = d else {
        return match call {
            "history" | "stop" => Ok(String::from("{\"session\":false}")),
            _ => Err(String::from("no wallet is running")),
        };
    };
    if let Some(s) = d.attachment_mut::<Session>() {
        s.inbox.clear();
        s.log.clear();
    }
    match call {
        "start" => {
            if d.attachment_mut::<Session>().is_none() {
                let schema =
                    crate::drive::keepkey::schema_for(d.wallet().model()).unwrap_or(&SCHEMA);
                d.attach(alloc::boxed::Box::new(Session::new(schema)));
            }
            let s = d.attachment_mut::<Session>().expect("just attached");
            match args.get("autoAck") {
                Json::Bool(b) => s.auto_button_ack = *b,
                Json::Null => {}
                _ => return Err(String::from("autoAck: true or false")),
            }
            if let Json::Obj(m) = args
                && let Some(p) = m.get("passphrase")
            {
                s.passphrase = match p {
                    Json::Null => None,
                    Json::Str(p) => Some(p.clone()),
                    _ => return Err(String::from("passphrase: a string or null")),
                };
            }
            let n = s.history.len();
            Ok(history_json(s, n))
        }
        "stop" => {
            d.detach::<Session>();
            Ok(String::from("{\"session\":false}"))
        }
        "send" => {
            let s = d
                .attachment_mut::<Session>()
                .ok_or("no trezor session (start one first)")?;
            let name = args.get("name").str().ok_or("send: no message name")?;
            let m = s
                .schema()
                .message(name)
                .ok_or_else(|| format!("unknown message {name}"))?;
            let f = fields_from_json(s.schema(), m, args.get("fields"))?;
            let index = s.history.len();
            s.send(name, f)?;
            Ok(format!("{{\"index\":{index}}}"))
        }
        "history" => {
            let from = args.get("from").num().unwrap_or(0.0).max(0.0) as usize;
            Ok(match d.attachment::<Session>() {
                Some(s) => history_json(s, from),
                None => String::from("{\"session\":false}"),
            })
        }
        _ => Err(format!("unknown trezor call {call:?}")),
    }
}

/// [`call`] with the request as JSON text, `{"call": ..., "args": {...}}`,
/// and the answer as `{"ok": ...}` or `{"error": "..."}`: the browser
/// build's one export for all of it.
pub fn call_text(d: Option<&mut Driver>, request: &[u8]) -> String {
    let r = json::parse(request).and_then(|v| {
        let c = v.get("call").str().unwrap_or("").to_string();
        call(d, &c, v.get("args"))
    });
    match r {
        Ok(v) => format!("{{\"ok\":{v}}}"),
        Err(e) => {
            let mut o = String::from("{\"error\":");
            json::string(&mut o, &e);
            o.push('}');
            o
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(s: &str) -> Json {
        json::parse(s.as_bytes()).unwrap()
    }

    #[test]
    fn the_schema_goes_out_whole() {
        let s = schema_json(&SCHEMA);
        let v = j(&s);
        assert_eq!(v.get("messages").arr().len(), SCHEMA.messages.len());
        assert_eq!(v.get("enums").arr().len(), SCHEMA.enums.len());
        let ga = v
            .get("messages")
            .arr()
            .iter()
            .find(|m| m.get("name").str() == Some("GetAddress"))
            .unwrap();
        assert_eq!(ga.get("wireId").num(), Some(29.0));
        let an = &ga.get("fields").arr()[0];
        assert_eq!(an.get("name").str(), Some("address_n"));
        assert_eq!(an.get("type").str(), Some("uint"));
        assert!(an.get("repeated").truthy());
        let st = ga
            .get("fields")
            .arr()
            .iter()
            .find(|f| f.get("name").str() == Some("script_type"))
            .unwrap();
        assert_eq!(st.get("type").str(), Some("enum"));
        assert_eq!(st.get("ref").str(), Some("InputScriptType"));
    }

    #[test]
    fn json_fields_encode_as_the_scenario_syntax_does() {
        let m = SCHEMA.message("GetAddress").unwrap();
        let from_json = fields_from_json(
            &SCHEMA,
            m,
            &j(r#"{"show_display":true,"script_type":"SPENDWITNESS","coin_name":"Bitcoin","address_n":"m/84h/0h/0h/0/1"}"#),
        )
        .unwrap();
        let args: Vec<String> = [
            "address_n=m/84h/0h/0h/0/1",
            "coin_name=Bitcoin",
            "show_display=true",
            "script_type=SPENDWITNESS",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let from_args = proto::parse_fields(&SCHEMA, m, &args).unwrap();
        let a = proto::encode(&SCHEMA, m, &from_json).unwrap();
        let b = proto::encode(&SCHEMA, m, &from_args).unwrap();
        assert_eq!(proto::decode(&SCHEMA, m, &a), proto::decode(&SCHEMA, m, &b));
        // The path as an array, and numbers as strings, encode the same.
        let arr = fields_from_json(
            &SCHEMA,
            m,
            &j(r#"{"address_n":[2147483732,"0x80000000",2147483648,0,1],"script_type":3,"coin_name":"Bitcoin","show_display":1}"#),
        )
        .unwrap();
        assert_eq!(proto::encode(&SCHEMA, m, &arr).unwrap(), a);
        // And back out: the decoded message as JSON.
        let back = proto::decode(&SCHEMA, m, &a).unwrap();
        let mut o = String::new();
        fields_json(&mut o, &back);
        let v = j(&o);
        assert_eq!(v.arr()[0].get("value").num(), Some(2147483732.0));
        let st = v
            .arr()
            .iter()
            .find(|f| f.get("name").str() == Some("script_type"))
            .unwrap();
        assert_eq!(st.get("value").str(), Some("SPENDWITNESS"));
        assert_eq!(st.get("number").num(), Some(3.0));
    }

    #[test]
    fn nested_messages_bytes_and_errors() {
        let m = SCHEMA.message("SignMessage").unwrap();
        let f = fields_from_json(
            &SCHEMA,
            m,
            &j(r#"{"address_n":"m/44h/0h/0h/0/0","message":{"text":"hi"}}"#),
        )
        .unwrap();
        assert_eq!(
            proto::get(&f, "message"),
            Some(&Value::Bytes(b"hi".to_vec()))
        );
        let f = fields_from_json(&SCHEMA, m, &j(r#"{"message":"hex:6869"}"#)).unwrap();
        assert_eq!(
            proto::get(&f, "message"),
            Some(&Value::Bytes(b"hi".to_vec()))
        );
        // Messages inside messages.
        let tx = SCHEMA.message("TxAckInput").unwrap();
        let f = fields_from_json(
            &SCHEMA,
            tx,
            &j(r#"{"tx":{"input":{"prev_hash":"00ff","prev_index":1}}}"#),
        )
        .unwrap();
        assert_eq!(proto::get(&f, "tx.input.prev_index"), Some(&Value::Int(1)));
        let bytes = proto::encode(&SCHEMA, tx, &f).unwrap();
        assert_eq!(proto::decode(&SCHEMA, tx, &bytes).unwrap(), f);
        assert!(fields_from_json(&SCHEMA, tx, &j(r#"{"tx":{"input":{"nope":1}}}"#)).is_err());
        for bad in [
            r#"{"nope":1}"#,
            r#"{"message":"xyz"}"#,
            r#"{"address_n":"84h/0"}"#,
            r#"{"address_n":[1.5]}"#,
            r#"{"script_type":"NOPE"}"#,
            r#"[1]"#,
        ] {
            assert!(fields_from_json(&SCHEMA, m, &j(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn calls_without_a_wallet() {
        assert!(call_text(None, br#"{"call":"schema"}"#).starts_with("{\"ok\":{\"messages\":["));
        assert_eq!(
            call_text(None, br#"{"call":"history","args":{}}"#),
            "{\"ok\":{\"session\":false}}"
        );
        assert!(
            call_text(None, br#"{"call":"send","args":{"name":"Initialize"}}"#)
                .starts_with("{\"error\":")
        );
        assert!(call_text(None, b"nope").starts_with("{\"error\":"));
    }
}
