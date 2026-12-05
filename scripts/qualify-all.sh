#!/bin/bash
# Qualify all recipes on the self-hosted runner.
# Run from the cookbook project root.
set -euo pipefail

SCRIPT_DIR="$(dirname "$(readlink -f "$0")")"
ROOT_DIR="$(dirname "$SCRIPT_DIR")"
RECIPES_DIR="$ROOT_DIR/recipes"

while [ $# -gt 0 ]; do
    case "$1" in
    --recipes-dir)
            RECIPES_DIR="${2:?--recipes-dir needs a directory}"
            case "$RECIPES_DIR" in
                *..*) echo "ERROR: '..' not allowed in --recipes-dir" >&2; exit 2 ;;
            esac
            shift ;;
        --self-test)   exec bash "$SCRIPT_DIR/selftest-gates.sh" ;;
        -h|--help)
            echo "Usage: $0 [--recipes-dir DIR] [--self-test]"
            exit 0 ;;
        *)
            echo "ERROR: unknown argument '$1'" >&2
            exit 2 ;;
    esac
    shift
done

if [ ! -d "$RECIPES_DIR" ]; then
    echo "ERROR: recipes directory not found: $RECIPES_DIR" >&2
    exit 2
fi

shopt -s nullglob
RECIPE_FILES=("$RECIPES_DIR"/*.yaml)
shopt -u nullglob
if [ "${#RECIPE_FILES[@]}" -eq 0 ]; then
    echo "ERROR: no recipe files found in $RECIPES_DIR" >&2
    exit 2
fi

echo "Qualifying ${#RECIPE_FILES[@]} recipes in $RECIPES_DIR..."

PASS=0
FAIL=0
SKIP=0

for recipe in "${RECIPE_FILES[@]}"; do
    NAME=$(basename "$recipe")
    STATE_DIR="/tmp/cookbook-qualify-${NAME%.yaml}"

    echo "--- $NAME ---"
    [[ -n "$STATE_DIR" && "$STATE_DIR" == /tmp/* && "$STATE_DIR" != *".."* ]] && rm -rf "$STATE_DIR"

    # Every machine a remote SSH host (recipe 78: jetson.local): this container
    # cannot reach it, so validate only and count it as skipped. The ledger keeps
    # it unqualified (ssh_only_recipes_are_not_qualified_without_their_hosts).
    if cargo run -q --bin cookbook-runner -- ssh-only -f "$recipe" 2>/dev/null; then
        if cargo run --bin cookbook-runner -- validate -f "$recipe"; then
            SKIP=$((SKIP + 1))
        else
            FAIL=$((FAIL + 1))
        fi
        echo ""
        continue
    fi

    if cargo run --bin cookbook-runner -- qualify -f "$recipe" --state-dir "$STATE_DIR"; then
        PASS=$((PASS + 1))
    else
        FAIL=$((FAIL + 1))
    fi
    echo ""
done

echo "Results: $PASS qualified, $FAIL failed, $SKIP skipped"

if [ "$FAIL" -gt 0 ]; then
    exit 1
fi
if [ "$PASS" -eq 0 ]; then
    echo "ERROR: 0 recipes qualified (all skipped) — refusing vacuous pass" >&2
    exit 2
fi
