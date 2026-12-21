# Changelog

## [Unreleased]

### Added

- Localize signup forms in any language with external or inline JSON catalogs. English and German are bundled. Regional variants and per-form overrides work without rebuilding the widget.

## [0.1.0] - 2026-12-20

### Added

- Embed a signup form with one JavaScript file and configure its API URL at runtime.
- Verify signups with Cloudflare Turnstile and double opt-in. Customize confirmation emails and browser pages for each website.
- Store subscriptions, consent history and queued mail in SQLite. Retry failed deliveries and limit repeat requests.
- Confirm, unsubscribe and resubscribe through explicit actions. Old links cannot change a later subscription.
- Export active subscribers with individual unsubscribe URLs. Use the private CLI to inspect or delete records and verify backups.
- Run a Docker demo with Mailpit or deploy separate production instances behind HTTPS.
- Run automated Rust, widget, browser and dependency checks. Build release archives and a container image from version tags.

Hopon sends confirmation emails. Campaign delivery and synchronization of previously exported lists remain the newsletter sender's responsibility.
