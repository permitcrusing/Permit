"""Package committed Permit! sources plus an explicitly selected Windows core."""
import argparse
import hashlib
from pathlib import Path, PurePosixPath
import os
import shutil
import subprocess
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'dist' / 'Permit_Windows.zip'
BRANCH = 'feature/permit-account-login'


def git(*args):
    return subprocess.check_output(['git', *args], cwd=ROOT)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def x64(path):
    data = path.read_bytes()
    offset = int.from_bytes(data[60:64], 'little')
    if not data.startswith(b'MZ') or data[offset:offset+6] != b'PE\0\0\x64\x86':
        raise ValueError(f'Expected a Windows x64 executable at {path}')
    return data


def source_files():
    files = git('ls-tree', '-r', '-z', 'HEAD').split(b'\0')
    for item in files:
        if not item:
            continue
        description, raw_name = item.split(b'\t', 1)
        mode, kind, oid = description.decode().split()
        name = raw_name.decode('utf-8')
        path = PurePosixPath(name.lower())
        if (kind != 'blob' or mode not in {'100644', '100755'}
                or not path.parts or path.is_absolute() or '\\' in name or ':' in name
                or {'..', '.git', 'target', 'dist', 'data', 'node_modules', 'credentials'} & set(path.parts)
                or path.name.startswith('.env') or path.name == 'google-client.json'
                or 'client_secret' in path.name or path.suffix in {
                    '.pem', '.key', '.dpapi', '.bundle', '.sqlite3', '.log', '.exe', '.bin'}):
            raise ValueError(f'Unexpected file in release: {name}')
        data = git('cat-file', 'blob', oid)
        if path.suffix == '.cmd' or name == 'START_HERE.txt':
            data = data.replace(b'\r\n', b'\n').replace(b'\n', b'\r\n')
        yield name, data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('core', type=Path)
    parser.add_argument('--node', action='store_true', help='Include the local Windows Node runtime with its license.')
    parser.add_argument('--bundle', type=Path, help='Include a complete, verified Git bundle of this release.')
    args = parser.parse_args()
    files = dict(source_files())
    files['engine/relay-core.exe'] = x64(args.core)
    if args.node:
        path = shutil.which('node')
        if not path or os.name != 'nt':
            raise SystemExit('Run --node on Windows with Node.js 22+')
        node = Path(path).resolve()
        license_file = next((node.with_name(n) for n in ('LICENSE', 'LICENSE.md', 'LICENSE.txt')
                             if node.with_name(n).is_file()), None)
        if not license_file or license_file.stat().st_size < 1000:
            raise SystemExit('Missing Node.js license. Omit --node or install the official distribution.')
        subprocess.run([str(node), '-e', "process.exit(Number(process.versions.node.split('.')[0]) >= 22 ? 0 : 1)"], check=True)
        files['engine/node.exe'] = x64(node)
        files['engine/Node-LICENSE.txt'] = license_file.read_bytes()
    if args.bundle:
        bundle = str(args.bundle.resolve())
        git('bundle', 'verify', bundle)
        heads = {ref: oid for oid, ref in (line.split() for line in git('bundle', 'list-heads', bundle).decode().splitlines())}
        if heads != {'refs/heads/main': git('rev-parse', 'main').decode().strip(),
                     'refs/heads/'+BRANCH: git('rev-parse', 'HEAD').decode().strip()}:
            raise ValueError('The bundle must include only main and the current feature branch')
        files['source/Permit.bundle'] = args.bundle.read_bytes()
    files['REVISION.txt'] = git('rev-parse', 'HEAD')
    files['SHA256SUMS.txt'] = ''.join(f'{sha(data)}  {name}\n' for name, data in sorted(files.items())).encode()
    OUT.parent.mkdir(exist_ok=True)
    temp = OUT.with_suffix('.tmp')
    try:
        with ZipFile(temp, 'w', compression=ZIP_DEFLATED, compresslevel=8) as z:
            for name, data in sorted(files.items()):
                z.writestr('Permit/' + name, data)
        with ZipFile(temp) as z:
            failed = z.testzip()
            if failed:
                raise ValueError('Bad archive member: ' + failed)
        temp.replace(OUT)
    finally:
        temp.unlink(missing_ok=True)
    print(f'{OUT.name}  {len(files)} files  SHA256 {sha(OUT.read_bytes())}')


if __name__ == '__main__':
    main()
