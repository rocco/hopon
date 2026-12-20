#!/usr/bin/env bash
set -euo pipefail
umask 077

# Only elevate Docker if requested. The calling user owns the exported file.
docker_command=(docker)
if [[ ${1:-} == --sudo ]]; then
  docker_command=(sudo docker)
  shift
fi
if [[ $# != 1 && $# != 3 ]]; then
  echo 'Usage: scripts/export-subscribers.sh [--sudo] OUTPUT.csv [PROJECT /absolute/path/to/client.env]' >&2
  exit 2
fi
destination=$1
if [[ $destination != *.csv || -d $destination ]]; then
  echo 'Choose a CSV file in a private directory.' >&2
  exit 2
fi
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
compose=("${docker_command[@]}" compose)
hopon=(hopon)
if [[ $# == 3 ]]; then
  compose+=(--env-file "$3" -f "$root/compose.production.yml" -p "$2")
  hopon+=(--env-file /etc/hopon/instance.env)
else
  compose+=(-f "$root/compose.yml")
fi

# Use a new inode on the same filesystem so replacement is private and atomic.
directory=$(dirname -- "$destination")
mkdir -p -- "$directory"
temporary=$(mktemp "$directory/.hopon-export.XXXXXXXX")
trap 'rm -f -- "$temporary"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"${compose[@]}" exec -T api "${hopon[@]}" export > "$temporary"
if [[ ! -s $temporary ]]; then
  echo 'Export returned no CSV header. Existing file left unchanged.' >&2
  exit 1
fi
mv -f -- "$temporary" "$destination"
