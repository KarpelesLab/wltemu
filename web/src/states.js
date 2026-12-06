// Named save states kept in this browser (IndexedDB), and the firmware
// images they were taken on, so a saved state can be loaded even after
// another image was opened. Nothing leaves the browser.
//
// Two stores:
//   states  {id, name, model, image, created, size, bytes}   image: the
//           state's image identity (src/wallet/state.rs, Identity::image)
//   images  {image, name, bytes, boot}                       keyed by identity
//
// An image is stored only when the page itself holds its bytes (a file or
// a download in the tab); one the local server fetched stays on the server,
// and its states load while that image is open.

const DB = "wltemu";
const VERSION = 1;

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
 * Every image kept, without its bytes: `{image, name, size, refs}`, `size`
 * the bytes it holds (bootloader included), `refs` how many states need it.
 */
export async function allImages() {
  const [imgs, states] = await Promise.all([tx("images", "readonly", (st) => st.getAll()), allStates()]);
  return imgs.map(({ image, name, bytes, boot }) => ({
    image,
    name,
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

/** Keep the image a state was taken on: `{image, name, bytes, boot}`. */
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
