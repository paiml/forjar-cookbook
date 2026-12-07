#!/bin/bash
# Coverage threshold check — enforces >= 95% line coverage.
# Uses cargo llvm-cov (NEVER tarpaulin). Fails closed on missing/malformed TOTAL.
set -euo pipefail

SCRIPT_DIR="$(dirname "$(readlink -f "$0")")"
THRESHOLD=95
INPUT_FILE=""

while [ $# -gt 0 ]; do
    case "$1" in
        --input)     INPUT_FILE="${2:?--input needs a file}"; shift ;;
        --self-test) exec bash "$SCRIPT_DIR/selftest-gates.sh" ;;
        -h|--help)
            echo "Usage: $0 [--input FILE] [--self-test]"
            exit 0 ;;
        *)
            echo "ERROR: unknown argument '$1'" >&2
            exit 2 ;;
    esac
    shift
done

echo "Checking coverage threshold (>= ${THRESHOLD}%)..."

if [ -n "$INPUT_FILE" ]; then
    if [ ! -r "$INPUT_FILE" ]; then
        echo "ERROR: cannot read coverage input file: $INPUT_FILE" >&2
        exit 1
    fi
    SUMMARY="$(<"$INPUT_FILE")"
else
    SUMMARY="$(cargo llvm-cov --workspace --lib --summary-only 2>&1)"
fi

# Strictly parse Lines Cover ($10) from the anchored ^TOTAL summary line:
# Filename Regions Missed Cover Functions Missed Executed Lines Missed Cover [Branches ...]
COVERAGE="$(awk '
    $1 == "TOTAL" && NF >= 10 && $10 ~ /^[0-9]+(\.[0-9]+)?%$/ {
        val = $10
        sub(/%$/, "", val)
        print val
        found = 1
        exit
    }
    END { if (!found) exit 1 }
' <<< "$SUMMARY" || true)"

if [ -z "$COVERAGE" ]; then
    echo "ERROR: could not extract TOTAL Lines Cover percentage from llvm-cov output" >&2
    echo "$SUMMARY" >&2
    exit 1
fi

if awk -v cov="$COVERAGE" -v min="$THRESHOLD" 'BEGIN { exit !(cov + 0 >= min + 0) }'; then
    echo "PASS: coverage ${COVERAGE}% >= ${THRESHOLD}%"
    exit 0
else
    echo "FAIL: coverage ${COVERAGE}% < ${THRESHOLD}%"
    exit 1
fi
