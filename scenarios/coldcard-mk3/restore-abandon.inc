# From the Empty Wallet menu (pin.inc), restore BIP-39's all-zero-entropy
# mnemonic "abandon abandon ... about" (12 words): Import Existing ->
# 12 Words -> the Seed Word Nest Menu (hw-reference menu-map-mk3-v4.2.0.md,
# B2), which picks a word by its letters: "a-", then "ab-", then the word.
# "abandon" is the first entry at every level; "about" is under "abo-", the
# fourth entry of the "ab-" list. Ends on the main menu (B3).

run     500ms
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
wait    region 0 0 80 17 ~ "a-"                 within 10s
settle  200ms within 5s
press   ok
wait    region 0 0 80 17 ~ "ab-"                within 10s
settle  200ms within 5s
press   ok
wait    region 0 0 80 17 ~ "abandon"            within 10s
settle  200ms within 5s
press   8
settle  500ms within 5s
press   8
settle  500ms within 5s
press   8
wait    region 0 0 80 64 ~ ">abo-"              within 10s
press   ok
wait    region 0 0 80 17 ~ ">about"             within 10s
settle  200ms within 5s
press   ok
# "Applying...", then the main menu.
wait    region 0 0 122 64 ~ "Passphrase"        within 60s
