# Foundation Passport Founder's Edition, v2.4.0: from a blank unit to the
# account screen of BIP-39's test mnemonic "abandon x11 about", entered on
# the keypad. Shared by restore.wlt, passphrase.wlt and sign-psbt.wlt; ends
# at `checkpoint passport-abandon` on the account screen, $WORDS set.
#
# `setup.inc` (PIN 123456), then Import Seed -> Save Seed -> 12 Words.
# Passport's word entry is predictive: each word is typed as the digits of
# its letters on the phone keypad (abandon 2226366, about 22688) and picked
# from the list under the entry; the first entry is checked to be the word
# before it is taken. The device warns about the repeated words, saves the
# seed, and its first microSD backup is skipped (no card in the slot;
# onboarding.wlt makes one).

include setup.inc

env WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about
btc     mnemonic $WORDS count 12

# Import Seed -> Save Seed -> 12 Words, then the two help pages.
press   down
press   select
wait    region 14 46 202 210 ~ "import temporarily"    within 10s
press   select
wait    region 20 52 190 18 ~ "Seed Format"            within 10s
press   select
wait    region 14 46 202 210 ~ "predictive text"       within 10s
press   select
wait    region 14 46 202 210 ~ "from the dropdown"     within 10s
press   select
wait    region 20 52 190 18 ~ "Enter word 1 of12"      within 10s

# The words: the digits typed as a person types them (no wait for a still
# screen between digits), the first match read before it is picked.
repeat  11
keytime 100ms 200ms
type    2226366
keytime 100ms 200ms settle 400ms
wait    region 22 129 180 20 ~ "abandon"               within 10s
press   select
end
keytime 100ms 200ms
type    22688
keytime 100ms 200ms settle 400ms
wait    region 22 129 180 20 ~ "about"                 within 10s
press   select

# Its warning about repeated words, then the seed saved.
wait    region 14 46 202 210 ~ "repeat words"          within 30s
png     passport-repeat-words.png
press   select
wait    region 14 46 202 210 ~ "imported"              within 60s
press   select
# The first backup: skipped (X, then confirm).
wait    region 14 46 202 210 ~ "create your first"     within 30s
press   back
wait    region 14 46 202 210 ~ "Skip initial backup"   within 10s
press   select
wait    region 14 46 202 210 ~ "configured"            within 30s
press   select
wait    region 14 46 202 210 ~ "Account Tools"         within 30s
checkpoint passport-abandon
