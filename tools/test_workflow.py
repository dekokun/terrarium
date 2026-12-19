"""Exercise the exact release shell with a fake GitHub transport; no remote calls."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

class ReleaseWorkflowTests(unittest.TestCase):
    def test_moved_tag_is_rejected_before_a_draft_is_created(self):
        self.exercise('b'*40, False)

    def test_matching_tag_creates_a_draft(self):
        self.exercise('a'*40, True)

    def test_readme_checksum_failure_does_not_extract_or_execute(self):
        root = Path(__file__).resolve().parents[1]
        shell = (root/'README.md').read_text().split('```sh\n')[1].split('```')[0]
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            archive = 'terrarium-v0.1.0-x86_64-unknown-linux-musl.tar.gz'
            (d/'SHA256SUMS').write_text('0'*64+'  '+archive+'\n')
            for name, code in [('gh', 0), ('sha256sum', 1), ('tar', 0)]:
                f = d/name
                marker = 'touch extracted\n' if name == 'tar' else 'touch checksum-called\n' if name == 'sha256sum' else ''
                f.write_text('#!/bin/sh\n' + marker + f'exit {code}\n')
                f.chmod(0o755)
            env = dict(os.environ, PATH=str(d)+':'+os.environ['PATH'], REPO='synthetic/test')
            p = subprocess.run(['bash', '-c', shell], cwd=d, env=env, capture_output=True)
            self.assertNotEqual(p.returncode, 0)
            self.assertTrue((d/'checksum-called').exists(), 'checksum rejection path did not execute')
            self.assertFalse((d/'extracted').exists())
            self.assertFalse((d/'terrarium-v0.1.0').exists())

    def test_successful_checksum_of_an_unrelated_file_does_not_allow_install(self):
        root = Path(__file__).resolve().parents[1]
        shell = (root/'README.md').read_text().split('```sh\n')[1].split('```')[0]
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            (d/'other').write_bytes(b'not the downloaded archive')
            (d/'SHA256SUMS').write_text(hashlib.sha256((d/'other').read_bytes()).hexdigest()+'  other\n')
            # An attacker-controlled archive would be extracted by the old block.
            import io, tarfile
            archive = d/'terrarium-v0.1.0-x86_64-unknown-linux-musl.tar.gz'
            with tarfile.open(archive, 'w:gz') as tf:
                data = b'synthetic unchecked archive'
                m = tarfile.TarInfo('marker')
                m.size = len(data)
                tf.addfile(m, io.BytesIO(data))
            gh = d/'gh'
            gh.write_text('#!/bin/sh\nexit 0\n')
            gh.chmod(0o755)
            p = subprocess.run(['bash', '-c', shell], cwd=d,
                               env=dict(os.environ, PATH=str(d)+':'+os.environ['PATH'], REPO='synthetic/test'),
                               capture_output=True)
            self.assertNotEqual(p.returncode, 0)
            self.assertFalse((d/'terrarium-v0.1.0').exists(), 'unchecked archive was extracted')

    def test_inner_manifest_must_cover_the_executable(self):
        self.install_control(inner_wrong=True, expected_success=False)

    def test_installation_checks_exact_archive_and_inner_files(self):
        self.install_control(expected_success=True)

    def test_archive_symlink_is_rejected_before_extraction(self):
        self.install_control(link=True, expected_success=False)

    def test_browser_download_installs_without_github_cli(self):
        self.install_control(browser_only=True, expected_success=True)

    def install_control(self, inner_wrong=False, link=False, expected_success=False, browser_only=False):
        import io
        import tarfile
        root = Path(__file__).resolve().parents[1]
        shell = (root/'README.md').read_text().split('```sh\n')[1].split('```')[0]
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            files = {name: b'synthetic documentation' for name in
                     ['LICENSE', 'README.md', 'SKILL.md', 'THIRD_PARTY_NOTICES.md', 'schemas/response.schema.json']}
            files['terrarium'] = b'#!/bin/sh\ntouch ../executed\n'
            covered = ['README.md'] if inner_wrong else sorted(files)
            files['SHA256SUMS'] = ''.join(hashlib.sha256(files[n]).hexdigest()+'  '+n+'\n'
                                         for n in covered).encode()
            archive = d/'terrarium-v0.1.0-x86_64-unknown-linux-musl.tar.gz'
            with tarfile.open(archive, 'w:gz') as tf:
                for name, data in files.items():
                    m = tarfile.TarInfo(name)
                    m.size = len(data)
                    m.mode = 0o755 if name == 'terrarium' else 0o644
                    if link and name == 'terrarium':
                        m.type, m.linkname, m.size = tarfile.SYMTYPE, '../outside', 0
                        tf.addfile(m)
                    else:
                        tf.addfile(m, io.BytesIO(data))
            (d/'SHA256SUMS').write_text(hashlib.sha256(archive.read_bytes()).hexdigest()+'  '+archive.name+'\n')
            gh = d/'gh'
            gh.write_text('#!/bin/sh\nexit 0\n')
            gh.chmod(0o755)
            path = str(d)+':'+os.environ['PATH']
            if browser_only:
                import shutil
                tools = d/'standard-tools'
                tools.mkdir()
                for command in ['sh', 'tar', 'gzip', 'sha256sum', 'wc', 'cut', 'sort', 'grep', 'mkdir', 'touch']:
                    executable = shutil.which(command)
                    assert executable is not None, command
                    (tools/command).symlink_to(executable)
                path = str(tools)
                self.assertIsNone(shutil.which('gh', path=path))
            p = subprocess.run(['sh', '-c', shell], cwd=d,
                               env=dict(os.environ, PATH=path, REPO='synthetic/test'),
                               capture_output=True)
            self.assertEqual(p.returncode == 0, expected_success, p.stdout+p.stderr)
            self.assertEqual((d/'executed').exists(), expected_success)
            if link:
                self.assertFalse((d/'terrarium-v0.1.0').exists())

    def test_tag_moved_after_draft_is_detected(self):
        self.exercise('a'*40, False, second_sha='b'*40, expect_draft=True)

    def test_unrelated_checksum_does_not_allow_draft_upload(self):
        self.exercise('a'*40, False, unrelated_manifest=True)

    def exercise(self, remote_sha, expected_success, second_sha=None, expect_draft=None, unrelated_manifest=False):
        root = Path(__file__).resolve().parents[1]
        yaml = (root/'.github/workflows/release.yml').read_text()
        shell = '\n'.join(line[10:] for line in yaml.split('        run: |\n')[-1].splitlines())
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            log = d/'gh-calls.jsonl'
            gh = d/'gh'
            gh.write_text('#!'+sys.executable+'\nimport json,os,sys\n'
                          'with open(os.environ["GH_CALL_LOG"],"a") as f: f.write(json.dumps(sys.argv[1:])+"\\n")\n'
                          'if sys.argv[1]=="api":\n'
                          ' calls=[json.loads(x) for x in open(os.environ["GH_CALL_LOG"])]\n'
                          ' count=sum(x[0]=="api" for x in calls)\n'
                          ' print(os.environ["REMOTE_SHA"] if count==1 else os.environ["SECOND_SHA"])\n')
            gh.chmod(0o755)
            archive = d/'terrarium-v0.1.0-x86_64-unknown-linux-musl.tar.gz'
            archive.write_bytes(b'synthetic payload; never uploaded')
            covered = archive
            if unrelated_manifest:
                covered = d/'other'
                covered.write_bytes(b'synthetic unrelated readable file')
            (d/'SHA256SUMS').write_text(hashlib.sha256(covered.read_bytes()).hexdigest()+'  '+covered.name+'\n')
            env = dict(os.environ, PATH=str(d)+':'+os.environ['PATH'], GH_REPO='synthetic/test',
                       RELEASE_TAG='v0.1.0', BUILT_SHA='a'*40, REMOTE_SHA=remote_sha,
                       SECOND_SHA=second_sha if second_sha is not None else remote_sha,
                       GH_CALL_LOG=str(log), GH_TOKEN=('synthetic-' + 'not-a-token'))
            p = subprocess.run(['bash', '-c', shell], cwd=d, env=env, capture_output=True, text=True)
            calls = [json.loads(x) for x in log.read_text().splitlines()] if log.exists() else []
            creates = [x for x in calls if x[:2]==['release','create']]
            self.assertEqual(p.returncode == 0, expected_success, p.stdout+p.stderr)
            self.assertEqual(bool(creates), expected_success if expect_draft is None else expect_draft, calls)
            if creates:
                notes = creates[0][creates[0].index('--notes')+1]
                self.assertIn('https://github.com/synthetic/test/blob/'+('a'*40)+'/README.md#distribution-status-and-installation', notes)
                self.assertIn('Before extraction', notes)
            if second_sha is not None and second_sha != remote_sha:
                self.assertEqual(sum(x[0] == 'api' for x in calls), 2, calls)
                self.assertFalse(any(x[:2] == ['release', 'view'] for x in calls), calls)

if __name__ == '__main__':
    unittest.main()
