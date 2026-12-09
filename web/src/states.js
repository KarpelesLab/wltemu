// Named save states kept in this browser (IndexedDB), and the firmware
// images they were taken on, so a saved state can be loaded even after
// another image was opened. Nothing leaves the browser.
//
// Four stores:
//   states    {id, name, model, image, created, size, bytes}   image: the
//             state's image identity (src/wallet/state.rs, Identity::image)
//   images    {image, name, bytes, boot, remote?}              keyed by identity
//   prefixes  {name, salt, model, scenario, created, used, size, bytes}
//             the prefix cache of in-tab scenario runs (`checkpoint`,
//             docs/automation.md "Prefix states"), keyed by the name the
//             library gives a key (src/drive/script.rs, prefix_name): the
//             CLI's file name, salted with this build's wltemu.wasm hash
//   files     {key, name, label, created, size, bytes}             files a
//             scenario run reads that the user chose (a `trezor upload`
//             image, a `resources` package: src/wasm/scenarios.rs `needs`),
//             keyed `<model>/<name>` as the library gives the key
//
// An image's bytes are stored when the page itself holds them (a file or a
// download in the tab). One a local server fetched (`wltemu serve`) stays
// on the server: only where it came from is kept (`remote`, `{source, file,
// bootloader}`, its `firmwareFetch`; bytes and boot null), and the server
// fetches it again, from its cache, to re-open it.

const DB = "wltemu";
const VERSION = 3;

let db = null;

function open() {
  if (db) return db;
  db = new Promise((resolve, reject) => {
    const req = indexedDB.open(DB, VERSION);
    req.onupgradeneeded = () => {
      const d = req.result;
      if (!d.objectStoreNames.contains("states")) {
        const s = d.createObjectStore("states", { keyPath: "id", autoIncrement: true });
        s.createIndex("model", "model");
      }
      if (!d.objectStoreNames.contains("images")) d.createObjectStore("images", { keyPath: "image" });
      if (!d.objectStoreNames.contains("prefixes")) d.createObjectStore("prefixes", { keyPath: "name" });
      if (!d.objectStoreNames.contains("files")) d.createObjectStore("files", { keyPath: "key" });
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("IndexedDB unavailable"));
  });
  return db;
}

async function tx(store, mode, fn) {
  const d = await open();
  return new Promise((resolve, reject) => {
    const t = d.transaction(store, mode);
    const r = fn(t.objectStore(store));
    t.oncomplete = () => resolve(r?.result);
    t.onerror = () => reject(t.error);
    t.onabort = () => reject(t.error ?? new Error("IndexedDB transaction aborted"));
  });
}

/** Keep a state: `{name, model, image, bytes}`. */
export function putState(s) {
  return tx("states", "readwrite", (st) => st.add({ ...s, created: Date.now(), size: s.bytes.length }));
}

/** The states of `model`, newest first, without their bytes. */
export async function listStates(model) {
  const all = await tx("states", "readonly", (st) => st.index("model").getAll(model));
  return all.map(({ bytes, ...rest }) => rest).sort((a, b) => b.created - a.created);
}

/** One state, with its bytes. */
export function getState(id) {
  return tx("states", "readonly", (st) => st.get(id));
}

/** Forget a state, and the image it was taken on once no state needs it. */
export async function deleteState(id) {
  await tx("states", "readwrite", (st) => st.delete(id));
  await pruneImages();
}

/** Every state, all models, without their bytes. */
export async function allStates() {
  const all = await tx("states", "readonly", (st) => st.getAll());
  return all.map(({ bytes, ...rest }) => rest).sort((a, b) => b.created - a.created);
}

/**
 * Every image kept, without its bytes: `{image, name, remote, size, refs}`, `size`
 * the bytes it holds (bootloader included), `refs` how many states need it.
 */
export async function allImages() {
  const [imgs, states] = await Promise.all([tx("images", "readonly", (st) => st.getAll()), allStates()]);
  return imgs.map(({ image, name, bytes, boot, remote }) => ({
    image,
    name,
    remote: !!remote,
    size: (bytes?.length ?? 0) + (boot?.length ?? 0),
    refs: states.filter((s) => s.image === image).length,
  }));
}

export function deleteImage(image) {
  return tx("images", "readwrite", (st) => st.delete(image));
}

/** Drop every image no state was taken on; the number dropped. */
export async function pruneImages() {
  const unused = (await allImages()).filter((i) => i.refs === 0);
  if (unused.length) await tx("images", "readwrite", (st) => unused.forEach((i) => st.delete(i.image)));
  return unused.length;
}

/** The browser's figures for this origin: `{usage, quota}` in bytes, or null. */
export async function estimate() {
  try {
    return (await navigator.storage?.estimate?.()) ?? null;
  } catch {
    return null;
  }
}

/** Keep the image a state was taken on: `{image, name, bytes, boot}` or `{image, name, remote}`. */
export function putImage(img) {
  return tx("images", "readwrite", (st) => st.put(img));
}

/** The image with this identity, if this browser kept it. */
export function getImage(image) {
  return tx("images", "readonly", (st) => st.get(image));
}

/** Offer `bytes` as a download called `name`. */
export function downloadBytes(name, bytes) {
  const url = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

// -- the prefix cache of in-tab scenario runs ----------------------------------

/** The size the prefix cache is pruned to, least recently used first. */
export const PREFIX_CAP = 512 << 20;

/** Every prefix state kept, without its bytes, most recently used first. */
export async function allPrefixes() {
  const out = [];
  await tx("prefixes", "readonly", (st) => {
    const r = st.openCursor();
    r.onsuccess = () => {
      const c = r.result;
      if (!c) return;
      const { bytes, ...rest } = c.value;
      out.push(rest);
      c.continue();
    };
    return null;
  });
  return out.sort((a, b) => b.used - a.used);
}

/**
 * The states kept under these names (`[{name, bytes}]`, those found), each
 * marked used now.
 */
export async function getPrefixes(names) {
  const found = [];
  await tx("prefixes", "readwrite", (st) => {
    for (const n of names) {
      const r = st.get(n);
      r.onsuccess = () => {
        if (!r.result) return;
        found.push({ name: n, bytes: r.result.bytes });
        st.put({ ...r.result, used: Date.now() });
      };
    }
    return null;
  });
  return found;
}

/**
 * Keep a prefix state `{name, salt, model, scenario, bytes}`, then prune:
 * other builds' states go (a page runs one build; they are never found
 * again), then the least recently used above `PREFIX_CAP`.
 */
export async function putPrefix(p) {
  const now = Date.now();
  await tx("prefixes", "readwrite", (st) => st.put({ ...p, created: now, used: now, size: p.bytes.length }));
  return prunePrefixes(p.salt);
}

/** Drop states of builds other than `salt`, then the least recently used above the cap; how many went. */
export async function prunePrefixes(salt, cap = PREFIX_CAP) {
  const all = await allPrefixes();
  const drop = [];
  let total = 0;
  for (const p of all) {
    if (salt && p.salt !== salt) drop.push(p.name);
    else if (total + p.size > cap) drop.push(p.name);
    else total += p.size;
  }
  if (drop.length) await tx("prefixes", "readwrite", (st) => drop.forEach((n) => st.delete(n)));
  return drop.length;
}

/** Forget every prefix state. */
export function clearPrefixes() {
  return tx("prefixes", "readwrite", (st) => st.clear());
}

// -- files scenario runs read (in-tab runs) ----------------------------------

/** Keep a file the user chose for a scenario run: `{key, name, label, bytes}`. */
export function putFile(f) {
  return tx("files", "readwrite", (st) => st.put({ ...f, created: Date.now(), size: f.bytes.length }));
}

/** The file kept under `key`, with its bytes, or undefined. */
export function getFile(key) {
  return tx("files", "readonly", (st) => st.get(key));
}

/** Every file kept, without its bytes. */
export async function allFiles() {
  const out = [];
  await tx("files", "readonly", (st) => {
    const r = st.openCursor();
    r.onsuccess = () => {
      const c = r.result;
      if (!c) return;
      const { bytes, ...rest } = c.value;
      out.push(rest);
      c.continue();
    };
    return null;
  });
  return out.sort((a, b) => a.key.localeCompare(b.key));
}

/** Forget the file kept under `key`. */
export function deleteFile(key) {
  return tx("files", "readwrite", (st) => st.delete(key));
}
