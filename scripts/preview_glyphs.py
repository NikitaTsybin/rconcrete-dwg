"""Read metrics and outlines for a local drawing preview.

Explicit font sources only. For the PDF route install PyMuPDF as well as
fontTools. No PDF engine or font files are linked to the DWG reader.
"""
from io import BytesIO
from pathlib import Path
import re

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont


def _family(name):
    name = re.sub(r"^[A-Z]{6}\+", "", name)
    return re.sub(r"[\s_-]+", "", name).casefold()


def _collect(font, mapping, characters, family):
    names = font["name"]
    if _family(family) not in {
        _family(names.getDebugName(key) or "") for key in (1, 4, 6, 16)
    }:
        raise ValueError("Font family mismatch")
    if "glyf" not in font or "OS/2" not in font:
        raise ValueError("Expected a TrueType font with horizontal metrics")
    if font["OS/2"].fsType & (2 | 0x0100 | 0x0200):
        raise ValueError("Restricted font or subsetting not permitted")
    missing = [c for c in sorted(set(characters)) if mapping.get(c, ".notdef") == ".notdef"]
    if missing:
        raise ValueError("Missing glyphs: " + ", ".join(f"U+{ord(c):04X}" for c in missing))
    table = font["glyf"]
    cap = getattr(font["OS/2"], "sCapHeight", 0)
    if cap <= 0 and "H" in mapping:
        cap = table[mapping["H"]].yMax
    if cap <= 0:
        raise ValueError("Unknown cap height")
    glyph_set = font.getGlyphSet()
    out = {}
    for c in sorted(set(characters)):
        key = mapping[c]
        glyph = table[key]
        advance, lsb = font["hmtx"][key]
        bounds = None
        if glyph.numberOfContours:
            bounds = [lsb, lsb + glyph.xMax - glyph.xMin]
        elif not c.isspace():
            raise ValueError(f"No outline for U+{ord(c):04X}")
        pen = SVGPathPen(glyph_set)
        glyph_set[key].draw(pen)
        out[c] = dict(advance=advance, ink=bounds, path=pen.getCommands())
    return dict(family=family, cap=cap, glyphs=out)


def from_ttf(path, characters, family):
    """Use a caller-supplied font with a Unicode cmap."""
    with TTFont(Path(path)) as font:
        mapping = {chr(i): k for i, k in (font.getBestCmap() or {}).items()}
        return _collect(font, mapping, characters, family)


def from_pdf(path, page_number, characters, family):
    """Use one unambiguous embedded TrueType subset on a 1-based page."""
    import pymupdf

    with pymupdf.open(path) as doc:
        if not 1 <= page_number <= len(doc):
            raise ValueError("Page out of range")
        page = doc[page_number - 1]
        refs = {f[0] for f in page.get_fonts() if _family(f[3]) == _family(family)}
        if len(refs) != 1:
            raise ValueError("Expected a single matching font on this page")
        data = doc.extract_font(refs.pop())[3]
        if not data:
            raise ValueError("No embedded font data")
        with TTFont(BytesIO(data)) as font:
            order = font.getGlyphOrder()
            lookup = {}
            # PDF subsets can have no cmap. Use the actual Unicode/GID pairs
            # reported by the PDF renderer, never positional matches to DWG text.
            for span in page.get_texttrace():
                if _family(span["font"]) != _family(family):
                    continue
                for code, gid, *_ in span["chars"]:
                    if not 0 <= code <= 0x10FFFF or chr(code) not in characters:
                        continue
                    if code == 0xFFFD or not 0 < gid < len(order):
                        raise ValueError("Invalid Unicode or glyph ID")
                    if lookup.setdefault(chr(code), order[gid]) != order[gid]:
                        raise ValueError("Ambiguous character mapping")
            return _collect(font, lookup, characters, family)
