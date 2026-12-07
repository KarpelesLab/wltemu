# After its first seed is saved, v5.6 shows a story once (hw-reference
# help-and-warning-screens.md, first-time UX): "Welcome! Your COLDCARD has
# been configured for best security: - USB disabled - NFC disabled -
# VirtDisk disabled", pointing to Settings -> Hardware On/Off. OK, and the
# main menu. A press that comes before the story listens is lost, so it is
# pressed again, as a person would.

wait    region 0 0 122 17 ~ "Welcome"           within 90s
settle  500ms within 10s
png     welcome.png
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 122 17 ~ "Welcome"
  end
  break if not region 0 0 122 17 ~ "Welcome"
end
wait    region 0 0 122 64 ~ "Passphrase"        within 30s
