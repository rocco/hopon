# Access subscriber data

Run commands from the project directory. These examples target the local Docker Compose API. No public list endpoint or database port is exposed.

## Inspect and export

```sh
docker compose exec -T api hopon status --json
docker compose exec -T api hopon inspect-subscriber --email reader@example.com
./scripts/export-subscribers.sh exports/subscribers.csv
```

The export contains `email`, `confirmed_at` (Unix seconds), `consent_version` and `unsubscribe_url` for currently subscribed addresses. Each export creates new unsubscribe tokens. Keep the file private and use a fresh list for each send. Import addresses as text in spreadsheet software. A previous export cannot automatically reflect later unsubscribes.

For production, select the actual project, Compose file and environment paths. For example, with the [deployment guide](deployment.md) layout, run

```sh
docker compose --env-file /etc/hopon/client-a.env -f compose.production.yml -p client-a \
  exec -T api hopon --env-file /etc/hopon/instance.env status --json
```

Replace `status --json` with `inspect-subscriber --email reader@example.com` to inspect one address. To export from that instance, run

```sh
./scripts/export-subscribers.sh "$HOME/hopon-private/client-a.csv" client-a /etc/hopon/client-a.env
```

If elevated access is required, add `--sudo` before the output path. Only Docker runs under sudo. Choose a private host directory outside the web root. The helper writes a new temporary file with mode 0600 in the destination directory and atomically replaces the CSV on success. A failed export leaves any previous CSV in place. Check the exit status before using the file. Avoid direct redirection into an existing CSV because it can retain permissive access rights.

## Query SQLite directly

The default database lives in the container at `/data/hopon.sqlite` in a persistent named volume. Query a verified snapshot on your computer so you get consistent data including committed WAL changes. With the API running, use the host's SQLite CLI and the filename printed by the backup script.

```sh
./scripts/backup-local.sh
sqlite3 -readonly build/backups/manual-2026-12-01T06-25-30Z.sqlite
```

At the SQLite prompt, run

```sql
.headers on
.mode column
SELECT status, COUNT(*) AS total FROM subscribers GROUP BY status;
SELECT email, status, datetime(requested_at, 'unixepoch') AS requested_utc,
       datetime(confirmed_at, 'unixepoch') AS confirmed_utc,
       datetime(unsubscribed_at, 'unixepoch') AS unsubscribed_utc,
       consent_version
FROM subscribers ORDER BY requested_at DESC LIMIT 25;
.quit
```

Only `status = 'subscribed'` is eligible for mailing. A resubscription can remain `unsubscribed` while waiting for fresh confirmation. Token hashes cannot reconstruct unsubscribe URLs. Use the export command for those. Treat snapshots as sensitive because queued messages can still contain working links. Use the [operator CLI](operations.md) for deletion and keep backups outside your web root.
