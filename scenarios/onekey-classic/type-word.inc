# Type the word $W on the Classic's word entry ("Enter word #N"), then pick
# it from the candidates the device offers.
#
# Each place offers the letters that can follow what is typed so far (a..z
# for the first), starting on the first of them; `down` steps forward, `ok`
# takes the letter. Once few words are left the device lists them instead
# (its title is what was typed, then "_"): `down` until $W is the one shown,
# `ok`.
# A BIP-39 word is known by its first four letters, so four places at most.
repeat 1
  break if region 3 0 122 11 ~ "_"
  prefix P "$W" 1
  repeat 26
    break if region 0 26 128 11 ~ "$P"
    press down
  end
  press ok
  break if region 3 0 122 11 ~ "_"
  prefix P "$W" 2
  repeat 26
    break if region 0 26 128 11 ~ "$P"
    press down
  end
  press ok
  break if region 3 0 122 11 ~ "_"
  prefix P "$W" 3
  repeat 26
    break if region 0 26 128 11 ~ "$P"
    press down
  end
  press ok
  break if region 3 0 122 11 ~ "_"
  prefix P "$W" 4
  repeat 26
    break if region 0 26 128 11 ~ "$P"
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
