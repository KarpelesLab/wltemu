# After its first seed is saved, v5.6 shows a story once (hw-reference
# help-and-warning-screens.md, first-time UX): "Welcome! Your COLDCARD has
# been configured for best security: - USB disabled - NFC disabled -
# VirtDisk disabled", pointing to Settings -> Hardware On/Off. OK, and the
# main menu. A press that comes before the story listens is lost, so it is
# pressed again, as a person would.

# Older releases ask instead, one question at a time (5.1.x): "Enable
# NFC/Tap? Lets you Tap your mobile phone on the COLDCARD..." (declined,
# X) and "Disable USB port? If you intend to operate in Air-Gapped mode..."
# (accepted, OK): the state the later releases' story reports. Others go
# straight to the main menu.
repeat  6
  repeat  90
    run     1s
    break if region 0 0 122 17 ~ "Welcome"
    break if region 0 0 122 17 ~ "Enable NFC"
    break if region 0 0 122 17 ~ "Disable USB"
    break if region 0 0 122 64 ~ "Passphrase"
  end
  break if region 0 0 122 64 ~ "Passphrase"
  settle  500ms within 10s
  repeat  1
    break if not region 0 0 122 17 ~ "Enable NFC"
    png     enable-nfc.png
    mark
    press   x
  end
  repeat  1
    break if not region 0 0 122 17 ~ "Disable USB"
    png     disable-usb.png
    mark
    press   ok
  end
  repeat  1
    break if not region 0 0 122 17 ~ "Welcome"
    png     welcome.png
    mark
    press   ok
  end
  # A key that came before the question listened: it is asked again below.
  repeat  25
    run     100ms
    break if screen changed
  end
end
wait    region 0 0 122 64 ~ "Passphrase"        within 30s
