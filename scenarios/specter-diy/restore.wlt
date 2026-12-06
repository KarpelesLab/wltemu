# Specter DIY: restore "abandon x11 about" on the touch keyboard (DRAFT:
# stops at the device's error after "Generating keys...", rsemu#183).
#
# From an empty board: the first boot (boot.wlt), then a PIN on the
# scrambled keypad, read off the screen digit by digit (tap-match with a
# learned digit font: docs/wallets/specter.md, "Driving the UI"), confirmed
# on a keypad scrambled again. The first boot's flash phase is the slow
# part (~130 s virtual), so the scenario takes it once and forks from a
# snapshot: first a confirmation that does not match, then the real one.
# Then "Enter recovery phrase", the twelve words typed key by key, Done.
#
# Blocked there, upstream: the firmware keeps its wallets and settings in a
# FAT file system on the QSPI NOR (/qspi), which it cannot read back on
# rsemu 0.0.27's model of the board's N25Q128A (rsemu#183: Quad I/O reads
# need a Winbond QE bit the Micron part does not have, and their dummy
# clocks are the W25Q's). Creating the default wallet fails with ENODEV. The
# address and xpub checks below the stop wait for that fix.
#
# Slow: about 300 s of virtual time, 15 to 20 minutes on the interpreter.

model   specter-diy
image   fw:1.10.5
font    specter-diy.glyphs

include boot.wlt
snapshot choose-pin

# A tap is held 200 ms and the next comes 800 ms later: the firmware
# redraws the anti-phishing words after each one and misses a finger that
# comes and goes while it does (as a fast typist would on the device).
keytime 200ms 800ms
env     PIN 1234

# -- a confirmation that does not match ---------------------------------------
repeat 4
  char D $PIN $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
png     pin-chosen.png
touch   240 735                                   # Next
settle  500ms within 20s
png     confirm-pin.png
repeat 4
  char D 4321 $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
touch   240 735
settle  1s within 20s
expect  screen == 86425cf02044bf6e                # "PIN codes are different!"
png     pin-mismatch.png

# -- the real one, from the same first boot -----------------------------------
restore choose-pin
repeat 4
  char D $PIN $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
touch   240 735
settle  500ms within 20s
repeat 4
  char D $PIN $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
touch   240 735
# "Processing... Setting up PIN code...": the dialog's top strip, until it
# goes (about 50 s virtual: internal flash writes).
wait    region 45 205 390 20 == 48a9f13a9ede839c within 20s
wait    region 45 205 390 20 != 48a9f13a9ede839c within 300s
settle  2s within 60s
expect  screen == 35c077c1a7acccc2                # "What do you want to do?"
png     menu.png

# -- the recovery phrase ------------------------------------------------------
touch   240 224                                   # Enter recovery phrase
settle  1s within 30s
png     keyboard.png
repeat 11
  multitap abandon q=25,573 w=71,573 e=119,573 r=167,573 t=214,573 y=262,573 u=309,573 i=357,573 o=404,573 p=451,573 a=28,637 s=79,637 d=131,637 f=184,637 g=237,637 h=290,637 j=343,637 k=396,637 l=449,637 z=31,701 x=90,701 c=149,701 v=208,701 b=268,701 n=327,701 m=387,701
  touch 237 765                                   # Next word
end
multitap about q=25,573 w=71,573 e=119,573 r=167,573 t=214,573 y=262,573 u=309,573 i=357,573 o=404,573 p=451,573 a=28,637 s=79,637 d=131,637 f=184,637 g=237,637 h=290,637 j=343,637 k=396,637 l=449,637 z=31,701 x=90,701 c=149,701 v=208,701 b=268,701 n=327,701 m=387,701
settle  500ms within 10s
png     phrase.png
touch   397 765                                   # Done
# "Generating keys... Please wait until the process is complete."
wait    region 45 205 390 20 == 48a9f13a9ede839c within 20s
wait    region 45 205 390 20 != 48a9f13a9ede839c within 300s
settle  2s within 60s
png     generated.png

# STOP (rsemu#183): creating the default wallet on /qspi fails, "OSError:
# [Errno 19] ENODEV" in keystore/ram.py save_aead. This is that screen; when
# it changes, the stop is gone and the checks below take over.
expect  screen == 66cd203fd235cc99

# Next, once /qspi works: the default wallet's first receive address and the
# master xpub read off the screen (a font for the UI's text), then:
#   btc fingerprint "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about" 73c5da0a
#   btc address "..." m/84h/0h/0h/0/0 $ADDRESS
#   btc xpub "..." m/84h/0h/0h $XPUB
