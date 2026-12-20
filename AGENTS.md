# Helping an operator set up Hopon

Hopon collects double opt-in subscriptions for one website or client per instance. Each instance owns a SQLite volume, templates and private configuration. Campaign delivery is external. Work from the project root and distinguish a source checkout from a release bundle, which lacks the development stack.

## Mandatory rule for every AI agent

Never read private environment files, even to validate, compare, redact or troubleshoot them. This applies to all agents, subagents, plugins and tools, in every directory and outside the checkout. Treat `.env`, `.env.*`, `*.env`, `*.env.*`, their backups, aliases, symlinks and mounted copies as private. Only the three public templates from a clean repository snapshot are permitted as fixtures (`.env.example`, `deploy/client.env.example`, `deploy/backup.env.example`). Never assume another example file is safe.

- Do not open, source, search, index, diff, copy, hash, parse, modify or upload private files. Do not request their contents, even redacted. Path-only ignore checks are allowed.
- Do not obtain their values indirectly through environment dumps, process inspection, container mounts, Compose interpolation, logs, debugging, shell expansion or another agent. Avoid broad filesystem searches. Restrict content searches to known public source files.
- Run tests and automation in an isolated, clean checkout with synthetic settings, no inherited secrets and no access to the operator's Docker daemon or private mounts. Compose, Vite and other tools can load env files automatically. Do not run them in an operator checkout containing private configuration.
- The operator performs all steps below that involve private files or real services. Provide commands with placeholders and ask for a pass/fail result only. If access is necessary, stop that step and continue with public fixtures. If a secret is exposed accidentally, do not repeat it. Tell the operator which credential may need rotation.

## Before changing anything

- Establish whether the operator wants a local demo, a new production deployment or maintenance of an existing instance. Check prerequisites without loading local configuration. Ask the operator for the project name and port if needed. Preserve the existing Compose project name and volume on upgrades.
- Ask for missing non-secret details such as website origins, API hostname, sender identity, SES region and paths to private configuration. Have the operator enter credentials locally. Never print environment files, resolved Compose configuration, subscriber rows, links, tokens or SMTP credentials in chat, logs or issues.
- Keep real configuration outside Git. Never overwrite an existing env file or use real credentials in tests. Get explicit approval for sending real mail, changing AWS or DNS, publishing, restoring, deleting data or removing volumes.

## Local demo from source

1. Have the operator follow the README quickstart privately. For agent-run checks, use only an isolated disposable sandbox populated from public fixtures. The demo uses public Turnstile test keys and Mailpit. See [README](README.md) for port conflicts.
2. Run `docker compose --profile demo up -d --build --wait` and check `docker compose --profile demo ps`. Verify `curl -fsS http://localhost:8080/health/ready` and the demo at http://localhost:5173.
3. Submit a synthetic address, open http://localhost:8025 and follow the link. Check that opening it alone leaves the signup pending. Press Confirm and check `docker compose exec -T api hopon status --json`.
4. Follow [subscriber access](docs/subscribers.md) to test export and unsubscribe with synthetic data. Verify the address disappears from a fresh export. Stop only a demo you started with `docker compose --profile demo down` when requested.

## Production guidance for the human operator

1. Follow [deployment](docs/deployment.md). Choose a unique project name and loopback port per client. Copy `deploy/client.env.example` to a private host path, set its absolute HOPON_ENV_FILE and template directory, and choose a built image or published release. Check read permissions for UID/GID 10001. Keep SQLite under /data.
2. Configure HTTPS, trusted proxy addresses, exact allowed website origins, Turnstile hostnames, distinct public and secret keys, consent version and authenticated SMTP. For [Amazon SES](docs/amazon-ses.md), verify the region, sending status, identity and sandbox limits. Do not infer delivery from configuration validation.
3. Before upgrades, create and verify a backup using [operations](docs/operations.md). The local backup script targets development. Use the production Compose commands in [deployment](docs/deployment.md) for the correct instance, including both host and container env paths. Validate with check-config before starting. Recreate the API after env or template changes.
4. Follow [website integration](docs/website.md). Check readiness, CORS from the actual website, the public widget configuration and an authorized end-to-end signup. Verify confirmation, unsubscribe and fresh exports. Ensure the campaign tool inserts each recipient's own unsubscribe URL and honors subsequent removals.
5. Report what was verified, remaining external steps, and how to stop or update the chosen instance without losing data.

## Development checks

In the isolated sandbox described above, use `npm --prefix widget ci`, `make check` and the browser test procedure in [README](README.md). Run `bash scripts/check-public-files.sh` before publication. Keep the README diagram synchronized with [the Mermaid source](docs/signup.mmd). Never use production data in fixtures.
