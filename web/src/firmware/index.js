// Firmware listings and downloads, per catalog firmware source.
//
// Same sources and trust model as TibaneLabs/catcard-mgr (docs/firmware.md):
// each list carries a SHA-256 per file from a source we trust, and every
// download is checked against it before the emulator sees a byte. The hosts
// that deliver the bytes (GitHub, the archive, the CORS proxy) are not trusted.
//
//   coldcard-archive  Coinkite's signatures.txt, clearsigned by Coinkite's
//                     pinned release key; bytes from the archive's LFS host
//   github-releases   GitHub's releases API and its per-asset digest; bytes
//                     through gh-release.tibane.net (GitHub's file host has
//                     no CORS)
//   trezor-data       data.trezor.io's releases.json; no file checksum is
//                     published there, so these are marked unverified.
//                     Trezor's own GitHub repository trezor/data carries the
//                     same manifests and files (identical, checked
//                     2026-12-05), served with CORS by GitHub's raw and LFS
//                     hosts. It is the primary source: some Chrome setups
//                     refuse data.trezor.io (cause unknown), which stays
//                     the fallback.

import { COINKITE_FINGERPRINT, COINKITE_KEY } from "./coinkite-key.ts";
import { readPublicKey, verifyClearsigned } from "./pgp.ts";

const ARCHIVE = "TibaneLabs/coldcard-firmware-archive";
const SIGNATURES_URL = `https://raw.githubusercontent.com/${ARCHIVE}/main/signatures.txt`;
const MEDIA = `https://media.githubusercontent.com/media/${ARCHIVE}/main`;
const PROXY = "https://gh-release.tibane.net";
const HOUR = 3600_000;
const TREZOR_DATA = "https://data.trezor.io";
const TREZOR_GH_RAW = "https://raw.githubusercontent.com/trezor/data/master";
const TREZOR_GH_MEDIA = "https://media.githubusercontent.com/media/trezor/data/master";

async function cached(url, parse) {
  const key = `wltemu:${url}`;
  try {
    const hit = JSON.parse(localStorage.getItem(key) ?? "null");
    if (hit && Date.now() - hit.at < HOUR) return hit.data;
  } catch { /* no storage, or a corrupt entry: refetch */ }
  // Only GitHub's API gets a header. Everything else is a bare GET, a CORS
  // "simple request" that needs no preflight (Fetch standard §3.2.3).
  const res = url.includes("api.github.com")
    ? await fetch(url, { headers: { Accept: "application/vnd.github+json" } })
    : await fetch(url);
  if (res.status === 403 || res.status === 429) throw new Error("GitHub is rate-limiting this network; try again later");
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  const data = await parse(res);
  try { localStorage.setItem(key, JSON.stringify({ at: Date.now(), data })); } catch { /* full */ }
  return data;
}

/** The first of `urls` that answers, cached under the first one's key. */
async function cachedAny(urls, parse) {
  let last;
  for (const url of urls) {
    try {
      return await cached(url, parse);
    } catch (e) {
      last = e;
      console.warn(`${url}: ${e.message}; trying the next source`);
    }
  }
  throw last;
}

// ---- Coldcard -------------------------------------------------------------

// `<date>T<hhmm>-v<version>-[<board>-]coldcard[-factory].dfu`. Coinkite's board
// names: none (Mk2/Mk3), `mk3`, `mk4`, `mk` (Mk4 and Mk5), `q1`.
const CC_NAME = /^(\d{4}-\d{2}-\d{2})T(\d{4})-v(\d+(?:\.\d+)*Q?X?)-(?:(mk3|mk4|mk|q1)-)?coldcard(-factory)?\.dfu$/;
const CC_BOARDS = { mk3: ["", "mk3"], mk4: ["mk4", "mk"], mk5: ["mk"], q1: ["q1"] };

// Verified once per page load: the text is only trusted after the check.
let signedList = null;
async function coldcardList() {
  signedList ??= (async () => {
    const key = await readPublicKey(COINKITE_KEY);
    if (key.fingerprint !== COINKITE_FINGERPRINT) throw new Error("pinned Coinkite key does not match its fingerprint");
    const res = await fetch(SIGNATURES_URL, { cache: "no-cache" });
    if (!res.ok) throw new Error(`signatures.txt: HTTP ${res.status}`);
    const { text } = await verifyClearsigned(await res.text(), key);
    const out = [];
    for (const line of text.split("\n")) {
      const m = /^([0-9a-f]{64}) [ *]?(\S+)$/.exec(line.trim());
      const n = m && CC_NAME.exec(m[2]);
      if (!n) continue;
      const board = n[4] ?? "";
      const edge = n[3].endsWith("X");
      const line_ = (board === "q1" ? "q1" : "mk");
      out.push({
        file: m[2], sha256: m[1], version: n[3], board, factory: !!n[5], edge,
        date: n[1], url: `${MEDIA}/${edge ? `edge-${line_}` : line_}/${m[2]}`,
      });
    }
    return out;
  })();
  try {
    return await signedList;
  } catch (e) {
    signedList = null;
    throw new Error(`Coinkite's signed list failed its check, nothing from it is offered: ${e.message}`);
  }
}

/**
 * Which of a release's assets are MCU firmware to offer (src/firmware/
 * sources.rs `mcu_assets`, the same rule): never an SE app (`thd89_app_*`);
 * an image published with one appended only where its bare image is
 * missing (1S 3.10.x) or is not the combined one less the SE app (1S
 * 3.14.0's is one byte short). The image's header bounds its MCU part.
 */
function mcuAssets(assets) {
  const se = assets.filter((a) => a.name.startsWith("thd89_app")).map((a) => a.size);
  const combinedOf = (bare) => {
    const stem = bare.replace(/\.bin$/, "").replace(/\.signed$/, "");
    return assets.findIndex((c) => c.name.includes("thd89") && c.name.startsWith(stem)
      && /^[_.]/.test(c.name.slice(stem.length)));
  };
  const offer = assets.map((a) => !a.name.includes("thd89"));
  assets.forEach((a, i) => {
    if (a.name.includes("thd89")) return;
    const c = combinedOf(a.name);
    if (c >= 0 && !se.some((s) => a.size + s === assets[c].size)) {
      offer[i] = false;
      offer[c] = true;
    }
  });
  assets.forEach((a, i) => {
    const combined = a.name.includes("thd89") && !a.name.startsWith("thd89_app");
    if (combined && !assets.some((b) => !b.name.includes("thd89") && combinedOf(b.name) === i)) offer[i] = true;
  });
  return offer;
}

/**
 * A plain Mk4/Mk5 (`mk4`, `mk`) or Q (`q1`) build carries the application
 * only: it boots on the bootloader its release's factory build leaves in
 * flash, not on its own (src/firmware/sources.rs `coldcard_needs_factory`,
 * the same rule).
 */
export function coldcardNeedsFactory(f) {
  return !f.factory && ["mk4", "mk", "q1"].includes(f.board);
}

/**
 * Coinkite's builds in the order they are offered: newest release first (a
 * release is one version of one board, dated by its newest build), its
 * factory build before the plain one that needs it (src/firmware/sources.rs
 * `coldcard_order`, the same rule, which the server's list follows).
 */
export function coldcardOrder(files) {
  const ts = (f) => f.file.slice(0, 15);
  const release = new Map();
  for (const f of files) {
    const k = `${f.version}\0${f.board}`;
    if (!(ts(f) <= (release.get(k) ?? ""))) release.set(k, ts(f));
  }
  const cmp = (x, y) => (x < y ? -1 : x > y ? 1 : 0);
  return [...files].sort((a, b) =>
    cmp(release.get(`${b.version}\0${b.board}`), release.get(`${a.version}\0${a.board}`))
    || cmp(b.version, a.version)
    || cmp(a.board, b.board)
    || (b.factory - a.factory)
    || cmp(b.file, a.file));
}

// ---- public API -----------------------------------------------------------

/**
 * The build a version names among a source's listing: the release's full
 * build, a Bitcoin-only one (OneKey lists `pro.4.21.0-Stable-btc-…` first)
 * only when it is the one there is, as the CLI's `fw::find` takes it.
 */
export function pickVersion(versions, label) {
  const same = versions.filter((x) => x.label === label);
  return same.find((x) => !(x.note ?? "").split(/[\s·]+/).includes("btc")) ?? same[0];
}

/**
 * The build a `?version=` link opens, as the list steers: the version's
 * entry ([`pickVersion`]), except that a plain Coldcard Mk4/Mk5/Q build
 * (`needsFactory`) gives way to its release's `(factory)` build, listed just
 * before it, which carries the bootloader the plain one needs in flash and
 * boots the same release (src/firmware/sources.rs `coldcard_needs_factory`).
 * `?version=5.4.5 (factory)` names the factory build itself; a plain build
 * with no factory build of its own (an edge release) is still the answer.
 * Scenarios' `fw:<v>` stay exact (`fw:<v>:factory` asks for the other).
 */
export function linkVersion(versions, label) {
  const v = pickVersion(versions, label);
  if (!v?.needsFactory) return v;
  return pickVersion(versions, `${label} (factory)`) ?? v;
}

/** A short name for a source, for the version list's headings. */
export function sourceLabel(src) {
  return { "coldcard-archive": "Coinkite (signed)", "trezor-data": "Trezor" }[src.source] ?? src.label ?? src.repo;
}

/**
 * Versions one source offers for `model`, newest first:
 * `{ label, date, url, sha256|null, note?, needsFactory? }` (`needsFactory`:
 * boots only after the release's factory build, which is listed before it;
 * the server's `firmwareList` says the same).
 */
export async function listVersions(model, src) {
  if (src.source === "coldcard-archive") {
    const boards = CC_BOARDS[model.internal] ?? [];
    return coldcardOrder((await coldcardList()).filter((f) => boards.includes(f.board)))
      .map((f) => ({
        label: f.version + (f.factory ? " (factory)" : ""),
        date: f.date,
        url: f.url,
        sha256: f.sha256,
        note: f.edge ? "edge" : "",
        needsFactory: coldcardNeedsFactory(f),
      }));
  }
  if (src.source === "github-releases") {
    const rel = await cached(`https://api.github.com/repos/${src.repo}/releases?per_page=100`, (r) => r.json());
    const out = [];
    for (const r of rel) {
      if (r.draft) continue;
      const offer = mcuAssets(r.assets);
      for (const [i, a] of r.assets.entries()) {
        if (!offer[i]) continue;
        const digest = /^sha256:([0-9a-f]{64})$/.exec(a.digest ?? "");
        // No digest, no offer: it could not be checked.
        // `prefix` is a prefix, or `head*tail` (src/firmware/sources.rs
        // `asset_flavour`: Passport's `v*-founders-passport.bin`).
        const star = src.prefix.indexOf("*");
        const matches = star < 0
          ? a.name.startsWith(src.prefix)
          : a.name.startsWith(src.prefix.slice(0, star)) && a.name.endsWith(src.prefix.slice(star + 1))
            && a.name.length >= src.prefix.length - 1;
        if (!matches || !digest) continue;
        // Tags: `touch/v4.12.0`, `v4.21.0`, `v4.21.0-btc`, `v7.0.0-beta1`.
        const version = r.tag_name.replace(/^.*\//, "").replace(/^v/, "").replace(/-btc$/, "");
        const flavour = star < 0 ? a.name.slice(src.prefix.length).replace(/\.(dfu|bin)$/, "") : "";
        const tags = [
          /(^|-)bitcoin(-|$)/.test(flavour) || a.name.includes("-btc-") ? "btc" : "",
          /(^|-)games(-|$)/.test(flavour) ? "games" : "",
          r.prerelease ? "pre" : "",
        ].filter(Boolean);
        out.push({
          label: version,
          date: (r.published_at ?? "").slice(0, 10),
          url: `${PROXY}/${src.repo}/${encodeURIComponent(r.tag_name)}/${encodeURIComponent(a.name)}`,
          sha256: digest[1],
          note: tags.join(" · "),
        });
      }
    }
    return out;
  }
  if (src.source === "trezor-data") {
    const rel = await cachedAny(
      [`${TREZOR_GH_RAW}/firmware/${src.slug}/releases.json`, `${TREZOR_DATA}/firmware/${src.slug}/releases.json`],
      (r) => r.json(),
    );
    // A release that names no bootloader (on the Model T, 2.1.1 to 2.5.3)
    // runs on the one the nearest later release names: the manifest is
    // newest first. One that names an unpublished bootloader runs on the
    // one the nearest earlier release names (or, with none, the nearest
    // later): the firmware installs its own over it. The same rule as the
    // library's (src/firmware/sources.rs `trezor_releases`,
    // `TREZOR_UNPUBLISHED_BOOTLOADERS`), and the same note, which `bootloader
    // auto` reads back.
    // A bootloader wltemu makes (TREZOR_DERIVED_BOOTLOADERS) counts as
    // published: the release runs on it, and the note says so.
    const derived = (b) => !!TREZOR_DERIVED_BOOTLOADERS[src.slug]?.[b];
    const unpublished = (b) => (TREZOR_UNPUBLISHED_BOOTLOADERS[src.slug] ?? []).includes(b) && !derived(b);
    const made = (b) => (derived(b) ? "; installed by wltemu" : "");
    const listed = rel.map((r) => ({
      label: r.version.join("."),
      named: r.bootloader_version?.join(".") ?? "",
    }));
    const usable = (x) => x.named && !unpublished(x.named);
    let later = null;
    return rel.map((r, i) => {
      const { label, named } = listed[i];
      let note;
      if (named && unpublished(named)) {
        const by =
          listed.slice(i + 1).find(usable) ?? listed.slice(0, i).reverse().find(usable);
        note = by
          ? `bootloader ${by.named} (as ${by.label} names; ${named} is not published${made(by.named)})`
          : `bootloader ${named}`;
      } else if (named) {
        later = { boot: named, from: label };
        note = derived(named) ? `bootloader ${named} (not published; installed by wltemu)` : `bootloader ${named}`;
      } else {
        note = later ? `bootloader ${later.boot} (as ${later.from} names)` : "bootloader ?";
      }
      return {
        label,
        date: "",
        url: `${TREZOR_GH_MEDIA}/${r.url.replace(/^data\//, "")}`,
        mirrors: [`${TREZOR_DATA}/${r.url.replace(/^data\//, "")}`],
        sha256: null,
        note,
      };
    });
  }
  if (src.source === "keepkey-releases") return keepkeyList(src.repo);
  return [];
}

// Unpublished bootloaders wltemu makes itself, by model slug and version:
// the release that installs it and the bootloader it is installed over
// (empty: the one the release carries, inflated from its image)
// (src/firmware/sources.rs `TREZOR_DERIVED_BOOTLOADERS`, the same list:
// tests/trezor_web_lists.rs fails when the two differ).
// The page makes them as the CLI does (`derivedBootloader`).
const TREZOR_DERIVED_BOOTLOADERS = {
  t3t1: {
    "2.1.6": { installer: "2.7.2", on: "" },
    "2.1.9": { installer: "2.8.7", on: "2.1.16" },
    "2.1.8": { installer: "2.8.3", on: "2.1.9" },
    "2.1.10": { installer: "2.8.9", on: "2.1.16" },
  },
  t3b1: {
    "2.1.8": { installer: "2.8.3", on: "" },
  },
};

// Bootloaders a Trezor manifest names that are not published, by model slug
// (src/firmware/sources.rs `TREZOR_UNPUBLISHED_BOOTLOADERS`, the same list:
// tests/trezor_web_lists.rs checks it).
const TREZOR_UNPUBLISHED_BOOTLOADERS = {
  t2t1: ["2.0.0", "2.1.6"],
  t2b1: ["2.1.8"],
  t3b1: ["2.1.8"],
  t3t1: ["2.1.6", "2.1.8", "2.1.9", "2.1.10"],
  t3w1: ["2.1.14", "2.1.15", "2.1.17"],
};

// ---- KeepKey --------------------------------------------------------------

// The asset names a release's firmware has had (src/firmware/sources.rs
// `keepkey_release_entries`, the same list): `firmware.keepkey.bin` from 5.4,
// `keepkey_main.bin` before, `keepkey.bin` once (4.0.3), and the bitcoin-only
// build. Bootloader (`bl_*`), white-label (`wl_*`) and other tags carry none.
const KK_ASSETS = {
  "firmware.keepkey.bin": false,
  "keepkey_main.bin": false,
  "keepkey.bin": false,
  "firmware.keepkey.bitcoin-only.bin": true,
};

/**
 * KeepKey's GitHub releases, as `wltemu fw list` gives them: every `v<x.y.z>`
 * release's firmware, GitHub's digest where the asset has one (2026 releases
 * on) and otherwise offered unverified, as the CLI does (KeepKey published
 * no checksums before; docs/firmware.md, *KeepKey*). Bytes through the proxy
 * (GitHub's file host has no CORS).
 */
async function keepkeyList(repo) {
  const rel = await cached(`https://api.github.com/repos/${repo}/releases?per_page=100`, (r) => r.json());
  const out = [];
  for (const r of rel) {
    const version = /^v(\d+(?:\.\d+)*)$/.exec(r.tag_name)?.[1];
    if (r.draft || !version) continue;
    for (const a of r.assets) {
      if (!(a.name in KK_ASSETS)) continue;
      const digest = /^sha256:([0-9a-fA-F]{64})$/.exec(a.digest ?? "")?.[1]?.toLowerCase() ?? null;
      const tags = [digest ? "" : "unverified", KK_ASSETS[a.name] ? "btc" : "", r.prerelease ? "pre" : ""];
      out.push({
        label: version,
        date: (r.published_at ?? "").slice(0, 10),
        url: `${PROXY}/${repo}/${encodeURIComponent(r.tag_name)}/${encodeURIComponent(a.name)}`,
        sha256: digest,
        note: tags.filter(Boolean).join(" "),
      });
    }
  }
  return out;
}

const KK_DIY = "https://raw.githubusercontent.com/keepkey/keepkey-diy/aa76a9e0a68e1fc727eabd4560df74cfaba40083/build_bl2.1.4_release";
const KK_RELEASE = `${PROXY}/keepkey/keepkey-firmware`;
// Each pinned by its SHA-256 (src/firmware/sources.rs `keepkey_boot`, the
// same files and digests: keep the two in step).
const KK_BOOT = {
  bootstrap: { label: "bootstrap (bootloader 2.1.4 build)", url: `${KK_DIY}/bootstrap.bin`, sha256: "8e9b26d3f238a4c75835aaacf5b74e0a4bb8040bf9026b2c274b0f844180f768" },
  variant: { label: "variant.keepkey.bin", url: `${KK_DIY}/variant.keepkey.bin`, sha256: "b03f72ec9be230ca779e2f9d9cab24b49358d72234f99acc054293f52bb69b4c" },
  bl214: { label: "bootloader 2.1.4", url: `${KK_DIY}/bootloader.bin`, sha256: "645c93cf5dd0fb06c4974ff29029a572ca1be93268eb7d16b47817242586c596" },
  bl200: { label: "bootloader 2.0.0 (bl_v2.0.0 blupdater.bin)", url: `${KK_RELEASE}/bl_v2.0.0/blupdater.bin`, sha256: "d4e420756648d45ef804410f2a9e373c23bb88b0cf725ae04b6dcc68f0b9ed04" },
  bootstrap1: { label: "bootstrap 1.x (v4.0.1 bootstrap_main.bin)", url: `${KK_RELEASE}/v4.0.1/bootstrap_main.bin`, sha256: "410d29e9c13394c118021243534da53abfbbc39640626a5b93506d08b931afcb" },
  bl10: { label: "bootloader 1.0.x (v4.0.1 bootloader_main.bin)", url: `${KK_RELEASE}/v4.0.1/bootloader_main.bin`, sha256: "275220c15246e988ef407540483cabb96e73b91e961edefd3a912a6435a07637" },
  bl110: { label: "bootloader 1.1.0 (bl_v1.1.0 blupdater.bin)", url: `${KK_RELEASE}/bl_v1.1.0/blupdater.bin`, sha256: "d7ce979601d2473fac7fbe35093edecf04fe9a1ef2fb8f8e94f1c6f762d9ae88" },
};

/**
 * The boot code `bootloader auto` assembles for KeepKey release `version`
 * (src/firmware/sources.rs `keepkey_boot`, the same rule): bootloader 2.1.4
 * for 7.3 and later, 2.0.0 for 6.1 to 7.2, with the bootstrap and variant
 * built with 2.1.4; 1.1.0 behind the 1.x bootstrap for 5.5 to 6.0, 1.0.x
 * (v4.0.1's) behind it for 1.0 to 5.0. Throws for a release no published
 * bootloader is known to run (5.1 to 5.4).
 */
export function keepkeyBootFiles(version) {
  const [major, minor] = version.split(".").map(Number);
  if (major > 7 || (major === 7 && minor >= 3)) return [KK_BOOT.bootstrap, KK_BOOT.bl214, KK_BOOT.variant];
  if (major === 7 || (major === 6 && minor >= 1)) return [KK_BOOT.bootstrap, KK_BOOT.bl200, KK_BOOT.variant];
  if ((major === 6 && minor === 0) || (major === 5 && minor >= 5)) return [KK_BOOT.bootstrap1, KK_BOOT.bl110];
  if (major >= 1 && (major < 5 || (major === 5 && minor === 0))) return [KK_BOOT.bootstrap1, KK_BOOT.bl10];
  throw new Error(`KeepKey ${version}: no published bootloader known to run it (docs/wallets/keepkey.md)`);
}

/** Whether a model's releases from `src` boot on stock boot code `bootCode` fetches. */
export function needsBootCode(model, src) {
  return src.source === "keepkey-releases" || (STOCK_BOOTLOADER.has(model.id) && ["trezor-data", "github-releases"].includes(src.source));
}

/**
 * The boot code `bootloader auto` means for listed version `v` of `model`, as
 * bytes, every file checked against its pinned SHA-256 where it has one;
 * `log(text, level)` hears what was fetched. A KeepKey's is its bootstrap,
 * bootloader and variant, concatenated (what the emulator takes); a Model
 * T's or a Safe's the bootloader its manifest names, a OneKey's its pinned
 * stock bootloader (`backend.bootloaderAuto` says which).
 */
export async function bootCode(model, v, backend, log = () => {}) {
  if (model.vendor === "keepkey") {
    const files = keepkeyBootFiles(v.label);
    const parts = [];
    for (const f of files) {
      parts.push(await download(f));
      log(`${f.label}: SHA-256 verified`, "info");
    }
    const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
    let at = 0;
    for (const p of parts) {
      all.set(p, at);
      at += p.length;
    }
    return all;
  }
  const auto = await backend.bootloaderAuto(model.id, v.note);
  if (auto?.derived) return derivedBootloader(model, auto.derived, backend, log);
  if (typeof auto !== "string") {
    // A OneKey's: one pinned file (src/firmware/sources.rs
    // `onekey_bootloader_auto`).
    const bytes = await download({ label: auto.file, url: auto.url, sha256: auto.sha256 });
    log(`${auto.file}: the stock bootloader ${auto.version} (${auto.sha256 ? "SHA-256 verified" : "unverified"})`, auto.sha256 ? "info" : "warn");
    return bytes;
  }
  const f = trezorDataFile(auto);
  const bytes = await download(f);
  log(`${f.label}: the bootloader ${v.label} names (unverified: no published checksum)`, "warn");
  return bytes;
}

// Where the page keeps a bootloader it made: Cache Storage, under a key
// that is never fetched (`.invalid`, RFC 6761), with its SHA-256 as first
// made beside it, as the CLI keeps one in its firmware cache
// (`files/trezor/derived/`).
const DERIVED_KEY = (file) => `https://wltemu.invalid/trezor/derived/${file}`;

/**
 * A Trezor bootloader that is not published and that wltemu makes itself
 * (`d` = `{file, version, installer, on}`, what `bootloader auto` answers;
 * src/firmware/sources.rs `TREZOR_DERIVED_BOOTLOADERS`): the release
 * `installer` run over the bootloader `on` (published, or made the same
 * way first) until it has installed the one it carries, read back out of
 * the emulated flash (`backend.deriveBootloader`: in the tab, in a worker of
 * its own; over `wltemu serve`, by the server from the files fetched here),
 * as `wltemu fw` makes it. Kept in this browser's cache after the first
 * time.
 */
export async function derivedBootloader(model, d, backend, log = () => {}) {
  const store = await globalThis.caches?.open("wltemu-firmware").catch(() => null);
  const hit = await store?.match(DERIVED_KEY(d.file)).catch(() => null);
  if (hit) {
    const bytes = new Uint8Array(await hit.arrayBuffer());
    const want = hit.headers.get("x-wltemu-sha256");
    if (want && hex(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))) === want) {
      log(`${d.file}: not published; made in this browser earlier (${d.on ? `installed by ${d.installer} over ${d.on}` : `carried by ${d.installer}`})`, "info");
      return bytes;
    }
    await store.delete(DERIVED_KEY(d.file)).catch(() => {});
  }
  if (!backend.deriveBootloader) {
    throw new Error(`${d.file} is not published, and this backend cannot make it`);
  }
  // The release that installs it, from the model's Trezor listing.
  const src = model.firmware.find((s) => s.source === "trezor-data");
  const iv = src && pickVersion(await listVersions(model, src), d.installer);
  if (!iv) throw new Error(`${d.file}: no published release ${d.installer} to install it`);
  const installer = await download(iv);
  // The bootloader it goes over: published, or made the same way first;
  // none for the one the release carries.
  let base = new Uint8Array(0);
  if (d.on) {
    const under = await backend.bootloaderAuto(model.id, `bootloader ${d.on}`);
    base = under?.derived
      ? await derivedBootloader(model, under.derived, backend, log)
      : await download(trezorDataFile(under));
    log(`${d.file}: not published; running ${d.installer} on bootloader ${d.on} to install it (once: kept in this browser)`, "info");
  } else {
    log(`${d.file}: not published; inflating the one ${d.installer} carries (once: kept in this browser)`, "info");
  }
  const bytes = await backend.deriveBootloader(model.id, d.version, installer, base);
  const sum = hex(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));
  await store?.put(DERIVED_KEY(d.file), new Response(bytes, { headers: { "x-wltemu-sha256": sum } })).catch(() => {});
  log(`${d.file}: ${bytes.length} bytes, ${d.on ? `installed by ${d.installer} over ${d.on}` : `carried by ${d.installer}`} (made in this page)`, "info");
  return bytes;
}

/**
 * A file of Trezor's data tree (`bootloader/t2t1/bootloader-t2t1-2.1.16.bin`,
 * as `bootloader auto` names it), as a downloadable entry: from the
 * `trezor/data` GitHub mirror, data.trezor.io as the fallback. Trezor
 * publishes no checksum for bootloaders either: unverified.
 */
export function trezorDataFile(path) {
  return { label: path.slice(path.lastIndexOf("/") + 1), url: `${TREZOR_GH_MEDIA}/${path}`, mirrors: [`${TREZOR_DATA}/${path}`], sha256: null };
}

/**
 * Models whose published releases boot on their stock bootloader, and need
 * it, as their scenarios' `bootloader auto` (docs/scenarios.md): the Model T
 * and the Safe models on the bootloader their manifest names (from 2.6 the
 * firmware checks the bootloader's header and stops on "Invalid bootloader
 * header" without one; docs/wallets/trezor.md), the OneKey Classic, Touch
 * and Pro on their pinned stock bootloader (docs/wallets/onekey.md). The
 * Model One and the Classic 1S run without (direct boot).
 */
export const STOCK_BOOTLOADER = new Set(["trezor-t2t1", "trezor-t2b1", "trezor-t3b1", "trezor-t3t1", "onekey-classic", "onekey-touch", "onekey-pro"]);

const hex = (b) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");

/** Download and, where the list gave one, check the SHA-256. */
export async function download(v) {
  // Published files never change under their URL: keep them (Cache Storage,
  // when the page has it), so a second run does not fetch again. Checked
  // against the listed SHA-256 below either way.
  const store = await globalThis.caches?.open("wltemu-firmware").catch(() => null);
  let bytes;
  const hit = await store?.match(v.url).catch(() => null);
  if (hit) bytes = new Uint8Array(await hit.arrayBuffer());
  // The listed URL first, then any mirror of the same file: a source the
  // browser cannot reach (blocked, offline) is not the end of the road.
  let last;
  for (const url of bytes ? [] : [v.url, ...(v.mirrors ?? [])]) {
    try {
      const res = await fetch(url);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      bytes = new Uint8Array(await res.arrayBuffer());
      await store?.put(v.url, new Response(bytes)).catch(() => {});
      break;
    } catch (e) {
      last = new Error(`${url}: ${e.message}`);
      console.warn(`${last.message}; trying the next source`);
    }
  }
  if (!bytes) throw last;
  if (v.sha256) {
    const got = hex(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)));
    if (got !== v.sha256) {
      await store?.delete(v.url).catch(() => {});
      throw new Error(`checksum mismatch (got ${got}), refused`);
    }
  }
  return bytes;
}
