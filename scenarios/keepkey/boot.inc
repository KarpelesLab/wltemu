# KeepKey: power on, open the session and ask for `Features` (a blank
# device). Shared by onboarding.wlt and recover-abandon.inc.
#
# The 5.0.0 pre-release is not signed with KeepKey's release keys, so
# bootloader 1.0.x stops before starting it: "UNOFFICIAL FIRMWARE / Do you
# want to continue booting?" (docs/wallets/keepkey.md, *Firmware before
# 6.1*). The device's own answer is a held button: its icon fills over
# about 2.5 s and turns into a check mark, and the firmware starts once the
# button is let go. The `Initialize` sent before waits on the host side and
# is answered by the firmware. Every other release goes straight to its
# firmware and answers at once.

wait    screen lit  within 20s
trezor  start
trezor  send   Initialize
repeat  200
  break if trezor received Features
  break if screen ~ "continue booting"
  run     100ms
end
repeat  1
  break if not screen ~ "continue booting"
  png     unofficial-firmware.png
  hold    confirm
  run     3000ms
  release confirm
end
trezor  expect Features initialized=false within 10s
