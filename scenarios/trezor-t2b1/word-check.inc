# Trezor Safe 3: once few words are left the recovery keyboard offers them
# instead of letters, on the same carousel, one boxed. Step right a few
# times looking for $W in the box (`30 30 68 14`, inside its edges); on
# the letter carousel the steps are harmless (the next letter is looked for
# from wherever the cursor is), and a single boxed letter can never read as
# a whole word.
repeat  6
  break if region 30 30 68 14 ~ "$W"
  press   right
  settle  150ms within 10s
end
