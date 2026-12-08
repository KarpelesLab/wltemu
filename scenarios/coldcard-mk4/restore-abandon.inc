# From the Empty Wallet menu (pin.inc), restore BIP-39's all-zero-entropy
# mnemonic "abandon abandon ... about" (12 words): Import Existing -> 12
# Words -> the Seed Word Nest Menu
# (hw-reference menu-map-mk4-mk5-q1-v5.6.2.md, B2), which picks a word by
# its letters, as on the Mk3: "a-", then "ab-", then the word, with "Word N"
# at the right. "abandon" is the first entry at every level; for the last
# word the nest lists the checksum-valid words under "a-", "about" first.
# Ends on the main menu (B3).

run     500ms
# Picked by name: Codex32 (5.6.3) comes before Import Existing, and 5.1.x
# lists 24 Words first.
menu-pick "Import Existing"        region 0 0 122 52
wait    region 0 0 122 64 ~ "12 Words"          within 10s
menu-pick "12 Words"               region 0 0 122 52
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
# The twelfth word is the checksum word. Later releases offer only the
# words that complete a valid mnemonic, listed under "a-" straight away,
# "about" first; 5.1.x and 5.2.x nest it like any other word (ab-, abo-).
# nest-pick reads its way down either.
wait    region 0 0 80 17 ~ "a-"                 within 10s
settle  200ms within 5s
png     restore-last-word.png
nest-pick about                    region 0 0 90 58
# "Applying...", the first-seed story, then the main menu.
include welcome.inc
