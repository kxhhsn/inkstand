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
        self.enterContext(mock.patch.object(build, 'DIST', self.folder / 'dist'))

    def build(self) -> dict[str, str]:
        with contextlib.redirect_stdout(io.StringIO()):
            build.main()
        dist = self.folder / 'dist'
        return {f'/{p.relative_to(dist).as_posix().removesuffix("index.html")}': p.read_text(encoding='utf-8') for p in dist.rglob('*.html')}

    def test_every_link_leads_somewhere(self):
        pages, dist = self.build(), self.folder / 'dist'
        self.assertEqual(len(pages), 14)
        for path, page in pages.items():
            self.assertEqual(page.count('<h1'), 2 if path == '/admin/' else 1, path)
            for target in re.findall(r'(?:href|src)="(/[^"]*|#[^"]*)"', page):
                name, _, place = target.partition('#')
                name = name or path
                file = dist / (name + 'index.html' if name.endswith('/') else name.partition('?')[0]).lstrip('/')
                # These are in the storage: the user sends the film, and the Worker fetches the packages.
                stored = name == '/film/inkstand.mp4' or name.startswith('/download/') and name.replace('@version@', '9.8.7')[10:] in [*NAMES, 'SHA256SUMS.txt']
                self.assertTrue(file.is_file() or stored, f'{path}: {target}')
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

    def test_the_worker_can_fill_the_places_that_are_left_open(self):
        pages = self.build()
        for path, page in pages.items():
            self.assertEqual('@' in re.sub(r'<pre.*?</pre>|<article>.*</article>', '', page, flags=re.S), path in ('/', '/download/'), path)
        page = pages['/download/']
        sizes = set(re.findall(r'@size ([^@]+@version@[^@]+)@', page))
        self.assertEqual({name.replace('@version@', '9.8.7') for name in sizes}, set(NAMES) - {'install-server.sh'})
        for name in sizes:
            self.assertIn(f'href="/download/{name}"', page)
        for page in (pages['/'], page):
            parts = re.findall(r'<!--files-->(.*?)<!--/files-->', page, re.S)
            self.assertEqual(page.count('@size '), sum(part.count('@size ') for part in parts))
            self.assertEqual(page.count('下载砚屏 @version@</h'), 1)
            self.assertEqual(page.count('@date@发布。'), 1)

    def test_files_are_only_offered_here(self):
        for path, page in self.build().items():
            # What a document shows as an example is no link.
            for target in re.findall(r'href="([^"]+)"', page):
                self.assertNotRegex(target, r'github\.com/[^/]+/[^/]+/releases(/latest|/download|$)', f'{path}: {target}')

    def test_the_change_log_is_a_page(self):
        page = self.build()['/docs/changelog/']
        self.assertIn('<h1 id="更新日志">更新日志</h1>', page)
        self.assertIn('href="/docs/apps/', page)
        self.assertIn(f'href="{build.GITHUB}/blob/main/firmware/CHANGELOG.md"', page)
        self.assertIn('>1.0.0（2026-12-30）</h2>', page)
        self.assertNotIn('未发布', page)

    def test_what_is_not_out_yet_is_not_told(self):
        text = '# 更新日志\n\n## [未发布]\n\n- 新的\n\n## [1.1.0] - 2027-01-01\n\n- 甲 [乙] - 丙\n'
        self.assertEqual(build.released(text), '# 更新日志\n\n## 1.1.0（2027-01-01）\n\n- 甲 [乙] - 丙\n')


if __name__ == '__main__':
    unittest.main()
