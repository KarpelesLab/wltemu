//! The session against a device written here from the same specification
//! (hw-reference usb-ckcc-protocol.md): the device's half of `ncry`, the
//! AES-CTR link, `mitm` signed with a BIP-32 master key, and the PSBT and
//! message flows with their polls. It checks the plumbing; the real check
//! is stock firmware (scenarios/coldcard-mk3/usb-*.wlt).

use super::*;
use crate::drive::btc;
use crate::wallet::{EntropyCount, Frame, InputEvent};
use alloc::boxed::Box;
use outscript::bip32::{ExtendedPrivKey, XPUB};

const WORDS: &str = "abandon abandon abandon abandon abandon abandon \
                     abandon abandon abandon abandon abandon about";

#[derive(Debug, Default)]
struct Device {
    rx: Reassembly,
    out: Vec<u8>,
    link: Option<Link>,
    /// Version 3, the device's side: its keys and sequence numbers.
    v3: Option<DevV3>,
    staged: Vec<u8>,
    result: Vec<u8>,
    /// Polls answered `okay` before the person "approves".
    waits: u32,
    /// What the device was asked, in order.
    seen: Vec<String>,
    msg_pending: bool,
    psbt_pending: bool,
    backup_pending: bool,
    /// The backup file, staged in region 0 as on the Mk3.
    backup: Vec<u8>,
    /// Enrolled multisig setup files.
    enrolled: Vec<Vec<u8>>,
    /// The last `p2sh` arguments.
    p2sh: Vec<u8>,
}

/// The device's half of a version 3 link (§2.4-§2.6): it decrypts with the
/// host-to-device key and checks `C2D` tags, and the other way round.
struct DevV3 {
    dec: Ctr<Aes256>,
    enc: Ctr<Aes256>,
    h2d_mac: [u8; 32],
    d2h_mac: [u8; 32],
    rx_seq: u32,
    tx_seq: u32,
}

impl fmt::Debug for DevV3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DevV3 { .. }")
    }
}

impl Device {
    fn master() -> ExtendedPrivKey {
        ExtendedPrivKey::from_seed(&btc::seed(WORDS, "").unwrap()).unwrap()
    }

    fn handle(&mut self, msg: &[u8]) -> Vec<u8> {
        let (op, args) = msg.split_at(4);
        self.seen.push(String::from_utf8_lossy(op).into());
        let int = |at: usize| u32le(args, at).unwrap() as usize;
        match op {
            b"ncry" => {
                let secret = sha256(b"device ephemeral");
                let key = session_key(&secret, &args[4..68]).unwrap();
                self.link = Some(Link::new(key));
                if u32le(args, 0) == Some(3) {
                    let dev_pk = public_key(&secret).unwrap();
                    let [h2d_enc, h2d_mac, d2h_enc, d2h_mac] = v3_keys(&key, &args[4..68], &dev_pk);
                    self.v3 = Some(DevV3 {
                        dec: Ctr::new(Aes256::new(&h2d_enc), &[0; 16]),
                        enc: Ctr::new(Aes256::new(&d2h_enc), &[0; 16]),
                        h2d_mac,
                        d2h_mac,
                        rx_seq: 0,
                        tx_seq: 0,
                    });
                }
                let m = Self::master();
                let xpub = m.neuter().encode(XPUB);
                let mut r = b"mypb".to_vec();
                r.extend_from_slice(&public_key(&secret).unwrap());
                r.extend_from_slice(&m.fingerprint());
                r.extend_from_slice(&(xpub.len() as u32).to_le_bytes());
                r.extend_from_slice(xpub.as_bytes());
                r
            }
            b"mitm" => {
                let key = self.link.as_ref().unwrap().key;
                let (r, s, v) = Self::master().private_key().sign_recoverable(&key);
                let mut o = b"biny".to_vec();
                o.push(27 + 4 + v);
                o.extend_from_slice(&r);
                o.extend_from_slice(&s);
                o
            }
            b"xpub" => {
                let path = core::str::from_utf8(args).unwrap().replace('\'', "h");
                let k = btc::derive_key(WORDS, "", &path).unwrap().neuter();
                let mut o = b"asci".to_vec();
                o.extend_from_slice(k.encode(XPUB).as_bytes());
                o
            }
            b"upld" => {
                let (at, total) = (int(0), int(4));
                assert_eq!(at, self.staged.len(), "uploads are sequential");
                assert_eq!(at % 256, 0);
                self.staged.extend_from_slice(&args[8..]);
                assert!(self.staged.len() <= total);
                let mut o = b"int1".to_vec();
                o.extend_from_slice(&(at as u32).to_le_bytes());
                o
            }
            b"stxn" => {
                assert_eq!(int(0), self.staged.len());
                if args[8..40] != sha256(&self.staged) {
                    return b"err_Checksum".to_vec();
                }
                // "Signs" by appending a byte.
                self.result = self.staged.clone();
                self.result.push(0xaa);
                self.psbt_pending = true;
                self.waits = 3;
                b"okay".to_vec()
            }
            b"smsg" => {
                self.msg_pending = true;
                self.waits = 2;
                b"okay".to_vec()
            }
            b"pass" => {
                self.waits = 1;
                b"okay".to_vec()
            }
            b"pwok" if self.waits == 0 => {
                let m = ExtendedPrivKey::from_seed(&btc::seed(WORDS, "TREZOR").unwrap()).unwrap();
                let mut o = b"asci".to_vec();
                o.extend_from_slice(m.neuter().encode(XPUB).as_bytes());
                o
            }
            b"back" => {
                self.backup = (0..1500u32).map(|i| (i * 7) as u8).collect();
                self.backup_pending = true;
                self.waits = 2;
                b"okay".to_vec()
            }
            b"bkok" if self.waits == 0 && self.backup_pending => {
                let mut o = b"strx".to_vec();
                o.extend_from_slice(&(self.backup.len() as u32).to_le_bytes());
                o.extend_from_slice(&sha256(&self.backup));
                o
            }
            b"enrl" => {
                assert_eq!(int(0), self.staged.len());
                if args[4..36] != sha256(&self.staged) {
                    return b"err_Checksum".to_vec();
                }
                self.enrolled.push(core::mem::take(&mut self.staged));
                b"okay".to_vec()
            }
            b"msck" => {
                let mut o = b"int1".to_vec();
                o.extend_from_slice(&(self.enrolled.len() as u32).min(1).to_le_bytes());
                o
            }
            b"p2sh" => {
                self.p2sh = args.to_vec();
                b"ascibc1qmultisig".to_vec()
            }
            b"stok" | b"smok" | b"pwok" | b"bkok" if self.waits > 0 => {
                self.waits -= 1;
                b"okay".to_vec()
            }
            b"stok" if self.psbt_pending => {
                let mut o = b"strx".to_vec();
                o.extend_from_slice(&(self.result.len() as u32).to_le_bytes());
                o.extend_from_slice(&sha256(&self.result));
                o
            }
            b"smok" if self.msg_pending => {
                let mut o = b"smrx".to_vec();
                o.extend_from_slice(&3u32.to_le_bytes());
                o.extend_from_slice(b"bc1");
                o.extend_from_slice(&[7; 65]);
                o
            }
            b"dwld" => {
                let (at, n) = (int(0), int(4));
                let file = if int(8) == 0 {
                    &self.backup
                } else {
                    &self.result
                };
                let mut o = b"biny".to_vec();
                o.extend_from_slice(&file[at..at + n]);
                o
            }
            b"refu" => b"refu".to_vec(),
            _ => b"err_Unknown cmd".to_vec(),
        }
    }
}

impl Wallet for Device {
    fn model(&self) -> &'static crate::catalog::Model {
        crate::catalog::model("coldcard-mk3").unwrap()
    }
    fn run_for(&mut self, _: u64) -> crate::Result<()> {
        Ok(())
    }
    fn frame(&self) -> Frame<'_> {
        Frame {
            width: 0,
            height: 0,
            rgba: &[],
            generation: 0,
        }
    }
    fn input(&mut self, _: InputEvent) {}
    fn entropy(&self) -> Vec<EntropyCount> {
        Vec::new()
    }
    fn usb_take(&mut self) -> Box<[u8]> {
        core::mem::take(&mut self.out).into_boxed_slice()
    }
    fn usb_send(&mut self, data: &[u8]) {
        for r in data.chunks(REPORT) {
            if let Some((mut msg, enc)) = self.rx.push(r).unwrap() {
                if enc {
                    if let Some(v3) = self.v3.as_mut() {
                        let at = msg.len() - V3_TAG;
                        let want = v3_tag(&v3.h2d_mac, b"C2D\0", v3.rx_seq, &msg[..at]);
                        assert_eq!(msg[at..], want, "the host's v3 tag");
                        v3.rx_seq += 1;
                        msg.truncate(at);
                        v3.dec.apply_keystream(&mut msg);
                    } else {
                        self.link.as_mut().unwrap().dec.apply_keystream(&mut msg);
                    }
                }
                let mut reply = self.handle(&msg);
                if enc {
                    if let Some(v3) = self.v3.as_mut() {
                        v3.enc.apply_keystream(&mut reply);
                        let tag = v3_tag(&v3.d2h_mac, b"D2C\0", v3.tx_seq, &reply);
                        v3.tx_seq += 1;
                        reply.extend_from_slice(&tag);
                    } else {
                        self.link.as_mut().unwrap().enc.apply_keystream(&mut reply);
                    }
                }
                for f in frame(&reply, enc) {
                    self.out.extend_from_slice(&f);
                }
            }
        }
    }
}

/// Pump until an outcome comes, at most `ms` milliseconds.
fn run(s: &mut Session, d: &mut Device, ms: u32) -> Outcome {
    for _ in 0..ms {
        s.pump(d).unwrap();
        if let Some(o) = s.take() {
            return o;
        }
    }
    panic!("no outcome; log: {:#?}", s.log);
}

fn field<'a>(o: &'a Outcome, k: &str) -> &'a Value {
    crate::drive::proto::get(&o.fields, k).unwrap_or_else(|| panic!("no {k} in {o:?}"))
}

#[test]
fn framing_is_ckccs() {
    // `ping` with 70 bytes: 63 in a report flagged 63, the rest in a last
    // report (§1.2).
    let msg: Vec<u8> = b"ping".iter().copied().chain(0..66u8).collect();
    let r = frame(&msg, false);
    assert_eq!(r.len(), 2);
    assert_eq!(r[0][0], 63);
    assert_eq!(&r[0][1..5], b"ping");
    assert_eq!(r[1][0], LAST | 7);
    assert!(r[1][8..].iter().all(|&b| b == 0));
    let e = frame(b"vers", true);
    assert_eq!(e[0][0], LAST | ENCRYPTED | 4);
    // The resync report: no payload, last.
    assert_eq!(frame(&[], false)[0][0], LAST);

    let mut re = Reassembly::default();
    assert_eq!(re.push(&r[0]).unwrap(), None);
    assert_eq!(re.push(&r[1]).unwrap(), Some((msg, false)));
    assert_eq!(re.push(&e[0]).unwrap(), Some((b"vers".to_vec(), true)));
    assert!(re.push(&[5, 1, 2]).is_err());
}

#[test]
fn replies_decode() {
    assert_eq!(decode(b"okay").0, "okay");
    let (n, f) = decode(b"asci4.2.0");
    assert_eq!((n.as_str(), f[0].1.text()), ("asci", "4.2.0".into()));
    let (n, f) = decode(b"int1\x00\x04\x00\x00");
    assert_eq!((n.as_str(), f[0].1.as_int()), ("int1", Some(1024)));
    let mut strx = b"strx".to_vec();
    strx.extend_from_slice(&5u32.to_le_bytes());
    strx.extend_from_slice(&[1; 32]);
    let (n, f) = decode(&strx);
    assert_eq!(n, "strx");
    assert_eq!(f[0].1.as_int(), Some(5));
    // A truncated typed reply is shown raw rather than half-read.
    assert!(decode(b"strx\x01").0.starts_with('#'));
    assert_eq!(addr_format("p2wpkh"), Some(7));
    assert_eq!(addr_format("0x13"), Some(0x13));
    assert_eq!(device_path("m/84h/0h/0h/0/1"), "m/84'/0'/0'/0/1");
}

#[test]
fn hkdf_expand_is_rfc_5869s() {
    // RFC 5869 Appendix A.1 (SHA-256): the PRK and the 42-byte OKM.
    let prk = HmacSha256::mac(&(0..=12u8).collect::<Vec<u8>>(), &[0x0b; 22]);
    assert_eq!(
        hex(prk.as_ref()),
        "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5"
    );
    let info: Vec<u8> = (0xf0..=0xf9u8).collect();
    assert_eq!(
        hex(&hkdf_expand(prk.as_ref(), &info, 42)),
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
    );
}

#[test]
fn the_v3_link_tags_both_ways() {
    let (mut s, mut d) = (Session::new(), Device::default());
    s.queue(Op::Encrypt(3));
    let o = run(&mut s, &mut d, 10);
    assert_eq!(o.name, "mypb");
    assert!(d.v3.is_some());
    // Requests and replies cross with their tags checked at both ends (the
    // device asserts the host's), sequence numbers counting up.
    for _ in 0..2 {
        s.queue(Op::Xpub("m/84h/0h/0h".into()));
        let o = run(&mut s, &mut d, 10);
        assert_eq!(o.name, "xpub", "{:#?}", s.log);
        btc::check_xpub(WORDS, "", "m/84h/0h/0h", &field(&o, "xpub").text()).unwrap();
    }
    s.queue(Op::Mitm);
    assert_eq!(run(&mut s, &mut d, 10).name, "mitm");
    let v3 = d.v3.as_ref().unwrap();
    assert_eq!((v3.rx_seq, v3.tx_seq), (3, 3));
    // A reply whose tag does not check is refused.
    d.v3.as_mut().unwrap().d2h_mac[0] ^= 1;
    s.queue(Op::Xpub("m/84h/0h/0h".into()));
    let o = run(&mut s, &mut d, 10);
    assert_eq!(o.name, "error");
    assert!(field(&o, "text").text().contains("tag"));
}

#[test]
fn the_link_is_set_up_and_checked() {
    let (mut s, mut d) = (Session::new(), Device::default());
    s.queue(Op::Encrypt(1));
    let o = run(&mut s, &mut d, 10);
    assert_eq!(o.name, "mypb");
    assert!(s.encrypted());
    assert_eq!(field(&o, "xfp").text(), "73c5da0a");
    // Both ends agree on the key: an encrypted request is read and the
    // encrypted reply decrypts.
    s.queue(Op::Xpub("m/84h/0h/0h".into()));
    let o = run(&mut s, &mut d, 10);
    assert_eq!(o.name, "xpub");
    let x = field(&o, "xpub").text();
    btc::check_xpub(WORDS, "", "m/84h/0h/0h", &x).unwrap();
    // The device's signature over the session key checks out.
    s.queue(Op::Mitm);
    assert_eq!(run(&mut s, &mut d, 10).name, "mitm");
    // An unknown request ends in the device's error.
    s.queue(Op::Raw(b"zzzz".to_vec()));
    let o = run(&mut s, &mut d, 10);
    assert_eq!(
        (o.name.as_str(), field(&o, "text").text()),
        ("err_", "Unknown cmd".into())
    );
    assert!(
        s.history
            .iter()
            .any(|l| l.name == "ncry" && l.dir == Dir::Out)
    );
    assert!(s.idle());
}

#[test]
fn a_psbt_is_uploaded_signed_polled_and_downloaded() {
    let (mut s, mut d) = (Session::new(), Device::default());
    let psbt: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
    // Without the link, signing is refused before anything is sent.
    s.queue(Op::SignPsbt(psbt.clone(), 0));
    assert_eq!(run(&mut s, &mut d, 5).name, "error");
    s.queue(Op::Encrypt(1));
    run(&mut s, &mut d, 10);
    s.queue(Op::SignPsbt(psbt.clone(), 0));
    // Three polls a quarter second apart, then the download.
    let o = run(&mut s, &mut d, 2000);
    assert_eq!(o.name, "psbt", "{:#?}", s.log);
    let mut want = psbt.clone();
    want.push(0xaa);
    assert_eq!(field(&o, "psbt"), &Value::Bytes(want));
    let ups = d.seen.iter().filter(|x| *x == "upld").count();
    assert_eq!(ups, 3);
    assert_eq!(d.seen.iter().filter(|x| *x == "stok").count(), 4);
    assert_eq!(d.seen.iter().filter(|x| *x == "dwld").count(), 3);
}

#[test]
fn a_message_is_signed_after_polls() {
    let (mut s, mut d) = (Session::new(), Device::default());
    s.queue(Op::SignMessage(
        7,
        "m/84h/0h/0h/0/0".into(),
        b"hello".to_vec(),
    ));
    let o = run(&mut s, &mut d, 2000);
    assert_eq!(o.name, "msg");
    assert_eq!(field(&o, "address").text(), "bc1");
    assert_eq!(d.seen, ["smsg", "smok", "smok", "smok"]);
}

#[test]
fn a_passphrase_is_applied_and_its_xpub_returned() {
    let (mut s, mut d) = (Session::new(), Device::default());
    s.queue(Op::Passphrase("TREZOR".into()));
    assert_eq!(run(&mut s, &mut d, 5).name, "error", "needs the link");
    s.queue(Op::Encrypt(2));
    run(&mut s, &mut d, 10);
    s.queue(Op::Passphrase("TREZOR".into()));
    let o = run(&mut s, &mut d, 2000);
    assert_eq!(o.name, "pass");
    btc::check_xpub(WORDS, "TREZOR", "m", &field(&o, "xpub").text()).unwrap();
    assert!(
        d.seen
            .ends_with(&["pass".into(), "pwok".into(), "pwok".into()])
    );
}

#[test]
fn a_backup_is_polled_and_downloaded_from_region_0() {
    let (mut s, mut d) = (Session::new(), Device::default());
    s.queue(Op::Backup);
    assert_eq!(run(&mut s, &mut d, 5).name, "error", "needs the link");
    s.queue(Op::Encrypt(1));
    run(&mut s, &mut d, 10);
    s.queue(Op::Backup);
    let o = run(&mut s, &mut d, 2000);
    assert_eq!(o.name, "backup", "{:#?}", s.log);
    assert_eq!(field(&o, "backup"), &Value::Bytes(d.backup.clone()));
    assert_eq!(d.seen.iter().filter(|x| *x == "bkok").count(), 3);
    assert_eq!(d.seen.iter().filter(|x| *x == "dwld").count(), 2);
}

#[test]
fn a_multisig_wallet_is_enrolled_and_its_address_asked_for() {
    use crate::drive::btc::multisig::Multisig;
    let text = include_str!("../../../scenarios/coldcard-mk3/multisig.txt");
    let ms = Multisig::parse(text).unwrap();
    let (mut s, mut d) = (Session::new(), Device::default());
    s.queue(Op::Enroll(text.as_bytes().to_vec()));
    let o = run(&mut s, &mut d, 100);
    assert_eq!(o.name, "okay", "{:#?}", s.log);
    assert_eq!(d.enrolled, [text.as_bytes().to_vec()]);
    s.queue(Op::P2sh(p2sh_args(&ms, &[0, 0]).unwrap()));
    let o = run(&mut s, &mut d, 100);
    assert_eq!(o.name, "addr");
    assert_eq!(field(&o, "address").text(), "bc1qmultisig");
    // `<IBBH`: P2WSH (0x0e), 2 of 3, the 105-byte witness script, then per
    // key (in script order) 7 words: the fingerprint and m/48'/0'/0'/2'/0/0.
    let a = &d.p2sh;
    assert_eq!(&a[..8], &[0x0e, 0, 0, 0, 2, 3, 105, 0]);
    let (script, order) = ms.script(&[0, 0]).unwrap();
    assert_eq!(&a[8..113], &script[..]);
    let mut at = 113;
    for i in order {
        assert_eq!(a[at], 7);
        assert_eq!(&a[at + 1..at + 5], &ms.keys[i].xfp);
        let path: Vec<u32> = a[at + 5..at + 29]
            .chunks(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert_eq!(
            path,
            [0x8000_0030, 0x8000_0000, 0x8000_0000, 0x8000_0002, 0, 0]
        );
        at += 29;
    }
    assert_eq!(at, a.len());
}
