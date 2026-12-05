// Glyph fonts for in-tab scenario runs, kept in this browser.
//
// A scenario's `font trezor-t1b1.glyphs` names the templates its screen
// reads use (src/drive/glyph.rs). They are learned from emulator renders of
// the vendor's fonts (`wltemu glyphs learn`), so they are not in the
// repository and not in this page: the user picks the file once, and it is
// stored here under the name the scenarios use. Nothing leaves the browser.

const KEY = "wltemu:font:";

/** The stored text of font `name`, or null. */
export function getFont(name) {
  try {
    return localStorage.getItem(KEY + name);
  } catch {
    return null;
  }
}

/** Store font `name`; throws when the text is not a glyph font or storage is full. */
export function putFont(name, text) {
  // A learned font is a text file whose first meaningful line names it
  // (`font <name>`); refuse anything else before it is relied on.
  if (!/^\s*(#.*\n\s*)*font\s/m.test(text.slice(0, 4096))) throw new Error(`${name}: not a wltemu glyph font`);
  localStorage.setItem(KEY + name, text);
}

/** Forget font `name`. */
export function removeFont(name) {
  try {
    localStorage.removeItem(KEY + name);
  } catch { /* no storage */ }
}
