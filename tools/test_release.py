import hashlib
import importlib.util
import os
from pathlib import Path
import tarfile
import tempfile
import unittest

MODULE = Path(__file__).with_name('release.py')

class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.assertTrue(MODULE.is_file(), 'release tooling is not implemented')
        spec = importlib.util.spec_from_file_location('release', MODULE)
        self.r = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.r)

    def test_package_is_versioned_checksums_match_and_only_allowlist_is_shipped(self):
        root = Path(__file__).resolve().parents[1]
        binary = Path(os.environ['TERRARIUM_TEST_BINARY'])
        with tempfile.TemporaryDirectory() as td:
            out = Path(td) / 'dist'
            archive = self.r.package(root, binary, out, 'v0.1.0')
            self.assertEqual(archive.name, 'terrarium-v0.1.0-x86_64-unknown-linux-musl.tar.gz')
            with tarfile.open(archive) as tf:
                self.assertEqual(set(tf.getnames()), set(self.r.ASSETS))
                self.assertTrue(all(m.isfile() for m in tf))
                self.assertEqual(tf.extractfile('terrarium').read(), binary.read_bytes())
            expected = hashlib.sha256(archive.read_bytes()).hexdigest()
            self.assertEqual((out / 'SHA256SUMS').read_text(), f'{expected}  {archive.name}\n')
            before = archive.read_bytes()
            self.r.package(root, binary, out, 'v0.1.0')
            self.assertEqual(before, archive.read_bytes())

    def test_each_secret_pattern_detects_its_intended_positive_and_not_safe_prose(self):
        cases = [
            ('gh' + 'p_' + 'A'*36).encode(),
            ('github_' + 'pat_' + 'A'*40).encode(),
            ('AI' + 'za' + 'A'*35).encode(),
            ('-----BEGIN OPENSSH ' + 'PRIVATE KEY-----').encode(),
            ('https://' + 'user:secretpassword@' + 'example.invalid/x').encode(),
            ('/' + 'home/' + 'builder/').encode(),
            ('https://discord.com/' + 'channels/123/456').encode(),
            ('pass' + 'word = ' + "'" + 'A'*20 + "'").encode(),
        ]
        import re
        self.assertEqual(len(cases), len(self.r.SECRET_PATTERNS))
        for index, (pattern, value) in enumerate(zip(self.r.SECRET_PATTERNS, cases)):
            with self.subTest(index=index):
                self.assertIsNotNone(re.search(pattern, value), f'intended pattern {index} missed its canary')
                self.assertIsNone(re.search(pattern, b'ordinary source and SHA256 checksum description'))

    def test_archive_rejects_secret_content_even_with_matching_checksums(self):
        import io
        root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as td:
            archive = self.r.package(root, Path(os.environ['TERRARIUM_TEST_BINARY']), Path(td), 'v0.1.0')
            with tarfile.open(archive) as tf:
                files = {m.name: tf.extractfile(m).read() for m in tf}
            files['README.md'] = ('gh' + 'p_' + 'Z' * 36).encode()
            files['SHA256SUMS'] = ''.join(f'{hashlib.sha256(files[n]).hexdigest()}  {n}\n'
                                        for n in sorted(files) if n != 'SHA256SUMS').encode()
            with tarfile.open(archive, 'w:gz') as tf:
                for name, data in files.items():
                    info = tarfile.TarInfo(name)
                    info.size = len(data)
                    tf.addfile(info, io.BytesIO(data))
            with self.assertRaisesRegex(ValueError, 'secret'):
                self.r.audit_archive(archive)

    def test_audit_rejects_unknown_files_and_secret_canaries(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            (root / 'safe.txt').write_text('synthetic data')
            self.assertTrue(hasattr(self.r, 'audit_tree'), 'publication audit is not implemented')
            self.r.audit_tree(root, ['safe.txt'])
            (root / 'unexpected.env').write_text('not approved')
            with self.assertRaises(ValueError):
                self.r.audit_tree(root, ['safe.txt'])
            (root / 'unexpected.env').unlink()
            (root / 'safe.txt').write_text('gh' + 'p_' + 'A' * 36)
            with self.assertRaises(ValueError):
                self.r.audit_tree(root, ['safe.txt'])
            (root / 'safe.txt').unlink()
            (root / 'safe.txt').symlink_to('/etc/passwd')
            with self.assertRaises(ValueError):
                self.r.audit_tree(root, ['safe.txt'])

if __name__ == '__main__':
    unittest.main()
