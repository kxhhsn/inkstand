#!/usr/bin/env python3
"""Cut the letters of the headings out of Noto Serif CJK (SIL Open Font License, see static/font/OFL.txt): website/font.py [FONT.ttc]

Most visitors have no such font, and the whole one would be 20 MB. Run it after headings have changed; build.py says when that is needed.
Needs fonttools."""
from __future__ import annotations

from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
SOURCE = '/usr/share/fonts/opentype/noto/NotoSerifCJK-Bold.ttc'
# Numbers change with every release.
ALWAYS = '0123456789. ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz，。、“”：'


def wanted() -> set[str]:
    """Every character that a template shows in this font."""
    found = set(ALWAYS)
    for file in (HERE / 'pages').glob('*.html'):
        if file.name == 'doc.html':
            continue
        text = file.read_text(encoding='utf-8')
        marked = re.findall(r'<(\w+) class="[^"]*serif[^"]*"[^>]*>(.*?)</\1>', text, re.S)
        parts = re.findall(r'<h[12][^>]*>(.*?)</h[12]>', text, re.S) + [part for _, part in marked]
        found.update(re.sub(r'<[^>]+>|\{\{.*?\}\}|\s', '', ''.join(parts)))
    from build import DOCS
    return found | {letter for heading, _ in DOCS for letter in heading}


def main() -> int:
    from fontTools import subset
    from fontTools.ttLib import TTCollection
    fonts = TTCollection(sys.argv[1] if len(sys.argv) > 1 else SOURCE, lazy=True).fonts
    font = next(f for f in fonts if f['name'].getDebugName(16) == 'Noto Serif CJK SC' or f['name'].getDebugName(1) == 'Noto Serif CJK SC')
    letters = ''.join(sorted(wanted()))
    # Quotation marks and commas take half a place beside each other, as in print.
    cutter = subset.Subsetter(subset.Options(layout_features=['kern', 'halt', 'palt', 'locl'], name_IDs=[0, 13, 14], hinting=False))
    cutter.populate(text=letters)
    cutter.subset(font)
    font.flavor = 'woff'
    target = HERE / 'static' / 'font' / 'heading.woff'
    font.save(target)
    target.with_suffix('.txt').write_text(f'{letters}\n', encoding='utf-8')
    print(f'{len(letters)} letters, {target.stat().st_size / 1000:.0f} KB')
    return 0


if __name__ == '__main__':
    sys.exit(main())
