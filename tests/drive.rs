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
