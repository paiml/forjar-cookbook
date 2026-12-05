#!/bin/bash
# Documentation consistency check — ensures README matches CSV and recipes/.
set -euo pipefail

SCRIPT_DIR="$(dirname "$(readlink -f "$0")")"
ROOT_DIR="$(dirname "$SCRIPT_DIR")"

while [ $# -gt 0 ]; do
    case "$1" in
        --root)      ROOT_DIR="${2:?--root needs a directory}"; shift ;;
        --self-test) exec bash "$SCRIPT_DIR/selftest-gates.sh" ;;
        -h|--help)
            echo "Usage: $0 [--root DIR] [--self-test]"
            exit 0 ;;
        *)
            echo "FAIL: unknown argument '$1'" >&2
            exit 2 ;;
    esac
    shift
done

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

# 4. Bidirectional check between top-level recipes/<number>-*.yaml|yml and recipes.csv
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

ORPHAN_CSV="$(awk -F, '
    FNR == NR {
        b = $0; sub(/.*\//, "", b); n = b; sub(/-.*/, "", n)
        if (n ~ /^[0-9]+$/) file_num[n + 0] = 1
        next
    }
    FNR > 1 {
        f1 = $1; gsub(/[" \t\r]/, "", f1)
        if (f1 ~ /^[0-9]+$/ && !((f1 + 0) in file_num)) printf " %d", f1 + 0
    }' - "$CSV" <<< "$(printf '%s\n' "${RECIPE_FILES[@]}")")"
if [ -n "$ORPHAN_CSV" ]; then
    echo "FAIL: orphan recipes.csv row(s) with no matching recipe file:$ORPHAN_CSV"
    exit 1
fi
echo "  CSV: bidirectional 1:1 match with ${#RECIPE_FILES[@]} recipe files"

# 5. README qualification table rows must match recipes.csv 1:1
README_MISMATCH="$(awk '
    FNR == NR {
        if (FNR == 1) next
        split($0, f, ",")
        if (f[1] ~ /^[0-9]+$/) csv[f[1] + 0] = 1
        next
    }
    /QUALIFICATION_TABLE_START/ { in_tbl = 1; next }
    /QUALIFICATION_TABLE_END/   { in_tbl = 0; next }
    in_tbl && /^\|[[:space:]]*[0-9]+[[:space:]]*\|/ {
        line = $0
        sub(/^\|[[:space:]]*/, "", line)
        sub(/[[:space:]]*\|.*/, "", line)
        if (line ~ /^[0-9]+$/) {
            k = line + 0
            readme[k] = 1
            readme_count++
        }
    }
    END {
        if (readme_count + 0 == 0) {
            printf "empty-readme-table"
            exit
        }
        for (k in csv) {
            if (!(k in readme)) printf " missing-in-readme:%d", k
        }
        for (k in readme) {
            if (!(k in csv)) printf " extra-in-readme:%d", k
        }
    }' "$CSV" "$README")"
if [ -n "$README_MISMATCH" ]; then
    echo "FAIL: README qualification table does not match recipes.csv:$README_MISMATCH"
    exit 1
fi
echo "  README: qualification table matches CSV ($CSV_ROWS recipes)"

echo "PASS: documentation consistency checks passed"
