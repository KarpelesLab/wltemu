# From the Empty Wallet menu (pin.inc), restore BIP-39's all-zero-entropy
# mnemonic "abandon abandon ... about" (12 words): Import Existing (the
# second item, third on 5.6.3) -> 12 Words (the first) -> the Seed Word Nest Menu
# (hw-reference menu-map-mk4-mk5-q1-v5.6.2.md, B2), which picks a word by
# its letters, as on the Mk3: "a-", then "ab-", then the word, with "Word N"
# at the right. "abandon" is the first entry at every level; for the last
# word the nest lists the checksum-valid words under "a-", "about" first.
# Ends on the main menu (B3).

run     500ms
# Codex32 (5.6.3) comes before Import Existing; older releases have none.
repeat  1
  break if not region 0 0 122 64 ~ "Codex32"
  press   8
  settle  300ms within 5s
end
press   8
settle  300ms within 5s
press   ok
wait    region 0 0 122 64 ~ "12 Words"          within 10s
run     300ms
press   ok
repeat  11
  wait    region 0 0 80 17 ~ "a-"               within 10s
  settle  200ms within 5s
  press   ok
  wait    region 0 0 80 17 ~ "ab-"              within 10s
  settle  200ms within 5s
  press   ok
  wait    region 0 0 80 17 ~ "abandon"          within 10s
  settle  200ms within 5s
  press   ok
end
# The twelfth word is the checksum word, and the nest offers only the words
# that complete a valid mnemonic: under "a-" they are listed straight away,
# "about" first.
wait    region 0 0 80 17 ~ "a-"                 within 10s
settle  200ms within 5s
press   ok
wait    region 0 0 80 17 ~ ">about"             within 10s
settle  200ms within 5s
png     restore-last-word.png
press   ok
# "Applying...", the first-seed story, then the main menu.
include welcome.inc
