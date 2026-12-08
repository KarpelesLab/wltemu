# Krux on the Maix Amigo: sign a PSBT that comes in as BC-UR, Blockchain Commons'
# animated QR format (a `crypto-psbt` UR, fountain-coded parts), and read
# the signed PSBT back off the screen as Krux shows it: a UR again.
#
# The PSBT and the checks are sign-psbt.wlt's (`sign-start.inc`,
# `sign-review.inc`); only the transport differs. `qrparts` cuts the PSBT
# as a phone wallet would (outscript's UR encoder); `capture SIGNED qr
# parts` decodes Krux's parts (outscript's fountain decoder) and gives
# the PSBT in Base64.
#
#   wltemu script scenarios/krux-amigo/sign-psbt-ur.wlt [--prefix-state DIR]

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

include load-abandon.inc
include sign-start.inc

# Fragments of at most 60 bytes: seven parts of 159 characters, as dense
# as the pMofN parts Krux reads in sign-psbt.wlt.
qrparts PARTS ur 60 $PSBT
nth     PART "$PARTS" 1
camera  qr $PART
touch   160 102
repeat  10
repeat  7
nth     PART "$PARTS" $N
camera  qr $PART
run     700ms
break if screen ~ "Fee:"
end
break if screen ~ "Fee:"
end
camera  none

include sign-review.inc

# The signed PSBT, as UR parts, read off the screen.
capture SIGNED qr parts                   within 60s
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
png     krux-amigo-signed-ur.png
