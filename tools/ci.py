"""The same bounded test/build/package path used locally and by GitHub Actions."""
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
from release import audit_archive, package, version
from smoke import smoke

root = Path(__file__).resolve().parents[1]


def call(*args, cwd=root, env=None):
    subprocess.run(args, cwd=cwd, env=env, check=True)


if __name__ == '__main__':
    tag = os.environ.get('RELEASE_TAG') or None
    version(root, tag)
    call('cargo', 'fmt', '--check', cwd=root/'native')
    call('cargo', 'clippy', '--locked', '--all-targets', '--', '-D', 'warnings', cwd=root/'native')
    call('cargo', 'test', '--locked', cwd=root/'native')
    # Panic/source locations otherwise embed the builder's private HOME in the ELF.
    build_env = dict(os.environ)
    build_env['CARGO_ENCODED_RUSTFLAGS'] = '\x1f'.join([
        # Source remapping removes builder paths from panic/source strings as well as debug data.
        '-C', 'target-feature=+crt-static',
        '--remap-path-prefix=' + str(root) + '=terrarium-source',
        '--remap-path-prefix=' + str(Path.home()) + '=build-home',
    ])
    call('cargo', 'build', '--locked', '--release', '--target', 'x86_64-unknown-linux-musl',
         cwd=root/'native', env=build_env)
    binary = root/'native/target/x86_64-unknown-linux-musl/release/terrarium'
    env = dict(os.environ, TERRARIUM_TEST_BINARY=str(binary))
    call('python3', '-m', 'unittest', 'discover', '-s', 'tools', '-p', 'test_*.py', '-v', env=env)
    call('python3', 'tools/audit.py')
    archive = package(root, binary, root/'dist', tag)
    members = audit_archive(archive)
    with tempfile.TemporaryDirectory(prefix='terrarium-install-') as td:
        with tarfile.open(archive) as tf:
            tf.extractall(td, filter='data')
        result = smoke(Path(td)/'terrarium')
    print(json.dumps({'archive': archive.name, 'members': members, 'acceptance': result}, indent=2))
