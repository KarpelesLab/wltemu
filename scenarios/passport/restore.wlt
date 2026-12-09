# Foundation Passport Founder's Edition, v2.4.0: restore BIP-39's test
# mnemonic "abandon x11 about" on the keypad (`abandon.inc`), then check
# what the device derives from it, independently (wltemu's btc steps,
# outscript):
#
# - Settings -> Device -> About: the master fingerprint (73C5DA0A) is the
#   words' (`about.inc`);
# - Account Tools -> Explore Addresses -> Segwit -> Receive: the first
#   receive address, read from its QR code, is the words' m/84'/0'/0'/0/0
#   (`address.inc`).
#
#   wltemu script scenarios/passport/restore.wlt [--prefix-state DIR]

include abandon.inc

include about.inc
btc     fingerprint $WORDS $FP

include address.inc
btc     address $WORDS m/84'/0'/0'/0/0 $AT
btc     address $WORDS m/84'/0'/0'/0/0 $A
