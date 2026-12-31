"""Génère src/icons.rs depuis les icônes Fluent de Microsoft (licence MIT).

    npm pack @fluentui/svg-icons
    python tools/make-icons.py <dossier package/icons>      (demande fonttools)
"""
import re, sys
from pathlib import Path
from fontTools.svgLib.path import parse_path

ICONS = """
ADD add | CAMERA camera | VIDEO video | MORE more_horizontal | DROPPER eyedropper | CROP crop
UNDO arrow_undo | REDO arrow_redo | SAVE save | COPY copy | SHARE share | SETTINGS settings
FOLDER folder_open | PRINT print | MIC mic | MIC_OFF mic_off | TRASH delete | EMOJI emoji
TABLE table | REDACT eye_off | CHECK checkmark | CLOSE dismiss | BACK arrow_left | ZOOM zoom_in
PLAY play | PAUSE pause | STOP stop | ERASER eraser | TOUCH hand_draw | PAINT color | TRIM cut
FIT full_screen_maximize | SPEAKER speaker_2 | IMAGE image
TIMER_OFF timer_off | TIMER_BODY timer_3
TIMER_3 timer_3 | TIMER_10 timer_10 | SHAPES shapes
SQUARE square | CIRCLE circle | ARROW arrow_up_left | NONE prohibited
TEXT_SCAN scan_text | IMAGE_SCAN image_sparkle | SEARCH search_visual | QUICK_MARKUP image_edit
SOUND desktop_speaker | SOUND_OFF desktop_speaker_off | RECORD record
SNIP_WINDOW window | SNIP_SCREEN desktop | SNIP_FREE lasso
ASK question_circle | WINDOWS window_multiple | KEYBOARD keyboard | SYNC arrow_sync | INFO info
POWER power | DOWNLOAD arrow_download | GLOBE globe
"""
# Traits centrés entre deux pixels : décalage (x, y) qui les remet sur la grille.
NUDGE = {"ADD": (1, 1), "GLOBE": (1, 1), "BACK": (0, 1), "DOWNLOAD": (1, 0), "INFO": (1, 0), "POWER": (1, 0)}
SIZES = [16, 20, 24, 28, 32]


class Pen:
    def __init__(self):
        self.out = []

    def _add(self, c, *pts):
        n = lambda v: f"{v:.3f}".rstrip("0").rstrip(".").replace("-0.", "-.") or "0"
        self.out.append(c + " ".join(n(v) for p in pts for v in p))

    def moveTo(self, p): self.last = p; self._add("M", p)
    def lineTo(self, p): self.last = p; self._add("L", p)
    def curveTo(self, *p): self.last = p[-1]; self._add("C", *p)
    def qCurveTo(self, q, p):
        a = self.last
        mix = lambda u, v: tuple(x + (y - x) * 2 / 3 for x, y in zip(u, v))
        self.curveTo(mix(a, q), mix(p, q), p)
    def closePath(self): self._add("Z")
    def endPath(self): pass


def main():
    src = Path(sys.argv[1])
    out = ["//! Icônes Fluent de Microsoft (licence MIT, voir assets/LICENCE-fluent.txt).",
           "//! Fichier généré par tools/make-icons.py, ne pas modifier à la main.", "",
           "/// Une icône, dessinée séparément pour chaque taille en pixels.",
           "#[derive(Debug, PartialEq)]", "pub struct Art(pub &'static [(u8, &'static str)], pub (u8, u8));", ""]
    for name, icon in (e.split() for l in ICONS.strip().splitlines() for e in l.split("|")):
        kinds = []
        for size in SIZES:
            f = src / f"{icon}_{size}_regular.svg"
            if not f.exists():
                continue
            pen = Pen()
            for d in re.findall(r'<path[^>]* d="([^"]+)"', f.read_text()):
                parse_path(d, pen)
            if name == "TIMER_BODY":
                # Le chiffre est le dernier contour.
                last = max(i for i, c in enumerate(pen.out) if c[0] == "M")
                pen.out = pen.out[:last]
            kinds.append(f'    ({size}, "{"".join(pen.out)}"),')
        assert any(k.startswith("    (20,") for k in kinds), icon
        out += [f"pub const {name}: Art = Art(&[", *kinds, "], %s);" % (NUDGE.get(name, (0, 0)),)]
    Path("src/icons.rs").write_text("\n".join(out) + "\n", encoding="utf-8", newline="\n")


main()
