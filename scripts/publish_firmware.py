#!/usr/bin/env python3
"""Put built firmware on its page on GitHub, beside the earlier versions.

    python scripts/publish_firmware.py [--check] FILE…

The firmware has versions of its own and is released apart from the program.
Its page always has the same address: the release `papers3-firmware`. There
Inkstand reads from `firmware.json` which versions there are. The version
is taken from the file itself, everything else about it from
firmware/CHANGELOG.md. With --check, nothing is published.

A screen takes a firmware over the network only with a signature that belongs
to firmware/publisher.pem. SIGNING names the file with the key (.p12) and
SIGNING_PASSWORD its password. Without them, or with an empty file, the
versions can only be installed over USB.

GitHub calls the page a pre-release on purpose: `releases/latest` has to stay
the newest release of the program.
"""
from __future__ import annotations

import base64
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

FIRMWARE = Path(__file__).resolve().parent.parent / 'firmware'
PAGE, TITLE = 'papers3-firmware', 'PaperS3 固件'
# Where the program begins in a file, as in src/firmware/image.rs.
PROGRAM_AT = 0x10000
MARK = re.compile(rb'InkstandFirmware/([0-9][0-9A-Za-z.+-]*)\0')
SECTION = re.compile(r'^## \[([^\]]+)\](?: - (\d{4}-\d\d-\d\d))?$', re.M)
PROGRAM = re.compile(r'需要砚屏 (\d+(?:\.\d+)+) 或更高版本')
ABOUT = '''PaperS3 屏幕的固件，与砚屏软件分别编号、分别更新。

一般不用在这里下载：有新版本时，控制台的“屏幕”页会提示，点击后通过 Wi-Fi 更新。新的屏幕用 USB 线连接后点击“安装固件”。电脑不能联网时，可以下载 `.bin` 文件，连接 USB 后点击“选择本地 .bin 文件”。

标记为 Pre-release，只是为了让“Latest”始终指向软件。'''


def number(version: str) -> list[int]:
    return [int(part) for part in re.split(r'[-+]', version)[0].split('.')]


def sections() -> dict[str, tuple[str, str]]:
    """The date and the text of every version in the changelog."""
    parts = SECTION.split((FIRMWARE / 'CHANGELOG.md').read_text(encoding='utf-8'))
    return {version: (date, text.strip()) for version, date, text in zip(parts[1::3], parts[2::3], parts[3::3])}


def entry(file: Path, known: dict[str, tuple[str, str]]) -> dict:
    data = file.read_bytes()
    if not (mark := MARK.search(data)):
        sys.exit(f'{file.name} is no firmware of Inkstand.')
    version = mark[1].decode()
    date, notes = known.get(version) or (None, '')
    if not date or not (program := PROGRAM.search(notes)):
        sys.exit(f'firmware/CHANGELOG.md needs a section “## [{version}] - YYYY-MM-DD” '
                 'that says “需要砚屏 X.Y.Z 或更高版本”.')
    return {'version': version, 'date': date, 'program': program[1], 'file': f'inkstand-firmware-papers3-{version}.bin',
            'size': len(data), 'sha256': hashlib.sha256(data).hexdigest(), 'notes': notes}


def sign(rows: list[dict], folder: Path, work: Path) -> None:
    """Add the signatures. The same firmware always gets the same one."""
    signing = os.environ.get('SIGNING', '')
    if not signing or not Path(signing).stat().st_size:
        return print('There is no key, so nothing is signed.')
    openssl = lambda *order: subprocess.run(['openssl', *map(str, order)], check=True, capture_output=True).stdout
    key, program, signature = work / 'key.pem', work / 'program', work / 'signature'
    key.touch(0o600)
    key.write_bytes(openssl('pkcs12', '-legacy', '-in', signing, '-nocerts', '-nodes', '-passin', 'env:SIGNING_PASSWORD'))
    for row in rows:
        program.write_bytes((folder / row['file']).read_bytes()[PROGRAM_AT:])
        signature.write_bytes(openssl('dgst', '-sha256', '-sign', key, program))
        # Fails if it is not the key that the screens know.
        openssl('dgst', '-sha256', '-verify', FIRMWARE / 'publisher.pem', '-signature', signature, program)
        row['signature'] = base64.b64encode(signature.read_bytes()).decode()


def github(*order: str | Path) -> subprocess.CompletedProcess:
    return subprocess.run(['gh', 'release', *map(str, order)], check=True)


def main() -> int:
    check, files = '--check' in sys.argv, [Path(name) for name in sys.argv[1:] if name != '--check']
    if not files:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    known = sections()
    with tempfile.TemporaryDirectory() as folder:
        old, new = Path(folder, 'old'), Path(folder, 'new')
        old.mkdir()
        new.mkdir()
        view = None if check else subprocess.run(['gh', 'release', 'view', PAGE], capture_output=True, text=True)
        if view and view.returncode and 'release not found' not in view.stderr:
            sys.exit(view.stderr.strip())
        exists = bool(view) and not view.returncode
        if exists:
            github('download', PAGE, '--pattern', '*.bin', '--dir', old)
        before = [entry(file, known) for file in old.iterdir()]
        added = [entry(file, known) for file in files]
        for row, file in zip(added, files):
            if any(number(row['version']) <= number(other['version']) for other in before):
                sys.exit(f"{row['version']} is not newer than what is published. Raise firmware/VERSION.")
            shutil.copyfile(file, new / row['file'])
        rows = sorted(before + added, key=lambda row: number(row['version']), reverse=True)
        sign(before, old, Path(folder))
        sign(added, new, Path(folder))
        index, page = Path(folder, 'firmware.json'), Path(folder, 'page.md')
        index.write_text(json.dumps({'versions': rows}, ensure_ascii=False, indent=1), encoding='utf-8')
        page.write_text('\n\n'.join([ABOUT, *(f"## {row['version']}（{row['date']}）\n\n{row['notes']}" for row in rows)]),
                        encoding='utf-8')
        print('Versions:', ', '.join(row['version'] for row in rows))
        if check:
            return 0
        licenses = Path(folder, 'firmware-licenses.txt')
        shutil.copyfile(FIRMWARE / 'THIRD-PARTY-LICENSES.txt', licenses)
        if not exists:
            github('create', PAGE, '--prerelease', '--title', TITLE, '--notes-file', page, *new.iterdir(), licenses, index)
            return 0
        # The index comes last, so that it never names a file that is not there.
        github('upload', PAGE, *new.iterdir())
        github('upload', PAGE, licenses, index, '--clobber')
        github('edit', PAGE, '--notes-file', page)
    return 0


if __name__ == '__main__':
    sys.exit(main())
