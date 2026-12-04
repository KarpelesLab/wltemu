# Trezor Model T: set up a new wallet, as far as the backup check.
#
# DRAFT: runs on stock 2.13.1 up to the "Check wallet backup" quiz, and
# stops there on purpose (`fail` at the end). What is left is reading the
# screen: the quiz's three answers are dark anti-aliased text on light
# buttons, which the glyph matcher binarises against the panel's black and
# breaks into fragments; the word pages need their page dots kept out of
# the reading region. Once the matcher binarises a bar against its own
# colour (docs/scenarios.md, "Model T"), this scenario reads the 12 words
# (`append WORDS region 0 50 210 100`), answers each "Select word N of 12"
# by tapping the button that reads the N-th word, and checks the words
# against the device's address as onboarding.wlt does on the Model One.
#
# What it shows today: trezorctl 0.20.2 drives the Model T over the UDP
# bridge; the device creates the wallet (its TRNG and the host's entropy,
# ~50 s of virtual time of "Processing", see docs/wallets/trezor.md); taps,
# swipes up through the word pages, and "hold to confirm" all work.
#
# Coordinates are display pixels (240x240). Screens are matched by their
# hash where no font is needed; PNGs of each step go to --out.

model      trezor-t2t1
image      fw:2.13.1
bootloader auto                 # the one releases.json names (2.1.16)
seed       1

bridge     udp:0
host timeout 600s

wait    screen lit  within 20s
host run ${TREZORCTL:-trezorctl} -p $BRIDGE wait-for-emulator -t 120
# BIP-39, 12 words; no entropy-check rounds (each costs ~35 s of virtual time).
host start @setup ${TREZORCTL:-trezorctl} -p $BRIDGE device setup -t 128 -b bip39 -e 0
run     3s
png     create-wallet.png
touch   155 212                 # CREATE WALLET

# "Processing... Done", then "Wallet created successfully": BACK UP.
wait    screen == 2bd101798602d12d  within 120s
png     wallet-created.png
touch   172 207                 # BACK UP
settle  500ms
touch   172 207                 # CONTINUE ("contains 12 words")
settle  500ms
touch   172 207                 # OK, I UNDERSTAND
settle  500ms
png     words-1.png             # words 1-4
swipe   120 180 120 40
settle  500ms
png     words-2.png             # words 5-8
swipe   120 180 120 40
settle  500ms
png     words-3.png             # words 9-12, HOLD TO CONFIRM
touch   172 208 2500ms          # hold to confirm
settle  500ms
png     check-backup.png        # "Select word N of 12" and three answers
fail    the backup check needs the quiz read off the screen (see the header)
