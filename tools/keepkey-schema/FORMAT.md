# KeepKey message tables: the binary format in the firmware image

Source: `firmware.keepkey.bin` of release `v7.14.2`
(`keepkey/keepkey-firmware` GitHub release asset). Worked out from that
image alone; the firmware's source and `.proto` files (LGPL-3.0, derived
from Trezor's GPL code) were not read. nanopb's own on-image layout is
public (its `pb.h` is zlib-licensed); only the struct shapes below were
needed, and each was checked against the image.

Addresses: the 256-byte `KPKY` header is flashed at `0x0806_0000`, so an
address is file offset + `0x0806_0000`.

## 1. The message map

A table of 16-byte entries, **indexed by wire id** (entry *k* is message
type *k*; ids with no message are all-zero entries). In 7.14.2 it is at
file offset `0x4B964`, 1506 entries long (ids 0-1505), 126 of them used.

```
u32 fields      address of the message's nanopb field array (0: no message)
u32 handler     address of the function that handles it on the device (0 for
                messages the device only sends)
u8  kind        0 in every entry of a release image [?: debug-link entries
                would differ; release builds carry none]
u8  0
u8  dir         0: host to device, 1: device to host
u8  0
u32 wire_id     equal to the entry's index
```

Checks: every `wire_id` equals its index; every `dir` 1 entry has no
handler, and every `dir` 0 entry has one except 19, 27 and 42 (the answers
to `PinMatrixRequest`, `ButtonRequest` and `PassphraseRequest`, which the
device waits for inside another message's handler); ids 0-60 match Trezor's numbering
(Initialize 0, Ping 1, Success 2, Failure 3, ..., Features 17, ...), and
`Features` (17) decodes the device's answer to `Initialize` field for field
(vendor "keepkey.com", version 7.14.2, the bootloader hash).

## 2. Field arrays (nanopb 0.3, 16-bit sizes, packed)

15 bytes a field, ended by an all-zero entry:

```
u16 tag
u8  type        low 4 bits: 0 bool, 1 varint (int32/enum), 2 uvarint,
                3 svarint, 4 fixed32, 5 fixed64, 6 bytes, 7 string,
                8 submessage, 10 fixed-length bytes
                bits 4-5: 0 required, 1 optional, 2 repeated, 3 oneof
                bits 6-7: 0 static, 1 callback, 2 pointer
u16 data_offset
i16 size_offset
u16 data_size
u16 array_size  repeated fields: the static array's length
u32 ptr         submessage: the submessage's field array; otherwise its
                default value (or 0)
```

Evidence: `GetAddress` (29) reads tag 1 `0x22` (repeated uvarint, 4 bytes,
8 of them: `address_n`), tag 2 string, tag 3 bool, tag 4 submessage, tag 5
varint; tags ascend in every array; all 410 arrays in the image end with
the all-zero entry.

## 3. Names

nanopb keeps no names. `extract.py` names, in order:

1. **Observed** (`OBSERVED` in the script): ids whose role was seen on the
   emulator. 80/81, `CharacterRequest`/`CharacterAck` (the device sends 80
   during recovery and waits for 81; 81 carries a string and two bools);
   22, `TxAck` (the answer to `TxRequest`, one submessage in field 1).
2. **Trezor's name for the same wire id** (from `src/drive/trezor/schema.rs`,
   itself learned from a Trezor image), when the fields both define agree
   in wire type: every one of them above id 100, most of them below
   (the shared core), the disagreeing fields keeping made-up names. The
   script's notes list each disagreement.
3. A made-up name: `KeepKey<id>` for a message, `<Message>_<field>` for a
   submessage, `f<tag>` for a field.

Submessages take the Trezor name of the field's type where the parent was
named after Trezor. Enum names and values are Trezor's, where the field is.

**`TxAck` aliases.** Trezor's later schema splits `TxAck` into
`TxAckInput`, `TxAckOutput`, `TxAckPrevMeta`, ... on the same id 22. Each
is added as an alias of the KeepKey `TxAck`, keeping only the fields whose
tag the KeepKey message at the same place defines with a compatible type,
so the sign plan (`drive::trezor::sign`) speaks to a KeepKey unchanged.

Confidence: the tables, high (every check above). Names from Trezor:
medium (same id and wire types, not proof of the same meaning: a field
named after Trezor's could mean something else on a KeepKey). Scenarios
only rely on fields they check against the device's behaviour.

## 4. Retired messages

A message an older release has and 7.14.2 does not is added from
`RETIRED` in the script, when the image read has no map entry at its id.
One so far: **47, `WordAck`** {1 `word`: string}, the host's answer to
`WordRequest` (46) in the scrambled-word recovery of 5.6.1 to 6.2.2. The
6.2.2 image's map lists 47 host-to-device with one required
length-delimited field, tag 1 (that image packs its field types one code
lower than 7.14.2 from bytes up, as nanopb 0.2 did, which the script does
not decode: it reads 47's string as `bytes`); on the emulator 6.2.2 takes
the word its screen names in that field and moves to the next step, and
answers `Failure "Wrong word retyped"` to another (docs/wallets/keepkey.md).
