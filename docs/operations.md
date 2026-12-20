# Operating an instance

The following commands use the local Compose project. For production, add the same
`--env-file`, `-f compose.production.yml`, and `-p client-a` options used to start the
instance, and pass `hopon --env-file /etc/hopon/instance.env` before its subcommand.

## Link results

Opening confirmation and unsubscribe links inspects their state without changing data.
Only valid links display a form. Expired confirmation links explain how to request a
replacement; unknown, wrong-purpose, and revoked links display an invalid-link page.
Used links for the current subscription show “Subscription already confirmed” or
“Already unsubscribed”. Repeated POSTs report the same completed outcome without
changing consent timestamps. JSON repeats return 200 too; expired JSON confirmations
return 400 with `expired_token`, and invalid/revoked links return `400 invalid_token`.

Revocation is separate from consumption. A generation counter prevents old links from
affecting a later subscription, even when both changes happen within the same second.
Legacy consumed tokens remain spent; their original consumed/revoked distinction cannot
be reconstructed. New operations revoke them when the subscription lifecycle changes.
Current consumed confirmation tokens remain available for informational repeat clicks;
expired unused and revoked confirmation tokens remain subject to cleanup.

Customize result text in the existing HTML templates. In addition to the existing variables,
`unsubscribed.html` receives `already_unsubscribed`, and `invalid-link.html` receives `expired`.

## Private diagnostics

```sh
docker compose exec -T api hopon status
docker compose exec -T api hopon status --json
docker compose exec -T api hopon inspect-subscriber --email reader@example.com
docker compose exec -T api hopon inspect-subscriber --email reader@example.com --json
```

These commands open the existing database read-only, never migrate it or create a missing
database, and do not require working HTML templates. They do not start a mail worker.
Timestamps use Unix seconds in UTC. `status` reports subscriber totals and outbox counts,
including failed emails, messages due for delivery, and the oldest pending message's age.
Delivery metadata is limited by normal cleanup; sent totals are not lifetime analytics.

Inspection uses the signup address comparison policy, reports cooldown/quota reasons,
the latest confirmation's expiry/consumption/revocation timestamps, and the 20 most recent
delivery records. Raw tokens, hashes, subjects, and message bodies are omitted. Treat
inspection output as private because it includes the requested address and consent history.
`address_resend_eligible_at` describes only address limits; `can_request_email_now` also
checks the instance email quota. Neither predicts browser IP limits, Turnstile, or SMTP availability.
A successful inspection of an unknown address reports `found: false`.

## Deletion

```sh
# Preview only (also accepts --dry-run).
docker compose exec -T api hopon delete-subscriber --email reader@example.com

# Explicitly remove the subscriber, tokens, and all associated outbox records.
docker compose exec -T api hopon delete-subscriber --email reader@example.com --execute --json
```

Preview is read-only. Execution is transactional and an unknown address is a harmless
no-op. Case-insensitive matching follows signup's policy; dots and plus tags are preserved.
The API worker and execution command share a filesystem lock next to the SQLite database.
Deletion waits for any SMTP delivery already in progress, then removes the remaining queue
before another delivery can select it. Accepted SMTP messages cannot be recalled.
The lock needs a local filesystem shared by the worker and CLI; use the supported Docker
volume and run the command inside the API container. Never manually remove the
`*.delivery.lock` file while any instance process is running.

Deletion is different from unsubscribing: it removes the record rather than preserving its
opt-out state. A subsequent signup can create a new pending record and must confirm again.
It does not erase already-exported CSVs, provider-side mail, old backups, or underlying SQLite
free pages/WAL. Apply the backup retention policy and reconcile restored data before sending.

## Manual local backups

With the local development API container running, run this from the project directory:

```sh
./scripts/backup-local.sh
```

Example local output file:

```text
build/backups/manual-2026-12-01T06-25-30Z.sqlite
```

The script reads the project's local Compose configuration and `.env`, creates a SQLite-aware
snapshot, verifies a restored copy, and checks the copy's SHA-256 before publishing it
on your machine as `build/backups/manual-YYYY-MM-DDTHH-MM-SSZ.sqlite` (UTC).
Files use mode 600 and temporary container/local files are cleaned up on success or failure.
Existing backups are never overwritten; repeat a same-second invocation a second later.
The destination is relative to the project, even when invoking the script from another directory.
`build/` is excluded from Git. The script requires Bash, Docker Compose, and either
`sha256sum` or `shasum`; it does not require a separate backup configuration file.

## Scheduled verified backups

`scripts/backup.sh` runs on the Docker host. It uses a separate, trusted Bash configuration;
copy `deploy/backup.env.example` to `/etc/hopon/backup-client-a.env` and restrict it to mode 600.
Use absolute paths, set the correct Compose project and instance configuration path, and
choose a dedicated backup directory. The script requires Bash, Docker Compose, standard
Unix tools, and either `sha256sum` or `shasum`. Python is needed only for the script tests.

```sh
/opt/hopon/scripts/backup.sh /etc/hopon/backup-client-a.env
```

The job takes a SQLite-aware snapshot, restores/verifies a private copy in the container,
copies the snapshot to the host, and checks that its SHA-256 matches the verified copy.
Only then does it publish the `.sqlite` file and its `.sha256` manifest. Snapshots use mode
600; partial files are dot-prefixed and never offered as completed backups. A lock prevents
overlapping jobs. After an abrupt host crash, remove a stale `.hopon-client-a.lock` directory
only after checking that no backup process is still running.

`RETENTION_DAYS` defaults to 14. Pruning uses complete days since file modification and only
matches this project's generated filenames. Any backup, verification, copy, or upload failure
exits before pruning. A failed upload can leave a valid local snapshot and a remote partial;
remote partials are not completed backups and may be removed after checking no job is running.
Protect and encrypt backup storage at rest according to the host/storage setup; SSH encrypts
transport, not the remote files at rest.

For optional off-server copying, set `SSH_DESTINATION`, `SSH_DIRECTORY`, and optionally
`SSH_IDENTITY_FILE`. Provision the key and known host for the service user first; the script
uses batch mode and strict host-key checking. The remote requires `sha256sum` and `find`.
The remote directory must be dedicated and absolute, using letters, digits, slashes,
underscores, or hyphens. An SSH host alias can select a custom port or IPv6 host.
The uploaded checksum is verified before remote publication and pruning.

To install the provided Linux timer after validating the job manually:

```sh
sudo install -m 644 /opt/hopon/deploy/systemd/hopon-backup@.service /etc/systemd/system/
sudo install -m 644 /opt/hopon/deploy/systemd/hopon-backup@.timer /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now hopon-backup@client-a.timer
sudo systemctl start hopon-backup@client-a.service
sudo journalctl -u hopon-backup@client-a.service
```

The example runs daily at 03:00 in the host's timezone with up to 15 minutes of jitter,
and catches up after downtime. It expects the project at `/opt/hopon`; adjust the service
if installed elsewhere. It runs as root to access Docker; its configuration and scripts
must be operator-owned and not writable by untrusted users. Configure host monitoring to
alert on failed units and missing recent backups. No scheduler or SSH destination is
installed automatically by building the project.

## Verify and restore

```sh
# Verify an archived snapshot copied into the container's data volume.
docker compose exec -T api hopon verify-backup /data/backups/snapshot.sqlite
```

`verify-backup` needs no instance configuration. It copies the snapshot to a private scratch
directory, checks SQLite integrity, foreign keys, and known migration checksums, applies
current migrations to the copy, and checks it again. JSON output includes SHA-256, source
and restored schema versions, and record counts. The original file is never opened writable.
Active databases with a nonempty WAL are rejected: use the backup command to obtain a snapshot.
The Compose API has a 256 MiB temporary filesystem; for larger verification jobs use
`docker compose exec -T -e TMPDIR=/data/backups api hopon verify-backup ...`.
The scheduled script selects the data-volume scratch directory automatically.

Verify off-server archives periodically too: check their `.sha256` manifest, copy one back,
run verification, and follow the isolated restoration procedure in `deployment.md`.
Verification never replaces the live database. Before a real restore, stop the instance,
keep the original volume, restore into a new volume with UID/GID 10001 and mode 600, and
reconcile signups and unsubscribes that happened after the snapshot.

## Upgrading the token lifecycle schema

Back up using the existing running version before applying migration 0002. It preserves
subscriber records and active links. Deploy the new API before using its deletion CLI;
an older worker does not participate in the delivery lock. All processes for one volume
must run the same release. Do not roll back to a binary that ignores `revoked_at` and
`lifecycle`: additive SQL compatibility alone does not preserve the new token semantics.
Use a compatible release or the documented backup restoration procedure.
