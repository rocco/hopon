# Security policy

Only the latest release is supported. Until the first release, use current `main` for development and evaluate changes before deployment.

Report vulnerabilities through [GitHub private vulnerability reporting](https://github.com/rocco/hopon/security/advisories/new).
The maintainer must enable private reporting in the repository's security settings; `scripts/configure-github.sh` does this.
If private reporting is unavailable, contact the maintainer through the contact details on their GitHub profile; do not post exploit details publicly.

Do not include real subscriber data, secrets, live tokens, or full database files. Include a minimal reproduction, affected version, and impact.

Treat configuration and email template files as trusted operator input. Protect the SQLite database, exports, backups, and outbox payloads.
Keep production credentials outside Git and do not run public PR code on production or persistent self-hosted runners.
