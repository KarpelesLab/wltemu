//! The USB bridge and the scenario host steps against a synthetic device: no
//! firmware, no emulator. The fake answers each 64-byte packet with the same
//! packet, its first byte complemented, a few milliseconds of virtual time
//! later, and reports "configured" only after 50 ms (so the bridge's
//! `PONGPONG` must wait for it). A real UDP socket on 127.0.0.1 stands in for
//! trezorlib's transport (its framing: docs/automation.md, "Bridges").

#![cfg(feature = "cli")]

use std::net::UdpSocket;
use std::time::Duration;

use wltemu::bridge::{self, Bridge};
use wltemu::catalog::{self, Model};
use wltemu::drive::script::{self, Host, MemoryHost};
use wltemu::drive::{Attachment, Driver, ms};
use wltemu::wallet::{EntropyCount, Frame, InputEvent, Wallet};

#[derive(Debug)]
struct Echo {
    model: &'static Model,
    t: u64,
    rgba: Vec<u8>,
    /// Packets received, with the instant they may be answered.
    pending: Vec<(u64, Vec<u8>)>,
    out: Vec<u8>,
}

impl Echo {
    fn new() -> Echo {
        Echo {
            model: catalog::model("trezor-t1b1").unwrap(),
            t: 0,
            rgba: vec![0; 8 * 8 * 4],
            pending: Vec::new(),
            out: Vec::new(),
        }
    }
}

impl Wallet for Echo {
    fn model(&self) -> &'static Model {
        self.model
    }
    fn run_for(&mut self, ns: u64) -> wltemu::Result<()> {
        self.t += ns;
        let t = self.t;
        let (due, later): (Vec<_>, Vec<_>) = self.pending.drain(..).partition(|p| p.0 <= t);
        self.pending = later;
        for (_, mut p) in due {
            p[0] = !p[0];
            self.out.extend_from_slice(&p);
        }
        Ok(())
    }
    fn frame(&self) -> Frame<'_> {
        Frame {
            width: 8,
            height: 8,
            rgba: &self.rgba,
            generation: 0,
        }
    }
    fn input(&mut self, _: InputEvent) {}
    fn entropy(&self) -> Vec<EntropyCount> {
        vec![EntropyCount::default()]
    }
    fn usb_take(&mut self) -> Box<[u8]> {
        std::mem::take(&mut self.out).into_boxed_slice()
    }
    fn usb_send(&mut self, data: &[u8]) {
        self.pending.push((self.t + 3_000_000, data.to_vec()));
    }
    fn usb_ready(&self) -> bool {
        self.t >= 50_000_000
    }
}

fn client(to: &str) -> UdpSocket {
    let c = UdpSocket::bind("127.0.0.1:0").unwrap();
    c.connect(to.trim_start_matches("udp:")).unwrap();
    c.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    c
}

/// Run the wallet, pumping the bridge, until `got` returns something.
fn pump_until<T>(
    w: &mut Echo,
    b: &mut dyn Bridge,
    mut got: impl FnMut() -> Option<T>,
) -> Option<T> {
    for _ in 0..500 {
        w.run_for(1_000_000).unwrap();
        b.pump(w).unwrap();
        if let Some(v) = got() {
            return Some(v);
        }
    }
    None
}

#[test]
fn udp_bridge_answers_pings_once_configured_and_moves_packets() {
    let mut b = bridge::open("udp:0").unwrap();
    let addr = b.endpoint().unwrap();
    assert!(addr.starts_with("udp:127.0.0.1:"), "{addr}");
    let c = client(&addr);
    let mut w = Echo::new();
    let mut buf = [0u8; 128];

    // Not configured yet: a ping goes unanswered. Loopback delivery is not
    // synchronous (macOS often has not queued the datagram yet), so let the
    // client's read timeout pass before pumping; otherwise the bridge reads
    // this ping only after the device is ready and answers it late.
    c.send(b"PINGPING").unwrap();
    assert!(c.recv(&mut buf).is_err());
    b.pump(&mut w).unwrap();
    assert!(
        c.recv(&mut buf).is_err(),
        "answered before the device was ready"
    );

    // Configured at 50 ms: the next ping is answered.
    for _ in 0..60 {
        w.run_for(1_000_000).unwrap();
    }
    c.send(b"PINGPING").unwrap();
    let n = pump_until(&mut w, b.as_mut(), || c.recv(&mut buf).ok()).expect("PONGPONG");
    assert_eq!(&buf[..n], b"PONGPONG");

    // Two packets in, two packets out, in order, 64 bytes each.
    let mut p1 = [0u8; 64];
    p1[..3].copy_from_slice(b"?##");
    let mut p2 = [7u8; 64];
    p2[0] = b'?';
    c.send(&p1).unwrap();
    c.send(&p2).unwrap();
    let mut got = Vec::new();
    pump_until(&mut w, b.as_mut(), || {
        while let Ok(n) = c.recv(&mut buf) {
            got.push(buf[..n].to_vec());
        }
        (got.len() >= 2).then_some(())
    })
    .expect("two answers");
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].len(), 64);
    assert_eq!(got[0][0], !b'?');
    assert_eq!(&got[0][1..3], b"##");
    assert_eq!(got[1][1..], p2[1..]);
    assert!(
        b.describe().contains("2 packets to the device"),
        "{}",
        b.describe()
    );
}

#[test]
fn the_driver_pumps_attachments_as_virtual_time_passes() {
    let b = bridge::open("udp:0").unwrap();
    let addr = b.endpoint().unwrap();
    let c = client(&addr);
    let mut d = Driver::new(Box::new(Echo::new()));
    d.attach(b);
    d.run(ms(60)).unwrap();
    c.send(b"PINGPING").unwrap();
    let mut buf = [0u8; 16];
    let mut n = None;
    for _ in 0..200 {
        d.run(ms(1)).unwrap();
        if let Ok(k) = c.recv(&mut buf) {
            n = Some(k);
            break;
        }
    }
    assert_eq!(&buf[..n.expect("PONGPONG through the driver")], b"PONGPONG");
    assert_eq!(d.attachments().len(), 1);
}

/// A front end with host processes: here a scripted fake, so the test does
/// not depend on a shell. `echo <text>` exits 0 printing it; `cat` echoes
/// what it is sent and exits on "eof"; `false` exits 1.
#[derive(Default)]
struct FakeHost {
    mem: MemoryHost,
    procs: Vec<(String, String, String, Option<i32>)>, // name, cmd, output, exit
    bridges: u32,
}

impl Host for FakeHost {
    fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.mem.save(name, bytes)
    }
    fn log(&mut self, line: &str) {
        self.mem.log(line);
    }
    fn start(&mut self, name: &str, cmd: &str, env: &[(String, String)]) -> Result<(), String> {
        let var = |k: &str| {
            env.iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let (out, code) = match cmd.split_once(' ').unwrap_or((cmd, "")) {
            ("echo", rest) => (format!("{}\n", rest.replace("$WHO", &var("WHO"))), Some(0)),
            ("cat", _) => (String::new(), None),
            _ => (String::new(), Some(1)),
        };
        self.procs.retain(|p| p.0 != name);
        self.procs.push((name.into(), cmd.into(), out, code));
        Ok(())
    }
    fn exited(&mut self, name: &str) -> Result<Option<i32>, String> {
        let p = self
            .procs
            .iter()
            .find(|p| p.0 == name)
            .ok_or("no such process")?;
        Ok(p.3)
    }
    fn output(&mut self, name: &str) -> Result<String, String> {
        let p = self
            .procs
            .iter()
            .find(|p| p.0 == name)
            .ok_or("no such process")?;
        Ok(p.2.clone())
    }
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        let p = self
            .procs
            .iter_mut()
            .find(|p| p.0 == name)
            .ok_or("no such process")?;
        if p.3.is_some() {
            return Err("broken pipe".into());
        }
        p.2.push_str(text);
        if p.2.contains("eof") {
            p.3 = Some(0);
        }
        Ok(())
    }
    fn kill(&mut self, name: &str) -> Result<(), String> {
        let p = self
            .procs
            .iter_mut()
            .find(|p| p.0 == name)
            .ok_or("no such process")?;
        p.3.get_or_insert(-9);
        Ok(())
    }
    fn bridge(&mut self, spec: &str) -> Result<Box<dyn Attachment>, String> {
        self.bridges += 1;
        bridge::open(spec)
    }
}

#[test]
fn scenarios_drive_host_commands_variables_loops_and_bridges() {
    let s = script::parse(
        "bridge udp:0\n\
         env WHO world\n\
         host run @hi echo hello $WHO\n\
         expect host @hi output ~ \"hello world\"\n\
         capture GREETING host @hi output\n\
         host start @cat cat\n\
         repeat 5\n\
           break if host @cat output ~ \"two\"\n\
           host send @cat one two\n\
         end\n\
         host type @cat eof\n\
         host wait @cat within 1s\n\
         expect host @cat exit\n\
         expect host @cat output ~ \"$GREETING\"\n",
    );
    // `$GREETING` is "hello world", which `cat` never printed: that last
    // line must fail, and say why.
    let s = s.unwrap();
    let mut d = Driver::new(Box::new(Echo::new()));
    let mut host = FakeHost::default();
    let o = script::run(&s, &mut d, &mut host);
    let f = o.failure().expect("the last expect fails");
    assert_eq!(f.line, 14, "{o:?}");
    assert!(f.error.as_ref().unwrap().contains("hello world"), "{f:?}");
    assert_eq!(host.bridges, 1);
    assert_eq!(d.attachments().len(), 1);
    let cat = host.procs.iter().find(|p| p.0 == "cat").unwrap();
    assert_eq!(cat.2, "one two\neof", "the loop sent once, then broke");

    // `host run` fails on a non-zero exit; a bad repeat block is a parse error.
    let s = script::parse("host run false\n").unwrap();
    let o = script::run(&s, &mut d, &mut FakeHost::default());
    assert!(
        o.failure()
            .unwrap()
            .error
            .as_ref()
            .unwrap()
            .contains("exited with 1")
    );
    assert!(script::parse("repeat 3\nrun 1ms\n").is_err());
    assert!(script::parse("end\n").is_err());
    assert!(script::parse("break if screen lit\n").is_err());
}

#[test]
fn n_is_the_innermost_loops_pass() {
    // Inner passes 1..3 twice, then the outer loop's pass is `$N` again;
    // a `break` restores it too.
    let s = script::parse(
        "bridge udp:0\n\
         host run @x echo 123123 12\n\
         env L \"\"\n\
         env O \"\"\n\
         repeat 2\n\
           repeat 3\n\
             env L \"$L$N\"\n\
           end\n\
           repeat 5\n\
             break if host @x exited\n\
           end\n\
           env O \"$O$N\"\n\
         end\n\
         expect host @x output ~ \"$L $O\"\n",
    )
    .unwrap();
    let mut d = Driver::new(Box::new(Echo::new()));
    let mut host = FakeHost::default();
    let o = script::run(&s, &mut d, &mut host);
    assert!(o.passed(), "{o:?}");
}

#[test]
fn shell_commands_are_kept_verbatim_and_includes_splice() {
    let s = script::parse("host start @p script -qfec \"a $B\" /dev/null  # note\n").unwrap();
    assert_eq!(
        s.steps[0].command,
        script::Command::HostStart("p".into(), "script -qfec \"a $B\" /dev/null".into())
    );
    let s = script::parse_with("model x\ninclude part.wlt\nrun 1ms\n", &mut |f| {
        assert_eq!(f, "part.wlt");
        Ok("image fw:1\nrun 2ms\npress left\n".into())
    })
    .unwrap();
    assert_eq!(s.image.as_deref(), Some("fw:1"));
    assert_eq!(s.steps.len(), 3);
    assert_eq!(s.steps[0].line, 2);
    assert!(
        s.steps[1].source.starts_with("part.wlt:3:"),
        "{:?}",
        s.steps[1]
    );
    assert!(script::parse("include x.wlt\n").is_err());

    // The other new lines parse.
    let s = script::parse(
        "bootloader auto\n\
         swipe 120 200 120 40\n\
         swipe 1 2 3 4 500ms\n\
         settle 300ms within 5s\n\
         capture W region 24 31 80 20 nospace\n\
         append W screen line 2\n",
    )
    .unwrap();
    assert_eq!(s.bootloader.as_deref(), Some("auto"));
    assert_eq!(
        s.steps[0].command,
        script::Command::Swipe(120, 200, 120, 40, ms(300))
    );
    assert_eq!(
        s.steps[2].command,
        script::Command::Settle(ms(300), ms(5000))
    );
    assert!(matches!(
        &s.steps[3].command,
        script::Command::Capture {
            append: false,
            from: script::Source::Screen(Some(_), None, script::TextMode::NoSpace),
            ..
        }
    ));
    assert!(matches!(
        &s.steps[4].command,
        script::Command::Capture {
            append: true,
            from: script::Source::Screen(None, Some(2), script::TextMode::Plain),
            ..
        }
    ));
}
