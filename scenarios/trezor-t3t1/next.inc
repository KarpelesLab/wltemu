# Move on from a screen that says "Tap to continue" (2.8.9 and later: a
# tap anywhere; the scenarios tap near the bottom) or "Swipe up" (2.8.7,
# the older UI, where that tap does nothing). Tap, then swipe up if the
# screen still asks for it. Shared by the scenarios (`include`).
touch   120 228                 # Tap to continue
settle  500ms within 30s
repeat  1
  break if not screen ~ "Swipe up"
  swipe   120 200 120 40        # Swipe up
  settle  500ms within 30s
end
