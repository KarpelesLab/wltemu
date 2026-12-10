//! Reports of a scenario run across firmware versions: JSON, JUnit XML and a
//! contact sheet of the final screens.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

use super::script::Outcome;
use crate::json;

/// One firmware version's run.
#[derive(Debug, Clone)]
pub struct VersionRun {
    /// The version label (`3.0.6`, `5.4.5 (factory)`).
    pub version: String,
    /// The image's SHA-256, hex, or empty.
    pub sha256: String,
    /// Whether the image's checksum came from a trusted list.
    pub verified: bool,
    /// The run, or why it could not start (fetch failed, board refused the
    /// image).
    pub outcome: Result<Outcome, String>,
    /// Host time it took, in milliseconds (the only wall-clock number, and
    /// kept out of anything compared between runs).
    pub wall_ms: u64,
    /// The final screen as RGBA (for the contact sheet), with its size.
    pub screen: Option<(u32, u32, Vec<u8>)>,
    /// The engine the run's cores ran on, asked for and in effect (`None`
    /// when the wallet never opened).
    pub engine: Option<crate::wallet::EngineUsed>,
}

impl VersionRun {
    /// Passed every step.
    pub fn passed(&self) -> bool {
        self.outcome.as_ref().is_ok_and(Outcome::passed)
    }

    /// Why it failed, in one line.
    pub fn failure(&self) -> Option<String> {
        match &self.outcome {
            Err(e) => Some(e.clone()),
            Ok(o) => o.failure().map(|s| {
                format!(
                    "line {}: {}: {}",
                    s.line,
                    s.source,
                    s.error.as_deref().unwrap_or("")
                )
            }),
        }
    }
}

/// The matrix as JSON.
pub fn json(model: &str, scenario: &str, runs: &[VersionRun]) -> String {
    let mut s = String::from("{\"model\":");
    json::string(&mut s, model);
    s += ",\"scenario\":";
    json::string(&mut s, scenario);
    let passed = runs.iter().filter(|r| r.passed()).count();
    let _ = write!(
        s,
        ",\"passed\":{passed},\"failed\":{},\"runs\":[",
        runs.len() - passed
    );
    for (i, r) in runs.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s += "{\"version\":";
        json::string(&mut s, &r.version);
        s += ",\"sha256\":";
        json::string(&mut s, &r.sha256);
        let _ = write!(
            s,
            ",\"verified\":{},\"passed\":{},\"wall_ms\":{}",
            r.verified,
            r.passed(),
            r.wall_ms
        );
        if let Some(e) = &r.engine {
            e.json_fields(&mut s);
        }
        if let Some(f) = r.failure() {
            s += ",\"failure\":";
            json::string(&mut s, &f);
        }
        if let Ok(o) = &r.outcome {
            let _ = write!(
                s,
                ",\"virtual_ms\":{},\"final_hash\":\"{:016x}\"",
                o.virtual_ns / 1_000_000,
                o.final_hash
            );
            // Glyphs of the final screen the font lacks (a failed run):
            // what `wltemu script` and each matrix row note, to teach them.
            if let Some(u) = &o.unknown_glyphs {
                let _ = write!(s, ",\"unknown_glyphs\":{{\"count\":{},\"font\":", u.count);
                json::string(&mut s, &u.font);
                s.push('}');
            }
            s += ",\"steps\":[";
            for (k, st) in o.steps.iter().enumerate() {
                if k > 0 {
                    s.push(',');
                }
                let _ = write!(
                    s,
                    "{{\"line\":{},\"at_ms\":{},\"source\":",
                    st.line,
                    st.at_ns / 1_000_000
                );
                json::string(&mut s, &st.source);
                if let Some(e) = &st.error {
                    s += ",\"error\":";
                    json::string(&mut s, e);
                }
                s.push('}');
            }
            s += "],\"log\":[";
            for (k, l) in o.log.iter().enumerate() {
                if k > 0 {
                    s.push(',');
                }
                json::string(&mut s, l);
            }
            s.push(']');
        }
        s.push('}');
    }
    s += "]}";
    s
}

fn xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o += "&amp;",
            '<' => o += "&lt;",
            '>' => o += "&gt;",
            '"' => o += "&quot;",
            '\'' => o += "&apos;",
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

/// The matrix as JUnit XML: one test suite per model and scenario, one test
/// case per firmware version.
pub fn junit(model: &str, scenario: &str, runs: &[VersionRun]) -> String {
    let failures = runs.iter().filter(|r| !r.passed()).count();
    let total_ms: u64 = runs.iter().map(|r| r.wall_ms).sum();
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        s,
        "<testsuites tests=\"{}\" failures=\"{failures}\" time=\"{}.{:03}\">",
        runs.len(),
        total_ms / 1000,
        total_ms % 1000
    );
    let name = xml(&format!("{model}: {scenario}"));
    let _ = writeln!(
        s,
        "  <testsuite name=\"{name}\" tests=\"{}\" failures=\"{failures}\">",
        runs.len()
    );
    for r in runs {
        let _ = write!(
            s,
            "    <testcase classname=\"{}\" name=\"{}\" time=\"{}.{:03}\"",
            xml(model),
            xml(&r.version),
            r.wall_ms / 1000,
            r.wall_ms % 1000
        );
        match r.failure() {
            None => s += "/>\n",
            Some(f) => {
                let _ = writeln!(
                    s,
                    ">\n      <failure message=\"{}\"/>\n    </testcase>",
                    xml(&f)
                );
            }
        }
    }
    s += "  </testsuite>\n</testsuites>\n";
    s
}

/// A 3×5 font for contact-sheet captions (digits, capitals, `.`, `-`, `(`,
/// `)`), drawn for wltemu. Each glyph is 5 rows of 3 bits, MSB left.
fn caption_glyph(c: char) -> [u8; 5] {
    match c.to_ascii_uppercase() {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 3, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        'A' => [2, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [3, 4, 4, 4, 3],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [3, 4, 5, 5, 3],
        'H' => [5, 5, 7, 5, 5],
        'I' => [7, 2, 2, 2, 7],
        'J' => [1, 1, 1, 5, 2],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'N' => [6, 5, 5, 5, 5],
        'O' => [2, 5, 5, 5, 2],
        'P' => [6, 5, 6, 4, 4],
        'Q' => [2, 5, 5, 6, 3],
        'R' => [6, 5, 6, 5, 5],
        'S' => [3, 4, 2, 1, 6],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'X' => [5, 5, 2, 5, 5],
        'Y' => [5, 5, 2, 2, 2],
        'Z' => [7, 1, 2, 4, 7],
        '.' => [0, 0, 0, 0, 2],
        '-' => [0, 0, 7, 0, 0],
        '(' => [1, 2, 2, 2, 1],
        ')' => [4, 2, 2, 2, 4],
        _ => [0; 5],
    }
}

/// A grid of the final screens, `cols` across, each framed green (passed) or
/// red (failed) with its version as a caption. Returns (width, height, RGBA).
pub fn contact_sheet(runs: &[VersionRun], cols: usize) -> (u32, u32, Vec<u8>) {
    let (sw, sh) = runs
        .iter()
        .filter_map(|r| r.screen.as_ref())
        .fold((128u32, 64u32), |(w, h), s| (w.max(s.0), h.max(s.1)));
    let (sw, sh) = (sw as usize, sh as usize);
    let cols = cols.clamp(1, runs.len().max(1));
    let rows = runs.len().div_ceil(cols).max(1);
    let (pad, border, caption) = (4usize, 2usize, 9usize);
    let cw = sw + 2 * border + pad;
    let ch = sh + 2 * border + caption + pad;
    let (w, h) = (cols * cw + pad, rows * ch + pad);
    let mut px = alloc::vec![0u8; w * h * 4];
    let put = |px: &mut Vec<u8>, x: usize, y: usize, c: [u8; 3]| {
        if x < w && y < h {
            let i = (y * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    };
    for y in 0..h {
        for x in 0..w {
            put(&mut px, x, y, [40, 40, 40]);
        }
    }
    for (n, r) in runs.iter().enumerate() {
        let (x0, y0) = (pad + (n % cols) * cw, pad + (n / cols) * ch);
        let frame = if r.passed() {
            [40, 200, 80]
        } else {
            [220, 50, 50]
        };
        for y in 0..sh + 2 * border {
            for x in 0..sw + 2 * border {
                put(&mut px, x0 + x, y0 + y, frame);
            }
        }
        for y in 0..sh {
            for x in 0..sw {
                let c = r.screen.as_ref().and_then(|(w2, h2, p)| {
                    let (w2, h2) = (*w2 as usize, *h2 as usize);
                    (x < w2 && y < h2).then(|| {
                        let i = (y * w2 + x) * 4;
                        [p[i], p[i + 1], p[i + 2]]
                    })
                });
                put(
                    &mut px,
                    x0 + border + x,
                    y0 + border + y,
                    c.unwrap_or([0, 0, 0]),
                );
            }
        }
        let cy = y0 + sh + 2 * border + 2;
        for (k, c) in r.version.chars().take((sw + 2 * border) / 4).enumerate() {
            for (dy, bits) in caption_glyph(c).iter().enumerate() {
                for dx in 0..3 {
                    if bits & (4 >> dx) != 0 {
                        put(&mut px, x0 + k * 4 + dx, cy + dy, [230, 230, 230]);
                    }
                }
            }
        }
    }
    (w as u32, h as u32, px)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::script::StepResult;

    fn run(v: &str, ok: bool) -> VersionRun {
        VersionRun {
            version: v.into(),
            sha256: "ab".into(),
            verified: true,
            outcome: Ok(Outcome {
                steps: alloc::vec![StepResult {
                    line: 3,
                    source: "expect screen ~ \"<A&B>\"".into(),
                    at_ns: 2_000_000,
                    error: (!ok).then(|| "nope".into()),
                }],
                virtual_ns: 2_000_000,
                final_hash: 0x1234,
                ..Default::default()
            }),
            wall_ms: 1500,
            screen: Some((4, 2, alloc::vec![255; 32])),
            engine: Some(crate::wallet::EngineUsed::INTERP),
        }
    }

    #[test]
    fn reports() {
        let runs = [
            run("3.0.6", true),
            run("4.1.0", false),
            VersionRun {
                outcome: Err("download failed".into()),
                screen: None,
                ..run("4.1.1", true)
            },
        ];
        let j = json("coldcard-mk3", "boot.wlt", &runs);
        assert!(j.starts_with("{\"model\":\"coldcard-mk3\""), "{j}");
        assert!(j.contains("\"passed\":1,\"failed\":2"), "{j}");
        assert!(j.contains("\"final_hash\":\"0000000000001234\""), "{j}");
        assert!(j.contains("\"failure\":\"download failed\""), "{j}");
        assert!(
            j.contains("\"engine\":\"interp\",\"engineAsked\":\"interp\""),
            "{j}"
        );
        let x = junit("coldcard-mk3", "boot.wlt", &runs);
        assert!(x.contains("tests=\"3\" failures=\"2\""), "{x}");
        assert!(x.contains("&lt;A&amp;B&gt;"), "{x}");
        assert!(x.contains("name=\"3.0.6\" time=\"1.500\"/>"), "{x}");
        let (w, h, px) = contact_sheet(&runs, 2);
        assert_eq!(px.len(), (w * h * 4) as usize);
        assert!(w > 2 * 128 && h > 2 * 64);
    }
}
