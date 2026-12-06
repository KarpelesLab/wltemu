#!/usr/bin/env python3
"""Learn the KeepKey wire schema black-box from a published firmware image.

Usage: python3 -I extract.py firmware.keepkey.bin src/drive/trezor/schema.rs > keepkey-schema.json

The KeepKey firmware is LGPL-3.0 and derives from Trezor's GPL code: its
source, its .proto files and its documentation are never read (CLAUDE.md).
What this reads is the image's own data, laid out as FORMAT.md describes:

1. the message map: a table indexed by wire id, 16 bytes an entry
   {fields*, handler*, u8 kind, u8 0, u8 dir, u8 0, u32 wire_id};
2. each message's nanopb field array: 15-byte packed entries
   {u16 tag, u8 type, u16 data_offset, i16 size_offset, u16 data_size,
    u16 array_size, u32 ptr}, ended by an all-zero entry;
3. names: nanopb keeps none, so a message is named after the Trezor message
   (src/drive/trezor/schema.rs, itself learned from a Trezor image) with the
   same wire id when its fields agree tag for tag in wire type, and a field
   after the Trezor field with its tag and a compatible type. What finds no
   name keeps a made-up one (`KeepKey<id>`, `f<tag>`): see FORMAT.md.
"""
import json
import re
import struct
import sys

BASE = 0x08060000  # the KPKY header's address; the code follows at +0x100
F = 15
LT = {0: 'bool', 1: 'varint', 2: 'uvarint', 3: 'svarint', 4: 'fixed32',
      5: 'fixed64', 6: 'bytes', 7: 'string', 8: 'submsg', 9: 'ext',
      10: 'fixed_len_bytes'}
HT = {0x00: 'required', 0x10: 'optional', 0x20: 'repeated', 0x30: 'oneof'}


def load(path):
    b = open(path, 'rb').read()
    if b[:4] != b'KPKY':
        sys.exit('not a KeepKey image')
    return b


def inside(b, p):
    return BASE + 0x100 <= p < BASE + len(b)


def field_array(b, p):
    """The fields at address p, or None if p does not hold a field array."""
    o = p - BASE
    out = []
    prev = 0
    while o + F <= len(b):
        if b[o:o + F] == bytes(F):
            return out
        tag, ty, doff, soff, dsz, asz, ptr = struct.unpack_from('<HBHhHHI', b, o)
        if not (prev < tag < 4096) or (ty & 0x0f) not in LT:
            return None
        out.append({'tag': tag, 'ltype': LT[ty & 0x0f], 'htype': HT[ty & 0x30],
                    'atype': ty >> 6, 'size': dsz, 'array': asz, 'ptr': ptr})
        prev = tag
        o += F
    return None


def message_map(b):
    """The longest run of map entries whose index is their wire id."""
    best = (0, 0)
    for start in range(0, len(b) - 16, 4):
        o = start
        n = 0
        named = 0
        while o + 16 <= len(b):
            f, h, w, i = struct.unpack_from('<IIII', b, o)
            if w & 0xff00ff00 or (f and not inside(b, f)) or (h and not inside(b, h)):
                break
            if f == 0 and (h or w or i):
                break
            if f and i != n:
                break
            named += 1 if f else 0
            n += 1
            o += 16
        if named > best[1]:
            best = (start, named, n)
            if named > 50:
                break
    start, _, n = best
    ents = []
    for k in range(n):
        f, h, w, i = struct.unpack_from('<IIII', b, start + 16 * k)
        if f:
            ents.append({'wire_id': i, 'fields': f, 'handler': h,
                         'kind': w & 0xff, 'dir': 'out' if (w >> 16) & 0xff else 'in'})
    return start, ents


def trezor_schema(path):
    """Messages and enums of our generated Trezor schema module."""
    s = open(path).read()
    msgs = {}
    for m in re.finditer(r'Message \{\s*name: "(\w+)",\s*wire_id: (None|Some\((\d+)\)),\s*fields: &\[(.*?)\],\s*\}', s, re.S):
        fields = []
        for fm in re.finditer(r'name: "(\w+)",\s*tag: (\d+),\s*ty: Ty::(\w+)(?:\("(\w+)"\))?,\s*repeated: (true|false)', m.group(4)):
            fields.append({'name': fm.group(1), 'tag': int(fm.group(2)), 'ty': fm.group(3),
                           'ref': fm.group(4), 'repeated': fm.group(5) == 'true'})
        msgs[m.group(1)] = {'wire_id': int(m.group(3)) if m.group(3) else None, 'fields': fields}
    enums = {}
    for m in re.finditer(r'Enum \{\s*name: "(\w+)",\s*values: &\[(.*?)\],\s*\}', s, re.S):
        enums[m.group(1)] = [(a, int(v)) for a, v in re.findall(r'\("(\w+)", (-?\d+)\)', m.group(2))]
    return msgs, enums


def wire_type(lt):
    return {'bool': 0, 'varint': 0, 'uvarint': 0, 'svarint': 0, 'fixed32': 5,
            'fixed64': 1, 'bytes': 2, 'string': 2, 'submsg': 2,
            'fixed_len_bytes': 2}.get(lt)


def ty_of(f):
    """Our proto::Ty for a KeepKey field, before naming."""
    return {'bool': 'Bool', 'varint': 'Uint', 'uvarint': 'Uint', 'svarint': 'Sint',
            'bytes': 'Bytes', 'fixed_len_bytes': 'Bytes', 'string': 'Str',
            'submsg': 'Msg'}.get(f['ltype'], 'Uint')


def compatible(kf, tf):
    k = ty_of(kf)
    t = tf['ty']
    if t == 'Enum':
        return kf['ltype'] in ('varint', 'uvarint')
    if t == 'Uint':
        return k == 'Uint'
    return k == t


# Names given by observation, before the Trezor ones (FORMAT.md, *Names*):
# what the device does with the message on the emulator, not anything read.
OBSERVED = {
    # The device asks for one character of a word during recovery (it sends
    # this after RecoveryDevice, the screen showing the cipher), and the host
    # answers with 81: the character (1), or a delete (2), or done (3). The
    # Trezor ids 80/81 are U2F counters, which this direction rules out.
    80: 'CharacterRequest',
    81: 'CharacterAck',
    # The answer to TxRequest: one TransactionType in field 1. Trezor's
    # later releases split it into TxAckInput, TxAckOutput, ... on the same
    # id; those are added as aliases (below).
    22: 'TxAck',
}


def aliases(b, out, tmsgs, names, kaddr_txack):
    """Trezor's split TxAck* messages (all wire 22), as aliases of KeepKey's
    TxAck: each Trezor message on the way is kept with only the fields whose
    tag the KeepKey message at the same place has, with a compatible type,
    so nothing the device would not understand can be sent."""
    done = {}

    def align(tname, kaddr):
        key = (tname, kaddr)
        if key in done:
            return done[key]
        name = tname
        if name in out['messages'] and names.get(kaddr) != name:
            name = tname + 'KK'
        done[key] = name
        kf = {f['tag']: f for f in (field_array(b, kaddr) or [])}
        fields = []
        for t in tmsgs[tname]['fields']:
            k = kf.get(t['tag'])
            if not k or not compatible(k, t):
                if k:
                    out['notes'].append('alias %s.%s (tag %d) disagrees with the image' % (tname, t['name'], t['tag']))
                continue
            ref = None
            ty = t['ty']
            if ty == 'Msg':
                ref = align(t['ref'], k['ptr'])
            elif ty == 'Enum':
                ref = t['ref']
                if ref in TENUMS:
                    out['enums'][ref] = TENUMS[ref]
            fields.append({'name': t['name'], 'tag': t['tag'], 'ty': ty, 'ref': ref,
                           'repeated': t['repeated'], 'label': k['htype'], 'ltype': k['ltype']})
        out['messages'][name] = {'fields': fields, 'alias_of': 'TxAck'}
        return name

    for tname, m in sorted(tmsgs.items()):
        if m['wire_id'] == 22:
            n = align(tname, kaddr_txack)
            out['messages'][n]['wire_id'] = 22
            out['messages'][n]['dir'] = 'in'


TENUMS = {}

# Field names for the observed messages: what each field does on the
# emulator (CharacterAck: a letter typed, a delete, the word done).
OBSERVED_FIELDS = {
    'CharacterAck': {1: 'character', 2: 'delete', 3: 'done'},
    'CharacterRequest': {1: 'word_pos', 2: 'character_pos'},
    'TxAck': {1: 'tx'},
}


# Messages older releases have and the image read may not (FORMAT.md,
# *Retired messages*): added when its message map has no entry at that id.
# 47: the answer to WordRequest (46) in the scrambled-word recovery of 5.6.1
# to 6.2.2. 6.2.2's map lists it host-to-device with one required
# length-delimited field, tag 1; on the emulator the device takes the word
# its screen names in that field and moves to the next step, and answers
# Failure "Wrong word retyped" to another. 7.x has no entry 47.
RETIRED = {
    47: ('WordAck', 'in', [{'name': 'word', 'tag': 1, 'ty': 'Str', 'ref': None,
                            'repeated': False, 'label': 'required', 'ltype': 'string'}]),
}


def main():
    b = load(sys.argv[1])
    tmsgs, tenums = trezor_schema(sys.argv[2])
    TENUMS.update(tenums)
    tby_id = {}
    for n, m in sorted(tmsgs.items()):
        if m['wire_id'] is not None:
            tby_id.setdefault(m['wire_id'], []).append(n)
    # An id Trezor gives several messages (22) names none of them by itself.
    tby_id = {i: v[0] for i, v in tby_id.items() if len(v) == 1}
    at, ents = message_map(b)
    sys.stderr.write('message map at file 0x%x: %d messages\n' % (at, len(ents)))
    version = re.search(rb'VERSION(\d+\.\d+\.\d+)', b)
    out = {'source': {'image': sys.argv[1].rsplit('/', 1)[-1],
                      'version': version.group(1).decode() if version else None,
                      'map_offset': at},
           'messages': {}, 'enums': {}, 'notes': []}
    names = {}       # field array address -> message name
    pending = []     # (address, trezor name or None, suggested name)

    def name_for(addr, tname, fallback):
        if addr in names:
            return names[addr]
        name = tname if tname and tname not in out['messages'] else fallback
        names[addr] = name
        out['messages'][name] = None
        pending.append((addr, tname, name))
        return name

    for e in ents:
        if e['wire_id'] in OBSERVED:
            name = OBSERVED[e['wire_id']]
            names[e['fields']] = name
            out['messages'][name] = {'wire_id': e['wire_id'], 'dir': e['dir']}
            pending.append((e['fields'], None, name))
            continue
        tname = tby_id.get(e['wire_id'])
        if tname:
            # The core messages (wire ids below 100, the ones both families
            # inherited) take the Trezor name when most fields they share
            # agree in type; the rest only when every shared field does.
            # A field that disagrees keeps a made-up name either way.
            kf = field_array(b, e['fields']) or []
            tf = {f['tag']: f for f in tmsgs[tname]['fields']}
            shared = [f for f in kf if f['tag'] in tf]
            bad = [f['tag'] for f in shared if not compatible(f, tf[f['tag']])]
            core = e['wire_id'] < 100
            if bad and (not core or 2 * len(bad) > len(shared)):
                out['notes'].append('wire %d: %s fields disagree; named KeepKey%d' % (e['wire_id'], tname, e['wire_id']))
                tname = None
            elif bad:
                out['notes'].append('wire %d: %s, but tags %s differ from Trezor\'s' % (e['wire_id'], tname, bad))
        name_for(e['fields'], tname, 'KeepKey%d' % e['wire_id'])
        out['messages'][names[e['fields']]] = {'wire_id': e['wire_id'], 'dir': e['dir']}

    while pending:
        addr, tname, name = pending.pop(0)
        kf = field_array(b, addr)
        if kf is None:
            out['notes'].append('%s: no field array at 0x%x' % (name, addr))
            kf = []
        tf = {f['tag']: f for f in tmsgs[tname]['fields']} if tname else {}
        fields = []
        for f in kf:
            t = tf.get(f['tag'])
            if t and not compatible(f, t):
                t = None
            fname = t['name'] if t else OBSERVED_FIELDS.get(name, {}).get(f['tag'], 'f%d' % f['tag'])
            ty = ty_of(f)
            ref = None
            if f['ltype'] == 'submsg':
                sub_t = t['ref'] if t and t['ty'] == 'Msg' else None
                ref = name_for(f['ptr'], sub_t, '%s_%s' % (name, fname))
            elif t and t['ty'] == 'Enum' and t['ref'] in tenums:
                ty = 'Enum'
                ref = t['ref']
                out['enums'][ref] = tenums[ref]
            fields.append({'name': fname, 'tag': f['tag'], 'ty': ty, 'ref': ref,
                           'repeated': f['htype'] == 'repeated',
                           'label': f['htype'], 'ltype': f['ltype']})
        entry = out['messages'].get(name) or {}
        entry['fields'] = fields
        out['messages'][name] = entry
    have = {e['wire_id'] for e in ents}
    for wid, (name, direction, fields) in sorted(RETIRED.items()):
        if wid not in have and name not in out['messages']:
            out['messages'][name] = {'wire_id': wid, 'dir': direction, 'fields': fields,
                                     'retired': True}
    txack = [e['fields'] for e in ents if e['wire_id'] == 22]
    if txack:
        tx = (field_array(b, txack[0]) or [{}])[0]
        if tx.get('ltype') == 'submsg':
            # Trezor's wrappers sit where TxAck.tx does.
            aliases(b, out, tmsgs, names, txack[0])
    json.dump(out, sys.stdout, indent=1, sort_keys=True)


if __name__ == '__main__':
    main()
