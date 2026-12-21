# GitHub maintenance

## Checks and builds

`ci.yml` runs on PRs targeting `main`, pushes to `main`, manual dispatch, and merge-group events.
There are no path filters or secret dependencies. PRs use GitHub-hosted ephemeral runners and read-only repository access.
Rust formatting, Clippy, tests, and the multi-stage Docker build run alongside widget checks/building.
The browser job loads the resulting API image and built widget, then tests those exact artifacts with Mailpit and a local verification mock.
The image runs with its default non-root user, read-only root filesystem, and a temporary writable SQLite mount.
The final `CI gate` runs with `always()` and requires all jobs to succeed, including jobs which could otherwise be skipped after a dependency failure.

`security.yml` checks Cargo and npm advisories weekly and manually. These recurring checks can catch advisories published without a source change.
Dependabot opens weekly update PRs for Rust, npm, Actions, and the development mail container.
Actions are pinned to full commit hashes.

## Rust build caches

Only pushes to `main` populate shared caches. PRs, merge groups and release runs can restore available entries. A cold build or an evicted cache still runs every check.

- The Rust job restores Cargo downloads and compiled dependencies with `Swatinem/rust-cache`. The cache key accounts for the Rust toolchain and dependency inputs. Workspace code is rebuilt.
- Buildx imports the `hopon-api` GitHub Actions cache. The Dockerfile compiles release dependencies before copying the application, migrations and build script. Changing those files rebuilds the app while retaining the dependency layer. Manifest, lockfile, base image and toolchain changes invalidate that layer.
- The runtime image is loaded locally as `hopon:ci` for validation, packaging and browser tests. The release job still publishes the exact tested image. Build caches are disposable and must never contain secrets or subscriber data.

After the first successful push to `main`, look for a restore hit in the Rust cache step and `CACHED` on the Docker dependency step on a subsequent build. Compare step durations in Actions. To force a cold build, remove the relevant entries under Actions → Caches.

## Activate repository protection

Workflow files do not activate GitHub branch protection. After the initial implementation and lockfiles are committed and CI has passed on the current `main`,
review `.github/repository.json` and `.github/rulesets/`, then run with a repository-admin GitHub CLI login:

```sh
bash scripts/configure-github.sh rocco/hopon
```

The script updates settings/rulesets by name, requires a successful `CI gate` on current `main`, enables first-time-contributor workflow approvals,
sets default workflow permissions to read-only, disables Actions approving PRs, and enables private vulnerability reporting.
It does not change repository visibility. GitHub plan limitations may apply for a private repository.

The rulesets separate responsibilities:

- **Main: CI and history:** required PRs, resolved conversations, linear history, no force pushes/deletion, and up-to-date required `CI gate` from GitHub Actions. No bypass actors, including administrators.
- **Main: community review:** one approval from a code owner, stale approvals dismissed. Repository administrators have a PR-only bypass so a sole maintainer can merge their own PR after CI passes.
- **Release tags:** only administrators can create or change `v*` tags. Treat published tags as immutable; the admin bypass exists for release management.

The review exception cannot bypass the independent CI/history ruleset. Remove or narrow it when a second maintainer can approve your PRs.
Use squash merges and delete merged branches. A merge queue is unnecessary initially; CI already supports its event if enabled later.
Approve first-time workflows only after reviewing the submitted code, especially changes to workflow files. Never expose production secrets to PR builds or switch builds to `pull_request_target`.

## Releases

1. Update the version in `Cargo.toml`, `Cargo.lock`, `widget/package.json`, and `widget/package-lock.json` through a PR.
2. Merge it and let CI pass on `main`.
3. Tag that commit, for example `git tag -a v0.1.0 -m 'Release v0.1.0'`, then push that specific tag.
4. The release workflow checks tag syntax, matching versions, committed lockfiles, and ancestry in `main`.
5. It calls the same CI workflow on the exact tagged source, then publishes that tested image to GHCR as `ghcr.io/rocco/hopon:VERSION` and `:sha-COMMIT`.
6. It publishes image/deployment/widget archives and SHA-256 checksums to the GitHub Release. Release write/package permissions exist only in the publication job.

Tags must be pushed by a maintainer (or an appropriately configured GitHub App). A tag pushed by another workflow using its ordinary `GITHUB_TOKEN` generally does not trigger a new workflow.
After the first publication, set the GHCR package visibility to public for anonymous community pulls, or keep it private and grant operators package-read access.
The release workflow does not deploy to client servers. Re-running a completed release will not overwrite an existing GitHub Release; investigate failures before retrying publication.
