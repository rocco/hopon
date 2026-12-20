# API

All JSON POST requests use `Content-Type: application/json`. Maximum body size is 8 KiB. Requests time out after 20 seconds.
The API uses no cookies or sessions. Confirmation and unsubscribe use unguessable bearer tokens.

## Widget configuration

`GET /v1/widget-config` returns only `{"turnstileSiteKey":"<public site key>"}`. The browser uses this value to load Turnstile. Keep the verification secret exclusively on the server.

## Signup

`POST /v1/subscriptions`

```json
{"email":"reader@example.com","turnstileToken":"token-from-widget"}
```

The API verifies Turnstile before writing subscriber data. It checks `success`, the configured hostname allowlist, and action `newsletter_signup`.
Email addresses must be ASCII mailboxes, without display names, up to 254 characters. Outer whitespace is trimmed.
Delivery spelling is preserved; duplicate comparison is case-insensitive for the whole address. Dots and `+tags` are never removed.
The documented always-pass dummy secret skips hostname/action metadata checks only in development. Production rejects all known dummy keys.

`202 Accepted` means the request was durably accepted or no further action is needed:

```json
{"message":"If confirmation is needed, you’ll receive an email shortly."}
```

Pending, subscribed, unsubscribed, and resend-limited addresses receive this same response. Already subscribed addresses receive no additional message.
Resubmitting requests a resend after the cooldown. Earlier unexpired links remain valid until a confirmation consumes all links for that subscription.
No automatic retries are made against Siteverify: tokens are single-use and a timeout may have consumed one. The widget resets the challenge for another attempt.

Typical errors:

| Status | Code | Meaning |
| --- | --- | --- |
| 400 | `invalid_request` | Invalid JSON, fields, content type, or body size |
| 400 | `invalid_email` | Unsupported or malformed mailbox |
| 400 | `verification_failed` | Missing, rejected, or invalid verification |
| 403 | `origin_not_allowed` | Browser origin is not allowed |
| 429 | `rate_limited` | IP request limit; includes `Retry-After: 60` |
| 503 | `verification_unavailable` | Verification provider unavailable |
| 503 | `temporarily_unavailable` | Instance-wide email quota reached |
| 500 | `internal_error` | Unexpected storage/rendering failure |

```json
{"error":{"code":"invalid_email","message":"Please enter a valid email address."}}
```

Address-specific limits are deliberately silent. The global quota is a count of queued confirmation messages, across all addresses, in the preceding hour.
IP rate limits are in memory, apply to all POST endpoints, and reset on process restart. Address/global email quotas are persisted in SQLite.

## Confirmation and unsubscribe

- `GET /confirm?token=…` checks the token and displays a form only for valid links. It never subscribes anyone.
- `POST /confirm` accepts URL-encoded `token` from that form and returns an HTML result.
- `POST /v1/subscriptions/confirm` accepts `{"token":"…"}` and returns JSON.
- `GET /unsubscribe?token=…` checks the token and displays a form only for valid links, without changing state.
- `POST /unsubscribe` accepts URL-encoded `token` and returns HTML.
- `POST /v1/subscriptions/unsubscribe` accepts `{"token":"…"}` and returns JSON.

HTML pages load from `PAGE_TEMPLATE_DIR` (default `./templates`, relative to the environment file).
After editing the layout, forms or result messages, [validate and recreate the API container](deployment.md#configuration-and-templates).

Successful JSON actions return `200` and a message. Repeating a completed confirmation or unsubscribe within the
current lifecycle also returns `200`, without changing timestamps or sending email. HTML GETs and POSTs show
“Subscription already confirmed” or “Already unsubscribed” for these links, with no action form.
Expired JSON confirmations return `400 expired_token`; HTML shows “Link expired”. Invalid, wrong-purpose,
unknown, and revoked tokens return `400 invalid_token` in JSON or an HTML invalid-link page.
Revoked links never act on a later subscription, including when lifecycle changes share the same timestamp.
HTML form POSTs accept the browser's `Origin: null` under the pages' `no-referrer` policy; the secret bearer token authorizes the action.
Signup and JSON endpoints retain their origin allowlist checks.
Confirmation expiry is configurable. Unsubscribe tokens do not expire within the current subscription lifecycle; a new confirmation revokes old links.
Unsubscribe revokes all other confirmation and unsubscribe links. Its consumed link remains informational until the next lifecycle.
A fresh signup plus confirmation is required to reactivate an address.

Use the export CLI inside the API container to generate unsubscribe links for current subscribers. Include each recipient's link in newsletters.
There is no public subscriber-list endpoint. This signup service does not implement the separate RFC 8058 one-click unsubscribe protocol or campaign sending.

## Health

`GET /health/live` returns `200 {"status":"ok"}`.
`GET /health/ready` checks the migrated database connection and returns `200 {"status":"ready"}` or `503`.
Readiness does not imply that SMTP or Cloudflare is reachable; monitor delivery-failure logs as well.
