#!/usr/bin/env bash
set -euo pipefail

# Run from the repository root after building the hopon:ci Docker image.
mkdir -p build
# Archive only files from the release commit, excluding private working-tree files.
git archive --format=tar.gz --prefix=hopon/ -o build/hopon-deployment.tar.gz HEAD \
  README.md LICENSE .env.example compose.production.yml templates deploy docs scripts AGENTS.md CHANGELOG.md
docker save hopon:ci | gzip > build/hopon-image.tar.gz
