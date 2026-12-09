# Foundation Passport Founder's Edition, v2.4.0: a new wallet. The seed is
# made on the device, backed up to a microSD card under a Backup Code the
# device shows and quizzes, and the words are read off its screen; then
# what the device derives is checked against the words, independently
# (wltemu's btc steps, outscript).
#
# From a blank unit (`setup.inc`: PIN 123456) with a blank card in the
# slot: Create New Seed -> 12 Words -> Continue. The device draws the seed
# from its own entropy (the MCU's RNG and the ATECC608A; with rsemu the
# same every run for a given machine seed). It then shows the 20-digit
# Backup Code, which is read off the screen and typed back for its quiz,
# and writes `/sd/backups/<fingerprint>-backup-001.7z`. Asked whether to
# view the words now, yes: the 12 words in two columns.
#
# Checks:
# - the words are a valid BIP-39 mnemonic (`btc mnemonic`);
# - the backup is on the card;
# - Settings -> Device -> About: the master fingerprint is the words';
# - Account Tools -> Explore Addresses -> Segwit -> Receive: the first
#   receive address, read from its QR code, is the words' m/84'/0'/0'/0/0.
#
#   wltemu script scenarios/passport/onboarding.wlt [--prefix-state DIR]

include setup.inc

card    insert blank
# Create New Seed -> 12 Words -> Continue.
press   select
wait    region 20 52 190 18 ~ "Seed Length"            within 10s
press   select
wait    region 14 46 202 210 ~ "word seed phrase"      within 10s
press   select
wait    region 14 46 202 210 ~ "create your first"     within 60s
press   select
wait    region 14 46 202 210 ~ "show you the Backup"   within 10s
press   select
wait    region 14 46 202 210 ~ "security"              within 10s
press   select
wait    region 14 46 202 210 ~ "physical access"       within 10s
press   select

# The Backup Code, five rows of four digits, then its quiz.
wait    region 20 52 190 18 ~ "Backup Code"            within 10s
settle  500ms                                          within 10s
png     passport-backup-code.png
capture C1 region 14 98 202 13 nospace
capture C2 region 14 131 202 13 nospace
capture C3 region 14 164 202 13 nospace
capture C4 region 14 198 202 13 nospace
capture C5 region 14 232 202 13 nospace
press   select
wait    region 14 46 202 210 ~ "Code correctly"        within 10s
press   select
keytime 100ms 200ms
type    $C1
type    $C2
type    $C3
type    $C4
type    $C5
keytime 100ms 200ms settle 400ms
press   select
wait    region 14 46 202 210 ~ "correctly!"            within 10s
press   select
wait    region 14 46 202 210 ~ "-backup-001.7z"        within 60s
png     passport-backup-saved.png
card    expect backups/*-backup-001.7z
press   select

# The words, now: 1-6 in the left column, 7-12 in the right.
wait    region 14 46 202 210 ~ "view them now"         within 10s
press   select
wait    region 116 50 96 200 ~ "12"                    within 10s
settle  500ms                                          within 10s
png     passport-words.png
capture WORDS region 14 50 96 200 words
append  WORDS region 116 50 96 200 words
btc     mnemonic $WORDS count 12
press   select
wait    region 14 46 202 210 ~ "created"               within 30s
press   select
wait    region 14 46 202 210 ~ "configured"            within 30s
press   select
wait    region 14 46 202 210 ~ "Account Tools"         within 30s

# The device's fingerprint and first address, from the words.
include about.inc
btc     fingerprint $WORDS $FP
include address.inc
btc     address $WORDS m/84'/0'/0'/0/0 $AT
btc     address $WORDS m/84'/0'/0'/0/0 $A
