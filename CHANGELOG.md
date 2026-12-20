# Changelog

## Unreleased

First release candidate for 0.1.0.

- Embed a JavaScript signup form on an existing website. Configure the API URL at runtime and manage Turnstile keys per instance.
- Collect signups in persistent SQLite storage with double opt-in, SMTP retries, resend limits and customizable templates.
- Confirm, unsubscribe and resubscribe through explicit actions. Older links cannot change a later subscription.
- Export active subscribers with individual unsubscribe URLs. Inspect and delete records through the private CLI.
- Run the local demo with Docker Compose and Mailpit. Deploy separate instances behind HTTPS and verify SQLite backups.
- Check Rust, TypeScript, browser behavior and dependencies in GitHub Actions. Build release artifacts from version tags.

Campaign delivery and synchronization of previously exported lists remain the sending tool's responsibility.
