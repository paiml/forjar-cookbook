#!/usr/bin/env bash
# Aggregate CI job results into the `gate` status context (the org ruleset
# "Green Main" requires it on every PR). Fails if any upstream job did not
# succeed, and fails if the gate does not aggregate EVERY job in the workflow,
# so a new job that is not wired into `needs:` is a hard error, never a silent
# hole in the gate.
#
# Usage: NEEDS_JSON='<toJSON(needs)>' scripts/ci-gate.sh [workflow-file]
# Tested by crates/cookbook-examples/tests/test_ci_gate.rs.
set -euo pipefail

workflow="${1:-.github/workflows/ci.yml}"
needs="${NEEDS_JSON:?NEEDS_JSON is required}"

fail() {
    printf 'FAIL: %s\n' "$1" >&2
    exit 1
}

# "a b c" on stdin, one per line -> "a, b, c"
join() { paste -sd, - | sed 's/,/, /g'; }

# Denominator 1: this gate must depend on every other job in the workflow.
grep -qx 'jobs:' "${workflow}" ||
    fail "could not locate the jobs: block in ${workflow}"
declared="$(awk 'f && /^  [A-Za-z0-9_-]+:/ { sub(/^  /, ""); sub(/:.*/, ""); print } /^jobs:$/ { f = 1 }' "${workflow}" |
    grep -vx 'gate' | LC_ALL=C sort -u || true)"
[ -n "${declared}" ] || fail "parsed 0 jobs from ${workflow}"
aggregated="$(jq -r 'keys[]' <<<"${needs}" | LC_ALL=C sort -u)"

count() { if [ -z "$1" ]; then echo 0; else wc -l <<<"$1" | tr -d ' '; fi; }
echo "ci.yml declares $(count "${declared}") job(s) besides gate; gate aggregates $(count "${aggregated}")."
missing="$(LC_ALL=C comm -23 <(echo "${declared}") <(echo "${aggregated}") | sed '/^$/d')"
unknown="$(LC_ALL=C comm -13 <(echo "${declared}") <(echo "${aggregated}") | sed '/^$/d')"
[ -z "${missing}" ] ||
    fail "gate does not depend on $(count "${missing}") CI job(s): $(join <<<"${missing}")"
[ -z "${unknown}" ] ||
    fail "gate depends on $(count "${unknown}") job(s) not in ci.yml: $(join <<<"${unknown}")"

# Denominator 2: every aggregated job must have actually succeeded.
jq -r 'to_entries | sort_by(.key)[] | "  \(.key): \(.value.result)"' <<<"${needs}"
total="$(jq -r 'length' <<<"${needs}")"
bad="$(jq -r --arg ok success 'to_entries[] | select(.value.result != $ok) | .key' <<<"${needs}" | LC_ALL=C sort)"
[ -z "${bad}" ] ||
    fail "$(count "${bad}") of ${total} CI job(s) did not succeed: $(join <<<"${bad}")"

echo "OK: ${total} of ${total} CI job(s) succeeded."
