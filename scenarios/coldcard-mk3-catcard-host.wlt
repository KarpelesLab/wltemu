# CatCard on the Mk3 board as a computer's wallet: the host-wallet
# commands over the paired channel (CatCard docs/USB.md, "Host-wallet
# commands: a computer asks, the person decides"), driven by wltemu's own
# `catcard` steps (src/drive/catcard.rs), every answer checked against the
# wallet's 12 words by wltemu's own Bitcoin code (`btc` steps).
#
# The wallet is coldcard-mk3-catcard-usb.wlt's (the same steps from reset,
# in coldcard-mk3-catcard-wallet.inc, so the seeded TRNGs draw the same
# words). Then, as a desktop wallet would:
#
# 1. pair (the code read off the OLED and compared with the host's);
# 2. HostInfo: what this build answers;
# 3. HostAddresses: "Computer asks for this wallet's addresses. Share?",
#    the account (empty is 0), the chains (all ticked; down to "Share
#    these"), "Share these?". The result's master fingerprint, BIP-84 and
#    BIP-86 account keys and first receive addresses are the words';
# 4. a message signed by a key under an account the session was not shown
#    (m/84'/0'/1'/0/0): Refused before anything reaches the screen;
# 5. HostAddressAt m/84'/0'/0'/0/3, then again with `show`: the device puts
#    the address on its screen and it is the one the host was given;
# 6. HostSignMessage (BIP-137) by m/84'/0'/0'/0/0, reviewed on the device:
#    the signature verifies for that key's address;
# 7. the sign blob for coldcard-mk3-catcard-unsigned.psbt (made by
#    wltemu::drive::btc::psbt::unsigned from the same words; tests/
#    coldcard_mk3.rs keeps it so), reviewed and approved: the signed PSBT
#    finalizes, and the network transaction the device returns, verify
#    against the output they spend;
# 8. HostAddresses again, declined on the device: the host hears Declined.
#
# The screen is read with `catcard-mk3.glyphs` (docs/wallets/coldcard.md,
# "CatCard"), in regions left of the scroll bar (x < 122), which otherwise
# joins every line.
#
#   wltemu script scenarios/coldcard-mk3-catcard-host.wlt --out /tmp/catcard-host \
#       [--prefix-state ~/.cache/wltemu/prefix]

model      coldcard-mk3
font       catcard-mk3.glyphs
image      fw:7.0.0-beta1
bootloader fw:3.0.6

include coldcard-mk3-catcard-wallet.inc

# "Wallet created": OK, the home menu.
press   ok
run     3s

# 1. Pairing, as in coldcard-mk3-catcard-pair.wlt.
catcard pair within 5s
capture CODE catcard code
wait    region 0 14 122 18 ~ "$CODE"                within 5s
press   ok
run     1s
catcard confirm within 5s

# 2. HostInfo: version 1, features 03 (HostAddressAt, HostSignMessage; no
# typed data on the Mk3), nothing shared yet, 960-byte messages, ten chains,
# Bitcoin first: addresses, transactions and messages (07), four formats.
catcard send   HostInfo
catcard expect Ok 010300c0030a01070403040201 within 5s

# 3. The wallet's addresses.
catcard send   HostAddresses
catcard expect Ok within 5s
wait    region 0 0 122 64 ~ "addresses. Share?"   within 10s
press   ok
wait    region 0 0 122 64 ~ "empty is account 0"  within 10s
press   ok
# The chains, each ticked; 8 moves down, past the last to "Share these".
wait    region 0 0 122 64 ~ "Ethereum"            within 10s
repeat  12
  press 8
end
run     1s
press   ok
wait    region 0 0 122 64 ~ "Share these?"        within 10s
expect  region 0 0 122 64 ~ "account 0"
press   ok
catcard result within 120s
wait    region 0 0 122 64 ~ "Sent back"           within 10s
press   ok
run     2s
capture XFP catcard xfp
btc     fingerprint "$WORDS" "$XFP"
capture XPUB catcard xpub:p2wpkh
btc     xpub "$WORDS" m/84h/0h/0h "$XPUB"
capture ADDR0 catcard address:p2wpkh
btc     address "$WORDS" m/84h/0h/0h/0/0 "$ADDR0"
capture XPUB86 catcard xpub:p2tr
btc     xpub "$WORDS" m/86h/0h/0h "$XPUB86"
capture ADDR86 catcard address:p2tr
btc     address "$WORDS" m/86h/0h/0h/0/0 "$ADDR86"
capture XPUB44 catcard xpub:p2pkh
btc     xpub "$WORDS" m/44h/0h/0h "$XPUB44"
capture ADDR49 catcard address:p2sh-p2wpkh
btc     address "$WORDS" m/49h/0h/0h/0/0 "$ADDR49"

# 4. A key under account 1, which this session was not shown: refused at
# once (version 1, Bitcoin, P2WPKH, BIP-137, m/84'/0'/1'/0/0, "hi").
catcard send   HostSignMessage 01010301 05 54000080 00000080 01000080 00000000 00000000 0200 6869
catcard expect Refused within 5s
capture WHY catcard text

# 5. One address by its path: the question read to its end, "Share
# address" with the cursor on "Share it", "Sent back".
catcard address btc p2wpkh m/84h/0h/0h/0/3
repeat  8
  break if region 0 0 122 64 ~ "Share it"
  press ok
  run   2s
end
press   ok
catcard result within 60s
capture ADDR3 catcard address
btc     address "$WORDS" m/84h/0h/0h/0/3 "$ADDR3"
wait    region 0 0 122 64 ~ "Sent back"           within 10s
press   ok
run     2s
# The same, shown on the device: the address there is the one the host has.
catcard address btc p2wpkh m/84h/0h/0h/0/3 show
repeat  8
  break if region 0 0 122 64 ~ "Share it"
  press ok
  run   2s
end
press   ok
# The address in three lines of the large face; the path under it, in the
# small one, touches the last (rows from 59), so the region stops above it.
wait    region 0 0 122 59 ~ "$ADDR3"              within 20s
png     catcard-host-address.png
repeat  8
  break if region 0 0 122 64 ~ "Sent back"
  press ok
  run   2s
end
catcard result within 60s
capture SHOWN catcard address
btc     address "$WORDS" m/84h/0h/0h/0/3 "$SHOWN"
press   ok
run     2s

# 6. A message: "Computer asks you to sign a Bitcoin message", then the
# message, the address that signs and how, read to the end and accepted.
catcard message btc p2wpkh bip137 m/84h/0h/0h/0/0 "hello catcard"
wait    region 0 0 122 64 ~ "Bitcoin message"     within 10s
press   ok
wait    region 0 0 122 64 ~ "hello catcard"       within 20s
png     catcard-host-message.png
repeat  8
  break if region 0 0 122 64 ~ "Sent back"
  press ok
  run   2s
end
catcard result within 60s
capture MSGADDR catcard address
btc     address "$WORDS" m/84h/0h/0h/0/0 "$MSGADDR"
capture SIG catcard signature
btc     message "$MSGADDR" "$SIG" "hello catcard"
press   ok
run     2s

# 7. A transaction: the blob uploaded, "Computer asks you to sign a
# Bitcoin transaction", the review (60,000 sat out, the fee, the change),
# read to its end and approved.
catcard sign   btc coldcard-mk3-catcard-unsigned.psbt m/84h/0h/0h/0/0
wait    region 0 0 122 64 ~ "Bitcoin transaction" within 10s
press   ok
wait    region 0 0 122 64 ~ "0.00060000 BTC"      within 30s
png     catcard-host-sign.png
repeat  20
  break if region 0 0 122 64 ~ "Sent back"
  press ok
  run   2s
end
catcard result within 60s
capture SIGNED catcard psbt
btc     psbt "$SIGNED" spends "$ADDR0" 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000
capture TX catcard tx
btc     tx "$TX" spends "$ADDR0" 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000
press   ok
run     2s

# 8. Asked again, and declined on the device: "Declined, computer was told".
catcard send   HostAddresses
catcard expect Ok within 5s
wait    region 0 0 122 64 ~ "addresses. Share?"   within 10s
press   x
catcard result Declined within 30s
wait    region 0 0 122 64 ~ "Declined"            within 10s
press   ok
run     2s
