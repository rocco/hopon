#!/usr/bin/env bash
set -euo pipefail

# Idempotently configure this repository only after CI has passed on main.
# Usage: bash scripts/configure-github.sh [owner/repo]
repository=${1:-rocco/hopon}
if [[ ! "$repository" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]; then
  echo "Expected owner/repo" >&2
  exit 1
fi
gate_count=$(gh api "repos/$repository/commits/main/check-runs" --jq '[.check_runs[] | select(.name == "CI gate" and .conclusion == "success")] | length')
if [[ "$gate_count" -lt 1 ]]; then
  echo "Run CI successfully on the current main commit before applying rulesets." >&2
  exit 1
fi
gh api --method PATCH "repos/$repository" --input .github/repository.json --silent
for ruleset in .github/rulesets/*.json; do
  ruleset_name=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["name"])' "$ruleset")
  existing_id=$(gh api "repos/$repository/rulesets" --paginate --jq ".[] | select(.name == \"$ruleset_name\") | .id")
  if [[ -n "$existing_id" ]]; then
    gh api --method PUT "repos/$repository/rulesets/$existing_id" --input "$ruleset" --silent
  else
    gh api --method POST "repos/$repository/rulesets" --input "$ruleset" --silent
  fi
done
gh api --method PUT "repos/$repository/actions/permissions/workflow" \
  -f default_workflow_permissions=read -F can_approve_pull_request_reviews=false --silent
gh api --method PUT "repos/$repository/actions/permissions/fork-pr-contributor-approval" \
  -f approval_policy=first_time_contributors --silent
gh api --method PUT "repos/$repository/private-vulnerability-reporting" --silent
echo "Configured $repository: required CI, community reviews, protected release tags, and fork approvals."
