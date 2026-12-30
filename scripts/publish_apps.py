#!/usr/bin/env python3
"""Put the applications of the folder `apps` on their page on GitHub.

    python scripts/publish_apps.py [--check | --to FOLDER]

That page always has the same address: the release `apps`. There Inkstand reads
from `apps.json` what can be installed. An application is published when the
version in its `app.json` is a new one. What was published under a version never
changes. With --check, nothing is published. With --to, all of them and the list
go into a folder instead, for another server.

GitHub calls the page a pre-release on purpose: `releases/latest` has to stay
the newest release of the program.
"""
from __future__ import annotations

import base64
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

APPS = Path(__file__).resolve().parent.parent / 'apps'
PAGE, TITLE = 'apps', 'Apps'
# What a new application begins with is none itself.
TEMPLATE = 'template'
ABOUT = '''Apps for Inkstand. Install them from the control page: **应用 → 添加应用**.

There is no need to download anything here. A computer without Internet access can use a `.zip` file from below with **从文件安装**.'''


def pack(folder: Path) -> bytes:
    """The same files always give the same archive."""
    out = io.BytesIO()
    with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for file in sorted(folder.rglob('*')):
            name = file.relative_to(folder)
            if file.is_file() and not any(part.startswith('.') for part in name.parts):
                archive.writestr(zipfile.ZipInfo(name.as_posix(), (1980, 1, 1, 0, 0, 0)), file.read_bytes(),
                                 zipfile.ZIP_DEFLATED)
    return out.getvalue()


def icon(folder: Path) -> str:
    """The icon inside of the list, so that nothing else has to be fetched."""
    for name, kind in (('icon.svg', 'svg+xml'), ('icon.png', 'png')):
        if (folder / name).is_file():
            return f'data:image/{kind};base64,{base64.b64encode((folder / name).read_bytes()).decode()}'
    sys.exit(f'{folder.name} has no icon.')


def entry(folder: Path, data: bytes) -> dict:
    app = json.loads((folder / 'app.json').read_text(encoding='utf-8'))
    if app['id'] != folder.name:
        sys.exit(f"The folder {folder.name} contains {app['id']}.")
    known = {key: app[key] for key in ('id', 'name', 'version', 'description', 'author', 'inkstand', 'network') if key in app}
    # How it appears on each of them is nothing for the list.
    known['screens'] = sorted(app['screens'])
    return {**known, 'file': f"{app['id']}-{app['version']}.zip", 'size': len(data),
            'sha256': hashlib.sha256(data).hexdigest(), 'icon': icon(folder)}


def everything() -> list[tuple[dict, bytes]]:
    """All applications, as they are in the list, with their archives."""
    folders = sorted(path.parent for path in APPS.glob('*/app.json') if path.parent.name != TEMPLATE)
    return [(entry(folder, data), data) for folder in folders for data in [pack(folder)]]


def write_list(path: Path, rows: list[dict]) -> None:
    path.write_text(json.dumps({'apps': rows}, ensure_ascii=False, indent=1), encoding='utf-8')


def github(*order: str | Path) -> subprocess.CompletedProcess:
    return subprocess.run(['gh', 'release', *map(str, order)], check=True)


def main() -> int:
    if '--to' in sys.argv:
        folder = Path(sys.argv[sys.argv.index('--to') + 1])
        folder.mkdir(parents=True, exist_ok=True)
        for row, data in everything():
            (folder / row['file']).write_bytes(data)
        write_list(folder / 'apps.json', [row for row, _ in everything()])
        return 0
    check = '--check' in sys.argv
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        view = None if check else subprocess.run(['gh', 'release', 'view', PAGE], capture_output=True, text=True)
        if view and view.returncode and 'release not found' not in view.stderr:
            sys.exit(view.stderr.strip())
        exists = bool(view) and not view.returncode
        before = {}
        if exists:
            github('download', PAGE, '--pattern', 'apps.json', '--dir', work)
            before = {app['id']: app for app in json.loads((work / 'apps.json').read_text(encoding='utf-8'))['apps']}
        rows, new = [], []
        for row, data in everything():
            old = before.get(row['id'])
            if old and old['version'] == row['version']:
                if old['sha256'] != row['sha256']:
                    sys.exit(f"{row['id']} was changed. Raise the version in its app.json.")
                rows.append({**row, 'icon': old['icon']})
                continue
            (work / row['file']).write_bytes(data)
            rows.append(row)
            new.append(work / row['file'])
        index, page = work / 'apps.json', work / 'page.md'
        write_list(index, rows)
        page.write_text('\n\n'.join([ABOUT, *(f"**{row['name']}** {row['version']}: {row['description']}" for row in rows)]),
                        encoding='utf-8')
        print('Applications:', ', '.join(f"{row['id']} {row['version']}" for row in rows))
        print('New:', ', '.join(file.name for file in new) or 'none')
        if check:
            return 0
        if not exists:
            github('create', PAGE, '--prerelease', '--title', TITLE, '--notes-file', page, *new, index)
            return 0
        # The list comes last, so that it never names a file that is not there.
        if new:
            github('upload', PAGE, *new)
        github('upload', PAGE, index, '--clobber')
        github('edit', PAGE, '--notes-file', page)
    return 0


if __name__ == '__main__':
    sys.exit(main())
