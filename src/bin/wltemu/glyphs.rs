//! `wltemu glyphs show|learn`: build a glyph font from emulator renders.
//!
//! ```text
//! wltemu glyphs show  <frame.png|ppm> [--font F]
//! wltemu glyphs learn <font-file> <frame.png|ppm> --text "line 1|line 2" [--line N] [--force] [--name NAME] [--commit]
//!   both: [--region X,Y,W,H]   only that part of the frame
//!   --text units: a character; {ab} a blob learned whole; [a b] or [a:W b] a blob
//!   learned letter by letter (split by known letters, or cut at the widths)
//! ```
//!
//! Frames come from a scenario's `png` command (or any PPM). `show` prints how
//! the frame segments, line by line, and what the font reads; `learn` labels
//! the glyphs of the frame (or of one line) with the text given, `|`
//! separating lines, and writes the font. See `wltemu::drive::glyph`.
//!
//! Learned fonts live outside the repository (they are renders of vendor
//! firmware) and are slow to rebuild, so `learn` never loses glyphs
//! ([`save_font`]): it writes a new version beside the font and renames it
//! over (a crash leaves the old one whole), refuses to write a font with
//! fewer glyphs than the one there or without one of its templates (unless
//! `--force`), keeps the last [`HISTORY`] versions as `<font>.bak`,
//! `<font>.bak.2`..., and holds `<font>.lock` from reading the font to
//! writing it so that two learns at once do not drop each other's glyphs.
//! With `--commit` (or `WLTEMU_GLYPHS_COMMIT=1`) a font in a git work tree
//! is committed after it is written, when its directory is the top of a
//! repository of its own (never into another work tree it sits in).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use wltemu::drive::glyph::{Bitmap, Font, segment_pitched};
use wltemu::drive::png;

use super::fw::{take_flag, take_opt};

fn read_frame(path: &str, region: Option<(usize, usize, usize, usize)>) -> Result<Bitmap, String> {
    let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if b.starts_with(b"P6") {
        // Binary PPM: P6 <w> <h> <max> then RGB.
        let mut fields = Vec::new();
        let mut at = 2;
        while fields.len() < 3 {
            while at < b.len() && (b[at].is_ascii_whitespace() || b[at] == b'#') {
                if b[at] == b'#' {
                    while at < b.len() && b[at] != b'\n' {
                        at += 1;
                    }
                }
                at += 1;
            }
            let s = at;
            while at < b.len() && b[at].is_ascii_digit() {
                at += 1;
            }
            fields.push(
                std::str::from_utf8(&b[s..at])
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
                    .ok_or(format!("{path}: bad PPM header"))?,
            );
        }
        let (w, h) = (fields[0], fields[1]);
        let px = b
            .get(at + 1..at + 1 + w * h * 3)
            .ok_or(format!("{path}: short PPM"))?;
        let rgba: Vec<u8> = px.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        return Ok(binarise(w, h, &rgba, region));
    }
    let p = png::decode(&b).map_err(|e| format!("{path}: {e}"))?;
    Ok(binarise(
        p.width as usize,
        p.height as usize,
        &p.rgba,
        region,
    ))
}

/// The whole frame, or a region binarised against its own background, as
/// a scenario reads it.
fn binarise(
    w: usize,
    h: usize,
    rgba: &[u8],
    region: Option<(usize, usize, usize, usize)>,
) -> Bitmap {
    match region {
        Some((x, y, rw, rh)) => Bitmap::from_rgba_region(w, h, rgba, x, y, rw, rh),
        None => Bitmap::from_rgba(w, h, rgba),
    }
}

pub fn main(mut args: Vec<String>) -> Result<(), String> {
    let font_path = take_opt(&mut args, "--font");
    let text = take_opt(&mut args, "--text");
    let line = take_opt(&mut args, "--line")
        .map(|l| l.parse::<usize>().map_err(|_| "--line wants a number"))
        .transpose()?;
    let force = take_flag(&mut args, "--force");
    let commit = take_flag(&mut args, "--commit");
    let name = take_opt(&mut args, "--name");
    // `--region X,Y,W,H`: only that part of the frame (as a scenario's
    // `region` conditions and `capture ... region` read it).
    let region = match take_opt(&mut args, "--region") {
        Some(r) => {
            let v: Vec<usize> = r.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            match v[..] {
                [x, y, w, h] => Some((x, y, w, h)),
                _ => return Err("--region wants X,Y,W,H".into()),
            }
        }
        None => None,
    };
    let read_frame = |p: &str| read_frame(p, region);
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["show", frame] => {
            let bm = read_frame(frame)?;
            let font = match &font_path {
                Some(p) => Some(Font::parse(&std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?)?),
                None => None,
            };
            for (i, l) in segment_pitched(&bm, font.as_ref().map_or(0, |f| f.pitch)).iter().enumerate() {
                let read = font.as_ref().map(|f| f.read_line(l)).unwrap_or_default();
                println!(
                    "line {i}: rows {}..{}, {} glyphs{}",
                    l.top,
                    l.bottom,
                    l.glyphs.len(),
                    if font.is_some() { format!(", reads {read:?}") } else { String::new() }
                );
                let x0 = l.glyphs.first().map_or(0, |g| g.x);
                let x1 = l.glyphs.last().map_or(0, |g| g.x + g.bitmap.width);
                // Each glyph's columns (from the line's first, as drawn
                // below), width, and reading: what `[a:W b]` cuts need.
                let boxes: Vec<String> = l
                    .glyphs
                    .iter()
                    .map(|g| {
                        let r = font
                            .as_ref()
                            .map(|f| format!("={:?}", f.read_glyph(g).unwrap_or_else(|| wltemu::drive::glyph::UNKNOWN.into())))
                            .unwrap_or_default();
                        format!("{}+{}{r}", g.x - x0, g.bitmap.width)
                    })
                    .collect();
                println!("  glyphs (x+width): {}", boxes.join(" "));
                for row in bm.crop(x0, l.top, x1 - x0, l.bottom - l.top).rows() {
                    println!("  {}", row.replace('.', " "));
                }
            }
            Ok(())
        }
        ["learn", fontfile, frame] => {
            let bm = read_frame(frame)?;
            let text = text.ok_or("learn wants --text \"line 1|line 2\"")?;
            let labels: Vec<&str> = text.split('|').collect();
            let path = Path::new(fontfile);
            // Held from reading the font to writing it back: two learns at
            // once would otherwise each write their own glyphs over the
            // other's.
            let _lock = Lock::take(path)?;
            let before = read_font(path)?;
            let mut font = match &before {
                Some(t) => Font::parse(t).map_err(|e| format!("{fontfile}: {e}"))?,
                None => Font::default(),
            };
            if let Some(n) = name {
                font.name = n;
            }
            let added = font.learn(&bm, line, &labels, force)?;
            let saved = save_font(path, before.as_deref(), &font, force)?;
            let how = match (saved.wrote, &saved.backup) {
                (false, _) => " (unchanged, not rewritten)".to_string(),
                (true, Some(b)) => format!("; the previous version is kept as {}", b.display()),
                (true, None) => String::new(),
            };
            eprintln!(
                "{fontfile}: {added} new glyphs, {} in all, space = {} columns{how}",
                font.glyphs.len(),
                font.space,
            );
            let env = std::env::var_os("WLTEMU_GLYPHS_COMMIT").is_some_and(|v| v == "1");
            if saved.wrote && (commit || env) {
                let file = path.file_name().map_or_else(|| fontfile.to_string(), |n| n.to_string_lossy().into_owned());
                let what = format!("{file}: {added} new glyphs, {} in all", font.glyphs.len());
                if let Err(e) = vcs_commit(path, &what) {
                    eprintln!("warning: {fontfile} written but not committed: {e}");
                }
            }
            Ok(())
        }
        _ => Err("usage:\n  wltemu glyphs show <frame.png|ppm> [--font F]\n  wltemu glyphs learn <font> <frame.png|ppm> --text \"line 1|line 2\" [--line N] [--force] [--name NAME] [--commit]\n  (both take --region X,Y,W,H)".into()),
    }
}

/// Previous versions kept beside a font: `<font>.bak` (the last one),
/// `<font>.bak.2`, ... `<font>.bak.HISTORY`.
pub const HISTORY: usize = 3;

/// `<font><suffix>`, beside it.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// The font's text, or `None` if there is no font there yet. Any other
/// error is one: a font that cannot be read is not an empty one to write
/// over.
fn read_font(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// What [`save_font`] did.
#[derive(Debug, PartialEq, Eq)]
pub struct Saved {
    /// Whether the file was written (not when the text is the same).
    pub wrote: bool,
    /// Where the version it replaced was kept.
    pub backup: Option<PathBuf>,
}

/// Write `font` to `path`, which held `before` when it was read (`None`: no
/// file). Never loses glyphs:
///
/// - unless `force`, refuses a font with fewer glyphs than `before`, or
///   without one of its templates (same text, rise and ink), or replacing a
///   file that does not parse;
/// - keeps `before` as `<font>.bak`, the older versions shifted to
///   `<font>.bak.2` .. `<font>.bak.HISTORY`;
/// - writes `<font>.tmp.<pid>`, flushed to disk, and renames it over the
///   font, so the font is at every moment the old one whole or the new one
///   whole.
///
/// A font whose text is unchanged is not rewritten.
pub fn save_font(
    path: &Path,
    before: Option<&str>,
    font: &Font,
    force: bool,
) -> Result<Saved, String> {
    let text = font.to_text();
    if before == Some(text.as_str()) {
        return Ok(Saved {
            wrote: false,
            backup: None,
        });
    }
    let shown = path.display();
    if let Some(b) = before
        && !force
    {
        let old = Font::parse(b).map_err(|e| {
            format!("{shown}: the font there does not parse ({e}); not overwriting it (--force to)")
        })?;
        if font.glyphs.len() < old.glyphs.len() {
            return Err(format!(
                "{shown}: refusing to shrink the font from {} to {} glyphs; it is left as it was (--force to write it anyway)",
                old.glyphs.len(),
                font.glyphs.len()
            ));
        }
        let lost: Vec<&str> = old
            .glyphs
            .iter()
            .filter(|t| !font.glyphs.contains(t))
            .map(|t| t.ch.as_str())
            .collect();
        if !lost.is_empty() {
            return Err(format!(
                "{shown}: refusing to drop {} learned glyph(s) ({}); it is left as it was (--force to write it anyway)",
                lost.len(),
                lost.join(" ")
            ));
        }
    }
    let backup = match before {
        Some(b) => {
            // Shift the history: .bak.(N-1) -> .bak.N, ..., .bak -> .bak.2.
            for i in (1..HISTORY).rev() {
                let from = if i == 1 {
                    beside(path, ".bak")
                } else {
                    beside(path, &format!(".bak.{i}"))
                };
                if from.exists() {
                    std::fs::rename(&from, beside(path, &format!(".bak.{}", i + 1)))
                        .map_err(|e| format!("{}: {e}", from.display()))?;
                }
            }
            let bak = beside(path, ".bak");
            write_atomic(&bak, b)?;
            Some(bak)
        }
        None => None,
    };
    write_atomic(path, &text)?;
    Ok(Saved {
        wrote: true,
        backup,
    })
}

/// Write `text` to `path` through a temporary file beside it, flushed to
/// disk, then renamed over it.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let tmp = beside(path, &format!(".tmp.{}", std::process::id()));
    let r = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    });
    r.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// `<font>.lock`, held while a font is read, learned and written; removed
/// when dropped. One left by a learn that died is taken over after a minute.
struct Lock(Option<PathBuf>);

impl Lock {
    fn take(font: &Path) -> Result<Lock, String> {
        let p = beside(font, ".lock");
        let start = Instant::now();
        loop {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&p)
            {
                Ok(_) => return Ok(Lock(Some(p))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&p)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(60));
                    if stale {
                        let _ = std::fs::remove_file(&p);
                        continue;
                    }
                    if start.elapsed() > Duration::from_secs(30) {
                        return Err(format!(
                            "{}: another `wltemu glyphs learn` holds this font (remove the file if none runs)",
                            p.display()
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                // Its directory does not exist, say: the write reports it.
                Err(_) => return Ok(Lock(None)),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Commit the font (only it) in the git repository its directory is the
/// top of: the glyph directory made a local repository of its own. A font
/// in a directory inside some other work tree (beside a scenario in a
/// checkout of wltemu, say) is never committed there: learned fonts stay out
/// of every repository but their own.
fn vcs_commit(font: &Path, message: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    let dir = font
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = font.file_name().ok_or("no file name")?;
    let run = |args: &[&OsStr]| -> Result<String, String> {
        let o = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(args)
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if o.status.success() {
            Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
        } else {
            Err(format!(
                "git: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ))
        }
    };
    let top = run(&["rev-parse".as_ref(), "--show-toplevel".as_ref()])
        .map_err(|_| format!("{} is not a git repository", dir.display()))?;
    if Path::new(&top).canonicalize().ok().as_deref() != Some(dir.as_path()) {
        return Err(format!(
            "{} is inside the work tree {top}, not a repository of its own (`git init` the glyph directory)",
            dir.display()
        ));
    }
    run(&["add".as_ref(), "--".as_ref(), name])?;
    run(&[
        "commit".as_ref(),
        "-q".as_ref(),
        "-m".as_ref(),
        message.as_ref(),
        "--".as_ref(),
        name,
    ])?;
    eprintln!("committed in {}: {message}", dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wltemu::drive::glyph::Template;

    fn glyph(ch: &str, ink: &[bool]) -> Template {
        Template {
            ch: ch.into(),
            bitmap: Bitmap {
                width: ink.len(),
                height: 1,
                ink: ink.to_vec(),
            },
            rise: 0,
        }
    }

    fn font(glyphs: &[Template]) -> Font {
        Font {
            name: "test".into(),
            glyphs: glyphs.to_vec(),
            ..Font::default()
        }
    }

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wltemu-glyphs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn files(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn a_font_never_shrinks_without_force() {
        let d = dir("shrink");
        let p = d.join("f.glyphs");
        let a = glyph("a", &[true]);
        let two = font(&[a.clone(), glyph("b", &[true, true])]);
        save_font(&p, None, &two, false).unwrap();
        let before = read(&p);

        // Fewer glyphs: refused, the font untouched, no history written.
        let one = font(std::slice::from_ref(&a));
        let e = save_font(&p, Some(&before), &one, false).unwrap_err();
        assert!(e.contains("from 2 to 1 glyphs"), "{e}");
        assert_eq!(read(&p), before);
        assert_eq!(files(&d), ["f.glyphs"]);

        // As many, but one template gone: refused too.
        let swapped = font(&[a.clone(), glyph("c", &[true, false, true])]);
        let e = save_font(&p, Some(&before), &swapped, false).unwrap_err();
        assert!(e.contains("drop 1 learned glyph(s) (b)"), "{e}");
        assert_eq!(read(&p), before);

        // A file that does not parse is not written over.
        let e = save_font(&p, Some("garbage here"), &two, false).unwrap_err();
        assert!(e.contains("does not parse"), "{e}");

        // More glyphs: written.
        let three = font(&[
            a.clone(),
            glyph("b", &[true, true]),
            glyph("c", &[true, false, true]),
        ]);
        assert!(save_font(&p, Some(&before), &three, false).unwrap().wrote);
        let before3 = read(&p);

        // --force writes a smaller one, and keeps the old one.
        let s = save_font(&p, Some(&before3), &one, true).unwrap();
        assert_eq!(s.backup, Some(d.join("f.glyphs.bak")));
        assert_eq!(read(&d.join("f.glyphs.bak")), before3);
        assert_eq!(Font::parse(&read(&p)).unwrap().glyphs.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn writes_are_atomic_and_keep_a_history() {
        let d = dir("atomic");
        let p = d.join("f.glyphs");
        let mut f = font(&[]);
        let mut texts = Vec::new();
        let mut before: Option<String> = None;
        for i in 0..5 {
            f.glyphs.push(glyph(&format!("g{i}"), &vec![true; i + 1]));
            let s = save_font(&p, before.as_deref(), &f, false).unwrap();
            assert!(s.wrote);
            let now = read(&p);
            assert_eq!(now, f.to_text());
            texts.push(now.clone());
            before = Some(now);
        }
        // No temporary file left; the last HISTORY versions kept, newest
        // in `.bak`.
        assert_eq!(
            files(&d),
            [
                "f.glyphs",
                "f.glyphs.bak",
                "f.glyphs.bak.2",
                "f.glyphs.bak.3"
            ]
        );
        assert_eq!(read(&d.join("f.glyphs.bak")), texts[3]);
        assert_eq!(read(&d.join("f.glyphs.bak.2")), texts[2]);
        assert_eq!(read(&d.join("f.glyphs.bak.3")), texts[1]);

        // The same text again: not rewritten, history untouched.
        let s = save_font(&p, before.as_deref(), &f, false).unwrap();
        assert_eq!(
            s,
            Saved {
                wrote: false,
                backup: None
            }
        );
        assert_eq!(read(&d.join("f.glyphs.bak")), texts[3]);

        // A write that cannot happen (no such directory) reports the font
        // and leaves the directory as it was.
        let gone = d.join("nowhere").join("f.glyphs");
        let e = save_font(&gone, None, &f, false).unwrap_err();
        assert!(e.contains("nowhere"), "{e}");
        assert_eq!(files(&d).len(), 4);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_font_that_cannot_be_read_is_not_taken_for_none() {
        let d = dir("unreadable");
        assert_eq!(read_font(&d.join("missing.glyphs")).unwrap(), None);
        // A directory where the font should be: an error, not an empty
        // font to write over.
        assert!(read_font(&d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_lock_is_exclusive_and_released() {
        let d = dir("lock");
        let p = d.join("f.glyphs");
        let lock = d.join("f.glyphs.lock");
        let l = Lock::take(&p).unwrap();
        assert!(lock.exists());
        drop(l);
        assert!(!lock.exists());
        // A lock left by a learn that died long ago is taken over.
        std::fs::write(&lock, "").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&lock)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
        drop(Lock::take(&p).unwrap());
        assert!(!lock.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn commit_only_in_a_repository_of_the_fonts_own() {
        let d = dir("vcs");
        let git = |dir: &Path, args: &[&str]| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
                .args(args)
                .output()
        };
        // No git on this machine: nothing to check.
        if git(&d, &["init", "-q"]).is_err() {
            return;
        }
        let p = d.join("f.glyphs");
        std::fs::write(&p, font(&[glyph("a", &[true])]).to_text()).unwrap();
        // The commit needs an identity; give the repository one.
        git(&d, &["config", "user.name", "t"]).unwrap();
        git(&d, &["config", "user.email", "t@example.invalid"]).unwrap();
        vcs_commit(&p, "f.glyphs: 1 new glyphs, 1 in all").unwrap();
        let log = git(&d, &["log", "--format=%s", "--", "f.glyphs"]).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&log.stdout).trim(),
            "f.glyphs: 1 new glyphs, 1 in all"
        );

        // A directory inside that work tree is not a repository of its own:
        // a font there is not committed into it.
        let sub = d.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let q = sub.join("g.glyphs");
        std::fs::write(&q, "font g\n").unwrap();
        let e = vcs_commit(&q, "no").unwrap_err();
        assert!(e.contains("not a repository of its own"), "{e}");
        let st = git(&d, &["status", "--porcelain"]).unwrap();
        assert!(String::from_utf8_lossy(&st.stdout).contains("?? sub/"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
