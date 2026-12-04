#!/usr/bin/env python3
"""Answer one step of a Trezor Model One's matrix ("advanced") recovery.

Learned black-box, from the emulated device's screen and trezorctl's own
instructions (no firmware or trezorlib source): the device asks for "the Nth
word of your mnemonic" and draws a grid of cells under the prompt. Each cell
holds a letter range of the word's prefix ("A-B", "C", "AP-AR", "ARE",
"AB A-O": prefix AB, third letter A to O), or,
at the last step, whole words, or "-" for an empty cell. The host answers
with the keypad position of the cell that holds the wanted word:

    3x3 grid          2x3 word list (left and right only)
    7 8 9             7 | 9
    4 5 6             4 | 6
    1 2 3             1 | 3

    matrix.py "<screen text, lines separated by |>" "<mnemonic>"

prints the key to type. The screen text is what a scenario's `capture X
screen` read: the prompt lines, then one entry per cell in reading order.
Exit status 1, with the reason, when the screen cannot be understood (an
unknown glyph reads as `?`: learn it, see the README).
"""

import re
import sys

ORDINAL = re.compile(r"(\d+)(st|nd|rd|th) word")


def fits(cell: str, word: str) -> bool:
    """Whether the word is behind this cell. Cells seen: a prefix ("C",
    "ABS"), a range of prefixes of one length ("A-B", "AP-AR"), a prefix
    and a range for the next letters ("AB A-O"), a whole word, "-"."""
    cell = cell.strip().lower()
    if cell in ("", "-"):
        return False
    prefix = ""
    if " " in cell:
        prefix, cell = cell.split(" ", 1)
        if not word.startswith(prefix):
            return False
    rest = word[len(prefix) :]
    if "-" in cell:
        lo, hi = (c.strip() for c in cell.split("-", 1))
        return lo <= rest[: len(lo)] <= hi
    return rest.startswith(cell)


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    lines = [l.strip() for l in sys.argv[1].split("|") if l.strip()]
    words = sys.argv[2].split()
    text = " ".join(lines)
    m = ORDINAL.search(text)
    if not m:
        sys.exit(f"no 'Nth word' prompt on the screen: {text!r}")
    index = int(m.group(1))
    if not 1 <= index <= len(words):
        sys.exit(f"the device asks for word {index} of a {len(words)}-word mnemonic")
    word = words[index - 1].lower()
    # The cells follow the prompt's last line.
    try:
        last = max(i for i, l in enumerate(lines) if "mnemonic" in l)
    except ValueError:
        sys.exit(f"no prompt on the screen: {text!r}")
    # One entry per grid row, its cells split by the gaps between the boxes
    # (read as `│`).
    cells = [c.strip() for row in lines[last + 1 :] for c in row.split("│")]
    # The cells' capital I and the bold lowercase l are the same bitmap, so
    # the glyph matcher reads both as one letter: in a cell of capitals it
    # is an I.
    cells = [c.replace("l", "I") if any(ch.isupper() for ch in c) else c for c in cells]
    if any("?" in c for c in cells):
        sys.exit(f"unknown glyphs in the cells {cells!r}: learn them (README)")
    keys = {9: [7, 8, 9, 4, 5, 6, 1, 2, 3], 6: [7, 9, 4, 6, 1, 3]}.get(len(cells))
    if keys is None:
        sys.exit(f"expected 6 or 9 cells, read {len(cells)}: {cells!r}")
    exact = [k for k, c in zip(keys, cells) if c.strip().lower() == word]
    hits = exact or [k for k, c in zip(keys, cells) if fits(c, word)]
    if len(hits) != 1:
        sys.exit(f"word {index} ({word!r}): {len(hits)} cells fit in {cells!r}")
    print(hits[0])


if __name__ == "__main__":
    main()
