#!/usr/bin/env python3
"""Make the pages of the website: everything that Cloudflare sends without asking the Worker goes into website/dist.

    python3 website/build.py

Needs nothing but Python. The packages are not here: the Worker takes every new version from GitHub, see src/collect.js, and puts its number,
its date and the sizes of its files into the places that are left free for them, see `fill` in src/files.js."""
from __future__ import annotations

import hashlib
from html import escape
import json
import os
from pathlib import Path
import re
import shutil
import sys

from documents import Page

HERE = Path(__file__).resolve().parent
ROOT, DIST = HERE.parent, HERE / 'dist'
SITE, GITHUB = 'https://inkstand.5--5.com', 'https://github.com/kxhhsn/inkstand'
# The documents for users, in the order of the page with all of them. The others are for whoever works on the program itself.
DOCS = [('使用', [('controls', '每一页怎样用遥控器、触摸和 NOTE4 的三个按键操作'), ('ai', '对话、语音识别和语音合成分别选哪个模型'),
                ('data-sources', '天气和行情从哪里来，怎样接入自己的数据'), ('tools', 'MCP 服务、HTTP 接口和每个工具的权限')]),
        ('版本', [('changelog', '每个版本新增、修改和修复了什么')]),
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

# Every file is named with * instead of the version, as release.yml calls it.
VERSION, DATE, SUMS = '@version@', '@date@', '@sums@'


def called(pattern: str) -> str:
    return pattern.replace('*', VERSION)


def size(pattern: str) -> str:
    return f'@size {called(pattern)}@'


def waiting(html: str) -> str:
    """A part that needs the files. Before the first version has arrived, something else stands there."""
    return f'<!--files-->{html}<!--/files-->'


# ---------------------------------------------------------------- parts of the pages

def code(text: str, kind: str = '') -> str:
    return f'<pre data-kind="{kind}"><code>{escape(text, quote=False)}</code></pre>'


def tile(picture: str, title: str, about: str, small: bool = False) -> str:
    size = 'width="400" height="300"' if picture.startswith('note4-') else 'width="960" height="540"'
    text = f'<h3>{title}</h3>' if small else f'<h3>{title}<span>{about}</span></h3>'
    return f'<div class="tile"><div class="scr"><img src="/img/page-{picture}.png" {size} alt="{title}页面" loading="lazy"></div>{text}</div>'


def first_rows() -> str:
    """The most common systems, for the start page."""
    rows = [('Windows', '10、11，64 位', 'inkstand-*-windows-x86_64-setup.exe'), ('macOS', '14 以上，Apple 芯片', 'inkstand-*-macos-arm64.dmg'),
            ('Ubuntu、Debian、Linux Mint', '.deb，另有 ARM 版本', 'inkstand_*_amd64.deb'),
            ('Fedora、openSUSE', '.rpm，另有 ARM 版本', 'inkstand-*-1.x86_64.rpm')]
    html = []
    for title, about, pattern in rows:
        html.append(f'<a href="/download/{called(pattern)}" download><span><b>{title}</b>{about}</span><i>{size(pattern)}</i>{ICONS["down"]}</a>')
    for title, about, where in [('Docker', '群晖、飞牛等 NAS', 'docker'), ('Linux 服务器、树莓派', '一条命令安装', 'server')]:
        html.append(f'<a href="/download/#{where}"><span><b>{title}</b>{about}</span><i>查看步骤</i>{ICONS["next"]}</a>')
    return '\n'.join(html)


def files(*rows: tuple[str, str, dict[str, str]]) -> str:
    """Packages, each with what it is, for whom, and a button for every file. The buttons only lead to the website: GitHub is slow for many
    people, and somebody would press the wrong one."""
    def button(label: str, pattern: str) -> str:
        name = called(pattern)
        return f'<a class="btn" href="/download/{name}" title="{name}" download>{ICONS["down"]}<b>{label}</b><i>{size(pattern)}</i></a>'

    html = [f'<li><p><b>{title}</b>{about}</p><div class="pick">{"".join(button(*each) for each in found.items())}</div></li>'
            for title, about, found in rows]
    return '<ul class="files">\n' + '\n'.join(html) + '\n</ul>'


def both(pattern: str, *names: str) -> dict[str, str]:
    """The files for both kinds of processors, which every system calls otherwise."""
    return {label: pattern.replace('ARCH', name) for label, name in zip(('x86_64', 'ARM64'), names)}


def desktop() -> str:
    systems = [
        ('windows', 'Windows', '', [('安装程序', 'Windows 10、11，64 位', {'下载': 'inkstand-*-windows-x86_64-setup.exe'})]),
        ('mac', 'macOS', '', [('磁盘映像', 'macOS 14 以上，Apple 芯片。打开后把砚屏拖进“应用程序”', {'下载': 'inkstand-*-macos-arm64.dmg'})]),
        ('linux', 'Linux', '<p>多数电脑选 x86_64，树莓派等 ARM 设备选 ARM64。</p>',
         [('.deb', 'Ubuntu 22.04、Debian 12、Linux Mint 21 及更新版本', both('inkstand_*_ARCH.deb', 'amd64', 'arm64')),
          ('.rpm', 'Fedora、openSUSE', both('inkstand-*-1.ARCH.rpm', 'x86_64', 'aarch64')),
          ('压缩包', '其他系统，glibc 2.35 以上', both('inkstand-*-linux-ARCH.tar.gz', 'x86_64', 'aarch64'))])]
    return '\n'.join(f'<article data-system="{key}"><div><h2>{title}</h2>{about}</div>\n{files(*rows)}</article>'
                     for key, title, about, rows in systems)


def values() -> dict[str, str]:
    """What the templates leave open."""
    readme = (ROOT / 'README.md').read_text(encoding='utf-8')
    compose = re.search(r'```yaml\n(services:.*?)\n```', readme, re.S)[1]
    offline = ('镜像文件', '不能联网，或者拉不下来镜像时导入', both('inkstand-docker-*-ARCH.tar.gz', 'x86_64', 'aarch64'))
    server = ('离线安装包', '主机不能联网时，先在别处下载再传过去', both('inkstand-server-*-ARCH.tar.gz', 'x86_64', 'aarch64'))
    return {
        'version': VERSION, 'date': DATE, 'github': GITHUB, 'site': SITE,
        'tiles': '\n'.join([*(tile(*row) for row in BUILT_IN), tile('2048', '2048', '从应用商店安装')]),
        'own-papers3': '\n'.join(tile(*row, small=True) for row in BUILT_IN),
        'own-note4': '\n'.join(tile(f'note4-{row[0]}', *row[1:], small=True) for row in BUILT_IN),
        'rows': waiting(first_rows()), 'desktop': waiting(desktop()), 'compose': code(compose, 'yaml'),
        'docker': waiting(files(offline)),
        'install': code(f'curl -fsSL {SITE}/download/install-server.sh | sudo sh', 'bash'),
        'server': waiting(files(server)),
        'sums': waiting(SUMS),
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


def released(text: str) -> str:
    """The change log without what nobody can download yet."""
    text = re.sub(r'^## \[未发布\]\n.*?(?=^## )', '', text, flags=re.S | re.M)
    return re.sub(r'^## \[(.+?)\] - (\S+)$', r'## \1（\2）', text, flags=re.M)


def documents(given: dict[str, str]) -> list[str]:
    """The documents of the repository, and the page with all of them."""
    known = {name: 'CHANGELOG.md' if name == 'changelog' else f'docs/{name}.md' for _, rows in DOCS for name, _ in rows}
    pages_of = {file: f'/docs/{name}/' for name, file in known.items()}

    def read(file: str) -> Page:
        def link(target: str) -> str:
            name, _, place = target.partition('#')
            if '://' in name or not name:
                return target
            there = os.path.normpath(os.path.join(os.path.dirname(file), name))
            return pages_of.get(there, f'{GITHUB}/blob/main/{there}') + (f'#{place}' if place else '')
        text = (ROOT / file).read_text(encoding='utf-8')
        return Page(released(text) if file == 'CHANGELOG.md' else text, link)

    pages = {name: read(file) for name, file in known.items()}
    title = {name: page.headings[0][2] for name, page in pages.items()}
    for name, page in pages.items():
        every = ''.join(f'<a href="/docs/{other}/"{" aria-current=page" if other == name else ""}>{title[other]}</a>'
                        for _, rows in DOCS for other, _ in rows)
        here = ''.join(f'<a class="h{level}" href="#{anchor}">{text}</a>' for level, anchor, text in page.headings if level in (2, 3))
        about = next(about for _, rows in DOCS for other, about in rows if other == name)
        write(f'/docs/{name}/', 'doc', given, title=f'{title[name]} · 砚屏', about=f'{about}。', all=every, here=here, article=page.html,
              file=known[name])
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
    check_letters()
    shutil.rmtree(DIST, ignore_errors=True)
    shutil.copytree(HERE / 'static', DIST)
    given = {**values(), 'font': font()}
    for path, template in [('/', 'index'), ('/download/', 'download'), ('/apps/', 'apps'), ('/admin/', 'admin'), ('/404', '404')]:
        write(path, template, given)
    paths = ['/', '/download/', '/apps/', '/docs/', *documents(given)]
    # The admin page checks files with the same rules as the Worker.
    for name in ('package.js', 'mp4.js'):
        shutil.copyfile(HERE / 'src' / name, DIST / 'admin' / name)
    safe = ''.join(f'  {name}: {value}\n' for name, value in json.loads((HERE / 'src' / 'headers.json').read_text()).items())
    (DIST / '_headers').write_text(f'/*\n{safe}' '/img/*\n  Cache-Control: public, max-age=86400\n/font/*\n  Cache-Control: public, max-age=31536000, immutable\n')
    (DIST / 'robots.txt').write_text(f'User-agent: *\nDisallow: /admin/\nDisallow: /api/\nSitemap: {SITE}/sitemap.xml\n')
    urls = ''.join(f'<url><loc>{SITE}{path}</loc></url>' for path in paths)
    (DIST / 'sitemap.xml').write_text('<?xml version="1.0" encoding="UTF-8"?>\n'
                                      f'<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">{urls}</urlset>\n')
    sizes = [file.stat().st_size for file in DIST.rglob('*') if file.is_file()]
    print(f'{len(paths) + 2} pages, {len(sizes)} files, {sum(sizes) / 1e6:.0f} MB in {DIST}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
