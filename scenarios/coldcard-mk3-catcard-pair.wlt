# CatCard on the Mk3 board: its paired encrypted USB channel (CatCard
# docs/USB.md, "The encrypted channel (`ncry` v2)"), driven from the host
# side by wltemu's own `catcard` steps (src/drive/catcard.rs).
#
# The host commits to an X25519 key (PairCommit), the device answers with
# its own, the host reveals (PairReveal); both derive the keys and a
# six-digit pairing code. The device shows the code ("Pair with this
# computer?"); the scenario reads it off the OLED and compares it with the
# host's, as the person holding both would, and only then accepts on the
# device. The host's sealed PairConfirm is answered Ok: the channel is
# paired. Then requests travel sealed (ChaCha20-Poly1305 records in
# NcryMsg): Ping, Identify, HostInfo. A record with one bit of its tag
# flipped is refused in the clear (BadRequest) and the device tears the
# session down, so the next sealed request is answered NotNow, unsealed.
# Last, a second handshake whose code the person refuses on the device:
# the host's PairConfirm hears Declined.
#
# The screen is read with `catcard-mk3.glyphs`, made from CatCard's own
# font tables (docs/wallets/coldcard.md, "CatCard").
#
#   wltemu script scenarios/coldcard-mk3-catcard-pair.wlt --out /tmp/catcard-pair

model      coldcard-mk3
image      fw:7.0.0-beta1
bootloader fw:3.0.6
font       catcard-mk3.glyphs

# The stock v3.0.6 bootloader provisions SE1 and hands over; CatCard
# attaches USB from bring-up, before the PIN prompt.
run     45s
wait    region 0 8 122 16 ~ "No PIN set"           within 10s

# Pairing opens a channel for wallet commands, so it needs the PIN: before
# it, a PairCommit is "not now" (and costs the host nothing).
catcard clear  PairCommit 0000000000000000000000000000000000000000000000000000000000000000
catcard expect NotNow within 5s

# "No PIN set": PIN 12-3456 chosen (prefix, the anti-phishing words
# accepted, suffix; the same again to confirm), then the login with it, as
# in coldcard-mk3-catcard-usb.wlt.
press ok
run 1s
type 12
run 500ms
press ok
run 2s
press ok
run 2s
type 3456
run 500ms
press ok
run 3s
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 5s
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 10s
wait    region 0 0 122 15 ~ "CatCard"              within 10s
expect  region 0 15 122 15 ~ "New"
checkpoint catcard-mk3-pin

# The handshake. The host's code is in CODE; the device shows its own in
# the title row, the question under it.
catcard pair within 5s
capture CODE catcard code
wait    region 0 14 122 18 ~ "$CODE"                within 5s
expect  region 0 31 122 16 ~ "Pair with this computer?"
png     pair-code.png
# The codes match: accept on the device, then confirm from the host.
press   ok
run     1s
catcard confirm within 5s

# Sealed requests, sealed replies. Ping echoes; Identify is protocol 2,
# capabilities 0xd201 (PAIRING among them), board "mk3", version
# "7.0.0b1"; HostInfo answers what this build can be asked for.
catcard send   Ping 68656c6c6f
catcard expect Ok 68656c6c6f within 5s
catcard send   Identify
catcard expect Ok 020001d2036d6b3307372e302e306231 within 5s
catcard send   HostInfo
catcard expect Ok 01 within 5s

# A record whose tag does not authenticate: refused in the clear, and the
# session is gone, so a well-sealed request after it is "not now".
catcard tamper Ping 01
catcard expect clear BadRequest within 5s
catcard send   Ping 02
catcard expect clear NotNow within 5s

# A second handshake (after the five-second cooldown every device key is
# charged), whose code the person refuses: the host hears Declined.
run     6s
catcard pair within 5s
capture CODE2 catcard code
wait    region 0 14 122 18 ~ "$CODE2"               within 5s
press   x
run     1s
catcard send   PairConfirm
catcard expect clear Declined within 5s
expect  region 0 0 122 15 ~ "CatCard"
