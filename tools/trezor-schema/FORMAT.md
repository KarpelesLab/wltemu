# Trezor core protobuf definitions: the binary format in the firmware image

Source: `trezor-t2t1-2.13.1.bin` (Model T, 2.13.1, update image without
bootloader). Everything here was worked out from that image alone. Only
MicroPython's own MIT-licensed bytecode/qstr format was used as background.
Load base: file offset + 0x08060000. All offsets below are **file offsets**.

## 1. qstr pools (MicroPython)

Three static pools are chained through `prev` pointers. Each pool header is
`{u32 prev, u32 total_prev_len|sorted<<31, u32 alloc, u32 len, u32 *hashes,
u8 *lengths, char *qstrs[len]}`.

| pool | header | total_prev_len | len |
|---|---|---|---|
| core | 0x18e938 | 0 | 184 |
| firmware | 0x188d70 | 184 | 3912 |
| frozen-module | 0x11e4ec | 4096 | 5480 |

The frozen-module pool holds the source file names, e.g. qstr 9077 =
`trezor/enums/MessageType.py`. `qs.load_qstrs()` finds the chain by scanning.
Confidence: certain. Every name used below resolves to a sensible identifier.

## 2. Rust message-definition blob (four adjacent parts)

| part | 2.13.1 offset | content |
|---|---|---|
| A. message blob (base `B`) | 0x166272 – 0x168aa6 | 412 message definitions, sorted by name |
| B. enum blob (base `E`) | 0x168aa6 – 0x168d80 | 59 enum value lists, sorted by enum name |
| C. name table | 0x168d80 – 0x1693f0 | 412 × `{u16 name_qstr, u16 msg_off}`, sorted by qstr |
| D. wire table | 0x1693f0 – 0x169a5c | 274 × `{u16 qstr("MessageType")=0x219, u16 wire_id, u16 msg_off}`, sorted by wire_id |

A path string (`rust/src/ui/shape/jpeg.rs`) sits right before A, and
`rust/src/micropython/buffer.rs` comes right after D.

### 2.1 Message definition (in A, at `B + msg_off`)

```
u8  n_fields
u8  n_default_bytes
u16 wire_id            0x7fff = not a wire message; 0xffff also seen (see below)
n_fields × field entry (6 bytes):
    u8  tag            protobuf field number
    u8  type|flags
    u16 ref            enum: byte offset into enum blob; msg: msg_off into A; else 0
    u16 name_qstr
n_default_bytes × u8   defaults (2.3)
pad to 2-byte alignment
```

Evidence: Address @0x166272 `02 00 1e00 | 01 86 0000 cb03 | 02 05 0000 9409`
decodes as 2 fields, wire 30, `address` tag 1 required string, `mac` tag 2
bytes. ResetDevice @0x167cd8 `0a 07 0e00 …` decodes as 10 fields, 7 default
bytes, wire 14, and its defaults are `02 80 02 0a 00 0c 00` followed by one pad
byte.

Checks:
- The whole blob parses back to back with no gaps: 412 messages, ending exactly
  at the enum blob.
- The tags inside every message are in ascending order.
- `ref` is 0 for every scalar field (1403 fields checked).

Confidence: certain.

Wire-id facts:
- Wire ids in headers agree with the wire table, and with Python's frozen
  `trezor.enums.MessageType` module, for all 274 table entries (0 mismatches).
- `TxAckInput`, `TxAckOutput`, `TxAckPrevMeta`, `TxAckPrevInput`,
  `TxAckPrevOutput` and `TxAckPrevExtraData` all carry wire_id **22** (TxAck)
  in their headers, but the wire table has no entry for 22. There is no Rust
  message called `TxAck` either. A TxAck on the wire is decoded as whichever
  TxAck* type the firmware expects next (inferred from the shared id and the
  missing table entry; it is also consistent with the T1 check in section 5).
- `EthereumAuth7702` and `EthereumAuth7702Tuple` have header wire 0xffff.
  Reading: bit 15 is a flag and 0x7fff means "none". The flag probably means
  "experimental" [?]. The only two fields that reference these messages carry
  type flag 0x20, below.
- MessageType names with no Rust definition: FirmwareErase, FirmwareRequest,
  FirmwareUpload, ProdTestT1, TxAck. These are handled by the bootloader, or
  are the TxAck case above.

### 2.2 `type|flags` byte

| bits | meaning | evidence | confidence |
|---|---|---|---|
| low 4 = 0 | uint32 | `strength`, `u2f_counter`, `pages`, `address_n` elements; nanopb T1: uvarint size 4 | certain |
| 1 | sint32 | `min_temp_c`, `relative_change`, `i32`, `slice_start` | inferred, by symmetry with 3 (no T1 field to compare) [?] |
| 2 | uint64 | `amount` (TxInput/TxOutput/PrevOutput), `chain_id`, `ttl`; T1: uvarint size 8 | certain |
| 3 | sint64 | Stellar `amount`, `starting_balance`, `i64`; T1: **svarint** size 8 (9 fields) | certain |
| 4 | bool | `*_protection`, `show_display`, `chunkify`; T1: bool | certain |
| 5 | bytes | `signature`, `mac`, `session_id`, `prev_hash`; T1: bytes | certain |
| 6 | string | `label`, `coin_name`, `address`, `xpub`; T1: string | certain |
| 7 | enum, `ref` → enum blob | `script_type`, `backup_type`, `code`; T1: uvarint | certain |
| 8 | message, `ref` → msg_off | `node`→HDNodeType, `multisig`→MultisigRedeemScriptType; T1: submessage | certain |
| 0x40 | repeated | `address_n`, `inputs`, `capabilities`; T1 htype repeated | certain |
| 0x80 | required | `Address.address`, `PinMatrixAck.pin`, `EntropyAck.entropy`; T1 htype required | certain |
| 0x20 | unknown, probably "experimental" | only on `EthereumSignTxEIP1559.auth7702` and `EthereumTxRequest.auth7702_list`, both refs to 0xffff-header messages | [?] |

No packed flag exists in this format. Whether the Rust encoder writes repeated
scalars packed was not determined [?]. proto2's default is unpacked, and nanopb
on T1 has no packed bit either. Treat inbound decoding as accepting both [?].

### 2.3 Defaults (`n_default_bytes` after the field entries)

The defaults are a sequence of `varint tag` followed by a value:
- numeric, bool and enum: a varint;
- string and bytes: `varint len` followed by the data.

Examples:
- GetAddress: `02 07 "Bitcoin" 05 00` gives coin_name="Bitcoin" and
  script_type=0.
- TxInput: `05 ff ff ff ff 0f` gives sequence=0xffffffff.
- Features: `32 01 40 32` gives language_version_matches=true and
  max_passphrase_len=50.
- SignTx: version=1 and serialize=true.

Confidence: certain for these types. No sint field has a default, so zigzag
decoding of sint defaults is untested [?].

### 2.4 Enum blob (in B; field `ref` = byte offset from `E`)

Each entry is `u16 count, u16 values[count]` with the values ascending. The
entries come in **alphabetical order of enum name**. They have no names on the
Rust side, so names come from the Python frozen modules `trezor/enums/<Name>.py`
(section 3). Aligning the 59 entries one-to-one with the 59 sorted Python enum
modules (MessageType excluded) gives:
- exact value-set equality for 56 of them;
- for the other 3, the Python values are a strict subset: ButtonRequestType
  has Rust-only value 14, Capability has 8, FailureType has 16. These are
  presumably deprecated values that Python no longer names.

The field refs also fit: `backup_method` → 0x1a = BackupMethod,
`backup_type` → 0x20 = BackupType, `ButtonRequest.code` → 0x34 =
ButtonRequestType.

Confidence: certain (the alignment cannot be accidental).

## 3. Python frozen modules (enum names and values)

- `mp_frozen_module_t` is `{u16 *qstr_table, mp_obj_t *obj_table, rc/bytecode*}`.
  The pointer array (mp_frozen_mpy_content) is at 0xc0550.
- `qstr_table[0]` is the source file qstr and `[1]` is `<module>`.
- Example: MessageType at 0xccf80 → qstr table 0xccf8c, bytecode 0xcd1c2.
- The bytecode is standard MicroPython (≥1.20):
  - prelude signature byte(s), then size info `xIIIIIIC`, then n_info bytes;
  - the body is `LOAD_CONST_SMALL_INT` (0x70–0xAF = v−0x80, or
    `0x22 + signed varint`) followed by `STORE_NAME 0x16 <qstr-table idx>`.
- `frozen.module_int_assignments()` interprets this and returns the 61
  `trezor/enums/*.py` modules.

Confidence: certain. MessageType ids match the Rust wire table exactly, and
the field refs match (2.4).

## 4. What is not in the binary

- Message and enum *comments*, and per-field options other than
  required/repeated/default.
- Field names for T1 (nanopb keeps only tags and types).

## 5. Model One cross-check (`trezor-t1b1-1.14.3.bin`, nanopb 0.4)

Layout of the T1 image:
- Load base 0x08010000.
- Message map at file 0x62348: 99 × `{u8 kind, u8 dir 'i'/'o', u16 wire_id,
  pb_msgdesc_t*, handler*}`.
- `pb_msgdesc_t` is `{field_info*, submsg_info*, default*, cb*, u16
  field_count, u16 required_count, u16 largest_tag}`.
- Field descriptors are 1, 2, 4 or 8 words. The low 2 bits give the size
  class; bits 2–7 the tag; bits 8–15 the pb_type (LTYPE low nibble,
  HTYPE bits 4–5).

`t1check.py` walks every T1 message by wire id, recursing into submessages.
Result (`t1check-1.14.3.txt`):
- **No conflict** in tag, type or label on any field that both images have.
  T1 enums are uvarint, and uint32/uint64 are told apart by the nanopb data
  size.
- The wire ids agree, except that 22 (TxAck) exists only as a T1 map entry.
- Fields only in T1 (deprecated or removed on T2): Initialize 2 (bool),
  ResetDevice 5 (string), SignTx 7 (bool), Features 17 (bool),
  ApplySettings 1 (string) and 5 (uvarint), RecoveryDevice 4 (string),
  EthereumAddress 1 (bytes).
- Fields only in T2 (newer): Address.mac, BackupDevice.groups,
  EthereumAddress.mac(3), EthereumDefinitions.encoded_display_format,
  `*.payment_req`, auth7702*, RebootToBootloader.firmware_header,
  StellarAddress.mac.
- T1's TxAck(22) is a single optional submessage at tag 1. Its container
  holds:

  | tag | content |
  |---|---|
  | 1 | version |
  | 2 | inputs (TxInput layout, tags 1–9, 13–20) |
  | 3 | bin_outputs (PrevOutput layout 1–3) |
  | 4 | lock_time |
  | 5 | outputs (TxOutput layout) |
  | 6 | inputs count |
  | 7 | outputs count |
  | 8 | extra data bytes |
  | 9–14 | the remaining PrevTx fields |

  This agrees with the T2 wrappers: TxAckInputWrapper.input=2,
  TxAckOutputWrapper.output=5, TxAckPrevInputWrapper.input=2,
  TxAckPrevOutputWrapper.output=3, TxAckPrevExtraDataWrapper.extra_data_chunk=8,
  and PrevTx tags 1/4/6/7/9/10/12/13/14. T1's single TxInputType has `amount`
  (8) optional, where T2's TxInput has it required. That is a label
  difference on a type the cross-walk does not reach by name.

## 6. Limits of extract.py

The discovery is generic (it scans for the qstr chain, the frozen modules,
the MessageType-keyed wire table, and the blob base found by the
enum-blob-ends-at-name-table constraint). It was **only validated on 2.13.1**.
On 2.12.5, 2.11.1 and 2.8.10 the Python `trezor/enums/*.py` modules are not
found under those source names, so extraction stops. Supporting older images
would need a different way to name the enums.
