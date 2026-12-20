#!/usr/bin/env bash
set -euo pipefail
umask 077

if [[ $# != 0 ]]; then
  echo 'Usage: scripts/backup-local.sh' >&2
  exit 2
fi

project_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
backup_dir="$project_dir/build/backups"
timestamp=$(date -u +%Y-%m-%dT%H-%M-%SZ)
destination="$backup_dir/manual-$timestamp.sqlite"
compose=("${DOCKER_BIN:-docker}" compose --project-directory "$project_dir" -f "$project_dir/compose.yml")

mkdir -p "$backup_dir"
temporary=$(mktemp -d "$backup_dir/.manual-backup.XXXXXXXX")
snapshot="/data/backups/${temporary##*/}.sqlite"
cleanup() {
  "${compose[@]}" exec -T api rm -f "$snapshot" >/dev/null 2>&1 || true
  rm -rf -- "$temporary"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

"${compose[@]}" exec -T api hopon backup "$snapshot"
report=$("${compose[@]}" exec -T -e TMPDIR=/data/backups api hopon verify-backup "$snapshot")
verified_digest=$(printf '%s\n' "$report" | sed -n 's/^  "sha256": "\([0-9a-f]*\)",*$/\1/p')
[[ $verified_digest =~ ^[0-9a-f]{64}$ ]] || { echo 'Missing verification checksum' >&2; exit 1; }

"${compose[@]}" cp "api:$snapshot" "$temporary/snapshot.sqlite"
chmod 600 "$temporary/snapshot.sqlite"
if command -v sha256sum >/dev/null; then
  digest=$(sha256sum "$temporary/snapshot.sqlite")
else
  digest=$(shasum -a 256 "$temporary/snapshot.sqlite")
fi
[[ ${digest%% *} == "$verified_digest" ]] || { echo 'Copied backup checksum failed' >&2; exit 1; }

# Publish the verified file atomically, without overwriting a same-second backup.
if ! ln "$temporary/snapshot.sqlite" "$destination"; then
  echo 'Cannot publish backup; if this timestamp already exists, try again in a second.' >&2
  exit 1
fi
printf 'Backup saved: %s\n' "$destination"
