# After `wait screen lit` and `run 3s`: release 2.9.0 stops on its first
# boot on "INTERNAL ERROR / MM @ 0x0C05F924", the release's own bug, fixed
# in 2.9.1 ("Fix crash on first boot"; docs/wallets/trezor.md, *2.9.0's
# first-boot crash*). It has written its OTP block by then, so the next
# power-on goes past it: a person replugs the device. On every other
# release this does nothing. The condition is that screen's hash (the font
# does not need to read it).
repeat 1
break if screen != 5ba0df73029e5bed
power cycle                     # unplug, plug in again
wait    screen lit  within 20s
run     3s
end
