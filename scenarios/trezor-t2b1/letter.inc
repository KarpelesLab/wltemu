# Trezor Safe 3: one letter of $W on the recovery keyboard, letter $K
# (set by the includer). The keyboard is a carousel of the letters that can
# come next (and a "previous" item), one boxed in the middle; it starts at
# a random place for each letter ("Position of the cursor will change
# between entries"). Step right until the box holds the letter, then select
# it with both buttons. The box's inside is `60 30 9 14`.
char    C $W $K
repeat  30
  break if region 60 30 9 14 ~ "$C"
  press   right
  settle  150ms within 10s
end
expect  region 60 30 9 14 ~ "$C"
hold    left
hold    right
run     150ms
release left
release right
settle  300ms within 20s
