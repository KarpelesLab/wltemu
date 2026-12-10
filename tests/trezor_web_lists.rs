//! The web page keeps copies of two Trezor tables of
//! `src/firmware/sources.rs` (`web/src/firmware/index.js`:
//! `TREZOR_DERIVED_BOOTLOADERS`, `TREZOR_UNPUBLISHED_BOOTLOADERS`), which
//! it needs before any wasm is loaded to list a model's releases. These
//! tests read the JavaScript and fail when a copy drifts from the library's
//! table, so the two cannot be changed apart.

use std::collections::BTreeSet;

use wltemu::firmware::sources::{TREZOR_DERIVED_BOOTLOADERS, TREZOR_UNPUBLISHED_BOOTLOADERS};

fn index_js() -> String {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/web/src/firmware/index.js");
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// The text of the object literal `const <name> = { ... };`, up to the
/// first line that is `};`.
fn object<'a>(js: &'a str, name: &str) -> &'a str {
    let head = format!("const {name} = {{\n");
    let at = js
        .find(&head)
        .unwrap_or_else(|| panic!("index.js declares no `{head}`"))
        + head.len();
    let len = js[at..]
        .find("\n};")
        .unwrap_or_else(|| panic!("`{name}` in index.js does not end with a `}};` line"));
    &js[at..at + len]
}

/// Every double-quoted string of `s`, in order (the tables hold no escapes).
fn strings(s: &str) -> Vec<&str> {
    s.split('"').skip(1).step_by(2).collect()
}

/// `slug: ...` lines open a model's entry; returns (slug, rest of the line).
fn slug(line: &str) -> Option<(&str, &str)> {
    let (k, rest) = line.trim().split_once(':')?;
    k.chars()
        .all(|c| c.is_ascii_alphanumeric())
        .then_some((k, rest))
}

#[test]
fn the_page_derives_the_bootloaders_the_library_does() {
    let js = index_js();
    let mut page = BTreeSet::new();
    let mut model = None;
    for line in object(&js, "TREZOR_DERIVED_BOOTLOADERS").lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") || t == "}," {
            continue;
        }
        if let Some((s, rest)) = slug(t)
            && rest.trim() == "{"
        {
            model = Some(s.to_string());
            continue;
        }
        // `"2.1.9": { installer: "2.8.7", on: "2.1.16" },`
        let q = strings(t);
        assert!(
            q.len() == 3 && t.contains("installer:") && t.contains("on:"),
            "index.js TREZOR_DERIVED_BOOTLOADERS: cannot read {t:?}"
        );
        let slug = model.clone().expect("an entry outside a model");
        page.insert((slug, q[0].to_string(), q[1].to_string(), q[2].to_string()));
    }
    let lib: BTreeSet<_> = TREZOR_DERIVED_BOOTLOADERS
        .iter()
        .map(|d| {
            (
                d.slug.to_string(),
                d.version.to_string(),
                d.installer.to_string(),
                d.on.to_string(),
            )
        })
        .collect();
    assert_eq!(
        page, lib,
        "web/src/firmware/index.js TREZOR_DERIVED_BOOTLOADERS (left) differs from \
         src/firmware/sources.rs (right)"
    );
}

#[test]
fn the_page_knows_the_unpublished_bootloaders_the_library_does() {
    let js = index_js();
    let mut page = BTreeSet::new();
    for line in object(&js, "TREZOR_UNPUBLISHED_BOOTLOADERS").lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        // `t3t1: ["2.1.6", "2.1.8"],`
        let (s, rest) = slug(t).unwrap_or_else(|| {
            panic!("index.js TREZOR_UNPUBLISHED_BOOTLOADERS: cannot read {t:?}")
        });
        for v in strings(rest) {
            page.insert((s.to_string(), v.to_string()));
        }
    }
    let lib: BTreeSet<_> = TREZOR_UNPUBLISHED_BOOTLOADERS
        .iter()
        .map(|&(s, v)| (s.to_string(), v.to_string()))
        .collect();
    assert_eq!(
        page, lib,
        "web/src/firmware/index.js TREZOR_UNPUBLISHED_BOOTLOADERS (left) differs from \
         src/firmware/sources.rs (right)"
    );
}
