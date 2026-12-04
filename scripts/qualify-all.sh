#!/bin/bash
# Qualify all recipes on the self-hosted runner.
# Run from the cookbook project root.
set -euo pipefail

SCRIPT_DIR="$(dirname "$(readlink -f "$0")")"
ROOT_DIR="$(dirname "$SCRIPT_DIR")"
RECIPES_DIR="$ROOT_DIR/recipes"

echo "Qualifying all recipes in $RECIPES_DIR..."

PASS=0
FAIL=0
SKIP=0

for recipe in "$RECIPES_DIR"/*.yaml; do
    NAME=$(basename "$recipe")
    STATE_DIR="/tmp/cookbook-qualify-${NAME%.yaml}"

    echo "--- $NAME ---"
    [[ -n "$STATE_DIR" && "$STATE_DIR" == /tmp/* ]] && rm -rf "$STATE_DIR"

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
