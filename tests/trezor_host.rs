//! The Trezor host panel's library API (`wltemu::drive::trezor::live`): a
//! session attached to an interactive wallet's driver, messages sent with
//! fields as JSON, the history read back as JSON, and a watch seeing every
//! message. On a scripted stand-in device always; on a published Model One
//! image when `WLTEMU_T1_FW` names one (`trezor-t1b1-*.bin`).

#![cfg(feature = "trezor")]

use wltemu::catalog::{self, Model};
use wltemu::drive::proto::{self, Value};
use wltemu::drive::trezor::{self, Logged, Reassembly, live, schema::SCHEMA};
use wltemu::drive::{Driver, Watch, ms};
use wltemu::json;
use wltemu::wallet::{EntropyCount, Frame, InputEvent, Wallet};

/// A device that answers on its USB the way a Trezor does, from a script:
/// `Initialize`/`GetFeatures` with `Features`, `GetAddress` with a
/// `ButtonRequest` and, once acknowledged, an `Address`.
#[derive(Debug)]
struct Scripted {
    model: &'static Model,
    rx: Reassembly,
    tx: Vec<u8>,
    rgba: Vec<u8>,
}

impl Scripted {
    fn new() -> Scripted {
        Scripted {
            model: catalog::model("trezor-t1b1").unwrap(),
            rx: Reassembly::default(),
            tx: Vec::new(),
            rgba: vec![0; 128 * 64 * 4],
        }
    }

    fn answer(&mut self, name: &str, f: proto::Fields) {
        let m = SCHEMA.message(name).unwrap();
        let payload = proto::encode(&SCHEMA, m, &f).unwrap();
        self.tx
            .extend_from_slice(&trezor::frame(m.wire_id.unwrap(), &payload));
    }
}

impl Wallet for Scripted {
    fn model(&self) -> &'static Model {
        self.model
    }
    fn run_for(&mut self, _: u64) -> wltemu::Result<()> {
        Ok(())
    }
    fn frame(&self) -> Frame<'_> {
        Frame {
            width: 128,
            height: 64,
            rgba: &self.rgba,
            generation: 0,
        }
    }
    fn input(&mut self, _: InputEvent) {}
    fn entropy(&self) -> Vec<EntropyCount> {
        Vec::new()
    }
    fn usb_take(&mut self) -> Box<[u8]> {
        std::mem::take(&mut self.tx).into_boxed_slice()
    }
    fn usb_send(&mut self, data: &[u8]) {
        for (id, payload) in self.rx.feed(data) {
            let m = SCHEMA.by_wire_id(id).unwrap();
            let f = proto::decode(&SCHEMA, m, &payload).unwrap();
            match m.name {
                "Initialize" | "GetFeatures" => self.answer(
                    "Features",
                    proto::fields([
                        ("vendor", Value::Str("scripted".into())),
                        ("major_version", Value::Int(1)),
                    ]),
                ),
                "GetAddress" => {
                    let n = proto::all(&f, "address_n").len() as i64;
                    self.answer("ButtonRequest", Vec::new());
                    // Remembered in the address, to check the path arrived.
                    self.rgba[0] = n as u8;
                }
                "ButtonAck" => self.answer(
                    "Address",
                    proto::fields([(
                        "address",
                        Value::Str(format!("addr-{}-levels", self.rgba[0])),
                    )]),
                ),
                other => self.answer(
                    "Failure",
                    proto::fields([("message", Value::Str(format!("unexpected {other}")))]),
                ),
            }
        }
    }
}

fn call(d: &mut Driver, req: &str) -> json::Value {
    let r = live::call_text(Some(d), req.as_bytes());
    let v = json::parse(r.as_bytes()).unwrap();
    assert!(v.get("error").str().is_none(), "{req}: {r}");
    v.get("ok").clone()
}

#[test]
fn a_session_on_an_interactive_wallet_sends_json_and_keeps_history() {
    let mut d = Driver::new(Box::new(Scripted::new()));
    let h = call(&mut d, r#"{"call":"history"}"#);
    assert!(!h.get("session").truthy());
    let h = call(&mut d, r#"{"call":"start","args":{"passphrase":"x"}}"#);
    assert!(h.get("session").truthy() && h.get("autoAck").truthy());
    assert_eq!(h.get("passphrase").str(), Some("x"));
    assert_eq!(h.get("next").num(), Some(0.0));

    let s = call(&mut d, r#"{"call":"send","args":{"name":"Initialize"}}"#);
    assert_eq!(s.get("index").num(), Some(0.0));
    d.run(ms(5)).unwrap();
    let s = call(
        &mut d,
        r#"{"call":"send","args":{"name":"GetAddress","fields":{"address_n":"m/84h/0h/0h/0/0","script_type":"SPENDWITNESS"}}}"#,
    );
    assert_eq!(s.get("index").num(), Some(2.0));
    d.run(ms(10)).unwrap();

    let h = call(&mut d, r#"{"call":"history","args":{"from":1}}"#);
    let e = h.get("entries").arr();
    let names: Vec<(&str, &str, bool)> = e
        .iter()
        .map(|x| {
            (
                x.get("dir").str().unwrap(),
                x.get("name").str().unwrap(),
                x.get("auto").truthy(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("in", "Features", false),
            ("out", "GetAddress", false),
            ("in", "ButtonRequest", true),
            ("out", "ButtonAck", true),
            ("in", "Address", false),
        ]
    );
    assert_eq!(h.get("next").num(), Some(6.0));
    assert_eq!(e[0].get("index").num(), Some(1.0));
    let vendor = &e[0].get("fields").arr()[0];
    assert_eq!(vendor.get("name").str(), Some("vendor"));
    assert_eq!(vendor.get("value").str(), Some("scripted"));
    assert_eq!(e[4].get("text").str(), Some("{address: \"addr-5-levels\"}"));
    // Virtual time went on between the messages.
    assert!(e[4].get("atNs").num() > e[0].get("atNs").num());

    // Bad requests say why, and leave the session as it was.
    for bad in [
        r#"{"call":"send","args":{"name":"Nope"}}"#,
        r#"{"call":"send","args":{"name":"GetAddress","fields":{"address_n":"84/0"}}}"#,
        r#"{"call":"send","args":{"name":"TxAckInputWrapper"}}"#,
        r#"{"call":"start","args":{"autoAck":"yes"}}"#,
        r#"{"call":"warp"}"#,
    ] {
        let r = live::call_text(Some(&mut d), bad.as_bytes());
        assert!(r.starts_with("{\"error\":"), "{bad}: {r}");
    }
    let h = call(&mut d, r#"{"call":"history","args":{"from":6}}"#);
    assert_eq!(h.get("entries").arr().len(), 0);

    // Without automatic acknowledgement the ButtonRequest waits.
    call(&mut d, r#"{"call":"start","args":{"autoAck":false}}"#);
    call(
        &mut d,
        r#"{"call":"send","args":{"name":"GetAddress","fields":{"address_n":[0]}}}"#,
    );
    d.run(ms(10)).unwrap();
    let h = call(&mut d, r#"{"call":"history","args":{"from":6}}"#);
    let last = h.get("entries").arr().last().unwrap().clone();
    assert_eq!(last.get("name").str(), Some("ButtonRequest"));
    assert!(!last.get("auto").truthy());
    call(&mut d, r#"{"call":"send","args":{"name":"ButtonAck"}}"#);
    d.run(ms(10)).unwrap();
    let h = call(&mut d, r#"{"call":"history","args":{"from":9}}"#);
    assert_eq!(
        h.get("entries").arr()[0].get("text").str(),
        Some("{address: \"addr-1-levels\"}")
    );

    let h = call(&mut d, r#"{"call":"stop"}"#);
    assert!(!h.get("session").truthy());
    assert!(d.attachment::<trezor::Session>().is_none());
}

/// Collects what [`Watch::wire`] is given.
#[derive(Debug, Default)]
struct Wire(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl Watch for Wire {
    fn tick(&mut self, _: &dyn Wallet, _: u64) -> Result<(), String> {
        Ok(())
    }
    fn wire(&mut self, l: &Logged) {
        self.0.lock().unwrap().push(l.line());
    }
}

#[test]
fn a_watch_sees_every_message_once_in_order() {
    let seen = std::sync::Arc::default();
    let mut d = Driver::new(Box::new(Scripted::new()));
    d.set_watch(Some(Box::new(Wire(std::sync::Arc::clone(&seen)))));
    let s = wltemu::drive::script::parse(
        "model trezor-t1b1\n\
         trezor start\n\
         trezor send GetFeatures\n\
         trezor expect Features vendor=scripted within 1s\n\
         trezor send GetAddress address_n=m/44h/0h\n\
         trezor expect Address within 1s\n",
    )
    .unwrap();
    let o = wltemu::drive::script::run(&s, &mut d, &mut NoHost);
    assert!(o.passed(), "{:?}", o.failure());
    let seen = seen.lock().unwrap();
    assert_eq!(
        *seen,
        [
            "trezor -> GetFeatures {}",
            "trezor <- Features {vendor: \"scripted\", major_version: 1}",
            "trezor -> GetAddress {address_n: 2147483692, address_n: 2147483648}",
            "trezor <- ButtonRequest {} (auto)",
            "trezor -> ButtonAck {} (auto)",
            "trezor <- Address {address: \"addr-2-levels\"}",
        ]
    );
}

#[derive(Debug)]
struct NoHost;
impl wltemu::drive::script::Host for NoHost {
    fn save(&mut self, _: &str, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

/// A published Model One answers `Initialize` with its `Features`, sent
/// from the panel's API while the wallet runs as it does interactively.
#[test]
fn a_stock_model_one_answers_the_panel() {
    let Some(path) = std::env::var_os("WLTEMU_T1_FW") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let mut d = Driver::new(wltemu::wallet::open("trezor-t1b1", &img).unwrap());
    call(&mut d, r#"{"call":"start"}"#);
    call(&mut d, r#"{"call":"send","args":{"name":"Initialize"}}"#);
    let mut features = None;
    for _ in 0..100 {
        // As the page's loop does: 1 ms at a time.
        for _ in 0..50 {
            d.run(ms(1)).unwrap();
        }
        let h = call(&mut d, r#"{"call":"history"}"#);
        if let Some(f) = h
            .get("entries")
            .arr()
            .iter()
            .find(|e| e.get("name").str() == Some("Features"))
        {
            features = Some(f.clone());
            break;
        }
    }
    let f = features.expect("no Features within 5 s");
    assert!(
        f.get("text")
            .str()
            .unwrap()
            .contains("vendor: \"trezor.io\""),
        "{f:?}"
    );
}
