# Deploying independent client containers

Run one Compose project per client, using the same API image but separate configuration files, template directories, networks, and SQLite volumes.
The API runs inside Docker; the TypeScript widget remains a static browser asset.
The initial GitHub release image targets Linux amd64. Build locally on another architecture, or extend CI's platform matrix when needed.

For a first deployment from source, follow the [step-by-step server setup](getting-started.md#3-prepare-one-production-instance). This reference covers alternative image sources, client isolation, configuration and updates.

## Install

1. Install Docker Engine and the Compose plugin on the server.
2. From a source checkout, run `docker build -t hopon:local .` and set `HOPON_IMAGE=hopon:local` in step 3. For a published release, verify and extract the deployment package and use its image tag.
3. Copy deploy/client.env.example to /etc/hopon/client-a.env and replace domains, SMTP credentials, Turnstile keys, and Compose settings.
4. Copy the provided templates to /etc/hopon/client-a/templates and set HOPON_TEMPLATES_DIR to that host path.
5. Make the configuration readable by the container's numeric group 10001, for example root:10001 with mode 0640. Template files must also be readable by UID/GID 10001; parent host directories should restrict access appropriately.
6. Run configuration validation, then start the instance:

```sh
docker compose --env-file /etc/hopon/client-a.env -f compose.production.yml -p client-a run --rm --no-deps api --env-file /etc/hopon/instance.env check-config
docker compose --env-file /etc/hopon/client-a.env -f compose.production.yml -p client-a up -d --wait
```

For client B, create another environment file/template directory, set another HOPON_PORT, and use -p client-b.
Compose project names isolate the named data volumes and networks. Do not reuse a project name between clients.
HOPON_ENV_FILE is the absolute host path of the instance's environment file. Compose mounts it read-only at /etc/hopon/instance.env.
It is read by Rust rather than injected wholesale into Docker's environment. Avoid logging or publishing Compose's resolved configuration, which may expose settings.

The example HOPON_IMAGE uses ghcr.io/rocco/hopon:0.1.0; use an existing release tag or immutable image digest.
After the first GHCR publication, the maintainer must make the package public for anonymous pulls, or operators must log in with package-read access.
For an offline install, load the released hopon-image.tar.gz with docker load and set HOPON_IMAGE=hopon:ci.
For a local build, run docker build -t hopon:local . and configure that image name.

The image runs as UID/GID 10001. Its root filesystem is read-only in Compose, capabilities are dropped, and SQLite writes only to /data.
Fresh Docker named volumes inherit the image's /data ownership. If using a host bind mount instead, provision that directory for UID/GID 10001.
Do not run multiple API containers against the same database. Restarting or replacing the container preserves the named volume.
Removing a Compose project's volumes deletes its subscriber data; do not use down --volumes for routine updates.

## Ports, HTTPS, and client IPs

The container listens on 0.0.0.0:8080 internally. Compose publishes it only on host loopback, at HOPON_PORT (8081 for the first production example).
Keep the internal port at 8080 so the image's health check remains valid.
Use an HTTPS reverse proxy from deploy/nginx.conf.example. The proxy forwards to the host loopback port.
Configure your SMTP sender's SPF, DKIM, and DMARC with the relay provider.

Docker can translate the host proxy's source address into the bridge gateway address. Set TRUSTED_PROXY_IPS to the actual direct peer IP presented to Hopon,
rather than assuming it is 127.0.0.1. For a normal bridge deployment, inspect the container's network gateway:

```sh
docker inspect --format '{{range .NetworkSettings.Networks}}{{.Gateway}} {{end}}' CONTAINER_ID
```

Verify your host's networking behaviour before trusting the address. If the proxy is another container, use its known direct IP instead.
Update the trust setting if the network is recreated with a different gateway.
Until configured, forwarded headers are ignored and POST limits apply to the apparent peer, which can aggregate visitors behind the proxy.

The proxy must overwrite CLIENT_IP_HEADER with one client IP rather than append a chain. Untrusted headers and comma-separated chains are ignored.
Do not trust an address from which arbitrary clients can reach the API.
If Cloudflare proxies the website, configure the reverse proxy's real-IP handling before forwarding its resulting client IP.

Set exact website origins in ALLOWED_ORIGINS and the page hostnames in TURNSTILE_HOSTNAMES and Cloudflare's widget configuration.
Allow outbound HTTPS to Cloudflare and TLS connections to the SMTP relay.
Follow the [website guide](website.md) to install the widget. It retrieves the public site key from the API. For Amazon mail delivery see [SES setup](amazon-ses.md).
No Node runtime is needed in production.

The supplied nginx access format uses $uri rather than a full query string. Review upstream load-balancer, error, analytics, and CDN logs too;
confirmation/unsubscribe URLs contain bearer tokens. Hopon logs route names, status, and timing without request bodies or token-bearing URLs.
Keep RUST_LOG=hopon=info; broad HTTP-library debug logging may expose URLs or headers.

## Configuration and templates

There is one environment file per client. The same file contains both application settings and the few HOPON_* values Compose uses.
Use single quotes for literal credentials containing dollar signs so both dotenv readers preserve their contents.
All application paths refer to paths inside the container. Relative paths resolve against the mounted configuration file's directory.

The image includes email templates at /app/templates/confirmation.html and /app/templates/confirmation.txt,
and six browser page templates in /app/templates.
To use them unchanged, point the email configuration at those files and PAGE_TEMPLATE_DIR at /app/templates.
To customise them, use the read-only template directory mounted at /etc/hopon/templates, or add another read-only mount and configure its container paths.
HOPON_TEMPLATES_DIR selects the host directory to mount; CONFIRMATION_TEMPLATE_HTML/TEXT select the files inside the container.
PAGE_TEMPLATE_DIR selects the directory containing page.html, confirm.html, unsubscribe.html, confirmed.html,
unsubscribed.html, and invalid-link.html. Copy all six files into a custom directory.

Set `CONSENT_VERSION` to identify the wording shown at signup. A missing or blank version prevents startup. If upgrading an instance that relied on the old default, set `CONSENT_VERSION=1` to preserve the previous value for unchanged wording.

Set `CONFIRMATION_SUBJECT` in the instance environment file. Startup and `check-config` reject a missing, blank or multiline subject.
Email template variables are site_name, website_url, confirmation_url, and expires_in_hours.
Both email templates must render the link.
Page variables are site_name, website_url, and token, plus already_confirmed for confirmed.html,
already_unsubscribed for unsubscribed.html, and malformed/expired for invalid-link.html.
The shared page.html defines the layout; the other pages extend it with heading and content blocks.
Preserve each form's POST action and hidden token field. Page templates are loaded once and all page states are rendered for startup validation.
Missing files, invalid templates, or undefined variables fail startup and check-config.
HTML variables are escaped automatically; do not apply safe to untrusted data. Templates are trusted operator input.

Environment variables override the mounted file. Compose explicitly sets the container listener address.
After changing configuration or templates, rerun `check-config` from the installation steps. If validation passes, recreate the API container. A restart can retain the old environment or mounts, and a plain `up` can miss changes to mounted files.

```sh
docker compose --env-file /etc/hopon/client-a.env -f compose.production.yml -p client-a \
  up -d --force-recreate --wait api
```

Already-queued emails keep their rendered content and original links.

## Delivery and retention

Signups and queued emails commit atomically. One in-process worker retries delivery with exponential backoff, bounded attempts, and token expiry.
Transient failures survive restarts. SMTP acceptance followed by a crash before the database update may cause duplicate delivery of the same link.
Queued HTML/text includes the confirmation URL, although the verification table stores only token hashes.
Protect the database, volume, and backups accordingly.

After sending, cancellation, expiry, or exhausted retries, the outbox's recipient and message bodies are cleared.
Expired confirmation tokens and abandoned pending signups are periodically removed.
Subscribed/unsubscribed records remain until the operator deletes them with the private delete-subscriber CLI.
SQLite deletion does not guarantee physical erasure from free pages, WAL, backups, or provider-side mail storage.

Monitor docker compose logs, container health, disk capacity, and Confirmation email exhausted retries events.
Health checks cover database readiness; they do not prove SMTP or Cloudflare is reachable.
After delivery exhaustion, the visitor can request another confirmation once the cooldown and quotas allow it.

## Backups and restoration

For the local development setup, run this from the project directory with the API running:

```sh
./scripts/backup-local.sh
```

It creates, verifies, and copies a snapshot to your machine as
`build/backups/manual-YYYY-MM-DDTHH-MM-SSZ.sqlite`, using a UTC timestamp and the local `.env`.
See [manual local backups](operations.md#manual-local-backups) for details.

For a production instance, the image includes a SQLite-aware backup command.
The following example assumes you created `/etc/hopon/client-a.env` on the deployment host;
replace it with your instance configuration path. Use the running instance's existing version before upgrading:

```sh
docker compose --env-file /etc/hopon/client-a.env -f compose.production.yml -p client-a \
  exec -T api hopon --env-file /etc/hopon/instance.env backup /data/backups/before-update.sqlite
```

This uses VACUUM INTO to create a consistent live snapshot, with private file permissions.
The destination must not already exist. Copy the snapshot off the container with docker compose cp,
encrypt it, transfer it off-server, and apply a deliberate retention policy. The same named volume is not an off-server backup.
Back up configuration and templates separately, keeping their credentials private.
Do not copy only the active database file while WAL mode is in use.

Test restoration into a separate stopped instance with a new volume: place the snapshot at its configured database path,
set ownership to UID/GID 10001 and mode 0600, then start the container and verify health, subscriber state, and unsubscribe behaviour.
The automated integration suite also checks that a live backup can be opened as an independent, migrated database.

## Updates

See [operations.md](operations.md) for scheduled verified backups, private diagnostics, explicit subscriber deletion,
and the token-lifecycle migration's rollback constraints.

Back up first and review database migrations, then pull the chosen image and run Compose up -d.
Startup applies migrations before serving. The migrate command can apply them separately.
Do not edit applied migrations. Prefer additive changes compatible with the preceding release.

An image rollback is safe only when the old code supports the migrated schema.
Restoring a database backup can lose later signups and unsubscribe events; reconcile suppression changes before sending from restored data.
Use fresh recipient exports and ensure the sending system honours subsequent unsubscribe/suppression changes.
An old CSV alone cannot provide that guarantee.
