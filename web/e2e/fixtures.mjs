// Synthetic firmware images for the browser tests: the same ones the Rust
// tests build (vendor firmware is never committed, CLAUDE.md). Each is a few
// instructions that spin forever, in a container the emulator accepts.

const le32 = (b, o, v) => {
  b[o] = v & 0xff;
  b[o + 1] = (v >>> 8) & 0xff;
  b[o + 2] = (v >>> 16) & 0xff;
  b[o + 3] = (v >>> 24) & 0xff;
};

/**
 * tests/save_state.rs's `TRZF` image for a Trezor Model One (direct boot):
 * vector table, then `b .` at 0x08010500. `variant` changes a byte after the
 * loop: the same machine, another image identity.
 */
export function trzf(variant = 0) {
  const code = new Uint8Array(0x104);
  le32(code, 0, 0x2002_0000);
  le32(code, 4, 0x0801_0501);
  code.set([0xfe, 0xe7], 0x100);
  code[0x102] = variant;
  const h = new Uint8Array(1024 + code.length);
  h.set(new TextEncoder().encode("TRZF"), 0);
  le32(h, 12, code.length);
  h.set([1, 99, 0, 0], 16);
  h.set(new TextEncoder().encode("T1B1"), 24);
  h.set(code, 1024);
  return h;
}

function crc32(bytes) {
  let crc = 0xffffffff;
  for (const b of bytes) {
    crc ^= b;
    for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
  }
  return crc >>> 0;
}

/** A DfuSe file with these `[address, bytes]` elements in one target (ST UM0391). */
export function dfuse(elements) {
  const parts = [];
  for (const [address, data] of elements) {
    const e = new Uint8Array(8 + data.length);
    le32(e, 0, address);
    le32(e, 4, data.length);
    e.set(data, 8);
    parts.push(e);
  }
  const elLen = parts.reduce((n, p) => n + p.length, 0);
  const t = new Uint8Array(274 + elLen);
  t.set(new TextEncoder().encode("Target"), 0);
  le32(t, 266, elLen);
  le32(t, 270, elements.length);
  let o = 274;
  for (const p of parts) {
    t.set(p, o);
    o += p.length;
  }
  const head = new Uint8Array(11);
  head.set(new TextEncoder().encode("DfuSe\x01"), 0);
  le32(head, 6, 11 + t.length);
  head[10] = 1;
  const suffix = new Uint8Array([0, 0, 0x11, 0xdf, 0x83, 0x04, 0x1a, 0x01, ...new TextEncoder().encode("UFD\x10")]);
  const body = new Uint8Array(head.length + t.length + suffix.length);
  body.set(head, 0);
  body.set(t, head.length);
  body.set(suffix, head.length + t.length);
  const f = new Uint8Array(body.length + 4);
  f.set(body, 0);
  le32(f, body.length, crc32(body));
  return f;
}

/** tests/boot_memory.rs's Coldcard Mk3 bootloader: spins at 0x08000100. */
function mk3Bootloader() {
  const bl = new Uint8Array(0x104).fill(0xff);
  le32(bl, 0, 0x2001_8000);
  le32(bl, 4, 0x0800_0101);
  bl.set([0xfe, 0xe7], 0x100);
  return bl;
}

/** A Mk3 release that carries its bootloader. */
export function mk3Release() {
  return dfuse([
    [0x0800_8000, new Uint8Array(64).fill(0x55)],
    [0x0800_0000, mk3Bootloader()],
  ]);
}

/** A Mk3 application alone: it runs on the bootloader in flash. */
export function mk3App() {
  return dfuse([[0x0800_8000, new Uint8Array(16)]]);
}

/** tests/passport.rs's image: `SSAP` header, code linked at 0x08020800 (a `b .`). */
export function passport() {
  const code = new Uint8Array(0x44);
  le32(code, 0, 0x2408_0000);
  le32(code, 4, 0x0802_0841);
  code.set([0xfe, 0xe7], 0x40);
  const f = new Uint8Array(0x800 + code.length);
  f.set(new TextEncoder().encode("SSAP"), 0);
  f.set(new TextEncoder().encode("Dec 06, 2026"), 8);
  f.set(new TextEncoder().encode("0.0.1"), 0x16);
  le32(f, 0x1e, code.length);
  f.set(code, 0x800);
  return f;
}

/** tests/specter.rs's image: a vector table at 0x08000000, every vector a `b .` at 0x08000040. */
export function specter() {
  const f = new Uint8Array(0x44);
  le32(f, 0, 0x2005_0000);
  for (let v = 1; v < 16; v++) le32(f, v * 4, 0x0800_0041);
  f.set([0xfe, 0xe7], 0x40);
  return f;
}

/**
 * A BitBox02 application, unsigned: the vector table the board checks for
 * (src/wallet/bitbox.rs `application`: stack in SRAM, reset in the
 * application's flash at 0x10000), every vector a `b .` at 0x00010040.
 */
export function bitbox02() {
  const f = new Uint8Array(0x44);
  le32(f, 0, 0x2001_0000);
  for (let v = 1; v < 16; v++) le32(f, v * 4, 0x0001_0041);
  f.set([0xfe, 0xe7], 0x40);
  return f;
}

/**
 * tests/onekey_boards.rs's OneKey Touch release stand-in (direct boot):
 * the `OKTV` vendor header, the `OKTF` image header, then code with its
 * vector table at +0x200 and `b .` at 0x08060e00, padded to 2 MiB.
 */
export function oktf() {
  const code = new Uint8Array(0x20_0000).fill(0xab);
  code.fill(0, 0, 0x400);
  le32(code, 0x200, 0x2002_0000);
  for (let i = 0; i < 16; i++) le32(code, 0x204 + 4 * i, 0x0806_0e00 | 1);
  code.set([0xfe, 0xe7], 0x400);
  const f = new Uint8Array(0x600 + 1024 + code.length);
  f.set(new TextEncoder().encode("OKTV"), 0);
  le32(f, 4, 0x600);
  f.set(new TextEncoder().encode("OKTF"), 0x600);
  le32(f, 0x600 + 12, code.length);
  f.set(code, 0x600 + 1024);
  return f;
}

/** A ZIP of `[name, bytes]` files, stored (no compression): APPNOTE.TXT 4.3. */
export function zip(entries) {
  const enc = new TextEncoder();
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const [name, data] of entries) {
    const n = enc.encode(name);
    const crc = (crc32(data) ^ 0xffffffff) >>> 0; // crc32() is DfuSe's, uninverted
    const l = new Uint8Array(30 + n.length + data.length);
    le32(l, 0, 0x04034b50);
    l[4] = 20;
    le32(l, 14, crc);
    le32(l, 18, data.length);
    le32(l, 22, data.length);
    l[26] = n.length & 0xff;
    l[27] = n.length >> 8;
    l.set(n, 30);
    l.set(data, 30 + n.length);
    const c = new Uint8Array(46 + n.length);
    le32(c, 0, 0x02014b50);
    c[4] = 20;
    c[6] = 20;
    le32(c, 16, crc);
    le32(c, 20, data.length);
    le32(c, 24, data.length);
    c[28] = n.length & 0xff;
    c[29] = n.length >> 8;
    le32(c, 42, offset);
    c.set(n, 46);
    locals.push(l);
    centrals.push(c);
    offset += l.length;
  }
  const cdLen = centrals.reduce((s, c) => s + c.length, 0);
  const end = new Uint8Array(22);
  le32(end, 0, 0x06054b50);
  end[8] = end[10] = entries.length;
  le32(end, 12, cdLen);
  le32(end, 16, offset);
  const out = new Uint8Array(offset + cdLen + 22);
  let o = 0;
  for (const p of [...locals, ...centrals, end]) {
    out.set(p, o);
    o += p.length;
  }
  return out;
}
