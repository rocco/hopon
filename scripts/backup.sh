#!/usr/bin/env bash
set -euo pipefail
umask 077

# This is a trusted, operator-owned Bash configuration, not the application's .env.
if [[ $# != 1 ]]; then
  echo 'Usage: backup.sh /absolute/path/to/backup.env' >&2
  exit 2
fi
source "$1"
: "${COMPOSE_FILE:?Set COMPOSE_FILE}" "${COMPOSE_ENV_FILE:?Set COMPOSE_ENV_FILE}"
: "${COMPOSE_PROJECT:?Set COMPOSE_PROJECT}" "${BACKUP_DIR:?Set BACKUP_DIR}"
RETENTION_DAYS=${RETENTION_DAYS:-14}
CONTAINER_ENV_FILE=${CONTAINER_ENV_FILE:-/etc/hopon/instance.env}
DOCKER_BIN=${DOCKER_BIN:-docker}
SSH_DESTINATION=${SSH_DESTINATION:-}
SSH_DIRECTORY=${SSH_DIRECTORY:-}
SSH_IDENTITY_FILE=${SSH_IDENTITY_FILE:-}
[[ $COMPOSE_PROJECT =~ ^[a-z0-9][a-z0-9_-]*$ ]] || { echo 'Invalid Compose project' >&2; exit 2; }
[[ $RETENTION_DAYS =~ ^[1-9][0-9]{0,4}$ ]] || { echo 'Invalid retention days' >&2; exit 2; }
[[ $BACKUP_DIR == /* && $BACKUP_DIR != / ]] || { echo 'BACKUP_DIR must be a dedicated absolute directory' >&2; exit 2; }
if [[ -n $SSH_DESTINATION ]]; then
  [[ $SSH_DESTINATION =~ ^[a-zA-Z0-9_][a-zA-Z0-9_.@-]*$ ]] || { echo 'Invalid SSH destination' >&2; exit 2; }
  [[ $SSH_DIRECTORY =~ ^/[a-zA-Z0-9_/-]+$ && $SSH_DIRECTORY != / ]] || { echo 'Invalid SSH directory' >&2; exit 2; }
fi
compose=("$DOCKER_BIN" compose --env-file "$COMPOSE_ENV_FILE" -f "$COMPOSE_FILE" -p "$COMPOSE_PROJECT")
mkdir -p "$BACKUP_DIR"
lock="$BACKUP_DIR/.hopon-$COMPOSE_PROJECT.lock"
mkdir "$lock" 2>/dev/null || { echo 'Another backup is running (or a stale lock needs removal)' >&2; exit 1; }
prefix="hopon-$COMPOSE_PROJECT-"
name="$prefix$(date -u +%Y%m%dT%H%M%SZ)-$$.sqlite"
snapshot="/data/backups/.$name.partial"
partial="$BACKUP_DIR/.$name.partial"
manifest="$BACKUP_DIR/.$name.sha256.partial"
cleanup() {
  "${compose[@]}" exec -T api rm -f "$snapshot" >/dev/null 2>&1 || true
  rm -f "$partial" "$manifest"
  rmdir "$lock"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"${compose[@]}" exec -T api hopon --env-file "$CONTAINER_ENV_FILE" backup "$snapshot"
report=$("${compose[@]}" exec -T -e TMPDIR=/data/backups api hopon verify-backup "$snapshot")
printf '%s\n' "$report"
verified_digest=$(printf '%s\n' "$report" | sed -n 's/^  "sha256": "\([0-9a-f]*\)",*$/\1/p')
[[ $verified_digest =~ ^[0-9a-f]{64}$ ]] || { echo 'Missing verification checksum' >&2; exit 1; }
"${compose[@]}" cp "api:$snapshot" "$partial"
chmod 600 "$partial"
if command -v sha256sum >/dev/null; then
  digest=$(sha256sum "$partial")
else
  digest=$(shasum -a 256 "$partial")
fi
digest=${digest%% *}
[[ $digest == "$verified_digest" ]] || { echo 'Copied backup checksum failed' >&2; exit 1; }
printf '%s  %s\n' "$digest" "$name" > "$manifest"
# Rename only complete, verified snapshots. Readers ignore dot-prefixed partials.
mv "$partial" "$BACKUP_DIR/$name"
mv "$manifest" "$BACKUP_DIR/$name.sha256"
if [[ -n $SSH_DESTINATION ]]; then
  ssh_args=(-o BatchMode=yes -o StrictHostKeyChecking=yes -o ConnectTimeout=15)
  if [[ -n $SSH_IDENTITY_FILE ]]; then ssh_args+=(-i "$SSH_IDENTITY_FILE"); fi
  ssh "${ssh_args[@]}" "$SSH_DESTINATION" "mkdir -p -m 700 '$SSH_DIRECTORY'"
  scp "${ssh_args[@]}" "$BACKUP_DIR/$name" "$SSH_DESTINATION:$SSH_DIRECTORY/.$name.partial"
  scp "${ssh_args[@]}" "$BACKUP_DIR/$name.sha256" "$SSH_DESTINATION:$SSH_DIRECTORY/.$name.sha256.partial"
  ssh "${ssh_args[@]}" "$SSH_DESTINATION" sh -s -- "$SSH_DIRECTORY" "$name" "$digest" "$prefix" "$RETENTION_DAYS" <<'REMOTE'
set -eu
cd "$1"
actual=$(sha256sum ".$2.partial")
[ "${actual%% *}" = "$3" ] || { echo 'Remote checksum failed' >&2; exit 1; }
mv ".$2.partial" "$2"
mv ".$2.sha256.partial" "$2.sha256"
find . -maxdepth 1 -type f \( -name "$4*.sqlite" -o -name "$4*.sqlite.sha256" \) -mtime +"$5" -delete
REMOTE
fi
# A failed backup, verification, copy, or upload exits before pruning anything.
find "$BACKUP_DIR" -maxdepth 1 -type f \( -name "$prefix*.sqlite" -o -name "$prefix*.sqlite.sha256" \) -mtime +"$RETENTION_DAYS" -delete
printf 'Backup completed: %s\n' "$BACKUP_DIR/$name"
