# KeepKey: onboarding, a new wallet.
#
# `ResetDevice` (12 words); the seed is generated on the device from its
# TRNG and the host's entropy (`EntropyAck`; fixed here, so a run is
# reproducible with `seed`). The backup words are read off the OLED, page by
# page, each page confirmed by holding the button. Checked by wltemu's own
# BIP-39/32: the words are a valid mnemonic and derive the address the
# device then reports.

model      keepkey-k1-14
image      fw:7.14.2
bootloader auto
font       keepkey-k1-14.glyphs
seed       1

include boot.inc
trezor  send   ResetDevice strength=128 label=wltemu
trezor  expect EntropyRequest within 30s
trezor  send   EntropyAck entropy=hex:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08
# An intro first ("Write down your recovery seed ... will only be shown
# once"), from 6.2 on; 6.1 goes straight to the words.
repeat  300
  break if screen ~ "will only be shown"
  break if screen ~ "1."
  run     100ms
end
repeat  1
  break if not screen ~ "will only be shown"
  settle  800ms within 20s
  png     backup-intro.png
  # Held 1.5 s: past the check mark (about 1.2 s in), as a person lets go
  # once it shows. 7.4.0 on rsemu 0.0.31 and 0.0.32 takes a release in
  # the millisecond before 1.2 s as no confirmation, an emulation artefact
  # (rsemu#244; docs/wallets/keepkey.md, *Release matrix*).
  hold    confirm
  run     1500ms
  release confirm
end
# The words, numbered ("1.essence 2.sport"), each page held to go on, until
# Success. From 6.5, pages of four or five on the left half of the panel,
# the right half its complement (docs/wallets/keepkey.md, *Backup pages*);
# before, all twelve on one page across the panel (read there first: on
# the later layout that region holds the complement, which does not read).
env     WORDS ""
repeat  8
  settle  800ms within 20s
  break if trezor received Success
  png     backup-$N.png
  # 6.0 shows the page a second time under a check mark, to confirm it:
  # read once.
  repeat  1
    break if region 224 0 32 16 == 21953b48def17627
    append  WORDS region 0 14 256 50 or 0 24 128 40 words
  end
  hold    confirm
  run     1500ms
  release confirm
  # 5.x wants the button held longer (about 3 s, then the check mark): its
  # page is still there, its hold icon still empty in the corner, and the
  # middle of the top row dark (where the later layouts have an icon or a
  # longer title).
  settle  500ms within 20s
  repeat  1
    break if trezor received Success
    break if not region 224 0 32 16 == 379455a289a59a88
    break if region 121 0 6 14 != c697289523aee08d
    hold    confirm
    run     3500ms
    release confirm
  end
end
trezor  expect Success within 30s
btc     mnemonic "$WORDS" count 12
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 10s
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$WORDS" m/44h/0h/0h/0/0 $ADDR
png     onboarded.png
