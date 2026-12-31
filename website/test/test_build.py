"""python3 -m unittest discover website/test"""
import contextlib
import hashlib
import io
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest import mock
from urllib.error import HTTPError
from urllib.parse import unquote

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import build  # noqa: E402
from documents import Page, slug  # noqa: E402

NAMES = ['inkstand-9.8.7-1.aarch64.rpm', 'inkstand-9.8.7-1.x86_64.rpm', 'inkstand-9.8.7-linux-aarch64.tar.gz', 'inkstand-9.8.7-linux-x86_64.tar.gz',
         'inkstand-9.8.7-macos-arm64.dmg', 'inkstand-9.8.7-windows-x86_64-setup.exe', 'inkstand-docker-9.8.7-aarch64.tar.gz',
         'inkstand-docker-9.8.7-x86_64.tar.gz', 'inkstand-server-9.8.7-aarch64.tar.gz', 'inkstand-server-9.8.7-x86_64.tar.gz',
         'inkstand_9.8.7_amd64.deb', 'inkstand_9.8.7_arm64.deb', 'install-server.sh']


def checksum(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def html(source: str) -> str:
    return Page(source, lambda target: f'<{target}').html


class Documents(unittest.TestCase):
    def test_text(self):
        self.assertEqual(html('a **b** `**c** <d>` & <e>'), '<p>a <strong>b</strong> <code>**c** &lt;d&gt;</code> &amp; &lt;e&gt;</p>')
        self.assertEqual(html('[a `b`](c.md#d)'), '<p><a href="&lt;c.md#d"><code>b</code></a></p>'.replace('<code>', 'a <code>'))
        self.assertEqual(html('one\ntwo\n\nthree'), '<p>one two</p>\n<p>three</p>')

    def test_headings_have_the_names_that_github_gives_them(self):
        self.assertEqual([slug(t) for t in ('PaperS3（`papers3`）', '打开 HTTP 接口', 'app.json')], ['papers3papers3', '打开-http-接口', 'appjson'])
        page = Page('# A\n## B\n## B', str)
        self.assertEqual(page.headings, [(1, 'a', 'A'), (2, 'b', 'B'), (2, 'b-1', 'B')])

    def test_lists_may_contain_code_and_lists(self):
        self.assertEqual(html('- a\n- b\n  - c'), '<ul>\n<li>a</li>\n<li>b\n<ul>\n<li>c</li>\n</ul></li>\n</ul>')
        self.assertEqual(html('1. a:\n\n   ```yaml\n   x:\n     - y\n\n   z\n   ```\n\n2. b\n\nc'),
                         '<ol>\n<li>a:\n<pre data-kind="yaml"><code>x:\n  - y\n\nz</code></pre></li>\n<li>b</li>\n</ol>\n<p>c</p>')

    def test_tables(self):
        self.assertEqual(html('| a | b |\n| --- | --- |\n| `x\\|y` | 2 |'),
                         '<div class="table"><table><thead><tr><th>a</th><th>b</th></tr></thead>\n<tbody>\n'
                         '<tr><td><code>x|y</code></td><td>2</td></tr>\n</tbody></table></div>')


class Building(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.release = self.folder / 'release'
        self.release.mkdir()
        for name in NAMES:
            (self.release / name).write_bytes(name.encode() * 40_000)
        self.sums()
        log = self.folder / 'CHANGELOG.md'
        log.write_text('## [未发布]\n\n## [9.8.7] - 2031-02-03\n', encoding='utf-8')
        read = Path.read_text
        # Everything but the date comes from the repository.
        self.enterContext(mock.patch.object(Path, 'read_text', lambda p, *a, **k: read(log if p.name == 'CHANGELOG.md' else p, *a, **k)))
        for name in ('DIST', 'CACHE'):
            self.enterContext(mock.patch.object(build, name, self.folder / name.lower()))
        # What GitHub has, by address, and what it was asked for.
        self.github, self.asked = {}, []
        self.enterContext(mock.patch.object(build.urllib.request, 'urlopen', self.answer))

    def answer(self, url: str, timeout: int) -> io.BytesIO:
        self.asked.append(url)
        if url not in self.github:
            raise HTTPError(url, 404, 'Not Found', None, None)
        return io.BytesIO(self.github[url])

    def sums(self):
        lines = [f'{checksum((self.release / name).read_bytes())}  {name}\n' for name in NAMES]
        (self.release / build.SUMS).write_text(''.join(lines))

    def build(self, source: str = '') -> dict[str, str]:
        with mock.patch.object(sys, 'argv', ['build.py', '--packages', source or str(self.release)]), contextlib.redirect_stdout(io.StringIO()):
            build.main()
        dist = self.folder / 'dist'
        return {f'/{p.relative_to(dist).as_posix().removesuffix("index.html")}': p.read_text(encoding='utf-8') for p in dist.rglob('*.html')}

    def test_every_link_leads_somewhere(self):
        pages, dist = self.build(), self.folder / 'dist'
        self.assertEqual(len(pages), 13)
        for path, page in pages.items():
            self.assertEqual(page.count('<h1'), 2 if path == '/admin/' else 1, path)
            for target in re.findall(r'(?:href|src)="(/[^"]*|#[^"]*)"', page):
                name, _, place = target.partition('#')
                name = name or path
                file = dist / (name + 'index.html' if name.endswith('/') else name.partition('?')[0]).lstrip('/')
                # The film is not a file: the user sends it from the admin page.
                self.assertTrue(file.is_file() or name == '/film/inkstand.mp4', f'{path}: {target}')
                if place and name in pages:
                    self.assertIn(f'id="{unquote(place)}"', pages[name], f'{path}: {target}')

    def test_a_font_with_other_letters_has_another_address(self):
        address = f'"/font/heading.woff?{checksum((build.HERE / 'static' / 'font' / 'heading.woff').read_bytes())[:10]}"'
        for page in self.build().values():
            self.assertIn(f'<link rel="preload" href={address}', page)
        self.assertIn(f'url({address})', (self.folder / 'dist' / 'site.css').read_text(encoding='utf-8'))

    def test_the_scripts_find_each_other(self):
        self.build()
        scripts = list((self.folder / 'dist').rglob('*.js'))
        self.assertGreater(len(scripts), 4)
        for script in scripts:
            for name in re.findall(r"^import (?:.* from )?'([^']+)'", script.read_text(encoding='utf-8'), re.M):
                self.assertTrue((script.parent / name).is_file(), f'{script.name}: {name}')

    def test_what_is_said_about_the_files_comes_from_them(self):
        page, dist = self.build()['/download/'], self.folder / 'dist'
        self.assertIn('9.8.7', page)
        self.assertIn('2031 年 2 月 3 日', page)
        for name in NAMES:
            data = (self.release / name).read_bytes()
            self.assertEqual((dist / 'download' / name).read_bytes(), data)
            self.assertIn(checksum(data), page)
            if name != 'install-server.sh':
                self.assertIn(f'href="/download/{name}"', page)
                self.assertIn(f'/releases/download/v9.8.7/{name}"', page)

    def test_the_latest_release_is_fetched_with_its_signature_if_it_has_one(self):
        there = f'{build.GITHUB}/releases/latest/download'
        self.github = {f'{there}/{name}': (self.release / name).read_bytes() for name in [*NAMES, build.SUMS]}
        # Something was damaged on the way.
        self.github[f'{there}/{NAMES[0]}'] += b'?'
        with self.assertRaisesRegex(SystemExit, NAMES[0]):
            self.build('github')
        self.assertFalse((build.CACHE / NAMES[0]).exists())
        self.github[f'{there}/{NAMES[0]}'] = (self.release / NAMES[0]).read_bytes()
        self.asked.clear()
        self.build('github')
        self.assertEqual(sorted(self.asked), sorted([*self.github, f'{there}/{build.SIGNATURE}']))
        signature = self.folder / 'dist' / 'download' / build.SIGNATURE
        self.assertFalse(signature.exists())
        # The second time only what may have changed.
        self.asked.clear()
        self.github[f'{there}/{build.SIGNATURE}'] = b'signed'
        self.build('github')
        self.assertEqual(self.asked, [f'{there}/{build.SUMS}', f'{there}/{build.SIGNATURE}'])
        self.assertEqual(signature.read_bytes(), b'signed')
        # That of an older release does not stay.
        del self.github[f'{there}/{build.SIGNATURE}']
        self.build('github')
        self.assertFalse(signature.exists())

    def test_damaged_and_large_files_stop_everything(self):
        damaged = self.release / NAMES[3]
        damaged.write_bytes(b'something else')
        with self.assertRaisesRegex(SystemExit, NAMES[3]):
            self.build()
        with damaged.open('wb') as file:
            file.truncate(build.LARGEST + 1)
        self.sums()
        with self.assertRaisesRegex(SystemExit, '25 MiB'):
            self.build()


if __name__ == '__main__':
    unittest.main()
