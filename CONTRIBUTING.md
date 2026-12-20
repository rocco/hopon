# Contributing to Hopon

Fork the repository, create a short-lived branch, and open a pull request against `main`.
Explain the problem and resulting behaviour, and include relevant validation. Small, focused changes are easiest to review.

Install Rust using `rustup`; `rust-toolchain.toml` selects the project toolchain. Install Node 22 and run `npm --prefix widget ci`.
See [README.md](README.md) for the demo and Mailpit setup. No production credentials or internet services are needed to run the tests once dependencies and the browser are installed.

```sh
make check
docker compose up -d mailpit
cd widget
npx --no-install playwright install chromium
cd ..
make browser
```

Rust tests use temporary, migrated SQLite databases. Unit/API tests mock verification and email;
provider-adapter and executable smoke tests use loopback HTTP. Browser tests use the real API container,
SQLite, and SMTP into Mailpit, with a local mock for Cloudflare. Docker runs as the image's default non-root user.
For a remote Playwright server matching the installed Playwright version, set `HOPON_BROWSER_WS_ENDPOINT`.
The test runner forwards loopback requests so the same local API and demo URLs continue to work.

Add tests for new lifecycle behaviour or meaningful bugs. Preserve single-instance configuration and keep deployments independent.
Commit updated `Cargo.lock` and `widget/package-lock.json` when changing dependencies. Keep backend and widget package versions aligned.

Use `cargo fmt`; Clippy warnings fail CI. CI checks the complete PR merge result, including documentation-only changes.
Community PRs need maintainer review. First-time contributors may need a maintainer to approve the workflow run first.
Merges are squashed. Do not commit `.env` files, subscriber data, confirmation links, exports, or credentials.

For vulnerabilities, follow [SECURITY.md](SECURITY.md) instead of opening a public issue.
