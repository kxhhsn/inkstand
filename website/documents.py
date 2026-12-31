"""The documents of the repository as parts of web pages. Knows what they use and nothing else: headings, paragraphs, lists, tables, code,
bold text and links."""
from __future__ import annotations

from collections.abc import Callable
from html import escape
import re

LIST = re.compile(r'( *)(-|\d+\.) +(.*)')


def slug(title: str) -> str:
    """The name of a heading in links, as GitHub makes it."""
    return re.sub(r'\s', '-', re.sub(r'[^\w\s-]', '', title.lower()).strip())


class Page:
    """`link` turns the target of a link into one that works on the website."""

    def __init__(self, source: str, link: Callable[[str], str]):
        self.link = link
        self.headings: list[tuple[int, str, str]] = []
        self.html = self.blocks(source.split('\n'))

    def text(self, source: str) -> str:
        codes: list[str] = []

        def keep(found: re.Match) -> str:
            codes.append(f'<code>{escape(found[1])}</code>')
            return f'\0{len(codes) - 1}\0'

        def anchor(found: re.Match) -> str:
            return f'<a href="{escape(self.link(found[2]))}">{found[1]}</a>'

        text = escape(re.sub(r'`([^`]+)`', keep, source.replace('\\|', '|')), quote=False)
        text = re.sub(r'\[([^\]]+)\]\(([^)\s]+)\)', anchor, text)
        text = re.sub(r'\*\*(.+?)\*\*', r'<strong>\1</strong>', text)
        return re.sub(r'\0(\d+)\0', lambda found: codes[int(found[1])], text)

    def heading(self, level: int, title: str) -> str:
        name = slug(title)
        taken = [other for _, other, _ in self.headings]
        name = next(n for n in [name, *(f'{name}-{i}' for i in range(1, 99))] if n not in taken)
        html = self.text(title)
        self.headings.append((level, name, re.sub(r'<[^>]+>', '', html)))
        return f'<h{level} id="{name}">{html}</h{level}>'

    def table(self, lines: list[str]) -> str:
        rows = [[self.text(cell.strip()) for cell in re.split(r'(?<!\\)\|', line.strip().strip('|'))] for line in lines]
        head = ''.join(f'<th>{cell}</th>' for cell in rows[0])
        body = ''.join('<tr>' + ''.join(f'<td>{cell}</td>' for cell in row) + '</tr>\n' for row in rows[2:])
        head = f'<thead><tr>{head}</tr></thead>\n' if any(rows[0]) else ''
        return f'<div class="table"><table>{head}<tbody>\n{body}</tbody></table></div>'

    def list(self, lines: list[str]) -> str:
        """All lines of one list. What is indented below an item belongs to it."""
        items: list[list[str]] = []
        first = LIST.fullmatch(lines[0])
        depth = 0
        for line in lines:
            found = LIST.fullmatch(line)
            if found and len(found[1]) == len(first[1]):
                depth = len(line) - len(found[3])
                items.append([found[3]])
            else:
                items[-1].append(line[depth:] if not line[:depth].strip() else line.lstrip())
        html = []
        for item in items:
            inside = self.blocks(item)
            # A single line is no paragraph of its own.
            html.append(f'<li>{re.sub(r"^<p>(.*?)</p>", r"\1", inside, count=1, flags=re.S)}</li>')
        kind = 'ul' if first[2] == '-' else 'ol'
        return f'<{kind}>\n' + '\n'.join(html) + f'\n</{kind}>'

    def blocks(self, lines: list[str]) -> str:
        out, at = [], 0
        while at < len(lines):
            line, end = lines[at], at + 1
            if not line.strip():
                at = end
                continue
            if fence := re.fullmatch(r'\s*```(\w*)', line):
                end = next(i for i in range(end, len(lines)) if lines[i].strip() == '```') + 1
                code = '\n'.join(lines[at + 1:end - 1])
                out.append(f'<pre data-kind="{fence[1]}"><code>{escape(code, quote=False)}</code></pre>')
            elif title := re.fullmatch(r'(#{1,6}) +(.*)', line):
                out.append(self.heading(len(title[1]), title[2]))
            elif line.startswith('|'):
                while end < len(lines) and lines[end].startswith('|'):
                    end += 1
                out.append(self.table(lines[at:end]))
            elif LIST.fullmatch(line):
                # It goes on after an empty line if what follows is indented or the next item.
                while end < len(lines) and (LIST.fullmatch(lines[end]) or lines[end].startswith('  ') or not lines[end].strip()
                                            or lines[end - 1].strip() and not re.match(r'[#|`]', lines[end])):
                    end += 1
                out.append(self.list([part for part in lines[at:end]]))
            else:
                while end < len(lines) and lines[end].strip() and not re.match(r'\s*(```|#|\||- |\d+\. )', lines[end]):
                    end += 1
                out.append(f'<p>{self.text(" ".join(part.strip() for part in lines[at:end]))}</p>')
            at = end
        return '\n'.join(out)
