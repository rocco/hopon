"""Check export permissions and failure handling without Docker or private settings."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[2] / 'scripts/export-subscribers.sh'


class ExportTests(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.root = Path(root.name)
        self.output = self.root / 'private data' / 'list.csv'
        docker = self.root / 'docker'
        docker.write_text("""#!/bin/sh
printf '%s\\n' "$@" > args
case "$MODE" in
    fail) echo partial; exit 1 ;;
    empty) exit 0 ;;
    *) echo email,confirmed_at,consent_version,unsubscribe_url ;;
esac
""")
        docker.chmod(0o700)

    def export(self, *args, mode='success'):
        return subprocess.run(
            ['bash', str(SCRIPT), str(self.output), *args], cwd=self.root,
            env={'PATH': f'{self.root}:{os.defpath}', 'MODE': mode},
            capture_output=True, text=True,
        )

    def test_export_replaces_permissive_file_with_private_copy(self):
        self.output.parent.mkdir()
        self.output.write_text('old')
        self.output.chmod(0o644)
        result = self.export('client-a', '/example/client-a.env')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.output.stat().st_mode & 0o777, 0o600)
        self.assertTrue(self.output.read_text().startswith('email,'))
        args = (self.root / 'args').read_text().splitlines()
        self.assertIn('/example/client-a.env', args)
        self.assertEqual(args[-6:], ['-T', 'api', 'hopon', '--env-file', '/etc/hopon/instance.env', 'export'])

    def test_local_export_creates_private_directory_and_preserves_file_on_failure(self):
        self.assertEqual(self.export().returncode, 0)
        self.assertEqual(self.output.parent.stat().st_mode & 0o777, 0o700)
        self.assertEqual(self.output.stat().st_mode & 0o777, 0o600)
        original = self.output.read_bytes()
        for mode in ('fail', 'empty'):
            with self.subTest(mode=mode):
                self.assertNotEqual(self.export(mode=mode).returncode, 0)
                self.assertEqual(self.output.read_bytes(), original)
                self.assertEqual(list(self.output.parent.iterdir()), [self.output])
