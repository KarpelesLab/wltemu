#!/usr/bin/env python3
"""Black-box extractor of the Trezor wire-protocol schema from a published
Trezor core firmware image (update image, no bootloader).

Usage: python3 -I extract.py IMAGE.bin [OUT.json]

Only the binary is used. See FORMAT.md for the decoded layout.
stdlib only.
"""
import json
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from qs import BASE, load_qstrs  # noqa: E402
from frozen import find_frozen_modules, module_int_assignments  # noqa: E402

TYPES = {0: "uint32", 1: "sint32", 2: "uint64", 3: "sint64",
         4: "bool", 5: "bytes", 6: "string", 7: "enum", 8: "msg"}
F_REQUIRED, F_REPEATED, F_X20 = 0x80, 0x40, 0x20


def uvarint(b, i):
    v = s = 0
    while True:
        c = b[i]
        i += 1
        v |= (c & 0x7F) << s
        s += 7
        if not c & 0x80:
            return v, i


def find_wire_table(b, mt_q):
    """Run of 6-byte entries (u16 qstr 'MessageType', u16 wire_id, u16 msg_off)."""
    pat = struct.pack("<H", mt_q)
    best = (0, 0)
    i = b.find(pat)
    while i >= 0:
        if i % 2 == 0:
            n, o = 0, i
            while struct.unpack_from("<H", b, o)[0] == mt_q:
                n += 1
                o += 6
            if n > best[1]:
                best = (i, n)
        i = b.find(pat, i + 1)
    return best


def find_name_table(b, names, end):
    """Sorted run of (u16 qstr, u16 msg_off) pairs ending at `end`."""
    o, prev = end - 4, 1 << 16
    while o > 0:
        q, _ = struct.unpack_from("<HH", b, o)
        if q >= prev or q >= len(names) or not names[q][:1].isupper():
            break
        prev = q
        o -= 4
    return o + 4


def parse_msg(b, o):
    nf, nd, wire = struct.unpack_from("<BBH", b, o)
    p = o + 4
    fields = []
    for _ in range(nf):
        tag, ty, ref, nq = struct.unpack_from("<BBHH", b, p)
        fields.append((tag, ty, ref, nq))
        p += 6
    defaults = b[p:p + nd]
    p += nd
    p += p & 1  # entries are 2-byte aligned
    return nf, nd, wire, fields, defaults, p


def decode_defaults(blob, fmap):
    out, i = {}, 0
    while i < len(blob):
        tag, i = uvarint(blob, i)
        ty = fmap[tag][1] & 0x0F
        if ty in (5, 6):
            ln, i = uvarint(blob, i)
            raw = blob[i:i + ln]
            i += ln
            out[tag] = raw.decode("utf-8") if ty == 6 else raw.hex()
        else:
            v, i = uvarint(blob, i)
            if ty == 4:
                v = bool(v)
            elif ty in (1, 3):
                v = (v >> 1) ^ -(v & 1)  # [?] zigzag assumed, no such default seen
            out[tag] = v
    return out


def main():
    img = sys.argv[1]
    out = sys.argv[2] if len(sys.argv) > 2 else "trezor-schema.json"
    b = open(os.path.expanduser(img), "rb").read()
    names, pools = load_qstrs(b)
    qidx = {n: i for i, n in enumerate(names)}

    # Python side: frozen enum modules trezor/enums/*.py
    mods = find_frozen_modules(b, names)
    py_enums = {}
    for k, v in mods.items():
        if k.startswith("trezor/enums/") and not k.endswith("__init__.py"):
            py_enums[k[len("trezor/enums/"):-3]] = module_int_assignments(b, names, v)

    # Rust side tables
    wt_off, wt_n = find_wire_table(b, qidx["MessageType"])
    nt_off = find_name_table(b, names, wt_off)
    name_tab = [struct.unpack_from("<HH", b, o) for o in range(nt_off, wt_off, 4)]
    wire_tab = [struct.unpack_from("<HHH", b, wt_off + 6 * i)[1:] for i in range(wt_n)]
    off2name = {off: names[q] for q, off in name_tab}
    maxoff = max(off2name)

    # Locate message blob base B and enum blob E: the enum blob (one
    # u16-count-prefixed u16 list per enum, sorted by enum name) must end
    # exactly at the name table.
    enum_names = sorted(k for k in py_enums if k != "MessageType")
    B = E = None
    for cand in range(nt_off - 2, max(0, nt_off - 0x10000), -2):
        o = cand + maxoff
        if o + 4 > nt_off:
            continue
        *_, e = parse_msg(b, o)
        p, k = e, 0
        while p < nt_off and k < 1000:
            n = struct.unpack_from("<H", b, p)[0]
            p += 2 + 2 * n
            k += 1
        if p == nt_off and k == len(enum_names):
            # sanity: first message parses with valid field-name qstrs
            ok = all(nq < len(names) for (_, _, _, fs, _, _) in [parse_msg(b, cand)] for (_, _, _, nq) in fs)
            if ok:
                B, E = cand, e
                break
    assert B is not None, "message blob base not found"

    enum_blob = []
    p = E
    while p < nt_off:
        n = struct.unpack_from("<H", b, p)[0]
        enum_blob.append((p - E, list(struct.unpack_from("<%dH" % n, b, p + 2))))
        p += 2 + 2 * n
    enumref = {}
    enums = {}
    enum_notes = {}
    for (off, vals), en in zip(enum_blob, enum_names):
        py = py_enums[en]
        pyvals = set(py.values())
        assert pyvals <= set(vals), en
        enumref[off] = en
        enums[en] = dict(sorted(py.items(), key=lambda kv: kv[1]))
        extra = sorted(set(vals) - pyvals)
        if extra:
            enum_notes[en] = {"rust_only_values": extra}
    # MessageType is not in the Rust enum blob; take it from Python
    enums["MessageType"] = dict(sorted(py_enums["MessageType"].items(), key=lambda kv: kv[1]))

    wire_by_off = {}
    for wire, off in wire_tab:
        wire_by_off.setdefault(off, []).append(wire)

    messages = {}
    for q, off in sorted(name_tab, key=lambda x: x[1]):
        nm = names[q]
        nf, nd, wire, fields, dblob, _ = parse_msg(b, B + off)
        fmap = {t: (names[nq], ty) for t, ty, _, nq in fields}
        dflt = decode_defaults(dblob, fmap)
        fl = []
        for tag, ty, ref, nq in fields:
            base = ty & 0x0F
            t = TYPES.get(base, "unknown%d" % base)
            if base == 7:
                t = "enum:" + enumref[ref]
            elif base == 8:
                t = "msg:" + off2name[ref]
            f = {"name": names[nq], "tag": tag, "type": t,
                 "label": "required" if ty & F_REQUIRED else
                          "repeated" if ty & F_REPEATED else "optional"}
            if ty & F_X20:
                f["flag_0x20"] = True
            if ty & ~(F_REQUIRED | F_REPEATED | F_X20 | 0x0F):
                f["unknown_flags"] = hex(ty)
            if tag in dflt:
                f["default"] = dflt[tag]
            fl.append(f)
        m = {}
        if wire & 0x7FFF != 0x7FFF:
            m["wire_id"] = wire
            tab = wire_by_off.get(off)
            if tab != [wire]:
                # e.g. the TxAck* wrappers: header carries TxAck's id (22),
                # but the wire->message lookup table has no entry for 22
                m["wire_id_not_in_lookup_table"] = True
        elif wire != 0x7FFF:
            m["header_wire_raw"] = hex(wire)  # 0xffff seen: [?] experimental
        m["fields"] = fl
        messages[nm] = m

    # cross-check wire ids with Python's MessageType enum
    mt = py_enums["MessageType"]
    mismatches = [(n, m["wire_id"], mt.get(n)) for n, m in messages.items()
                  if "wire_id" in m and mt.get(n) != m["wire_id"]
                  and not m.get("wire_id_not_in_lookup_table")]
    shared = {n: m["wire_id"] for n, m in messages.items()
              if m.get("wire_id_not_in_lookup_table")}
    py_only = sorted(n for n in mt if n not in messages)

    res = {
        "source": {
            "image": os.path.basename(img),
            "qstr_pools": pools,
            "message_blob": hex(B), "enum_blob": hex(E),
            "name_table": hex(nt_off), "wire_table": hex(wt_off),
            "n_messages": len(messages), "n_wire": wt_n,
        },
        "messages": dict(sorted(messages.items())),
        "enums": dict(sorted(enums.items())),
        "enum_notes": enum_notes,
        "checks": {"wire_id_vs_python_MessageType_mismatches": mismatches,
                   "MessageType_names_without_rust_definition": py_only,
                   "header_wire_id_without_lookup_entry": shared},
    }
    with open(out, "w") as fh:
        json.dump(res, fh, indent=1)
    print("messages %d (wire %d), enums %d, base %s, mismatches %d, py-only %d"
          % (len(messages), wt_n, len(enums), hex(B), len(mismatches), len(py_only)))


if __name__ == "__main__":
    main()
