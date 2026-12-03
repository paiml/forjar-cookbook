#!/bin/bash
# Documentation consistency check — ensures README matches CSV.
set -euo pipefail

SCRIPT_DIR="$(dirname "$(readlink -f "$0")")"
ROOT_DIR="$(dirname "$SCRIPT_DIR")"
CSV="$ROOT_DIR/docs/certifications/recipes.csv"
README="$ROOT_DIR/README.md"

echo "Checking documentation consistency..."

# 1. CSV exists and has content
if [ ! -f "$CSV" ]; then
    echo "FAIL: $CSV not found"
    exit 1
fi

CSV_ROWS=$(tail -n +2 "$CSV" | grep -c '.' || true)
if [ "$CSV_ROWS" -eq 0 ]; then
    echo "FAIL: $CSV has no data rows"
    exit 1
fi
echo "  CSV: $CSV_ROWS recipes"

# 2. README has markers
if ! grep -q "QUALIFICATION_TABLE_START" "$README"; then
    echo "FAIL: README.md missing QUALIFICATION_TABLE_START marker"
    exit 1
fi
if ! grep -q "QUALIFICATION_TABLE_END" "$README"; then
    echo "FAIL: README.md missing QUALIFICATION_TABLE_END marker"
    exit 1
fi
echo "  README: markers present"

# 3. README has qualification summary
if ! grep -q "Qualification Summary" "$README"; then
    echo "FAIL: README.md missing Qualification Summary"
    exit 1
fi
echo "  README: summary present"

# 4. Every top-level recipes/<number>-*.yaml|yml has exactly one number and a
#    CSV row (rows 63-87 were missing until #43). One awk pass: no pipes
#    under pipefail, no fork per file.
shopt -s nullglob
RECIPE_FILES=("$ROOT_DIR"/recipes/[0-9]*-*.yaml "$ROOT_DIR"/recipes/[0-9]*-*.yml)
shopt -u nullglob
if [ "${#RECIPE_FILES[@]}" -eq 0 ]; then
    echo "FAIL: no recipe files under $ROOT_DIR/recipes"
    exit 1
fi
MISSING="$(awk -F, '
    FNR == NR { if ($1 ~ /^[0-9]+$/) row[$1 + 0] = 1; next }
    {
        b = $0; sub(/.*\//, "", b); n = b; sub(/-.*/, "", n)
        if (n !~ /^[0-9]+$/) { printf " %s(bad-number)", b; next }
        k = n + 0
        if (k in seen) { printf " %s(duplicate-of-%s)", b, seen[k]; next }
        seen[k] = b
        if (!(k in row)) printf " %s", b
    }' "$CSV" - <<< "$(printf '%s\n' "${RECIPE_FILES[@]}")")"
if [ -n "$MISSING" ]; then
    echo "FAIL: recipes with no row in recipes.csv, or a bad/duplicate number:$MISSING"
    exit 1
fi
echo "  CSV: every recipe file (${#RECIPE_FILES[@]}) has a row"

echo "PASS: documentation consistency checks passed"
