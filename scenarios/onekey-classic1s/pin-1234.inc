# PIN 1234 on the Classic 1S's PIN screen (the Classic's): each place
# starts on a digit the device picks at random, `down` steps it (0..9, then
# ✓); `ok` takes it.
# After the fourth digit the place offers ✓ first: `ok` there ends the PIN.
repeat 11
  break if region 0 26 128 11 ~ "1"
  press down
end
press ok
repeat 11
  break if region 0 26 128 11 ~ "2"
  press down
end
press ok
repeat 11
  break if region 0 26 128 11 ~ "3"
  press down
end
press ok
repeat 11
  break if region 0 26 128 11 ~ "4"
  press down
end
press ok
repeat 11
  break if region 0 26 128 11 ~ "✓"
  press down
end
press ok
