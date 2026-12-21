# Changelog

## [Unreleased]

## [0.2.0] - 2026-12-21

### Added

- Localize signup forms in any language with external or inline JSON catalogs. English and German are bundled. Regional variants and per-form overrides work without rebuilding the widget.
- Localize browser validation, Turnstile status messages and API errors, including rate limits returned by a proxy.
- Use the [localization guide](docs/localization.md) and [French example](docs/translations.example.json) to translate all 15 messages.

### Changed

- Updated Rust and widget dependencies, Mailpit and the Node setup action. Token generation continues to use operating-system randomness.
- Cache compiled Cargo dependencies and Docker build layers in GitHub Actions.

### Upgrading from 0.1.0

Replace the hosted `newsletter-widget.js` and refresh any cached copy. The localized widget works with the 0.1.0 API. Remove hardcoded English overrides to use translations. Email and link page templates remain configured per instance.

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
