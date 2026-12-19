"""Local release construction. No network, Git mutation or publication."""
import argparse
import gzip
import hashlib
import io
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import tomllib

ASSETS = ('terrarium', 'README.md', 'SKILL.md', 'LICENSE', 'THIRD_PARTY_NOTICES.md',
          'schemas/response.schema.json', 'SHA256SUMS')


def version(root, tag=None):
    v = tomllib.loads((root / 'native/Cargo.toml').read_text())['package']['version']
    if not re.fullmatch(r'\d+\.\d+\.\d+', v):
        raise ValueError('only stable numeric semver supported')
    lock = tomllib.loads((root / 'native/Cargo.lock').read_text())
    assert [p['version'] for p in lock['package'] if p['name'] == 'terrarium-cli'] == [v]
    assert json.loads((root / 'package.json').read_text())['version'] == v
    assert f'version: {v}\n' in (root / 'SKILL.md').read_text()
    if tag is not None and tag != 'v' + v:
        raise ValueError('tag must exactly match Cargo version')
    return v


def static_elf(binary):
    b = binary.read_bytes()
    if b[:5] != b'\x7fELF\x02' or b[5] != 1 or int.from_bytes(b[18:20], 'little') != 62:
        raise ValueError('expected little-endian ELF64 x86_64')
    ph = subprocess.check_output(['readelf', '-lW', str(binary)], text=True)
    dyn = subprocess.check_output(['readelf', '-dW', str(binary)], text=True)
    if 'INTERP' in ph or '(NEEDED)' in dyn:
        raise ValueError('binary is dynamically linked')


def audit_archive(path):
    with tarfile.open(path, 'r:gz') as tf:
        members = tf.getmembers()
        if len(members) != len(ASSETS) or set(m.name for m in members) != set(ASSETS):
            raise ValueError('archive member allowlist mismatch')
        for m in members:
            p = PurePosixPath(m.name)
            if not m.isfile() or p.is_absolute() or '..' in p.parts:
                raise ValueError('unsafe archive member')
            scan_bytes(tf.extractfile(m).read(), 'archive/' + m.name)
        sums = tf.extractfile('SHA256SUMS').read().decode().splitlines()
        expected = {m.name: hashlib.sha256(tf.extractfile(m).read()).hexdigest()
                    for m in members if m.name != 'SHA256SUMS'}
        if sums != [f'{expected[n]}  {n}' for n in sorted(expected)]:
            raise ValueError('internal checksum mismatch')
    return [m.name for m in members]


def package(root, binary, out, tag=None):
    v = version(root, tag)
    if binary.is_symlink() or not binary.is_file():
        raise ValueError('unsafe binary')
    static_elf(binary)
    reported = json.loads(subprocess.check_output([str(binary.resolve()), 'version']))
    if reported['data']['version'] != v or reported['ok'] is not True:
        raise ValueError('binary version mismatch')
    files = {'terrarium': binary.read_bytes()}
    for name in ASSETS[1:-1]:
        p = root / ('native/' + name if name.startswith('schemas/') else name)
        if p.is_symlink() or not p.is_file():
            raise ValueError('unsafe or missing asset: ' + name)
        files[name] = p.read_bytes()
    files['SHA256SUMS'] = ''.join(f'{hashlib.sha256(files[n]).hexdigest()}  {n}\n'
                                for n in sorted(files)).encode()
    out.mkdir(parents=True, exist_ok=True)
    archive = out / f'terrarium-v{v}-x86_64-unknown-linux-musl.tar.gz'
    with archive.open('wb') as raw, gzip.GzipFile(fileobj=raw, mode='wb', filename='', mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode='w') as tf:
            for name, data in files.items():
                info = tarfile.TarInfo(name)
                info.size = len(data)
                info.mode = 0o755 if name == 'terrarium' else 0o644
                tf.addfile(info, io.BytesIO(data))
    audit_archive(archive)
    (out / 'SHA256SUMS').write_text(f'{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}\n')
    return archive


# Heuristic, not proof that all possible secrets are absent. Findings never echo values.
SECRET_PATTERNS = [
    rb'gh[pousr]_[A-Za-z0-9]{20,}', rb'github_pat_[A-Za-z0-9_]{20,}',
    rb'AIza[A-Za-z0-9_-]{30,}', rb'-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----',
    rb'https://[^/\s:@]+:[^/\s@]+@',
    rb'(?:/home/|/Users/)[A-Za-z0-9_.-]+/',
    rb'discord(?:app)?\.com/(?:api/webhooks|channels)/[0-9]',
    rb'(?i)(?:api_key|password|secret|token)\s*[:=]\s*["\'][A-Za-z0-9_/-]{16,}["\']',
]


def scan_bytes(data, label):
    for pattern in SECRET_PATTERNS:
        if re.search(pattern, data):
            raise ValueError('potential secret/private path in ' + label)


def audit_tree(root, allowed):
    allowed = set(allowed)
    seen = set()
    # Never infer publishable files from .gitignore. These are build-only exclusions.
    excluded = {'.git', 'native/target', 'dist', 'tools/__pycache__'}
    def walk(folder):
        for p in folder.iterdir():
            name = p.relative_to(root).as_posix()
            if name in excluded:
                if p.is_symlink():
                    raise ValueError('symlink in build exclusion')
                continue
            if p.is_symlink():
                raise ValueError('source symlink: ' + name)
            if p.is_dir():
                yield from walk(p)
            elif p.is_file():
                yield p, name
            else:
                raise ValueError('special source entry: ' + name)
    rows = []
    for p, name in walk(root):
        if name not in allowed:
            raise ValueError('not in publication allowlist: ' + name)
        b = p.read_bytes()
        scan_bytes(b, name)
        rows.append({'path': name, 'bytes': len(b), 'sha256': hashlib.sha256(b).hexdigest()})
        seen.add(name)
    if seen != allowed:
        raise ValueError('missing allowlisted files: ' + ', '.join(sorted(allowed - seen)))
    return sorted(rows, key=lambda r: r['path'])


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--out', type=Path, default=Path('dist'))
    parser.add_argument('--tag')
    a = parser.parse_args()
    print(package(Path(__file__).resolve().parents[1], a.binary, a.out, a.tag))
