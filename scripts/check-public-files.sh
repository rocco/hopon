#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
for path in .env .env.local client.env deploy/client-a.env deploy/client-a.env.bak widget/.env.production .aws/credentials exports/list.csv data/hopon.sqlite build/backups/manual.sqlite; do
  git check-ignore -q --no-index -- "$path" || { echo "Missing ignore rule for $path" >&2; exit 1; }
done
for path in .env.example deploy/client.env.example deploy/backup.env.example; do
  test -f "$path"
  if git check-ignore -q --no-index -- "$path"; then
    echo "Required example is ignored: $path" >&2
    exit 1
  fi
done
# An ignore rule cannot protect a file already added to the index.
while IFS= read -r -d '' path; do
  case "$path" in
    .env.example|deploy/client.env.example|deploy/backup.env.example) continue ;;
    .env|*.env|*.env.*|*.sqlite*|*.db|*.db-*|*.csv|*.pem|*.key|.aws/*|*/.aws/*)
      echo "Private file in Git index: $path" >&2
      exit 1 ;;
  esac
done < <(git ls-files -z)
