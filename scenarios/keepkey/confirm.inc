# KeepKey: confirm the dialog on the screen by holding the button: 1.2 s
# from 6.x on; 5.x wants it held about 3 s, and after a shorter hold still
# shows the same dialog (its hold icon empty again), so hold again then.
mark    screen
hold    confirm
run     1200ms
release confirm
settle  500ms within 20s
repeat  1
  break if screen changed
  hold    confirm
  run     3500ms
  release confirm
end
