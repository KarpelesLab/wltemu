# After the PIN: the wallet is written ("Processing...", "Updating (n%)",
# then "PIN is set" (the Classic's "PIN is set!") on a new wallet, which
# waits for `ok`; the 1S stores its mnemonic in the SE there), then
# "Congratulations!" and a few screens of advice, each `ok`, to the home
# screen.
repeat  240
  break if region 3 0 122 11 ~ "Congratulations!"
  repeat 1
    break if screen !~ "PIN is set"
    press ok
  end
  run   500ms
end
expect  region 3 0 122 11 ~ "Congratulations!"
expect  screen ~ "Wallet is ready!"
repeat  8
  press ok
  break if region 0 26 128 14 ~ "OneKey Classic"
end
expect  region 0 26 128 14 ~ "OneKey Classic"
