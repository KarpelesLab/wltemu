// Firmware listings and downloads, per catalog `firmware.source`.
// docs/firmware.md has the sources and why each URL is the one it is.

const CC_REPO = "TibaneLabs/coldcard-firmware-archive";
const HOUR = 3600_000;

// The GitHub API allows 60 unauthenticated requests an hour; listings are
// cached in localStorage so browsing models does not burn through them.
async function cachedJson(url) {
  const key = `wltemu:${url}`;
  try {
    const hit = JSON.parse(localStorage.getItem(key) ?? "null");
    if (hit && Date.now() - hit.at < HOUR) return hit.data;
  } catch { /* corrupt entry: refetch */ }
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  const data = await res.json();
  try { localStorage.setItem(key, JSON.stringify({ at: Date.now(), data })); } catch { /* full */ }
  return data;
}

// <UTC timestamp>-v<version>[-<board>]-coldcard[-factory].dfu
// (src/firmware/sources.rs parse_coldcard_name, same rules)
function parseColdcard(name) {
  const m = /^(\d{4}-\d{2}-\d{2}T\d{4})-v([^-]+)(?:-([a-z0-9]+))?-coldcard(-factory)?\.dfu$/.exec(name);
  return m && { timestamp: m[1], version: m[2], board: m[3] ?? "", factory: !!m[4] };
}

/**
 * @returns {Promise<Array<{version, label, date, url, browser: boolean, note?}>>}
 *   newest first. `browser: false` means the page cannot download it itself
 *   (no CORS): the user downloads `url` and drops the file in.
 */
export async function listVersions(model) {
  const src = model.firmware;
  if (src.source === "coldcard-archive") {
    const files = await cachedJson(`https://api.github.com/repos/${CC_REPO}/contents/${src.dir}`);
    return files
      .map((f) => ({ f, p: parseColdcard(f.name) }))
      .filter(({ p }) => p && p.board === src.tag)
      .map(({ f, p }) => ({
        version: p.version,
        label: p.factory ? `${p.version} (factory)` : p.version,
        date: p.timestamp.slice(0, 10),
        // LFS: media.githubusercontent.com serves the object, raw.* the pointer.
        url: `https://media.githubusercontent.com/media/${CC_REPO}/main/${src.dir}/${f.name}`,
        browser: true,
      }))
      .sort((a, b) => b.date.localeCompare(a.date));
  }
  if (src.source === "trezor-data") {
    const rel = await cachedJson(`https://data.trezor.io/firmware/${src.slug}/releases.json`);
    return rel.map((r) => ({
      version: r.version.join("."),
      label: r.version.join("."),
      date: "",
      url: `https://data.trezor.io/${r.url.replace(/^data\//, "")}`,
      browser: true,
      note: `bootloader ${r.bootloader_version?.join(".") ?? "?"}`,
    }));
  }
  if (src.source === "github-releases") {
    const rel = await cachedJson(`https://api.github.com/repos/${src.repo}/releases?per_page=100`);
    const out = [];
    for (const r of rel) {
      for (const a of r.assets) {
        if (!a.name.startsWith(src.prefix) || a.name.includes("thd89")) continue;
        // Tags: `touch/v4.12.0`, `v4.21.0`, `v4.21.0-btc` (Bitcoin-only build).
        const version = r.tag_name.replace(/^.*\//, "").replace(/^v/, "").replace(/-btc$/, "");
        out.push({
          version,
          label: a.name.includes("-btc") ? `${version} (btc-only)` : version,
          date: (r.published_at ?? "").slice(0, 10),
          url: a.browser_download_url,
          browser: false,
        });
      }
    }
    return out;
  }
  return [];
}

export async function download(url) {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return new Uint8Array(await res.arrayBuffer());
}
