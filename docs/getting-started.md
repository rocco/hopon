# Getting started with Hopon

Start with [the local demo](#1-run-the-local-demo) to see signup, confirmation and unsubscribe without sending real email. To put the form on a website, continue with [production setup](#3-prepare-one-production-instance). The two setups use separate databases. Demo addresses stay on your computer.

| | Local demo | Live website |
|---|---|---|
| Form | Built-in demo page | One JavaScript file on your website |
| API | Docker on your computer | Docker behind HTTPS on your server |
| Email | Mailpit captures messages locally | Your SMTP provider delivers them |
| Turnstile | Public test keys | A key pair for your website |
| SQLite | Created automatically in a Docker volume | One persistent volume per client |

Hopon sends confirmation emails. You use a separate newsletter sender for campaigns. It must support a different unsubscribe link for each recipient and honor removals from your list.

## 1. Run the local demo

Use a terminal on macOS or Linux, or a Linux shell with Docker access on Windows. Install Git and Docker with the Compose plugin. Start Docker Desktop or the Docker engine. You need internet access for the initial builds and Cloudflare's test challenge. Docker builds the Rust API and JavaScript widget for you.

```sh
git --version
docker info
docker compose version
```

If Docker cannot connect, start its engine before continuing. Use a Compose version that supports `up --wait`. For a new checkout, run

```sh
git clone https://github.com/rocco/hopon.git
cd hopon
```

If you already have the source, open its root folder instead. You should see `compose.yml`, `widget/` and `templates/`. A deployment archive alone lacks the demo. Run the remaining local commands from this folder.

```sh
cp -n .env.example .env
docker compose --profile demo up -d --build --wait
docker compose --profile demo ps
```

The copy preserves any existing file. Use a fresh development checkout if you're unsure what an existing configuration does. Keep production secrets out of the demo. The first build can take several minutes.

Check that the three services are running. Open [API readiness](http://localhost:8080/health/ready) and look for `{"status":"ready"}`. Open [the signup form](http://localhost:5173) and [Mailpit](http://localhost:8025) in two tabs. Mailpit also uses port 1025 for SMTP.

## 2. Follow one subscriber through the system

1. Submit `reader@example.com` on the demo page. A message should appear in Mailpit after a few seconds. The local stack always delivers there, even if you type your own email address.
2. Open the email link in the same computer's browser. Leave the page open without pressing **Confirm**. Run the following command and check that `pending_subscribers` is 1 on a fresh database.

   ```sh
   docker compose exec -T api hopon status --json
   ```

3. Press **Confirm** and run the command again. The address now counts toward `subscribed`. Only confirmed, active subscribers appear in exports.
4. Create a private export on your computer.

   ```sh
   ./scripts/export-subscribers.sh exports/demo.csv
   ```

5. Open `exports/demo.csv` locally in a text editor. Copy the test row's `unsubscribe_url` into your browser and press **Unsubscribe**. Run the status command again. The address should now count toward `unsubscribed`. Repeat the export to verify the row is gone. A new signup requires a new confirmation.

To inspect a record or save a verified snapshot while the API is running, use

```sh
docker compose exec -T api hopon inspect-subscriber --email reader@example.com
./scripts/backup-local.sh
```

The snapshot lands in `build/backups/`. See [subscriber access](subscribers.md) for read-only SQL queries. Treat exports and backups as private. Keep them out of the website's public directories.

**Optional:** To reuse the JavaScript built by the running demo without installing Node, copy it out now.

```sh
mkdir -p build
docker compose --profile demo cp demo:/app/dist/newsletter-widget.js build/newsletter-widget.js
```

Stop the demo when finished. The named volume retains your data. Adding `--volumes` would delete it.

```sh
docker compose --profile demo down
```

Run the startup command again to resume. If you only wanted to try Hopon, you're done.

## 3. Prepare one production instance

The rest of this guide assumes a Linux server with Docker Compose, administrative access, a website you can edit, and a reverse proxy on the same server as Hopon. Commands use a source checkout and a local image build. For a release archive or a second client, see [deployment](deployment.md#install).

Replace the example names consistently. The form and API can use different hosts.

| Example | What you need |
|---|---|
| `https://www.example.com` | The existing website where visitors enter an address |
| `https://newsletter.example.com` | A DNS record pointing to the API server and a valid TLS certificate for this name |
| `client-a` | A permanent, unique Compose project name that identifies this client's data volume |
| `8081` | A free loopback port for the reverse proxy to reach the API |
| `newsletter@example.com` | An authorized sender address with working SMTP access |

Before starting, [create a Turnstile widget](website.md#get-a-turnstile-site-key) for the **website** hostname and obtain your SMTP host, port, security mode and credentials. For AWS, follow [Amazon SES setup](amazon-ses.md), including sender verification and sandbox checks. Allow outbound HTTPS and SMTP from the server.

On the server, clone the project as in step 1 or enter an existing source checkout. Build the API and create the host directories. The following copy commands are for a **new** client. They preserve existing files.

```sh
sudo docker build -t hopon:local .
sudo install -d -m 0750 /etc/hopon /etc/hopon/client-a
sudo install -d -m 0755 /etc/hopon/client-a/templates
sudo cp -n templates/*.html templates/*.txt /etc/hopon/client-a/templates/
sudo cp -n deploy/client.env.example /etc/hopon/client-a.env
sudo chown root:10001 /etc/hopon/client-a.env
sudo chmod 0640 /etc/hopon/client-a.env
sudoedit /etc/hopon/client-a.env
```

The example file supplies the full configuration. Edit it privately on the server. Keep the container listener, database path and template paths from the example. Ensure the container user (UID/GID 10001) can read the template files. Set or replace these values in the existing file.

```dotenv
APP_ENV=production
HOPON_IMAGE=hopon:local
HOPON_PORT=8081
HOPON_ENV_FILE=/etc/hopon/client-a.env
HOPON_TEMPLATES_DIR=/etc/hopon/client-a/templates
SITE_NAME="Example newsletter"
PUBLIC_BASE_URL=https://newsletter.example.com
WEBSITE_URL=https://www.example.com
ALLOWED_ORIGINS=https://www.example.com
TURNSTILE_HOSTNAMES=www.example.com
```

- Set `TURNSTILE_SITE_KEY` and `TURNSTILE_SECRET_KEY` to the matching production pair. The browser receives only the public site key.
- Set `SMTP_HOST`, `SMTP_PORT`, `SMTP_SECURITY`, `SMTP_USERNAME` and `SMTP_PASSWORD` for the relay. Use the provider's TLS settings, for example `587` with `starttls`.
- Set `EMAIL_FROM`, `EMAIL_REPLY_TO`, `CONFIRMATION_SUBJECT` and `CONSENT_VERSION`. Replace all sample domains and placeholders. Update the consent version when the wording changes.

`PUBLIC_BASE_URL` determines where email links point. `ALLOWED_ORIGINS` must match the browser's website origin exactly, including scheme and any nonstandard port, without a trailing slash. `TURNSTILE_HOSTNAMES` contains hostnames only.

## 4. Start the API and connect HTTPS

Define this shell function from the project root on the server. It selects the same instance for every command. Define it again if you open a new shell.

```sh
hopon_client_a() {
  sudo docker compose --env-file /etc/hopon/client-a.env \
    -f compose.production.yml -p client-a "$@"
}
hopon_client_a run --rm --no-deps api --env-file /etc/hopon/instance.env check-config
```

The first file path is on the host. The second is where Docker mounts that file inside the container. If validation fails, fix the reported setting or template and repeat it. Validation checks local configuration only. Once it passes, run

```sh
hopon_client_a up -d --wait
curl -fsS http://127.0.0.1:8081/health/ready
```

The API creates its SQLite database on first start. Keep the project name stable across upgrades. Never start a second API against the same volume.

1. Point the API hostname's DNS to your server. Provision a certificate using your proxy's normal TLS process. Allow public HTTPS on port 443. Keep port 8081 on loopback.
2. Forward the entire API hostname, including confirmation and unsubscribe pages, to `http://127.0.0.1:8081`. For nginx, adapt [the supplied configuration](../deploy/nginx.conf.example) with your domain and certificate paths. Install it in the nginx HTTP context, test with `sudo nginx -t` and reload with `sudo systemctl reload nginx` on systemd hosts.
3. Follow [proxy and client IP setup](deployment.md#ports-https-and-client-ips) to configure `TRUSTED_PROXY_IPS` safely. Keep query strings out of logs because links contain private tokens.
4. After editing settings or templates, validate and recreate the API. Test the **public** URL from outside the server, substituting your domain.

```sh
hopon_client_a run --rm --no-deps api --env-file /etc/hopon/instance.env check-config
hopon_client_a up -d --force-recreate --wait api
curl -fsS https://newsletter.example.com/health/ready
```

Expect the same ready response as on loopback. The production stack has no Mailpit or demo page.

## 5. Publish the form and test delivery

Use the `newsletter-widget.js` file from step 2, the widget release archive, or [build it with npm](website.md#install-the-widget). Upload just that file to your website at `/assets/newsletter-widget.js`. Add the following to the page, replacing the API URL, consent text and privacy link.

```html
<div data-newsletter-signup
     data-api-url="https://newsletter.example.com"
     data-privacy-url="/privacy"
     data-consent-text="Receive our monthly newsletter. You can unsubscribe at any time.">
</div>
<script defer src="/assets/newsletter-widget.js"></script>
```

For a multilingual website, remove the English `data-consent-text` above. Set `lang` on the page or form. English and German are bundled. To add French, for example, copy [this translation file](translations.example.json) to your website and use the following form with the same script.

```html
<div data-newsletter-signup lang="fr-CH"
     data-api-url="https://newsletter.example.com"
     data-translations="/assets/translations.example.json"
     data-privacy-url="/confidentialite"></div>
```

See [localization](localization.md) for other languages, inline JSON, fallback rules and translating the email and link pages separately.

Visit the page over HTTPS. Submit an address you control, check your actual inbox and confirm. On the server, verify the subscriber count and export the list into a private directory outside the web root.

```sh
hopon_client_a exec -T api hopon --env-file /etc/hopon/instance.env status --json
./scripts/export-subscribers.sh --sudo "$HOME/hopon-private/client-a.csv" client-a /etc/hopon/client-a.env
```

Test your own unsubscribe link as in step 2. Verify a fresh export excludes that address. Before accepting signups, [schedule and verify backups](operations.md) and make sure your sender inserts each recipient's own `unsubscribe_url`. Refresh the list before every send. A previously imported CSV cannot remove people who unsubscribe later.

## Troubleshooting

| Symptom | First check |
|---|---|
| Demo port busy | Stop any existing widget dev server or set `DEMO_PORT=5174` and change the port in `WEBSITE_URL` and `ALLOWED_ORIGINS`. Recreate the demo and API. |
| No form | Check that the JavaScript file loads successfully and `/v1/widget-config` returns the public key. Check [website CSP settings](website.md#install-the-widget). |
| CORS error | Compare the browser's exact origin with `ALLOWED_ORIGINS`. For example, an IDE preview at `http://localhost:63342` needs its own entry. Recreate the API after editing. |
| No confirmation email | Check Mailpit locally or your SMTP provider in production. Use [private diagnostics](operations.md#private-diagnostics) to check delivery attempts and resend limits. Active subscribers get no duplicate confirmation. |
| Expired link | The default lifetime is 24 hours. Submit the address again after the resend cooldown (five minutes by default) and use the newest email. |
| Production permission error | Check both host paths exist, the env file is readable by group 10001 and the mounted template directory is traversable by the container user. |
| Empty database after an update | Verify the Compose project name and volume before accepting new signups. Avoid deleting volumes or importing data until you identify the original database. |
