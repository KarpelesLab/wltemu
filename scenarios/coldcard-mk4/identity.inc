# From the main menu (B3): Advanced/Tools ("Advanced" on 5.1.x) -> View
# Identity, and the master key fingerprint it shows, in `FP`. Menus are
# picked by name (`menu-pick`), so the same lines work whatever items a
# release puts above these.

run     500ms
menu-pick Advanced                 region 0 0 122 52
# Advanced/Tools opens on Backup; View Identity is further down.
wait    region 0 0 122 64 ~ "Backup"            within 10s
run     300ms
menu-pick "View Identity"          region 0 0 122 52
wait    region 0 0 122 64 ~ "Master Key"        within 30s
settle  500ms within 10s
png     identity.png
show
