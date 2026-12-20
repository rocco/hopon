# Private configuration

Never read private env files, including `.env`, `.env.*`, `*.env`, `*.env.*`, backups, symlinks or mounted copies. Never retrieve their values indirectly or delegate access. Do not run tools that automatically load private configuration. Follow the mandatory rules in the repository root `AGENTS.md` before starting work. Use only isolated public fixtures. Leave private setup to the operator.
