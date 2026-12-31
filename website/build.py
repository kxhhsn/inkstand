#!/usr/bin/env python3
"""Make the website: everything that Cloudflare sends goes into website/dist.

    python3 website/build.py --packages FOLDER    # the files of a release, with SHA256SUMS.txt
    python3 website/build.py --packages github    # fetch those of the latest release

Needs nothing but Python. What the pages say about versions, sizes and checksums comes from the files themselves."""
from __future__ import annotations

import hashlib
from html import escape
import json
import os
from pathlib import Path
import re
import shutil
import sys
import urllib.error
import urllib.request

from documents import Page

HERE = Path(__file__).resolve().parent
ROOT, DIST = HERE.parent, HERE / 'dist'
SITE, GITHUB = 'https://inkstand.5--5.com', 'https://github.com/kxhhsn/inkstand'
SUMS, SIGNATURE = 'SHA256SUMS.txt', 'SHA256SUMS.txt.sig'
# What was fetched from GitHub.
CACHE = HERE / '.cache'
# The most that Cloudflare takes as one file.
LARGEST = 25 * 1024 * 1024
# The documents for users, in the order of the page with all of them. The others are for whoever works on the program itself.
DOCS = [('使用', [('controls', '每一页怎样用遥控器、触摸和 NOTE4 的三个按键操作'), ('ai', '对话、语音识别和语音合成分别选哪个模型'),
                ('data-sources', '天气和行情从哪里来，怎样接入自己的数据'), ('tools', 'MCP 服务、HTTP 接口和每个工具的权限')]),
        ('部署', [('docker', '放在 NAS 上，或者已经在用 Docker 的电脑上'), ('server', '服务器、树莓派和虚拟机，作为系统服务运行')]),
        ('开发', [('apps', '给 PaperS3 或 NOTE4 写一个自己的应用')])]
BUILT_IN = [('weather', '天气', '全球城市，10 天预报'), ('assets', '行情', '股票、基金、外汇、黄金'), ('music', '音乐', '本地、电台、网易云、QQ'),
            ('calendar', '日历', '一个月一页'), ('clock', '时钟', '没人用时自动显示')]
ICONS = {
    'play': '<svg width="16" height="18" viewBox="0 0 16 18" aria-hidden="true"><path d="M1 1l14 8-14 8z" fill="currentColor"/></svg>',
    'close': '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>',
    'down': '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v11M7 11l5 5 5-5M5 20h14"/></svg>',
    'next': '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6"/></svg>',
}


# ---------------------------------------------------------------- the packages

def get(file: Path, wanted: str, url: str) -> bytes:
    """The contents of a file with this checksum. It is only fetched if it is not there yet."""
    if file.is_file() and hashlib.sha256(data := file.read_bytes()).hexdigest() == wanted:
        return data
    print('fetching', url)
    data = urllib.request.urlopen(url, timeout=600).read()
    if hashlib.sha256(data).hexdigest() != wanted:
        sys.exit(f'{url} does not have the checksum {wanted}.')
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_bytes(data)
    return data


def fetch(folder: Path) -> Path:
    """The files of the latest release. Cloudflare builds the website with this."""
    base = f'{GITHUB}/releases/latest/download'
    folder.mkdir(parents=True, exist_ok=True)
    listed = urllib.request.urlopen(f'{base}/{SUMS}', timeout=60).read()
    (folder / SUMS).write_bytes(listed)
    for line in listed.decode().splitlines():
        wanted, name = line.split()
        get(folder / name, wanted, f'{base}/{name}')
    # Releases have no signature yet. It is not in the list, because the list is what it signs.
    try:
        (folder / SIGNATURE).write_bytes(urllib.request.urlopen(f'{base}/{SIGNATURE}', timeout=60).read())
    except urllib.error.HTTPError as problem:
        problem.close()
        if problem.code != 404:
            raise
        (folder / SIGNATURE).unlink(missing_ok=True)
    return folder


def packages(folder: Path) -> dict[str, tuple[int, str]]:
    """Size and checksum by name, after a check, and the files themselves in dist/download."""
    found, target = {}, DIST / 'download'
    target.mkdir(parents=True, exist_ok=True)
    for line in (folder / SUMS).read_text().splitlines():
        wanted, name = line.split()
        data = (folder / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != wanted:
            sys.exit(f'{name} does not have the checksum of {SUMS}.')
        if len(data) > LARGEST:
            sys.exit(f'{name} has {len(data) / 1048576:.1f} MiB, more than the 25 MiB that Cloudflare takes.')
        found[name] = len(data), wanted
    for name in [*found, SUMS, *([SIGNATURE] if (folder / SIGNATURE).is_file() else [])]:
        try:
            os.link(folder / name, target / name)
        except OSError:
            shutil.copyfile(folder / name, target / name)
    return found


class Release:
    def __init__(self, folder: Path):
        self.files = packages(folder)
        self.version = next(found[1] for name in self.files if (found := re.fullmatch(r'inkstand-([\d.]+)-windows-x86_64-setup\.exe', name)))
        day = re.search(rf'^## \[{re.escape(self.version)}\] - (\d+)-(\d+)-(\d+)', (ROOT / 'CHANGELOG.md').read_text(encoding='utf-8'), re.M)
        self.date = '{} 年 {} 月 {} 日'.format(*map(int, day.groups()))

    def name(self, pattern: str) -> str:
        """One of the files, named with * instead of the version."""
        name = pattern.replace('*', self.version)
        return name if name in self.files else sys.exit(f'The release has no {name}.')

    def size(self, name: str) -> str:
        return f'{self.files[name][0] / 1e6:.1f} MB'


# ---------------------------------------------------------------- parts of the pages

def code(text: str, kind: str = '') -> str:
    return f'<pre data-kind="{kind}"><code>{escape(text, quote=False)}</code></pre>'


def tile(picture: str, title: str, about: str, small: bool = False) -> str:
    size = 'width="400" height="300"' if picture.startswith('note4-') else 'width="960" height="540"'
    text = f'<h3>{title}</h3>' if small else f'<h3>{title}<span>{about}</span></h3>'
    return f'<div class="tile"><div class="scr"><img src="/img/page-{picture}.png" {size} alt="{title}页面" loading="lazy"></div>{text}</div>'


def first_rows(release: Release) -> str:
    """The most common systems, for the start page."""
    rows = [('Windows', '10、11，64 位', 'inkstand-*-windows-x86_64-setup.exe'), ('macOS', '14 以上，Apple 芯片', 'inkstand-*-macos-arm64.dmg'),
            ('Ubuntu、Debian、Linux Mint', '.deb，另有 ARM 版本', 'inkstand_*_amd64.deb'),
            ('Fedora、openSUSE', '.rpm，另有 ARM 版本', 'inkstand-*-1.x86_64.rpm')]
    html = []
    for title, about, pattern in rows:
        name = release.name(pattern)
        html.append(f'<a href="/download/{name}" download><span><b>{title}</b>{about}</span><i>{release.size(name)}</i>{ICONS["down"]}</a>')
    for title, about, where in [('Docker', '群晖、飞牛等 NAS', 'docker'), ('Linux 服务器、树莓派', '一条命令安装', 'server')]:
        html.append(f'<a href="/download/#{where}"><span><b>{title}</b>{about}</span><i>查看步骤</i>{ICONS["next"]}</a>')
    return '\n'.join(html)


def files(release: Release, rows: list[tuple[str, str]]) -> str:
    """Links to files, each with the same one on GitHub."""
    html = []
    for label, pattern in rows:
        name = release.name(pattern)
        there = f'{GITHUB}/releases/download/v{release.version}/{name}'
        html.append(f'<li><a class="file" href="/download/{name}" download>{ICONS["down"]}<span><b>{label}</b>{name}</span>'
                    f'<i>{release.size(name)}</i></a><a class="line" href="{there}">GitHub</a></li>')
    return '<ul class="files">\n' + '\n'.join(html) + '\n</ul>'


def desktop(release: Release) -> str:
    systems = [
        ('windows', 'Windows', 'Windows 10、11，64 位', [('安装程序', 'inkstand-*-windows-x86_64-setup.exe')]),
        ('mac', 'macOS', 'macOS 14 以上，Apple 芯片。打开后把砚屏拖进“应用程序”', [('磁盘映像', 'inkstand-*-macos-arm64.dmg')]),
        ('linux', 'Linux', 'Ubuntu 22.04、Debian 12、Linux Mint 21 及更新版本用 .deb，Fedora 和 openSUSE 用 .rpm，其他系统用压缩包（glibc 2.35 以上）',
         [('deb，x86_64', 'inkstand_*_amd64.deb'), ('deb，ARM64', 'inkstand_*_arm64.deb'), ('rpm，x86_64', 'inkstand-*-1.x86_64.rpm'),
          ('rpm，ARM64', 'inkstand-*-1.aarch64.rpm'), ('压缩包，x86_64', 'inkstand-*-linux-x86_64.tar.gz'),
          ('压缩包，ARM64', 'inkstand-*-linux-aarch64.tar.gz')])]
    return '\n'.join(f'<article data-system="{key}"><div><h2>{title}</h2><p>{about}</p></div>\n{files(release, rows)}</article>'
                     for key, title, about, rows in systems)


def values(release: Release) -> dict[str, str]:
    """What the templates leave open."""
    readme = (ROOT / 'README.md').read_text(encoding='utf-8')
    compose = re.search(r'```yaml\n(services:.*?)\n```', readme, re.S)[1]
    offline = [('镜像文件，x86_64', 'inkstand-docker-*-x86_64.tar.gz'), ('镜像文件，ARM64', 'inkstand-docker-*-aarch64.tar.gz')]
    server = [('服务器版，x86_64', 'inkstand-server-*-x86_64.tar.gz'), ('服务器版，ARM64', 'inkstand-server-*-aarch64.tar.gz')]
    return {
        'version': release.version, 'date': release.date, 'github': GITHUB, 'site': SITE,
        'tiles': '\n'.join([*(tile(*row) for row in BUILT_IN), tile('2048', '2048', '从应用商店安装')]),
        'own-papers3': '\n'.join(tile(*row, small=True) for row in BUILT_IN),
        'own-note4': '\n'.join(tile(f'note4-{row[0]}', *row[1:], small=True) for row in BUILT_IN),
        'rows': first_rows(release), 'desktop': desktop(release), 'compose': code(compose, 'yaml'),
        'docker': '<p>不能联网，或者拉不下来镜像时：</p>\n' + files(release, offline),
        'install': code(f'curl -fsSL {SITE}/download/install-server.sh | sudo sh', 'bash'),
        'server': '<p>不能联网的主机，先在别处下载：</p>\n' + files(release, server),
        'sums': '\n'.join(f'<div><dt>{name}</dt><dd>{checksum}</dd></div>' for name, (_, checksum) in release.files.items()),
        'new-app': code('inkstand app new my-app      # 新建\ninkstand app run my-app      # 在浏览器里试，保存后自动更新', 'bash'),
        **{f'icon-{name}': svg for name, svg in ICONS.items()},
    }


# ---------------------------------------------------------------- pages

def write(path: str, template: str, given: dict[str, str], **own: str) -> None:
    """A page at `path`: a template from the folder pages inside of the common frame."""
    source = (HERE / 'pages' / f'{template}.html').read_text(encoding='utf-8')
    about = dict(re.findall(r'<!-- (title|about|note): (.*?) -->\n', source))
    main = re.sub(r'<!-- (title|about|note): .*? -->\n', '', source)
    scripts = {'admin': '<script type="module" src="/admin/admin.js"></script>'}
    common = {'robots': '', 'class': template, 'script': scripts.get(template, '<script type="module" src="/site.js"></script>'), 'path': path}
    if template in ('admin', '404'):
        common['robots'] = '<meta name="robots" content="noindex">'
    given = {**given, **common, **about, **own}

    def insert(text: str) -> str:
        return re.sub(r'\{\{([\w-]+)\}\}', lambda found: given[found[1]], text)

    given['main'] = insert(main).strip()
    html = insert((HERE / 'pages' / 'layout.html').read_text(encoding='utf-8'))
    target = DIST / '404.html' if path == '/404' else DIST / path.strip('/') / 'index.html'
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(html, encoding='utf-8')


def documents(given: dict[str, str]) -> list[str]:
    """The documents of the repository, and the page with all of them."""
    known = {name for _, rows in DOCS for name, _ in rows}

    def link(target: str) -> str:
        name, _, place = target.partition('#')
        if '://' in name or not name:
            return target
        if name.removesuffix('.md') in known:
            return f'/docs/{name.removesuffix(".md")}/' + (f'#{place}' if place else '')
        away = os.path.normpath(f'docs/{name}')
        return f'{GITHUB}/blob/main/{away}' + (f'#{place}' if place else '')

    pages = {name: Page((ROOT / 'docs' / f'{name}.md').read_text(encoding='utf-8'), link) for name in known}
    title = {name: page.headings[0][2] for name, page in pages.items()}
    for name, page in pages.items():
        every = ''.join(f'<a href="/docs/{other}/"{" aria-current=page" if other == name else ""}>{title[other]}</a>'
                        for _, rows in DOCS for other, _ in rows)
        here = ''.join(f'<a class="h{level}" href="#{anchor}">{text}</a>' for level, anchor, text in page.headings if level in (2, 3))
        about = next(about for _, rows in DOCS for other, about in rows if other == name)
        write(f'/docs/{name}/', 'doc', given, title=f'{title[name]} · 砚屏', about=f'{about}。', all=every, here=here, article=page.html,
              file=f'{name}.md')
    groups = [f'<section class="group"><h2>{heading}</h2><div>' + ''.join(
        f'<a href="/docs/{name}/"><b>{title[name]}</b><span>{about}</span></a>' for name, about in rows) + '</div></section>'
        for heading, rows in DOCS]
    write('/docs/', 'docs', given, groups='\n'.join(groups))
    return [f'/docs/{name}/' for name in sorted(known)]


def font() -> str:
    """The address of the font. Browsers keep it for good, so with other letters in it the address has to be another one."""
    plain, style = '/font/heading.woff', DIST / 'site.css'
    address = f'{plain}?{hashlib.sha256((DIST / plain[1:]).read_bytes()).hexdigest()[:10]}'
    style.write_text(style.read_text(encoding='utf-8').replace(plain, address), encoding='utf-8')
    return address


def check_letters() -> None:
    """The font of the headings has only the letters that font.py put into it."""
    from font import wanted
    missing = wanted() - set((HERE / 'static' / 'font' / 'heading.txt').read_text(encoding='utf-8'))
    if missing:
        sys.exit(f'The font of the headings lacks {"".join(sorted(missing))}: run website/font.py.')


def main() -> int:
    if '--packages' not in sys.argv:
        sys.exit(__doc__)
    source = sys.argv[sys.argv.index('--packages') + 1]
    check_letters()
    shutil.rmtree(DIST, ignore_errors=True)
    shutil.copytree(HERE / 'static', DIST)
    release = Release(fetch(CACHE) if source == 'github' else Path(source).expanduser())
    given = {**values(release), 'font': font()}
    for path, template in [('/', 'index'), ('/download/', 'download'), ('/apps/', 'apps'), ('/admin/', 'admin'), ('/404', '404')]:
        write(path, template, given)
    paths = ['/', '/download/', '/apps/', '/docs/', *documents(given)]
    # The admin page checks files with the same rules as the Worker.
    for name in ('package.js', 'mp4.js'):
        shutil.copyfile(HERE / 'src' / name, DIST / 'admin' / name)
    safe = ''.join(f'  {name}: {value}\n' for name, value in json.loads((HERE / 'src' / 'headers.json').read_text()).items())
    (DIST / '_headers').write_text(f'/*\n{safe}' '/img/*\n  Cache-Control: public, max-age=86400\n/font/*\n  Cache-Control: public, max-age=31536000, immutable\n'
                                   '/download/inkstand*\n  Cache-Control: public, max-age=31536000, immutable\n')
    (DIST / 'robots.txt').write_text(f'User-agent: *\nDisallow: /admin/\nDisallow: /api/\nSitemap: {SITE}/sitemap.xml\n')
    urls = ''.join(f'<url><loc>{SITE}{path}</loc></url>' for path in paths)
    (DIST / 'sitemap.xml').write_text('<?xml version="1.0" encoding="UTF-8"?>\n'
                                      f'<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">{urls}</urlset>\n')
    sizes = [file.stat().st_size for file in DIST.rglob('*') if file.is_file()]
    print(f'Inkstand {release.version}: {len(paths) + 2} pages, {len(sizes)} files, {sum(sizes) / 1e6:.0f} MB in {DIST}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
