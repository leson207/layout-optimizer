"""Regenerates the built-in keyboard files. Columns: id hand finger row col x y effort [flags]"""
import os
out = os.path.join(os.path.dirname(__file__), "..", "data")
HEAD = "# key <id> <hand> <finger p|r|m|i|t> <row> <col> <x> <y> <effort> [layer] [nosym]\n" \
       "#   layer = may be used as a hold-for-layer key;  nosym = never holds a symbol (modifier-only key)\n" \
       "# mod <C|S|A|G> <key ids...>\n"
F = {0: "p", 1: "r", 2: "m", 3: "i", 4: "i"}
STAG = {0: .6, 1: .2, 2: 0, 3: .15, 4: .25}
# Key effort of the Colemak Mod-DH model for column-staggered boards (pinky to inner index), 1.0 = index home key:
# https://github.com/ColemakMods/mod-dh/blob/gh-pages/webapp/resources/config/effort_matrix_simple_config.dat
NUM = [4.0, 3.3, 2.8, 2.8, 3.6]
EFF = [[3.0, 2.4, 2.0, 2.2, 3.2], [1.6, 1.3, 1.1, 1.0, 2.9], [3.2, 2.6, 2.3, 1.6, 3.0]]
OUT = [3.9, 3.4, 3.9]  # outer pinky column; the bottom one is an assumption
# Thumb values are assumptions: the best thumb key about as easy as a home key, as in dariogoetz's configs.
def split(outer):
    s = HEAD
    for r in range(3):
        if outer: s += f"key L{r}o L p {r} -1 -1 {r+.6:.2f} {OUT[r]}{' nosym' if r else ''}\n"
        for c in range(5): s += f"key L{r}{c} L {F[c]} {r} {c} {c} {r+STAG[c]:.2f} {EFF[r][c]}\n"
        for c in range(4, -1, -1): s += f"key R{r}{c} R {F[c]} {r} {13-c} {13-c} {r+STAG[c]:.2f} {EFF[r][c]}\n"
        if outer: s += f"key R{r}o R p {r} 14 14 {r+.6:.2f} {OUT[r]}{' nosym' if r==2 else ''}\n"
    for i, (c, e) in enumerate([(3, 1.9), (4, 1.1), (5, 1.4)]): s += f"key LT{i} L t 3 {c} {c} 3.4 {e} layer\n"
    for i, (c, e) in enumerate([(8, 1.4), (9, 1.1), (10, 1.9)]): s += f"key RT{i} R t 3 {c} {c} 3.4 {e} layer\n"
    if outer: s += "mod S L2o R2o\nmod C L1o\nmod A L10 R10\nmod G L11 R11\n"
    else: s += "mod G L10 R10\nmod A L11 R11\nmod C L12 R12\nmod S L13 R13\n"
    return s
open(f"{out}/split36.kb", "w").write(split(False))
open(f"{out}/split42.kb", "w").write(split(True))
# Sofle rev1 (6x4+5 per half). Coordinates: qmk_firmware keyboards/sofle/rev1/keyboard.json, thumbs from ZMK's
# josefadamcik/sofle.dtsi. Modifiers and layer keys sit where the default QMK and ZMK keymaps have them.
s = HEAD
ST = [.5, .375, .125, 0, .125, .25]
SF = "pprmii"
SE = [[4.6] + NUM] + [[OUT[r]] + EFF[r] for r in range(3)]
for r in range(4):
    for c in range(6): s += f"key L{r}{c} L {SF[c]} {r} {c} {c} {r+ST[c]:.2f} {SE[r][c]}{' nosym' if (r, c) == (3, 0) else ''}\n"
    for c in range(5, -1, -1): s += f"key R{r}{c} R {SF[c]} {r} {15-c} {15-c} {r+ST[c]:.2f} {SE[r][c]}{' nosym' if (r, c) == (3, 0) else ''}\n"
TH = [(2, 1.75, 4.37, 3.6, "nosym"), (3, 2.75, 4.12, 2.8, "nosym"), (4, 3.75, 4.12, 1.9, "nosym"), (5, 4.9, 4.12, 1.1, "layer"), (6, 6, 4.1, 1.4, "layer")]
for i, (c, x, y, e, f) in enumerate(TH): s += f"key LT{i} L t 4 {c} {x} {y} {e} {f}\n"
for i, (c, x, y, e, f) in enumerate(reversed(TH)): s += f"key RT{i} R t 4 {15-c} {15-x} {y} {e} {f}\n"
s += "mod S L30 R30\nmod C LT2 RT2\nmod A LT1 RT3\nmod G LT0 RT4\n"
open(f"{out}/sofle.kb", "w").write(s)
