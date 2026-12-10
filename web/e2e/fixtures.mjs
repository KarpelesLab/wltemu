// Synthetic firmware images for the browser tests: the same ones the Rust
// tests build (vendor firmware is never committed, CLAUDE.md). Each is a few
// instructions that spin forever, in a container the emulator accepts.

import { createHash, generateKeyPairSync, sign as rsaSign } from "node:crypto";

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

/**
 * A dense code's text: a single-part UR of `n` bytewords (minimal form, two
 * upper-case letters a byte), the shape a phone wallet shows a whole PSBT
 * in. Made up, deterministic (a 32-bit LCG); not a valid CBOR payload,
 * which the camera controls do not need.
 */
export function denseUr(n = 300) {
  const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
  let x = 0x1234_5678;
  let t = "UR:CRYPTO-PSBT/";
  for (let i = 0; i < n * 2; i++) {
    x = (Math.imul(x, 1_103_515_245) + 12_345) >>> 0;
    t += letters[(x >>> 16) % 26];
  }
  return t;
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

/**
 * A Mk4-shaped factory image (tests/coldcard_mk4.rs `factory`): the
 * application at 0x08020000 and a bootloader at 0x08000000 whose reset
 * handler is a `b .` at 0x08000100.
 */
export function mk4Factory() {
  const boot = new Uint8Array(0x104).fill(0xff);
  le32(boot, 0, 0x200a_0000);
  le32(boot, 4, 0x0800_0101);
  boot.set([0xfe, 0xe7], 0x100);
  return dfuse([
    [0x0802_0000, new Uint8Array(16)],
    [0x0800_0000, boot],
  ]);
}

/** The plain build of the same release: the application only. */
export function mk4Plain() {
  return dfuse([[0x0802_0000, new Uint8Array(16)]]);
}

// -- an OpenPGP signer (RFC 4880), for a synthetic Coinkite signatures.txt ----
//
// The page checks Coinkite's list against the pinned release key
// (web/src/firmware/pgp.ts: a v4 RSA key, one v4 canonical-text signature
// over SHA-256). The browser tests build the page with a test key pinned
// instead (`WLTEMU_E2E_COINKITE_KEY`, vite.config.js) and sign their own
// list with it: the page's whole path, signature check included, on
// synthetic files.

const be = (n, bytes) => Uint8Array.from({ length: bytes }, (_, i) => (n / 2 ** (8 * (bytes - 1 - i))) & 0xff);
const cat = (...parts) => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  parts.reduce((at, p) => (out.set(p, at), at + p.length), 0);
  return out;
};

/** A multiprecision integer (RFC 4880 §3.2): its bit count, then its bytes, no leading zeros. */
function mpi(bytes) {
  let i = 0;
  while (i < bytes.length - 1 && bytes[i] === 0) i++;
  const b = bytes.subarray(i);
  const bits = (b.length - 1) * 8 + (32 - Math.clz32(b[0]));
  return cat(be(bits, 2), b);
}

/** A new-format packet (RFC 4880 §4.2.2). */
function packet(tag, body) {
  const n = body.length;
  const len = n < 192 ? [n] : n < 8384 ? [((n - 192) >> 8) + 192, (n - 192) & 0xff] : [255, ...be(n, 4)];
  return cat(Uint8Array.from([0xc0 | tag, ...len]), body);
}

/** RFC 4880 §6.1. */
function crc24(data) {
  let crc = 0xb704ce;
  for (const b of data) {
    crc ^= b << 16;
    for (let i = 0; i < 8; i++) {
      crc <<= 1;
      if (crc & 0x1000000) crc ^= 0x1864cfb;
    }
  }
  return crc & 0xffffff;
}

function armor(kind, data) {
  const b64 = Buffer.from(data).toString("base64").match(/.{1,64}/g).join("\n");
  const crc = Buffer.from(be(crc24(data), 3)).toString("base64");
  return `-----BEGIN ${kind}-----\n\n${b64}\n=${crc}\n-----END ${kind}-----`;
}

/**
 * A fresh RSA signing key: `{armored, fingerprint, clearsign(text)}`, the
 * public key block and v4 fingerprint (lower-case hex) to pin, and a signer
 * of clearsigned messages (RFC 4880 §7) that the key verifies.
 */
export function pgpKey() {
  const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const jwk = publicKey.export({ format: "jwk" });
  const created = 1_765_000_000;
  const body = cat(Uint8Array.from([4]), be(created, 4), Uint8Array.from([1]), mpi(Buffer.from(jwk.n, "base64url")), mpi(Buffer.from(jwk.e, "base64url")));
  const fp = createHash("sha1").update(cat(Uint8Array.from([0x99]), be(body.length, 2), body)).digest();
  const clearsign = (text) => {
    const lines = text.split("\n");
    const canonical = new TextEncoder().encode(lines.map((l) => l.replace(/[ \t]+$/, "")).join("\r\n"));
    const hashed = cat(
      Uint8Array.from([5, 2]), be(created, 4), // signature creation time
      Uint8Array.from([22, 33, 4]), fp, // issuer fingerprint
    );
    const head = cat(Uint8Array.from([4, 0x01, 1, 8]), be(hashed.length, 2), hashed);
    const signed = cat(canonical, head, Uint8Array.from([0x04, 0xff]), be(head.length, 4));
    const digest = createHash("sha256").update(signed).digest();
    const sig = rsaSign("sha256", signed, privateKey);
    const unhashed = cat(Uint8Array.from([9, 16]), fp.subarray(12)); // issuer key ID
    const pkt = packet(2, cat(head, be(unhashed.length, 2), unhashed, digest.subarray(0, 2), mpi(sig)));
    const escaped = lines.map((l) => (l.startsWith("-") ? `- ${l}` : l)).join("\n");
    return `-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\n${escaped}\n${armor("PGP SIGNATURE", pkt)}\n`;
  };
  return { armored: armor("PGP PUBLIC KEY BLOCK", packet(6, body)), fingerprint: fp.toString("hex"), clearsign };
}

/**
 * A Coinkite `signatures.txt` body (`<sha256>  <file>` lines) for `files`,
 * `[name, bytes]`, as the archive lists its builds.
 */
export function coinkiteSums(files) {
  return files.map(([name, bytes]) => `${createHash("sha256").update(bytes).digest("hex")}  ${name}`).join("\n");
}
