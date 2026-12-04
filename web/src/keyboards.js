// Keyboard and keypad faces, as the devices are engraved.
//
// Codes are what InputEvent::Key carries (src/wallet/mod.rs `keys`):
// printable keys send the Unicode scalar of their main legend; the others
// sit above the Unicode range. The board maps a code to its matrix position
// and the firmware applies Shift/Sym itself, so `alt` is only the printed
// secondary legend.

const B = 0x110000;
export const K = {
  UP: B + 1, DOWN: B + 2, LEFT: B + 3, RIGHT: B + 4, ENTER: B + 5, CANCEL: B + 6,
  BACKSPACE: B + 7, TAB: B + 8, SHIFT: B + 9, SYM: B + 10, POWER: B + 11,
  QR: B + 12, NFC: B + 13, LAMP: B + 14, SPACE: 0x20,
};

const ch = (c) => c.codePointAt(0);
// One row: main legends as a string, secondary legends as an array (or a
// string, one character per key; a space means none).
const row = (s, alts = []) => {
  const a = typeof alts === "string" ? [...alts] : alts;
  return [...s].map((c, i) => ({ label: c.toUpperCase(), alt: (a[i] ?? "").trim(), code: ch(c) }));
};

// Coldcard Q (photographed key caps).
export const COLDCARD_Q = {
  // The function cluster above the letters: two small columns, the D-pad,
  // and CANCEL / ENTER.
  cluster: {
    left: [
      [{ label: "⏻", code: K.POWER, title: "power" }, { label: "QR", code: K.QR }],
      [{ label: "NFC", code: K.NFC }, { label: "↦", code: K.TAB, title: "tab" }],
    ],
    pad: { up: { label: "▲", code: K.UP }, down: { label: "▼", code: K.DOWN }, left: { label: "◀", code: K.LEFT }, right: { label: "▶", code: K.RIGHT } },
    right: [{ label: "CANCEL", code: K.CANCEL }, { label: "ENTER", code: K.ENTER }],
  },
  rows: [
    row("1234567890", "!@#$%^&*()"),
    row("qwertyuiop", "-_`   []{}"),
    row("asdfghjkl'", "+  =:;~|\\\""),
    row("zxcvbnm,./", ["F1", "F2", "F3", "F4", "F5", "F6", "", "<", ">", "?"]),
    [
      { label: "☼", code: K.LAMP, title: "light" },
      { label: "SHIFT", alt: "CAPS", code: K.SHIFT, w: 2 },
      { label: "", code: K.SPACE, w: 3, title: "space" },
      { label: "SYM", code: K.SYM, w: 2 },
      { label: "⌫", code: K.BACKSPACE, title: "backspace" },
    ],
  ],
};

// Coldcard Mk3/Mk4/Mk5 numpad: arrows engraved on 5, 7, 8 and 9.
export const COLDCARD_NUMPAD_ARROWS = { 5: "up", 7: "left", 8: "down", 9: "right" };
