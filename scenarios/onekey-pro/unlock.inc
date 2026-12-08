# OneKey Pro: from "Wallet is Ready" to the home screen. Continue; the two
# pages of the introduction (Download, Connect Wallet, each its arrow);
# the lock screen; "Tap to unlock", the PIN pad (1234), the home screen
# (the app drawer).
touch   356 744
settle  1s within 30s
touch   356 744
settle  1s within 30s
touch   356 744
settle  1s within 30s
png     locked.png
touch   240 700
run     2s
include pin-1234.inc
settle  1s within 30s
run     2s
png     home.png
