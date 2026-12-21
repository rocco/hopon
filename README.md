# Hopon

A small, self-hosted newsletter signup service: Rust, SQLite, Cloudflare Turnstile, and double opt-in.
Run a separate instance for each client, configured through an environment file. A reusable TypeScript widget builds to one embeddable JavaScript file.

Hopon handles collecting addresses, confirmation emails, confirmation, unsubscribe, and CSV exports. Campaign composition and bulk newsletter sending are outside its scope.

## Getting started

**[Follow the complete setup guide](docs/getting-started.md)** to run a local demo, confirm a signup, export the address and test unsubscribe. Then deploy the API and embed the form on your own website.

- **Trying Hopon locally?** You need Git, Docker with Compose, and internet access. The demo includes a test page, public Turnstile test keys and a local inbox. Docker handles the builds and SQLite setup.
- **Going live?** Start with [production prerequisites](docs/getting-started.md#3-prepare-one-production-instance). You'll need a server, HTTPS, a Turnstile widget and an SMTP provider. The demo always routes mail to Mailpit.
- **Contributing?** See [local development](#local-development) and [the contribution guide](CONTRIBUTING.md).

## Try it with Docker

From a terminal with Docker running, get the source. Skip the first two commands if you're already in the project root.

```sh
git clone https://github.com/rocco/hopon.git
cd hopon
cp -n .env.example .env
docker compose --profile demo up -d --build --wait
```

Open the [demo](http://localhost:5173), submit a test address, then open [Mailpit](http://localhost:8025). Follow the email link and press **Confirm**. Check the result with `docker compose exec -T api hopon status --json`.

Continue with [export and unsubscribe](docs/getting-started.md#2-follow-one-subscriber-through-the-system) or see [troubleshooting](docs/getting-started.md#troubleshooting). Stop the demo with `docker compose --profile demo down`. SQLite persists in the project's named volume.

## Setup guides

- [Localize the signup form in any language](docs/localization.md) with a [sample JSON catalog](docs/translations.example.json)

- [Get a Turnstile site key](docs/website.md#get-a-turnstile-site-key), [website integration](docs/website.md) and [API reference](docs/api.md)
- [Production deployment](docs/deployment.md) and [Amazon SES setup](docs/amazon-ses.md)
- [Subscriber data and exports](docs/subscribers.md) and [operations](docs/operations.md)
- [Agent setup instructions](AGENTS.md) and [changelog](CHANGELOG.md)

## Protect private configuration

[Agent instructions](AGENTS.md) prohibit AI agents from reading private environment files. Run the setup commands yourself on the deployment host. Never paste secrets or resolved Compose output into an assistant.

For enforced isolation, give agents a clean checkout in a separate sandbox with no private files, inherited credentials, host Docker socket, production SSH access or shared mounts. Keep operator configuration on the host outside that sandbox. Git and editor ignore rules alone cannot prevent a process running with your permissions from reading a file.

## Signup and unsubscribe flow

[Mermaid source](docs/signup.mmd)

```mermaid
flowchart TD
    W[Website widget] -->|GET public site key| A[Hopon API]
    W -->|Email and challenge token| A
    A -->|Verify token and hostname| T[Cloudflare Turnstile]
    A -->|Accepted signup| D[(SQLite subscribers, tokens and outbox)]
    D --> M[Mail worker]
    M -->|SMTP| E[Confirmation email]
    E -->|Open link| C[Confirmation page]
    C -->|Press Confirm| S[Active subscription]
    S --> D
    D -->|Active recipients only| X[CSV with individual unsubscribe URLs]
    X --> N[External newsletter sender]
    N -->|Recipient opens link| U[Unsubscribe page]
    U -->|Press Unsubscribe| R[Revoke links and exclude from future exports]
    R --> D
```

## Local development

For live widget editing, stop the Docker demo service with `docker compose --profile demo stop demo`. Use Node 22 and npm alongside the Docker API. Native checks require rustup with the toolchain in `rust-toolchain.toml`.

```sh
docker compose up -d --build --wait
npm --prefix widget ci
npm --prefix widget run dev
```

Rebuild after Rust changes with `docker compose up -d --build api`. The automated browser suite replaces Cloudflare locally and needs no real credentials.

If you serve the form through another development server, add its exact origin to the comma-separated `ALLOWED_ORIGINS` in `.env`.
For example, JetBrains' built-in server uses `http://localhost:63342`. Apply configuration changes with
`docker compose up -d --no-deps --force-recreate api`; the persistent SQLite volume is retained.

## Embed on a website

Follow [website setup](docs/getting-started.md#5-publish-the-form-and-test-delivery) for the complete deployment. To build the file from source with Node 22, run

```sh
npm --prefix widget ci
npm --prefix widget run build
```

Copy `widget/dist/newsletter-widget.js` to the website. Configure each instance in HTML, without rebuilding:

```html
<div
  data-newsletter-signup
  data-api-url="https://newsletter.example.com"
  data-privacy-url="https://example.com/privacy"
  data-consent-text="Receive our newsletter. You can unsubscribe at any time."
></div>
<script defer src="/assets/newsletter-widget.js"></script>
```

Set the page or form language with `lang`. English and German are bundled. For any other language, supply a [JSON translation catalog](docs/localization.md) with `data-translations`. Remove the English consent override above to use the selected translation.

The script includes scoped styling and loads Turnstile once for all containers present at initialization.
It requires no browser framework, separate CSS file, or Node runtime on the website.
Place it after the containers or use `defer`. Dynamically inserted containers after initialization are not mounted automatically.
`data-api-url` must be an HTTPS origin; HTTP loopback is allowed during development. The site's origin must be in the API's CORS allowlist.
For strict host-site CSP, permit the widget's script source, its injected stylesheet,
`https://challenges.cloudflare.com` for Turnstile scripts/frames, and the API origin in `connect-src`.
If your CSP uses nonces, put the nonce on the embed script; the widget propagates it to its stylesheet and Turnstile loader.
The built `widget/dist/demo.html` uses the same classic-script embed. Preview with `npm --prefix widget run preview`.

## Instance configuration and templates

Use the [first installation instructions](docs/getting-started.md#3-prepare-one-production-instance) to create the private client file and template directory. The example below assumes your account can read that file and run Docker. See [deployment](docs/deployment.md) for release images and multiple clients.

```sh
docker compose --env-file /etc/hopon/client-a.env -f compose.production.yml -p client-a run --rm --no-deps api --env-file /etc/hopon/instance.env check-config
docker compose --env-file /etc/hopon/client-a.env -f compose.production.yml -p client-a up -d --wait
```

Process environment variables override the file. Relative paths resolve against the environment file's directory.
Copy the shipped templates and point configuration at your own files:

```dotenv
SITE_NAME="Client A"
PUBLIC_BASE_URL=https://newsletter.client-a.example
DATABASE_PATH=/data/hopon.sqlite
CONFIRMATION_TEMPLATE_HTML=/etc/hopon/templates/confirmation.html
CONFIRMATION_TEMPLATE_TEXT=/etc/hopon/templates/confirmation.txt
PAGE_TEMPLATE_DIR=/etc/hopon/templates
```

Email template variables: `site_name`, `website_url`, `confirmation_url`, and `expires_in_hours`.
Both email templates must include the confirmation URL.

The browser pages also use editable files in [templates](templates): `page.html` provides the shared layout;
`confirm.html` and `unsubscribe.html` provide the forms; `confirmed.html`, `unsubscribed.html`, and `invalid-link.html` provide the results.
`PAGE_TEMPLATE_DIR` defaults to `./templates`, relative to the environment file. Copy all six page files when using a custom directory.
Page variables are `site_name`, `website_url`, and `token`, plus `already_confirmed` in `confirmed.html`,
`already_unsubscribed` in `unsubscribed.html`, and `malformed`/`expired` in `invalid-link.html`.
Keep each form's POST action and hidden `token` field when customising it.
HTML variables are escaped automatically; missing files, invalid templates, and undefined variables in page states fail startup and `check-config`.
After changing configuration or templates, rerun `check-config` above. If it passes, recreate the API container to apply updated settings and mounts. A restart can leave old settings in use. Queued messages keep their original rendered content.

```sh
docker compose --env-file /etc/hopon/client-a.env -f compose.production.yml -p client-a \
  up -d --force-recreate --wait api
```

See [.env.example](.env.example) for all settings and [the deployment guide](docs/deployment.md) for production setup.

## Checks and production builds

```sh
make check
make build
```

`make check` runs rustfmt, Clippy with warnings denied, Cargo tests, TypeScript checking, and widget tests.
It also runs the host backup script tests using Python 3.
`make build` produces the `hopon:local` Docker image, `widget/dist/newsletter-widget.js`, and the built demo.
The multi-stage Docker build compiles an optimized Rust release binary and copies it into a small runtime image.
The image runs as a non-root user and includes its example templates and a readiness health check.
Tagged GitHub releases publish the tested image to GHCR; the initial CI image targets Linux amd64.

For browser tests, keep Mailpit running and install Chromium once:

```sh
cd widget
npx --no-install playwright install chromium
cd ..
make browser
```

These tests start a temporary API container on port 8080, a verification mock on 18081, and a demo server on 15173
(override the latter with `HOPON_TEST_WIDGET_PORT`). Stop your development API first (`docker compose stop api`). Keep Mailpit running.
CI runs the browser suite against packaged release artifacts. See [CONTRIBUTING.md](CONTRIBUTING.md) and [GitHub maintenance](docs/github.md).

## Export current subscribers

```sh
./scripts/export-subscribers.sh "$HOME/hopon-private/client-a.csv" client-a /etc/hopon/client-a.env
```

The [export helper](docs/subscribers.md#inspect-and-export) replaces the destination with a new owner-only file after a successful export. Add `--sudo` before the output path if Docker or the client configuration requires elevated access.

Only confirmed, currently subscribed addresses are exported, along with consent metadata and unique unsubscribe URLs.
Include the corresponding unsubscribe URL in every newsletter. Use fresh recipient data and ensure the sending system honours subsequent unsubscribes;
an old CSV cannot enforce current suppression state. Exports contain personal data and bearer credentials.

API details: [docs/api.md](docs/api.md). Production installation, backups, and instance isolation: [docs/deployment.md](docs/deployment.md).

## Manual local backup

Create a manual backup on your local machine with the running development API:

```sh
./scripts/backup-local.sh
```

It saves a verified snapshot to `build/backups/manual-YYYY-MM-DDTHH-MM-SSZ.sqlite` (UTC),
using the local Compose setup and `.env`. The script works from any working directory.
For example: `build/backups/manual-2026-12-01T06-25-30Z.sqlite`.
Existing backups are never overwritten, and temporary files are cleaned up.
See [manual backup details](docs/operations.md#manual-local-backups).

## Private operations

```sh
docker compose exec -T api hopon status --json
docker compose exec -T api hopon inspect-subscriber --email reader@example.com
# Preview by default; add --execute to delete permanently.
docker compose exec -T api hopon delete-subscriber --email reader@example.com
docker compose exec -T api hopon verify-backup /data/backups/snapshot.sqlite
```

Diagnostics and deletion previews are read-only. Link pages show expired, completed, and invalid states without changing subscriptions.
The host backup script includes verification, retention, optional SSH copying, and an example daily systemd timer.
See [the operations guide](docs/operations.md) for setup, deletion behavior, restore checks, and migration precautions.
