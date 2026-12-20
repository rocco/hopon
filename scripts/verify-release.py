#!/usr/bin/env python3
"""Validate a release tag against the checked-out source. Never interpolate it into a shell."""
import json
import os
import re
import subprocess
import tomllib
from pathlib import Path

tag = os.environ["RELEASE_TAG"]
if not re.fullmatch(r"v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", tag):
    raise SystemExit("Release tags must have the form v1.2.3 or v1.2.3-rc.1")
version = tag[1:]
with Path("Cargo.toml").open("rb") as file:
    cargo_version = tomllib.load(file)["package"]["version"]
widget_version = json.loads(Path("widget/package.json").read_text())["version"]
if version != cargo_version or version != widget_version:
    raise SystemExit("Tag, Cargo.toml, and widget/package.json versions must agree")
for lockfile in ["Cargo.lock", "widget/package-lock.json"]:
    if not Path(lockfile).is_file():
        raise SystemExit(f"Missing committed lockfile: {lockfile}")
subprocess.run(["git", "merge-base", "--is-ancestor", "HEAD", "origin/main"], check=True)
print(f"Validated {tag}: version matches and commit is included in main")
