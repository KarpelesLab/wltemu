# CatCard 7.0.0-beta1 on the Mk3 board (the v3.0.6 bootloader): from reset
# to "Wallet created", shared by coldcard-mk3-catcard-usb.wlt and
# coldcard-mk3-catcard-host.wlt (these steps and their timings are what
# draws WORDS from the seeded TRNGs, so both make the same wallet), with a
# checkpoint at the end (docs/automation.md, "Prefix states").
#
# The including scenario names the model, image, bootloader and font.

env     WORDS "rescue fish sun spoil bulk negative blade chronic say rural east bacon"

# CatCard attaches USB from bring-up, before the PIN prompt.
run     45s
diag
png     catcard-no-pin.png

# Ping "hello": Ok, 5 bytes, "hello".
usb     send   01 00 0100 05000000 68656c6c6f
usb     expect 010000000500000068656c6c6f within 5s

# Identify: Ok, 16 bytes: protocol 2, then the board ("mk3", length
# prefixed) and the version string ("7.0.0b1" for 7.0.0-beta1).
usb     send   01 00 0200 00000000
usb     expect 01000000100000000200 within 5s

# "No PIN set": choose a PIN. New PIN prefix 12, then the anti-phishing
# words (accepted), suffix 3456; the same again to confirm ("Repeat
# prefix"); then the login with it. The run times are the ones the words
# below were drawn with.
press ok
run 1s
type 12
run 500ms
press ok
run 2s
press ok
run 2s
type 3456
run 500ms
press ok
run 3s
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 5s
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 10s
png     catcard-menu.png
# The menu (New, Import, Utils, Settings, ...): New -> 12 words (second)
# -> "Create wallet?" -> "Add your own?" (device only) -> "Entropy OK" ->
# the words, scrolled to the end -> the quiz ("Which is word N?", three
# numbered choices), answered from the words: read off the OLED with
# CatCard's own faces (`catcard-mk3.glyphs`, docs/wallets/coldcard.md,
# "CatCard"), the word picked by its number, its choice's key pressed.
press ok
run 2s
press 8
run 300ms
press ok
run 3s
press ok
run 5s
press ok
run 5s
press ok
run 5s
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
# The last page of words (the numbers and words left of x = 80; the
# picture right of them is noise art): the twelfth is the last of WORDS.
expect  region 0 46 80 18 ~ "12 bacon"
press ok
run 3s
wait    region 0 0 122 64 ~ "Which is word"   within 10s
png     catcard-quiz.png
repeat 12
  break if region 0 0 122 64 !~ "Which is word"
  # Which word: the title's number ("Which is word 7?": `nth` takes the
  # first number, and the `?` is a glyph the font knows).
  capture T region 0 0 122 15
  nth     W "$WORDS" "$T"
  repeat 1
    break if region 0 0 122 64 !~ "1 $W"
    press 1
    run   2s
  end
  repeat 1
    break if region 0 0 122 64 !~ "2 $W"
    press 2
    run   2s
  end
  repeat 1
    break if region 0 0 122 64 !~ "3 $W"
    press 3
    run   2s
  end
end
wait    region 0 0 122 64 ~ "Wallet created"  within 10s
png     catcard-wallet-created.png
checkpoint catcard-mk3-wallet
