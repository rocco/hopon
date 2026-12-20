"""Exercise the host backup job with isolated Docker/SSH command substitutes."""
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[2]
FAKE = r'''#!/usr/bin/env python3
import hashlib,json,os,pathlib,shutil,subprocess,sys
args=sys.argv[1:]
kind=pathlib.Path(sys.argv[0]).name
with open(os.environ['CALLS'],'a') as f:f.write(json.dumps([kind,args])+"\n")
fail=os.environ.get('FAIL_STEP')
if kind=='docker':
 if 'cp' in args:
  if fail=='copy':sys.exit(1)
  source,destination=args[-2:]
  shutil.copyfile(pathlib.Path(os.environ['CONTAINER'])/pathlib.Path(source).name,destination)
  if fail=='corrupt-copy':pathlib.Path(destination).write_bytes(b'broken')
 elif 'exec' in args:
  command=args[args.index('api')+1:]
  path=pathlib.Path(os.environ['CONTAINER'])/pathlib.Path(command[-1]).name
  if 'backup' in command:
   if fail=='backup':sys.exit(1)
   path.write_bytes(b'isolated database snapshot')
  elif 'verify-backup' in command:
   if fail=='verify':sys.exit(1)
   print(json.dumps({'sha256':hashlib.sha256(path.read_bytes()).hexdigest()},indent=2))
  elif command[0]=='rm':path.unlink(missing_ok=True)
else:
 # Skip SSH/scp options and their values; only generated, trusted commands execute.
 while args and args[0] in ['-o','-i']:args=args[2:]
 if fail=='upload':sys.exit(1)
 if kind=='scp':shutil.copyfile(args[0],args[1].split(':',1)[1])
 else:
  command=args[1:]
  if command[:3]==['sh','-s','--']:
   sys.exit(subprocess.run(command,input=sys.stdin.buffer.read()).returncode)
  sys.exit(subprocess.run(command[0],shell=True).returncode)
'''

class BackupJobTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix='hopon-backup-')
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.backups = self.root / 'backups'
        self.backups.mkdir()
        self.container = self.root / 'container'
        self.container.mkdir()
        self.bin = self.root / 'bin'
        self.bin.mkdir()
        for name in ['docker', 'ssh', 'scp']:
            path = self.bin / name
            path.write_text(FAKE)
            path.chmod(0o700)
        # The remote host requires sha256sum. Supply a portable test substitute on macOS.
        if not shutil.which('sha256sum'):
            path = self.bin / 'sha256sum'
            path.write_text('#!/usr/bin/env python3\nimport hashlib,sys\np=sys.argv[1]\nprint(hashlib.sha256(open(p,"rb").read()).hexdigest()+"  "+p)\n')
            path.chmod(0o700)
        self.env = dict(os.environ, PATH=str(self.bin)+os.pathsep+os.environ['PATH'], CONTAINER=str(self.container), CALLS=str(self.root/'calls'))
        self.config = self.root / 'backup.env'
        self.values = dict(COMPOSE_FILE='/test/compose.yml', COMPOSE_ENV_FILE='/test/client.env', COMPOSE_PROJECT='client-a', BACKUP_DIR=str(self.backups), RETENTION_DAYS='2')
        self.old = self.backups / 'hopon-client-a-old.sqlite'
        self.old.write_bytes(b'old')
        os.utime(self.old, (time.time()-5*86400,)*2)
        self.unrelated = self.backups / 'hopon-client-b-old.sqlite'
        self.unrelated.write_bytes(b'unrelated')
        os.utime(self.unrelated, (time.time()-5*86400,)*2)

    def run_job(self, fail=''):
        self.config.write_text('\n'.join(key+'='+shlex.quote(value) for key,value in self.values.items()))
        return subprocess.run(['bash', str(ROOT/'scripts/backup.sh'), str(self.config)], env=dict(self.env, FAIL_STEP=fail), capture_output=True, text=True)

    def test_success_publishes_verified_private_snapshot_and_prunes_only_own_old_files(self):
        result = self.run_job()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(self.old.exists())
        self.assertTrue(self.unrelated.exists())
        snapshots = list(self.backups.glob('hopon-client-a-*.sqlite'))
        self.assertEqual(len(snapshots),1)
        snapshot=snapshots[0]
        self.assertEqual(snapshot.stat().st_mode & 0o777,0o600)
        checksum=Path(str(snapshot)+'.sha256').read_text()
        self.assertEqual(checksum,hashlib.sha256(snapshot.read_bytes()).hexdigest()+'  '+snapshot.name+'\n')
        self.assertEqual(list(self.container.iterdir()),[])
        self.assertEqual(list(self.backups.glob('.*')),[])

    def test_failures_never_prune_or_leave_published_unverified_snapshots(self):
        for stage in ['backup','verify','copy','corrupt-copy']:
            with self.subTest(stage=stage):
                result=self.run_job(stage)
                self.assertNotEqual(result.returncode,0)
                self.assertTrue(self.old.exists())
                self.assertEqual(list(self.backups.glob('hopon-client-a-*.sqlite')),[self.old])
                self.assertEqual(list(self.container.iterdir()),[])
                self.assertEqual(list(self.backups.glob('.*')),[])

    def test_remote_copy_is_verified_and_failed_upload_does_not_prune_local_backups(self):
        remote=self.root/'remote'
        self.values.update(SSH_DESTINATION='backup@example.test',SSH_DIRECTORY=str(remote))
        failed=self.run_job('upload')
        self.assertNotEqual(failed.returncode,0)
        self.assertTrue(self.old.exists())
        result=self.run_job()
        self.assertEqual(result.returncode,0,result.stderr)
        snapshots=list(remote.glob('*.sqlite'))
        self.assertEqual(len(snapshots),1)
        self.assertTrue(Path(str(snapshots[0])+'.sha256').exists())
        self.assertFalse(self.old.exists())

    def test_overlapping_job_refuses_to_run(self):
        lock=self.backups/'.hopon-client-a.lock'
        lock.mkdir()
        result=self.run_job()
        self.assertNotEqual(result.returncode,0)
        self.assertTrue(lock.exists())
        self.assertTrue(self.old.exists())
        self.assertFalse((self.root/'calls').exists())
