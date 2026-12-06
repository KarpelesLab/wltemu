# From the main menu (B3): Advanced/Tools -> View Identity, and the master
# key fingerprint it shows, in `FP`. Menus are walked by reading them, so
# the same lines work whatever items a release puts above these.

run     500ms
repeat  12
  break if region 0 0 122 64 ~ ">Advanced"
  press   8
  settle  300ms within 5s
end
press   ok
wait    region 0 0 122 64 ~ "View Identity"     within 10s
run     300ms
repeat  12
  break if region 0 0 122 64 ~ ">View Identity"
  press   8
  settle  300ms within 5s
end
press   ok
wait    region 0 0 122 64 ~ "Fingerprint"       within 30s
settle  500ms within 10s
png     identity.png
show
