# Type the word $W on the Classic 1S's word entry ("Enter Word #N"), then
# pick it from the candidates the device offers.
#
# The 1S shows eight places ("a _ _ _ _ _ _ _"), the current one on a letter
# wheel: `down` steps it forward, `up` back, `ok` takes the letter and moves
# to the next place. Once one word (or a few) is left the device lists the
# candidates instead (its title is what was typed, then "_"): `down` until
# $W is the one shown, `ok`. The places read with a space between letters,
# so the line is matched against the letters taken so far, spaced ($SP),
# and the one wanted.
# A BIP-39 word is known by its first four letters, so four places at most.
env     SP ""
repeat 1
  break if region 3 0 122 11 ~ "_"
  char C "$W" 1
  repeat 26
    break if region 0 26 128 11 ~ "$SP$C"
    press down
  end
  press ok
  env SP "$SP$C "
  break if region 3 0 122 11 ~ "_"
  char C "$W" 2
  repeat 26
    break if region 0 26 128 11 ~ "$SP$C"
    press down
  end
  press ok
  env SP "$SP$C "
  break if region 3 0 122 11 ~ "_"
  char C "$W" 3
  repeat 26
    break if region 0 26 128 11 ~ "$SP$C"
    press down
  end
  press ok
  env SP "$SP$C "
  break if region 3 0 122 11 ~ "_"
  char C "$W" 4
  repeat 26
    break if region 0 26 128 11 ~ "$SP$C"
    press down
  end
  press ok
end
expect  region 3 0 122 11 ~ "_"
repeat 12
  break if region 0 14 128 26 ~ "$W"
  press down
end
expect  region 0 14 128 26 ~ "$W"
press   ok
