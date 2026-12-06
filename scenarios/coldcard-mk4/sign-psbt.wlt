# Coldcard Mk4, stock v5.6.3: clear-sign a PSBT from the microSD card.
# The unsigned PSBT goes on a card, the person reviews the outputs on the
# screen and approves, and the signed PSBT comes back off the card.
#
# DRAFT, NOT RUN PAST THE SELF-TEST. See factory.inc and onboarding.wlt.
# The card half runs today: the Mk4's socket and its SD_DETECT switch are
# modelled, and the `card` steps work on any board with a socket
# (docs/automation.md, "Cards").
#
# Menu map (hw-reference menu-map-mk4-mk5-q1-v5.6.2.md) B3: Ready To Sign
# finds a PSBT on the card (one file: it signs it; several: a file picker),
# shows the transaction, and on OK writes `<name>-signed.psbt` (and the
# final transaction, when it is complete) back to the card.
#
# `unsigned.psbt` beside this file is the PSBT to sign: it must spend from
# the wallet on the unit (the restore.wlt one, "abandon ... about"). Make it
# with any wallet watching that seed's xpub; it is not committed here.
#
#   wltemu script scenarios/coldcard-mk4/sign-psbt.wlt --out out/

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

# TODO: the restore steps of restore.wlt, up to the main menu.
include factory.inc
wait    screen ~ "Ready To Sign"           within 300s

# A card with the PSBT on it: card out, file on, card in.
card    put unsigned.psbt unsigned.psbt

# Ready To Sign is the first item.
press   ok
# The review: amount, destination, fee; recorded for the report.
wait    screen ~ "OK TO SEND"              within 60s
png     sign-review.png
press   ok
# The firmware writes the signed PSBT next to the unsigned one.
card    expect *-signed.psbt               within 60s
card    get *-signed.psbt signed.psbt
png     sign-done.png
