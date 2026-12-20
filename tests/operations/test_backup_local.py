"""Verify manual backup publication, cleanup, and protection of existing files."""
import shutil
import subprocess
import unittest

import test_backup


class LocalBackupTests(unittest.TestCase):
    def setUp(self):
        test_backup.BackupJobTests.setUp(self)
        self.backups = self.root / 'build/backups'
        scripts = self.root / 'scripts'
        scripts.mkdir()
        self.script = scripts / 'backup-local.sh'
        shutil.copyfile(test_backup.ROOT / 'scripts/backup-local.sh', self.script)

    def run_job(self, fail=''):
        return subprocess.run(
            ['bash', str(self.script)], cwd=self.root.parent,
            env=dict(self.env, FAIL_STEP=fail), capture_output=True, text=True,
        )

    def test_publishes_verified_private_backup_under_project_from_another_directory(self):
        result = self.run_job()
        self.assertEqual(result.returncode, 0, result.stderr)
        snapshots = list(self.backups.glob('manual-*.sqlite'))
        self.assertEqual(len(snapshots), 1)
        snapshot = snapshots[0]
        self.assertRegex(snapshot.name, r'^manual-\d{4}-\d{2}-\d{2}T\d{2}-\d{2}-\d{2}Z\.sqlite$')
        self.assertEqual(snapshot.read_bytes(), b'isolated database snapshot')
        self.assertEqual(snapshot.stat().st_mode & 0o777, 0o600)
        self.assertIn(str(snapshot), result.stdout)
        self.assertEqual(list(self.container.iterdir()), [])
        self.assertEqual(list(self.backups.glob('.*')), [])

    def test_failures_do_not_publish_partial_backups_or_remove_existing_files(self):
        self.backups.mkdir(parents=True)
        existing = self.backups / 'manual-existing.sqlite'
        existing.write_bytes(b'keep this backup')
        for stage in ['backup', 'verify', 'copy', 'corrupt-copy']:
            with self.subTest(stage=stage):
                result = self.run_job(stage)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(list(self.backups.iterdir()), [existing])
                self.assertEqual(existing.read_bytes(), b'keep this backup')
                self.assertEqual(list(self.container.iterdir()), [])

    def test_same_second_collision_never_overwrites_the_existing_backup(self):
        date = self.bin / 'date'
        date.write_text('#!/bin/sh\nprintf "%s\\n" "2026-12-01T12-00-00Z"\n')
        date.chmod(0o700)
        self.assertEqual(self.run_job().returncode, 0)
        existing = self.backups / 'manual-2026-12-01T12-00-00Z.sqlite'
        existing.write_bytes(b'existing backup must survive')
        result = self.run_job()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(existing.read_bytes(), b'existing backup must survive')
        self.assertEqual(list(self.backups.iterdir()), [existing])
        self.assertEqual(list(self.container.iterdir()), [])
