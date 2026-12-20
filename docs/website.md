# Embed Hopon on an existing website

Use one API instance per client. In this example the form lives at `https://www.example.com` and the API at `https://newsletter.example.com`.

If you still need to install the API, start with [the full setup guide](getting-started.md).

## Get a Turnstile site key

The local Docker demo includes public test keys. For production, create a separate Turnstile widget for each client.

1. Sign in to the [Cloudflare dashboard](https://dash.cloudflare.com/), open **Turnstile** and select **Add widget**.
2. Give it a recognizable name such as `Example newsletter`. Choose the region for your visitors. Cloudflare fixes the region when you create the widget.
3. Under **Hostname management**, enter the hostname where visitors see the form, such as `www.example.com`. Omit the protocol, port and path. The API hostname alone won't work if the form is on a different host.
4. Choose **Managed** for a standard signup form, leave pre-clearance off and select **Create**.
5. In the private instance file on your server, set `TURNSTILE_SITE_KEY` to the public site key and `TURNSTILE_SECRET_KEY` to the matching secret. Keep the secret out of HTML, Git and chat. Hopon already handles the browser widget and server verification.

If you already have a widget, select it in Turnstile to review its settings. See [Cloudflare's dashboard guide](https://developers.cloudflare.com/turnstile/get-started/widget-management/dashboard/).

## Configure the API

Follow [deployment](deployment.md) and set these values in the private instance environment file. Use the exact website origin, including a nonstandard port if necessary. Hostnames have no protocol or path.

```dotenv
PUBLIC_BASE_URL=https://newsletter.example.com
WEBSITE_URL=https://www.example.com
ALLOWED_ORIGINS=https://www.example.com
TURNSTILE_HOSTNAMES=www.example.com
TURNSTILE_SITE_KEY=replace-with-real-public-key
TURNSTILE_SECRET_KEY=replace-with-real-secret
CONSENT_VERSION=2026-12
```

Register the website hostname in the Cloudflare Turnstile dashboard. If both apex and www serve the form, add both to Cloudflare and use comma-separated lists for origins and hostnames. Update the consent version when the signup wording changes. Validate with `check-config` and recreate the API after changing environment settings.

## Install the widget

Download and extract the widget archive from your release, or build it in a source checkout with Node 22 and npm.

```sh
npm --prefix widget ci
npm --prefix widget run build
```

Serve `widget/dist/newsletter-widget.js` as JavaScript from your website at `/assets/newsletter-widget.js`. Add the following where you want the form. Load the script once per page.

```html
<div data-newsletter-signup
     data-api-url="https://newsletter.example.com"
     data-privacy-url="/privacy"
     data-consent-text="Receive our monthly newsletter. You can unsubscribe at any time.">
</div>
<script defer src="/assets/newsletter-widget.js"></script>
```

The API URL is an origin without a path. The privacy link and consent wording are optional. All containers present at initialization are mounted. The widget fetches only the public site key from `GET /v1/widget-config`. Existing embeds may use `data-turnstile-site-key` to supply the public key directly. Never put the secret key or an environment file in a website asset.

For a strict content security policy, permit the script source, the API in `connect-src`, and `https://challenges.cloudflare.com` in `script-src` and `frame-src`. The embed script's nonce is propagated to the inserted style and Turnstile script. Allow that nonce in the corresponding directives.

## Verify the complete flow

1. Check that the config request returns 200 with the public key. A CORS error usually means a missing exact origin. A rejected challenge can indicate a key pair or hostname mismatch.
2. Submit a test address you control. A 202 deliberately hides whether the address already exists. Inspect the private CLI for delivery status.
3. Open the confirmation email. The address remains pending until you press Confirm. Verify it now appears in the [subscriber export](subscribers.md).
4. Use the exported unsubscribe URL for that test address and press Unsubscribe. Verify the next export excludes it. A fresh signup requires confirmation again.

Hopon sends confirmation email. Your newsletter sender must insert each recipient's own unsubscribe URL and honor changes since the last export. There is no automatic synchronization or RFC 8058 one-click endpoint.
