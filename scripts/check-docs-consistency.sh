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

# 4. Every recipes/NN-*.yaml has a CSV row (rows 63-87 were missing until #41)
MISSING=""
for f in "$ROOT_DIR"/recipes/[0-9][0-9]-*.yaml; do
    b="$(basename "$f" .yaml)"
    n="$((10#${b%%-*}))"
    if ! cut -d, -f1 "$CSV" | grep -qx "$n"; then
        MISSING="$MISSING $b"
    fi
done
if [ -n "$MISSING" ]; then
    echo "FAIL: recipes with no row in recipes.csv:$MISSING"
    exit 1
fi
echo "  CSV: every recipe file has a row"

echo "PASS: documentation consistency checks passed"
