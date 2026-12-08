//! The automation layer against a synthetic wallet: no firmware, no
//! emulator, only the public `Wallet` trait, so CI exercises the driver, the
//! scenario runner, the glyph matcher and the reports on every commit.
//!
//! The fake is a two-button wallet (the Trezor Model One's `left`/`right`)
//! with a touch-panel twin: it shows a counter that `right` increments and
//! `left` decrements, drawn in a 3x5 font made up for this test.

use wltemu::catalog::{self, Model};
use wltemu::drive::glyph::{Bitmap, Font};
use wltemu::drive::report::{self, VersionRun};
use wltemu::drive::script::{self, MemoryHost};
use wltemu::drive::{Driver, Predicate, ms, png};
use wltemu::wallet::{EntropyCount, Frame, InputEvent, Wallet};

const W: usize = 64;
const H: usize = 32;

fn digit(d: u8) -> [&'static str; 5] {
    [
        ["###", "#.#", "#.#", "#.#", "###"],
        [".#.", "##.", ".#.", ".#.", "###"],
        ["###", "..#", "###", "#..", "###"],
        ["###", "..#", ".##", "..#", "###"],
        ["#.#", "#.#", "###", "..#", "..#"],
        ["###", "#..", "###", "..#", "###"],
        ["###", "#..", "###", "#.#", "###"],
        ["###", "..#", ".#.", ".#.", ".#."],
        ["###", "#.#", "###", "#.#", "###"],
        ["###", "#.#", "###", "..#", "###"],
    ][usize::from(d)]
}

#[derive(Debug)]
struct Counter {
    model: &'static Model,
    n: u32,
    t: u64,
    ready_at: u64,
    rgba: Vec<u8>,
    generation: u64,
    usb: Vec<u8>,
    draws: u64,
}

impl Counter {
    fn new(model: &str, ready_at: u64) -> Counter {
        let mut c = Counter {
            model: catalog::model(model).unwrap(),
            n: 0,
            t: 0,
            ready_at,
            rgba: vec![0; W * H * 4],
            generation: 0,
            usb: Vec::new(),
            draws: 0,
        };
        c.draw();
        c
    }

    fn draw(&mut self) {
        self.rgba = vec![0; W * H * 4];
        for p in self.rgba.chunks_mut(4) {
            p[3] = 255;
        }
        if self.t >= self.ready_at {
            for (k, ch) in self.n.to_string().bytes().enumerate() {
                for (dy, row) in digit(ch - b'0').iter().enumerate() {
                    for (dx, b) in row.bytes().enumerate() {
                        if b == b'#' {
                            let i = ((10 + dy) * W + 4 + k * 4 + dx) * 4;
                            self.rgba[i..i + 3].copy_from_slice(&[255, 255, 255]);
                        }
                    }
                }
            }
        }
        self.generation += 1;
    }
}

impl Wallet for Counter {
    fn model(&self) -> &'static Model {
        self.model
    }
    fn run_for(&mut self, ns: u64) -> wltemu::Result<()> {
        let was = self.t >= self.ready_at;
        self.t += ns;
        if was != (self.t >= self.ready_at) {
            self.draw();
        }
        Ok(())
    }
    fn frame(&self) -> Frame<'_> {
        Frame {
            width: W as u16,
            height: H as u16,
            rgba: &self.rgba,
            generation: self.generation,
        }
    }
    fn input(&mut self, ev: InputEvent) {
        let up = match ev {
            InputEvent::Button {
                index: 1,
                down: true,
            } => true,
            InputEvent::Button {
                index: 0,
                down: true,
            } => false,
            InputEvent::Touch { x, down: true, .. } => x >= W as u16 / 2,
            _ => return,
        };
        self.n = if up {
            self.n + 1
        } else {
            self.n.saturating_sub(1)
        };
        self.draws += 4;
        self.usb.push(self.n as u8);
        self.draw();
    }
    fn entropy(&self) -> Vec<EntropyCount> {
        self.model
            .entropy_sources()
            .map(|_| EntropyCount {
                draws: self.draws / 4,
                delivered: self.draws,
                internal: 0,
            })
            .collect()
    }
    fn usb_take(&mut self) -> Box<[u8]> {
        std::mem::take(&mut self.usb).into_boxed_slice()
    }
    fn usb_send(&mut self, _: &[u8]) {}
}

/// Learn the digits from the wallet's own renders, the way a person would
/// with `wltemu glyphs learn`: drive it to show each number, label it.
fn learn_digits() -> Font {
    let mut d = Driver::new(Box::new(Counter::new("trezor-t1b1", 0)));
    let mut font = Font {
        name: "counter".into(),
        ..Font::default()
    };
    for n in 0..=10 {
        let f = d.frame();
        let bm = Bitmap::from_rgba(usize::from(f.width), usize::from(f.height), f.rgba);
        font.learn(&bm, None, &[&n.to_string()], false).unwrap();
        d.press("right").unwrap();
    }
    assert_eq!(font.glyphs.len(), 10);
    font
}

#[test]
fn a_scenario_drives_the_fake_and_reads_its_screen() {
    let font = learn_digits();
    let text = r#"
        model trezor-t1b1
        wait screen ~ "0" within 2s     # it boots after 300 ms
        mark entropy
        press right
        press right
        expect screen ~ "2"
        hold left
        run 50ms
        release left
        expect screen ~ "1"
        expect screen changed
        usb expect 010201
        expect entropy 0 delivered >= 12
        png one.png
        show
    "#;
    let s = script::parse(text).unwrap();
    let mut d = Driver::new(Box::new(Counter::new("trezor-t1b1", ms(300))));
    d.set_font(Some(font));
    let mut host = MemoryHost::default();
    let o = script::run(&s, &mut d, &mut host);
    assert!(o.passed(), "{:#?}", o.steps);
    assert_eq!(host.files.len(), 1);
    let pic = png::decode(&host.files[0].1).unwrap();
    assert_eq!((pic.width, pic.height), (W as u32, H as u32));
    assert_eq!(pic.rgba, d.frame().rgba);
    assert!(host.log[0].contains("text \"1\""), "{:?}", host.log);
}

#[test]
fn failures_carry_the_line_and_the_screen() {
    let s = script::parse("wait screen ~ \"7\" within 1s\npress right\n").unwrap();
    let mut d = Driver::new(Box::new(Counter::new("trezor-t1b1", 0)));
    d.set_font(Some(learn_digits()));
    let o = script::run(&s, &mut d, &mut MemoryHost::default());
    let f = o.failure().unwrap();
    assert_eq!(f.line, 1);
    let e = f.error.as_deref().unwrap();
    assert!(
        e.contains("timed out after 1000 ms") && e.contains("text \"0\""),
        "{e}"
    );
    assert_eq!(o.steps.len(), 1, "stops at the first failure");
}

/// The `engine` header: `interp` or `jit`, one value; an included file's
/// applies where the including one names none; the front end's choice wins
/// over it ([`wltemu::drive::runner::engine_for`]).
#[test]
fn the_engine_header() {
    use wltemu::drive::runner::engine_for;
    use wltemu::wallet::Engine;
    let s = script::parse("engine jit\nrun 1ms\n").unwrap();
    assert_eq!(s.engine, Some(Engine::Jit));
    assert_eq!(engine_for(None, &s), Engine::Jit);
    assert_eq!(engine_for(Some(Engine::Interp), &s), Engine::Interp);
    let none = script::parse("run 1ms\n").unwrap();
    assert_eq!(none.engine, None);
    assert_eq!(engine_for(None, &none), Engine::Interp);
    for bad in ["engine warp\n", "engine\n", "engine jit interp\n"] {
        let e = script::parse(bad).unwrap_err();
        assert_eq!(e[0].msg, "engine interp | jit", "{bad}");
    }
    let mut read = |_: &str| Ok(String::from("engine jit\nrun 1ms\n"));
    let inc = script::parse_with("include a.wlt\n", &mut read).unwrap();
    assert_eq!(inc.engine, Some(Engine::Jit));
    let own = script::parse_with("engine interp\ninclude a.wlt\n", &mut read).unwrap();
    assert_eq!(own.engine, Some(Engine::Interp));
}

#[test]
fn touch_and_hashes() {
    let mut d = Driver::new(Box::new(Counter::new("trezor-t2t1", 0)));
    let zero = d.frame_hash();
    d.touch(60, 10).unwrap();
    d.expect(&Predicate::Changed).unwrap();
    assert_ne!(d.frame_hash(), zero);
    d.touch(2, 10).unwrap();
    d.expect(&Predicate::Hash(zero)).unwrap();
    // Buttons are refused on a touch-only model.
    assert!(d.press("left").is_err());
}

#[test]
fn matrix_reports() {
    let font = learn_digits();
    let s = script::parse("press right\nexpect screen ~ \"1\"\n").unwrap();
    let runs: Vec<VersionRun> = [("1.0.0", 0u64), ("1.1.0", ms(10_000))]
        .iter()
        .map(|&(v, ready)| {
            let mut d = Driver::new(Box::new(Counter::new("trezor-t1b1", ready)));
            d.set_font(Some(font.clone()));
            let o = script::run(&s, &mut d, &mut MemoryHost::default());
            let f = d.frame();
            VersionRun {
                version: v.into(),
                sha256: String::new(),
                verified: false,
                outcome: Ok(o),
                wall_ms: 1,
                screen: Some((u32::from(f.width), u32::from(f.height), f.rgba.to_vec())),
                engine: None,
            }
        })
        .collect();
    assert!(runs[0].passed());
    assert!(
        !runs[1].passed(),
        "1.1.0 has not booted when the key is pressed"
    );
    let j = report::json("trezor-t1b1", "t.wlt", &runs);
    assert!(j.contains("\"passed\":1,\"failed\":1"), "{j}");
    let x = report::junit("trezor-t1b1", "t.wlt", &runs);
    assert!(x.contains("<failure message=\"line 2: "), "{x}");
    let (w, h, px) = report::contact_sheet(&runs, 2);
    let p = png::decode(&png::encode(w, h, &px)).unwrap();
    assert_eq!(p.rgba, px);
}

/// What an observer and a watch see of a run: the web UI's live view.
#[derive(Debug, Default)]
struct Seen {
    events: Vec<String>,
    stop_after: Option<usize>,
}

impl script::Observer for Seen {
    fn step_started(&mut self, index: usize, step: &script::Step, _at_ns: u64) {
        self.events.push(format!("start {index} {}", step.line));
    }
    fn step_finished(&mut self, index: usize, r: &script::StepResult) {
        self.events.push(format!(
            "end {index} {}",
            if r.error.is_none() { "ok" } else { "FAIL" }
        ));
    }
    fn variable(&mut self, name: &str, value: &str) {
        self.events.push(format!("var {name}={value}"));
    }
    fn stop_requested(&mut self) -> bool {
        self.stop_after
            .is_some_and(|n| self.events.iter().filter(|e| e.starts_with("end")).count() >= n)
    }
}

#[derive(Debug)]
struct Ticks(std::sync::Arc<std::sync::Mutex<Vec<(u64, u64)>>>, u64);

impl wltemu::drive::Watch for Ticks {
    fn tick(&mut self, w: &dyn Wallet, now_ns: u64) -> Result<(), String> {
        self.0.lock().unwrap().push((now_ns, w.frame().generation));
        if now_ns >= self.1 {
            Err("enough".into())
        } else {
            Ok(())
        }
    }
}

#[test]
fn a_run_can_be_observed_step_by_step_and_stopped() {
    let font = learn_digits();
    let s = script::parse(
        "repeat 2\n  press right\nend\ncapture N screen\nenv X \"n=$N\"\nrun 1s\npress right\n",
    )
    .unwrap();
    let ticks = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut d = Driver::new(Box::new(Counter::new("trezor-t1b1", 0)));
    d.set_font(Some(font.clone()));
    d.set_watch(Some(Box::new(Ticks(ticks.clone(), ms(5000)))));
    let mut seen = Seen::default();
    let o = script::run_observed(&s, &mut d, &mut MemoryHost::default(), &mut seen);
    assert!(o.passed(), "{:#?}", o.steps);
    // Every pass of the loop is seen, though the outcome folds them.
    assert_eq!(
        seen.events[..8],
        [
            "start 0 1",
            "end 0 ok",
            "start 1 2",
            "end 1 ok",
            "start 2 3",
            "end 2 ok",
            "start 1 2",
            "end 1 ok"
        ]
    );
    assert!(
        seen.events.contains(&"var N=2".to_string()),
        "{:?}",
        seen.events
    );
    assert!(
        seen.events.contains(&"var X=n=2".to_string()),
        "{:?}",
        seen.events
    );
    assert_eq!(o.steps.len(), 8);
    // The watch saw time pass in 10 ms slices, the screen change with it.
    let t = ticks.lock().unwrap().clone();
    assert!(t.windows(2).all(|w| w[1].0 - w[0].0 <= ms(10)), "{t:?}");
    assert!(t.last().unwrap().1 > t[0].1);

    // Stopped between steps by the observer ...
    let mut d = Driver::new(Box::new(Counter::new("trezor-t1b1", 0)));
    d.set_font(Some(font.clone()));
    let mut seen = Seen {
        stop_after: Some(2),
        ..Seen::default()
    };
    let o = script::run_observed(&s, &mut d, &mut MemoryHost::default(), &mut seen);
    let f = o.failure().unwrap();
    assert_eq!(f.line, 3);
    assert!(f.error.as_deref().unwrap().starts_with("stopped"), "{f:?}");

    // ... and inside one by the watch.
    let mut d = Driver::new(Box::new(Counter::new("trezor-t1b1", 0)));
    d.set_font(Some(font));
    d.set_watch(Some(Box::new(Ticks(ticks.clone(), ms(700)))));
    let o = script::run(&s, &mut d, &mut MemoryHost::default());
    let f = o.failure().unwrap();
    assert_eq!(f.source, "run 1s");
    assert_eq!(f.error.as_deref(), Some("stopped: enough"));
    assert_eq!(d.now_ns(), ms(700));
}

/// Run states (`state` header, `state save`, `checkpoint`): a run resumed
/// from a state is the run that went straight through, on a synthetic Model
/// One (no firmware) and, given `WLTEMU_T1_FW`, on the published one.
#[cfg(feature = "trezor")]
mod run_states {
    use wltemu::drive::Driver;
    use wltemu::drive::script::{self, MemoryHost, Outcome, Scenario};
    use wltemu::wallet::open;

    /// tests/save_state.rs's synthetic `TRZF` image (direct boot), with
    /// `tag` in its version so two images differ.
    fn trzf(tag: u8) -> Vec<u8> {
        let mut code = vec![0u8; 0x104];
        code[0..4].copy_from_slice(&0x2002_0000u32.to_le_bytes());
        code[4..8].copy_from_slice(&0x0801_0501u32.to_le_bytes());
        code[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
        let mut h = vec![0u8; 1024];
        h[..4].copy_from_slice(b"TRZF");
        h[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
        h[16..20].copy_from_slice(&[1, 99, tag, 0]);
        h[24..28].copy_from_slice(b"T1B1");
        h.extend_from_slice(&code);
        h
    }

    type StepRow = (usize, String, u64, Option<String>);

    fn steps(o: &Outcome) -> Vec<StepRow> {
        o.steps
            .iter()
            .map(|s| (s.line, s.source.clone(), s.at_ns, s.error.clone()))
            .collect()
    }

    /// Everything a run leaves that must not depend on how it got there.
    fn same(a: &(Outcome, Driver), b: &(Outcome, Driver), what: &str) {
        assert_eq!(steps(&a.0), steps(&b.0), "{what}: steps");
        assert_eq!(a.0.log, b.0.log, "{what}: log");
        assert_eq!(a.0.virtual_ns, b.0.virtual_ns, "{what}: virtual time");
        assert_eq!(a.0.final_hash, b.0.final_hash, "{what}: final screen");
        assert_eq!(a.1.wallet().diag(), b.1.wallet().diag(), "{what}: diag");
        assert_eq!(
            a.1.save_state().unwrap(),
            b.1.save_state().unwrap(),
            "{what}: the whole state"
        );
    }

    const PREFIX: &str = "run 10ms\npress left\nenv A one\nkeytime 50ms 70ms\nrun 3ms\n";
    const SUFFIX: &str = "press right\nrun 25ms\n";

    fn run(img: &[u8], s: &Scenario, host: &mut MemoryHost) -> (Outcome, Driver) {
        let mut d = Driver::new(open("trezor-t1b1", img).unwrap());
        let o = script::run(s, &mut d, host);
        (o, d)
    }

    fn resumed(host: &MemoryHost, from: usize) -> bool {
        host.log[from..]
            .iter()
            .any(|l| l.contains("resumed from the prefix"))
    }

    #[test]
    fn a_checkpoint_resumes_bit_identically() {
        let img = trzf(0);
        let s = script::parse(&format!("{PREFIX}checkpoint p\n{SUFFIX}")).unwrap();
        // Without a prefix cache, a checkpoint does nothing.
        let straight = run(&img, &s, &mut MemoryHost::default());
        assert!(straight.0.passed(), "{:#?}", straight.0.steps);

        let mut host = MemoryHost {
            prefixes: Some(Vec::new()),
            ..MemoryHost::default()
        };
        let first = run(&img, &s, &mut host);
        same(&straight, &first, "the run that kept the prefix");
        assert_eq!(host.prefixes.as_ref().unwrap().len(), 1, "{:?}", host.log);
        assert!(!resumed(&host, 0));
        let again = run(&img, &s, &mut host);
        assert!(resumed(&host, 0), "{:?}", host.log);
        same(&straight, &again, "the resumed run");

        // Another scenario with the same prefix resumes from it too ...
        let other = script::parse(&format!(
            "# another scenario\n{PREFIX}checkpoint p\nrun 5ms\npress right\n"
        ))
        .unwrap();
        let mut log = host.log.len();
        let o = run(&img, &other, &mut host);
        assert!(resumed(&host, log), "{:?}", host.log);
        let full = run(&img, &other, &mut MemoryHost::default());
        same(&full, &o, "a scenario sharing the prefix");

        // ... and one whose prefix differs does not, nor another image.
        let changed = script::parse(&format!("{PREFIX}run 1ms\ncheckpoint p\n{SUFFIX}")).unwrap();
        log = host.log.len();
        run(&img, &changed, &mut host);
        assert!(!resumed(&host, log));
        log = host.log.len();
        run(&trzf(1), &s, &mut host);
        assert!(!resumed(&host, log));
        assert_eq!(host.prefixes.as_ref().unwrap().len(), 3);
    }

    /// The engine is not part of a prefix state's identity: a `checkpoint`
    /// kept by a run on one engine resumes a run on the other, and either
    /// way the run is the one that went straight through on the
    /// interpreter. The engine each run asked for comes from
    /// [`runner::engine_for`]: the front end's choice over the scenario's
    /// `engine` header.
    #[test]
    fn a_checkpoint_kept_on_one_engine_resumes_on_the_other() {
        use wltemu::drive::runner;
        use wltemu::wallet::Engine;
        let img = trzf(0);
        // The header asks for the JIT; the front end may say otherwise.
        let s = script::parse(&format!("engine jit\n{PREFIX}checkpoint p\n{SUFFIX}")).unwrap();
        assert_eq!(s.engine, Some(Engine::Jit));
        let on = |chosen: Option<Engine>, host: &mut MemoryHost| {
            let engine = runner::engine_for(chosen, &s);
            let (mut d, used) =
                runner::open_driver(&s, "trezor-t1b1", &img, None, None, None, engine, host)
                    .unwrap();
            assert_eq!(used.asked, engine);
            let jit = cfg!(feature = "jit") && Engine::Jit.native();
            assert_eq!(
                used.running,
                if engine == Engine::Jit && !jit {
                    Engine::Interp
                } else {
                    engine
                }
            );
            assert_eq!(used.why.is_some(), used.running != used.asked);
            let o = script::run(&s, &mut d, host);
            ((o, d), used)
        };
        // Everything but the JIT's own statistics in `diag`.
        let same_run = |a: &(Outcome, Driver), b: &(Outcome, Driver), what: &str| {
            let diag = |d: &Driver| {
                let d = d.wallet().diag();
                d.find(" jit=").map_or(d.clone(), |i| d[..i].into())
            };
            assert_eq!(steps(&a.0), steps(&b.0), "{what}: steps");
            assert_eq!(a.0.log, b.0.log, "{what}: log");
            assert_eq!(a.0.virtual_ns, b.0.virtual_ns, "{what}: virtual time");
            assert_eq!(a.0.final_hash, b.0.final_hash, "{what}: final screen");
            assert_eq!(diag(&a.1), diag(&b.1), "{what}: diag");
            assert_eq!(
                a.1.save_state().unwrap(),
                b.1.save_state().unwrap(),
                "{what}: the whole state"
            );
        };
        let (straight, _) = on(Some(Engine::Interp), &mut MemoryHost::default());
        assert!(straight.0.passed(), "{:#?}", straight.0.steps);
        for (keep, resume) in [(None, Some(Engine::Interp)), (Some(Engine::Interp), None)] {
            let mut host = MemoryHost {
                prefixes: Some(Vec::new()),
                ..MemoryHost::default()
            };
            let (first, _) = on(keep, &mut host);
            assert!(!resumed(&host, 0));
            assert_eq!(host.prefixes.as_ref().unwrap().len(), 1);
            same_run(&straight, &first, "the run that kept the prefix");
            let log = host.log.len();
            let (again, _) = on(resume, &mut host);
            assert!(resumed(&host, log), "{:?}", host.log);
            same_run(&straight, &again, "the run resumed on the other engine");
        }
    }

    #[test]
    fn a_state_file_starts_a_scenario_where_another_saved_it() {
        let img = trzf(0);
        let s = script::parse(&format!("{PREFIX}state save p.wltstate\n")).unwrap();
        let mut host = MemoryHost::default();
        let (o, _) = run(&img, &s, &mut host);
        assert!(o.passed(), "{:#?}", o.steps);
        let (name, bytes) = host.files.last().unwrap().clone();
        assert_eq!(name, "p.wltstate");

        // The scenario from the state ends where the whole one does; the
        // variables and the key timing came along.
        let straight = run(
            &img,
            &script::parse(&format!("{PREFIX}{SUFFIX}fail \"$A\"\n")).unwrap(),
            &mut MemoryHost::default(),
        );
        let from = script::parse(&format!("state p.wltstate\n{SUFFIX}fail \"$A\"\n")).unwrap();
        let mut host = MemoryHost {
            inputs: vec![(name.clone(), bytes.clone())],
            ..MemoryHost::default()
        };
        let resumed = run(&img, &from, &mut host);
        assert_eq!(
            resumed.0.failure().unwrap().error.as_deref(),
            straight.0.failure().unwrap().error.as_deref()
        );
        assert_eq!(resumed.0.virtual_ns, straight.0.virtual_ns);
        assert_eq!(resumed.0.final_hash, straight.0.final_hash);
        assert_eq!(
            resumed.1.save_state().unwrap(),
            straight.1.save_state().unwrap()
        );

        // A state of another image is refused, saying so, before any step.
        let mut host = MemoryHost {
            inputs: vec![(name, bytes)],
            ..MemoryHost::default()
        };
        let (o, _) = run(&trzf(1), &from, &mut host);
        assert_eq!(o.steps.len(), 1);
        let e = o.failure().unwrap().error.clone().unwrap();
        assert!(
            e.contains("state p.wltstate") && e.contains("another firmware image"),
            "{e}"
        );
        // `checkpoint` may not sit inside a loop.
        let e = script::parse("repeat 2\ncheckpoint x\nend\n").unwrap_err();
        assert!(e[0].msg.contains("inside `repeat`"), "{e:?}");
    }

    /// The browser's host (a bundle of texts, prefix states fetched from
    /// IndexedDB before the run): `prefix_keys` names the states a run
    /// looks up, a run keeps its state under that name, the next run given
    /// it resumes bit-identically; a `state` header reads the file the user
    /// picked, and the keys fold that state in.
    #[test]
    fn the_browser_host_keeps_and_finds_prefix_states_by_name() {
        use std::sync::{Arc, Mutex};
        use wltemu::drive::library::{Bundle, BundleHost, Prefixes};
        type Kept = Arc<Mutex<Vec<(String, Vec<u8>)>>>;
        let img = trzf(0);
        let text = format!("model trezor-t1b1\n{PREFIX}checkpoint p\n{SUFFIX}");
        let mut b = Bundle::new();
        b.insert("e/x.wlt", &text);
        b.insert(
            "e/from.wlt",
            &format!("state mid.wltstate\nrun 2ms\ncheckpoint q\n{SUFFIX}"),
        );
        let kept: Kept = Arc::default();
        let logged: Arc<Mutex<Vec<String>>> = Arc::default();
        let host = |path: &str, found: Vec<(String, Vec<u8>)>| {
            let k = kept.clone();
            let l = logged.clone();
            let mut h = BundleHost::new(
                b.clone(),
                path,
                Box::new(|_, _| {}),
                Box::new(move |line| l.lock().unwrap().push(line.into())),
                None,
            );
            h.set_prefixes(Prefixes {
                salt: "build-salt-0123456789".into(),
                found,
                keep: Box::new(move |n, bytes| k.lock().unwrap().push((n.into(), bytes.into()))),
            });
            h
        };
        let s = b.load("e/x.wlt").unwrap();
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        let names = script::prefix_keys(&s, &mut d, &mut host("e/x.wlt", Vec::new())).unwrap();
        assert_eq!(names.len(), 1);
        let name = script::prefix_name("build-salt-0123456789", &names[0]);
        assert!(name.starts_with("build-salt-01234-"), "{name}");

        let straight = run(&img, &s, &mut MemoryHost::default());
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        let o = script::run(&s, &mut d, &mut host("e/x.wlt", Vec::new()));
        same(&straight, &(o, d), "the run that kept the prefix");
        let found = kept.lock().unwrap().clone();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, name);
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        logged.lock().unwrap().clear();
        let o = script::run(&s, &mut d, &mut host("e/x.wlt", found.clone()));
        let resumed = logged
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("checkpoint p: resumed from the prefix state"));
        assert!(resumed, "{:?}", logged.lock().unwrap());
        same(&straight, &(o, d), "the resumed run");

        // `state <file>`: the user's file, by the name the header gives.
        let st = straight.1.save_state().unwrap();
        let from = b.load("e/from.wlt").unwrap();
        let mut h = host("e/from.wlt", Vec::new());
        h.add_input("mid.wltstate", st.clone());
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        let k1 = script::prefix_keys(&from, &mut d, &mut h).unwrap();
        // Another state (a later clock) is another key.
        let later = {
            let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
            d.load_state(&st).unwrap();
            d.run(1_000_000).unwrap();
            d.save_state().unwrap()
        };
        let mut h2 = host("e/from.wlt", Vec::new());
        h2.add_input("mid.wltstate", later);
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        let k2 = script::prefix_keys(&from, &mut d, &mut h2).unwrap();
        assert_eq!((k1.len(), k2.len()), (1, 1));
        assert_ne!(k1, k2);
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        let o = script::run(&from, &mut d, &mut h);
        assert!(o.passed(), "{:#?}", o.steps);
        // Without the file, the run says what is missing.
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        let e =
            script::prefix_keys(&from, &mut d, &mut host("e/from.wlt", Vec::new())).unwrap_err();
        assert!(e.contains("mid.wltstate"), "{e}");
    }

    /// The published Model One (`WLTEMU_T1_FW`, the 1.14.3 image; its font
    /// in `~/.local/share/wltemu/glyphs`): scenarios/trezor-t1b1/restore.wlt
    /// run straight, run keeping its restore prefix, and run resumed from
    /// it (a Trezor host session in the state) end the same, bit for bit.
    #[test]
    fn a_stock_model_one_restore_resumes_bit_identically() {
        let Some(path) = std::env::var_os("WLTEMU_T1_FW") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        let home = std::env::var("HOME").unwrap();
        let font = std::fs::read_to_string(format!(
            "{home}/.local/share/wltemu/glyphs/trezor-t1b1.glyphs"
        ))
        .expect("the Model One font");
        let font = wltemu::drive::glyph::Font::parse(&font).unwrap();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/scenarios/trezor-t1b1");
        let text = std::fs::read_to_string(format!("{dir}/restore.wlt")).unwrap();
        let s = script::parse_with(&text, &mut |f| {
            std::fs::read_to_string(format!("{dir}/{f}")).map_err(|e| e.to_string())
        })
        .unwrap();
        let go = |host: &mut MemoryHost| {
            let w = wltemu::wallet::open_opts(
                "trezor-t1b1",
                &img,
                wltemu::wallet::OpenOptions {
                    boot: None,
                    seed: s.seed,
                    resources: None,
                    ..Default::default()
                },
            )
            .unwrap();
            let mut d = Driver::new(w);
            d.set_font(Some(font.clone()));
            let o = script::run(&s, &mut d, host);
            assert!(o.passed(), "{:#?}", o.failure());
            (o, d)
        };
        let straight = go(&mut MemoryHost::default());
        let mut host = MemoryHost {
            prefixes: Some(Vec::new()),
            ..MemoryHost::default()
        };
        let first = go(&mut host);
        same(&straight, &first, "the run that kept the prefix");
        assert_eq!(host.prefixes.as_ref().unwrap().len(), 1, "{:?}", host.log);
        let again = go(&mut host);
        assert!(resumed(&host, 0), "{:?}", host.log);
        same(&straight, &again, "the resumed run");
    }
}
