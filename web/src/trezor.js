// The Trezor wire protocol, from the page's side: the schema wltemu exports
// (src/drive/trezor/live.rs, `schema`), forms built from it, the JSON a send
// takes, the history entries it gives back, and a *host*: the session on the
// running wallet, over either backend.
//
//   server  `trezor*` calls, new history pushed as {push: "trezor"}
//   wasm    `wltemu_trezor`, history polled (the tab runs the emulator, so a
//           poll after a run slice sees everything)
//
// docs/automation.md, "The Trezor host panel", is the protocol.

/** Index a schema: `{messages, enums, msg(name), en(name), wire}`. */
export function indexSchema(s) {
  const msgs = new Map(s.messages.map((m) => [m.name, m]));
  const enums = new Map(s.enums.map((e) => [e.name, e]));
  return {
    ...s,
    msg: (n) => msgs.get(n),
    en: (n) => enums.get(n),
    // Messages that travel on their own, by name.
    wire: s.messages.filter((m) => m.wireId !== null).sort((a, b) => a.name.localeCompare(b.name)),
  };
}

// -- BIP-32 paths ------------------------------------------------------------

const H = 0x80000000;

/** `[2147483732, 0, 1]` -> `m/84'/0/1` */
export function pathText(ns) {
  return ["m", ...ns.map((n) => (n >= H ? `${n - H}'` : `${n}`))].join("/");
}

/** `m/84h/0'/0/1` -> numbers, or null when it is not a path. */
export function parsePath(p) {
  const parts = p.trim().split("/");
  if (parts[0] !== "m") return null;
  const out = [];
  for (const x of parts.slice(1)) {
    const m = /^(\d+)(['hH]?)$/.exec(x);
    if (!m || Number(m[1]) >= H) return null;
    out.push(Number(m[1]) + (m[2] ? H : 0));
  }
  return out;
}

/** The script type a path's purpose implies (BIP-44/49/84/86). */
export function scriptTypeFor(path) {
  const ns = parsePath(path) ?? [];
  return { [44 + H]: "SPENDADDRESS", [49 + H]: "SPENDP2SHWITNESS", [84 + H]: "SPENDWITNESS", [86 + H]: "SPENDTAPROOT" }[ns[0]] ?? "SPENDADDRESS";
}

export const PATHS = [
  ["m/44'/0'/0'/0/0", "BIP-44 legacy, first address"],
  ["m/49'/0'/0'/0/0", "BIP-49 wrapped segwit"],
  ["m/84'/0'/0'/0/0", "BIP-84 native segwit"],
  ["m/86'/0'/0'/0/0", "BIP-86 taproot"],
  ["m/84'/0'/0'", "BIP-84 account"],
  ["m/44'/60'/0'/0/0", "Ethereum, first account"],
];

// -- forms -------------------------------------------------------------------
//
// A form's state mirrors the message: per field a raw string (scalars; a
// repeated integer is one string, a path or a comma list), `{hex, v}` for
// bytes, `null` or a nested state for a message, and an array of those for
// another repeated field. `toFields` turns it into the JSON a send takes.

export function emptyState(schema, msgName) {
  const st = {};
  for (const f of schema.msg(msgName)?.fields ?? []) st[f.name] = emptyField(f);
  return st;
}

export function emptyField(f, element = false) {
  if (f.repeated && !element) return f.type === "uint" || f.type === "sint" ? "" : [];
  if (f.type === "bytes") return { hex: false, v: "" };
  if (f.type === "message") return null;
  return "";
}

/** The `fields` object of a send, from a form state; throws on bad input. */
export function toFields(schema, msgName, st) {
  const out = {};
  for (const f of schema.msg(msgName)?.fields ?? []) {
    const v = st[f.name];
    if (f.repeated && (f.type === "uint" || f.type === "sint")) {
      const s = (v ?? "").trim();
      if (!s) continue;
      out[f.name] = s.startsWith("m") ? s : s.split(/[\s,]+/).filter(Boolean).map((x) => intText(f, x));
    } else if (f.repeated) {
      if (v?.length) out[f.name] = v.map((e) => element(schema, f, e)).filter((e) => e !== undefined);
    } else {
      const e = element(schema, f, v);
      if (e !== undefined) out[f.name] = e;
    }
  }
  return out;
}

function intText(f, x) {
  if (!/^(-?\d+|0x[0-9a-fA-F]+)$/.test(x)) throw new Error(`${f.name}: ${x} is not an integer`);
  return x;
}

function element(schema, f, v) {
  switch (f.type) {
    case "message":
      return v ? toFields(schema, f.ref, v) : undefined;
    case "bytes":
      if (!v?.v) return undefined;
      return v.hex ? v.v.replace(/\s+/g, "") : { text: v.v };
    case "bool":
      return v === "" || v === undefined ? undefined : v === "true";
    case "uint":
    case "sint":
      return v === "" || v === undefined ? undefined : intText(f, String(v).trim());
    default: // string, enum
      return v === "" || v === undefined ? undefined : v;
  }
}

/** A form state from history fields (to edit and send again). */
export function stateFrom(schema, msgName, fields) {
  const st = emptyState(schema, msgName);
  const defs = schema.msg(msgName)?.fields ?? [];
  for (const x of fields) {
    const f = defs.find((d) => d.name === x.name);
    if (!f) continue;
    const v = valueState(schema, f, x);
    if (f.repeated && (f.type === "uint" || f.type === "sint")) {
      const ns = fields.filter((y) => y.name === f.name).map((y) => y.value);
      st[f.name] = f.name.endsWith("address_n") && ns.every((n) => typeof n === "number") ? pathText(ns) : ns.join(", ");
    } else if (f.repeated) st[f.name].push(v);
    else st[f.name] = v;
  }
  return st;
}

function valueState(schema, f, x) {
  switch (x.type) {
    case "message":
      return stateFrom(schema, f.ref, x.value);
    case "bytes": {
      const text = utf8(x.value);
      return text !== null ? { hex: false, v: text } : { hex: true, v: x.value };
    }
    case "bool":
      return String(x.value);
    case "enum":
      return x.value ?? String(x.number);
    default:
      return String(x.value);
  }
}

/** Hex as printable UTF-8 text, or null. */
export function utf8(hex) {
  if (!hex) return "";
  const b = new Uint8Array(hex.match(/../g).map((h) => parseInt(h, 16)));
  try {
    const s = new TextDecoder("utf-8", { fatal: true }).decode(b);
    return /^[\P{C}\n\t]*$/u.test(s) ? s : null;
  } catch {
    return null;
  }
}

// -- history -----------------------------------------------------------------

/**
 * Fields for display: a repeated integer field named `*address_n` folded
 * into one path row.
 */
export function displayFields(fields) {
  const out = [];
  for (const x of fields) {
    const prev = out.at(-1);
    if (x.name.endsWith("address_n") && x.type === "int") {
      if (prev?.name === x.name && prev.type === "path") prev.ns.push(x.value);
      else out.push({ name: x.name, type: "path", ns: [x.value] });
    } else out.push(x);
  }
  return out.map((x) => (x.type === "path" ? { ...x, value: pathText(x.ns) } : x));
}

/** A message's fields on one line, paths folded: `address_n: m/84'/0'/0'/0/0, ...`. */
export function brief(fields) {
  return displayFields(fields)
    .map((f) => {
      switch (f.type) {
        case "message":
          return `${f.name}: {${brief(f.value)}}`;
        case "string":
          return `${f.name}: "${f.value}"`;
        case "bytes": {
          const t = utf8(f.value);
          return `${f.name}: ${t ? JSON.stringify(t) : f.value.length > 40 ? `${f.value.slice(0, 40)}…` : f.value}`;
        }
        case "enum":
          return `${f.name}: ${f.value ?? f.number}`;
        default:
          return `${f.name}: ${f.value}`;
      }
    })
    .join(", ");
}

/** The one-line gist of an answer worth showing big: an address, a key. */
export function gist(entry) {
  const f = (n) => entry.fields.find((x) => x.name === n)?.value;
  switch (entry.name) {
    case "Address":
      return f("address");
    case "PublicKey":
      return f("xpub");
    case "MessageSignature":
      return f("address") && `${f("address")} · ${f("signature")}`;
    case "Features":
      return [f("vendor"), [f("major_version"), f("minor_version"), f("patch_version")].join("."), f("label")].filter(Boolean).join(" · ");
    case "Failure":
      return f("message");
    case "Success":
      return f("message");
    default:
      return "";
  }
}

// -- the host ----------------------------------------------------------------

/**
 * A Trezor host session on the backend's running wallet. `onEntries(list)`
 * gets new history entries as they come; `onState({session, autoAck,
 * passphrase})` the session's state.
 */
export class TrezorHost {
  #b;
  #next = 0;
  #off = null;
  #poll = 0;

  constructor(backend, { onEntries, onState }) {
    this.#b = backend;
    this.onEntries = onEntries;
    this.onState = onState;
    if (backend.kind === "server") {
      this.#off = backend.on("trezor", (m) => this.#take(m));
    }
  }

  get available() {
    return typeof this.#b.trezor === "function" && this.#b.trezorAvailable !== false;
  }

  async schema() {
    return indexSchema(await this.#b.trezor("trezorSchema"));
  }

  /** Attach (or reconfigure): `{autoAck, passphrase}`. */
  async start(opts) {
    const h = await this.#b.trezor("trezorStart", opts);
    this.onState(h);
    this.#take(h);
    this.#startPolling();
  }

  async stop() {
    this.#stopPolling();
    this.onState(await this.#b.trezor("trezorStop"));
  }

  /** Send `name` with `fields` (the JSON a send takes); its history index. */
  async send(name, fields) {
    const r = await this.#b.trezor("trezorSend", { name, fields });
    if (this.#b.kind !== "server") await this.refresh();
    return r.index;
  }

  /** Everything from the start (after a reconnect, or to resync). */
  async reload() {
    this.#next = 0;
    const h = await this.#b.trezor("trezorHistory", { from: 0 });
    this.onState(h);
    if (h.session) {
      this.#take(h, true);
      this.#startPolling();
    }
    return h;
  }

  async refresh() {
    try {
      const h = await this.#b.trezor("trezorHistory", { from: this.#next });
      if (!h.session) {
        this.#stopPolling();
        this.onState(h);
      } else this.#take(h);
    } catch {
      this.#stopPolling();
    }
  }

  #take(h, reset = false) {
    if (!h.entries?.length) return;
    const fresh = h.entries.filter((e) => e.index >= this.#next);
    this.#next = h.next;
    if (fresh.length || reset) this.onEntries(fresh, reset);
  }

  // The tab has no pushes: read the history ten times a second.
  #startPolling() {
    if (this.#b.kind !== "server" && !this.#poll) this.#poll = setInterval(() => this.refresh(), 100);
  }

  #stopPolling() {
    clearInterval(this.#poll);
    this.#poll = 0;
  }

  dispose() {
    this.#stopPolling();
    this.#off?.();
  }
}
