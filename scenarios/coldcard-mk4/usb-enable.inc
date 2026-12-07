# USB back on after the first-seed story switched it off (welcome.inc):
# Settings (fifth on the main menu) -> Hardware On/Off (second) -> USB
# Port (first): a chooser, "Default On" above "Disable USB", which is
# ticked; 5 moves up.
run     500ms
repeat  12
  break if region 0 0 122 64 ~ ">Settings"
  press   8
  settle  300ms within 5s
end
press   ok
wait    region 0 0 122 64 ~ "Hardware On/Off"   within 10s
run     300ms
press   8
settle  300ms within 5s
press   ok
wait    region 0 0 122 64 ~ "USB Port"          within 10s
run     300ms
press   ok
wait    region 0 0 122 64 ~ "Default On"        within 10s
run     300ms
press   5
settle  300ms within 5s
expect  region 0 0 122 17 ~ ">Default On"
press   ok
settle  500ms within 10s
# The host enumerates the device again.
run     3s

