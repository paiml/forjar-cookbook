#!/usr/bin/env bash
# Self-test for forjar-cookbook gate scripts:
#   - scripts/check-docs-consistency.sh
#   - scripts/coverage-check.sh
#   - scripts/qualify-all.sh
# Proves each gate fails closed on known-bad inputs and passes on valid controls.
set -euo pipefail

SCRIPT_DIR="$(dirname "$(readlink -f "$0")")"
ROOT_DIR="$(dirname "$SCRIPT_DIR")"

WORK="$(mktemp -d "/tmp/forjar-cookbook-selftest.XXXXXXXX")"
cleanup() {
    [[ -n "$WORK" && "$WORK" == /tmp/* ]] && rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

fails=0
pass() { echo "  PASS [$1]: $2"; }
fail() { echo "  FAIL [$1]: $2" >&2; fails=$((fails + 1)); }

make_docs_fixture() {
    local dir="$1"
    mkdir -p "$dir/recipes" "$dir/docs/certifications"
    printf 'version: "1.0"\n' > "$dir/recipes/01-demo.yaml"
    cat > "$dir/docs/certifications/recipes.csv" <<'EOF'
recipe_num,name,category,status
1,demo,infra,qualified
EOF
    cat > "$dir/README.md" <<'EOF'
<!-- QUALIFICATION_TABLE_START -->
**Qualification Summary**
| # | Recipe |
|---|--------|
| 1 | demo |
<!-- QUALIFICATION_TABLE_END -->
EOF
}

# 1. Control: valid docs fixture passes
make_docs_fixture "$WORK/docs-ok"
if bash "$ROOT_DIR/scripts/check-docs-consistency.sh" --root "$WORK/docs-ok" >"$WORK/t1.log" 2>&1; then
    pass "docs-valid-control" "valid recipe/CSV/README fixture passed"
else
    fail "docs-valid-control" "valid docs fixture failed"
fi

# 2. Orphan CSV row (recipe 99 in CSV, no recipes/99-*.yaml) must fail
make_docs_fixture "$WORK/docs-orphan-csv"
printf '99,ghost,infra,pending\n' >> "$WORK/docs-orphan-csv/docs/certifications/recipes.csv"
cat > "$WORK/docs-orphan-csv/README.md" <<'EOF'
<!-- QUALIFICATION_TABLE_START -->
**Qualification Summary**
| # | Recipe |
|---|--------|
| 1 | demo |
| 99 | ghost |
<!-- QUALIFICATION_TABLE_END -->
EOF
if bash "$ROOT_DIR/scripts/check-docs-consistency.sh" --root "$WORK/docs-orphan-csv" >"$WORK/t2.log" 2>&1; then
    fail "docs-orphan-csv" "exited 0 despite orphan CSV row 99 with no recipe file"
else
    pass "docs-orphan-csv" "rejected orphan CSV row with no matching recipe file"
fi

# 2b. Quoted orphan CSV row ("99") must fail the same as an unquoted one
make_docs_fixture "$WORK/docs-orphan-quoted"
printf '"99",ghost,infra,pending\n' >> "$WORK/docs-orphan-quoted/docs/certifications/recipes.csv"
if bash "$ROOT_DIR/scripts/check-docs-consistency.sh" --root "$WORK/docs-orphan-quoted" >"$WORK/t2b.log" 2>&1; then
    fail "docs-orphan-quoted" "exited 0 despite quoted orphan CSV row \"99\" with no recipe file"
else
    pass "docs-orphan-quoted" "rejected quoted orphan CSV row with no matching recipe file"
fi

# 3. Empty README qualification table must fail
make_docs_fixture "$WORK/docs-empty-readme"
cat > "$WORK/docs-empty-readme/README.md" <<'EOF'
<!-- QUALIFICATION_TABLE_START -->
**Qualification Summary**
<!-- QUALIFICATION_TABLE_END -->
EOF
if bash "$ROOT_DIR/scripts/check-docs-consistency.sh" --root "$WORK/docs-empty-readme" >"$WORK/t3.log" 2>&1; then
    fail "docs-empty-readme" "exited 0 despite empty README qualification table"
else
    pass "docs-empty-readme" "rejected empty README qualification table"
fi

# 4. Mismatched README recipe number (CSV has 1, README has 2) must fail
make_docs_fixture "$WORK/docs-mismatch-readme"
cat > "$WORK/docs-mismatch-readme/README.md" <<'EOF'
<!-- QUALIFICATION_TABLE_START -->
**Qualification Summary**
| # | Recipe |
|---|--------|
| 2 | wrong |
<!-- QUALIFICATION_TABLE_END -->
EOF
if bash "$ROOT_DIR/scripts/check-docs-consistency.sh" --root "$WORK/docs-mismatch-readme" >"$WORK/t4.log" 2>&1; then
    fail "docs-mismatch-readme" "exited 0 despite README listing recipe 2 while CSV has recipe 1"
else
    pass "docs-mismatch-readme" "rejected mismatched README vs CSV recipe numbers"
fi

# 5. coverage-check.sh must fail when TOTAL line is absent even if output has 100.00%
cat > "$WORK/cov-no-total.txt" <<'EOF'
Filename                      Regions    Missed Regions     Cover   Functions  Missed Functions  Executed       Lines      Missed Lines     Cover    Branches   Missed Branches     Cover
-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------
src/only_one.rs                    10                 0   100.00%           2                 0   100.00%          10                 0   100.00%           0                 0         -
EOF
if bash "$ROOT_DIR/scripts/coverage-check.sh" --input "$WORK/cov-no-total.txt" >"$WORK/t5.log" 2>&1; then
    fail "cov-missing-total" "exited 0 without a TOTAL line (spoofed by single-file 100.00%)"
else
    if grep -qi "TOTAL" "$WORK/t5.log"; then
        pass "cov-missing-total" "refused coverage output with missing TOTAL line"
    else
        fail "cov-missing-total" "failed for wrong reason (missing TOTAL error expected)"
    fi
fi

# 6. coverage-check.sh must check Lines Cover ($10), NOT Branches Cover ($13 / tail -1)
cat > "$WORK/cov-branch-spoof.txt" <<'EOF'
Filename                      Regions    Missed Regions     Cover   Functions  Missed Functions  Executed       Lines      Missed Lines     Cover    Branches   Missed Branches     Cover
-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------
TOTAL                            1000                40    96.00%         100                 2    98.00%        1000                51    94.90%         100                 1    99.00%
EOF
if bash "$ROOT_DIR/scripts/coverage-check.sh" --input "$WORK/cov-branch-spoof.txt" >"$WORK/t6.log" 2>&1; then
    fail "cov-lines-column" "exited 0 when Lines Cover=94.90% (< 95%) because Branches Cover=99.00%"
else
    if grep -q "FAIL: coverage 94.90% < 95%" "$WORK/t6.log"; then
        pass "cov-lines-column" "rejected Lines Cover=94.90% despite Branches Cover=99.00%"
    else
        fail "cov-lines-column" "failed without reporting Lines Cover 94.90%"
    fi
fi

# 7. Control: valid llvm-cov TOTAL line with Lines Cover=97.08% passes
cat > "$WORK/cov-ok.txt" <<'EOF'
Filename                      Regions    Missed Regions     Cover   Functions  Missed Functions  Executed       Lines      Missed Lines     Cover    Branches   Missed Branches     Cover
-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------
TOTAL                            1234                35    97.16%         120                 2    98.33%         994                29    97.08%           0                 0         -
EOF
if bash "$ROOT_DIR/scripts/coverage-check.sh" --input "$WORK/cov-ok.txt" >"$WORK/t7.log" 2>&1; then
    pass "cov-valid-control" "accepted TOTAL Lines Cover=97.08% (>= 95%)"
else
    fail "cov-valid-control" "valid TOTAL Lines Cover=97.08% failed"
fi

# 8. qualify-all.sh must fail closed on an empty recipes directory (anti-vacuity)
mkdir -p "$WORK/empty-recipes"
if bash "$ROOT_DIR/scripts/qualify-all.sh" --recipes-dir "$WORK/empty-recipes" >"$WORK/t8.log" 2>&1; then
    fail "qualify-empty-dir" "exited 0 on empty recipes directory"
else
    if grep -qi "no recipe" "$WORK/t8.log"; then
        pass "qualify-empty-dir" "failed closed with anti-vacuity error on empty recipes directory"
    else
        fail "qualify-empty-dir" "failed without anti-vacuity message (no --recipes-dir / empty-dir guard)"
    fi
fi

# 8c. qualify-all.sh must refuse a run where every recipe is skipped (PASS==0).
# A shim cargo that always succeeds makes each recipe SSH-only and validated,
# so the run qualifies nothing and must exit non-zero with the vacuity refusal.
mkdir -p "$WORK/vac-shim" "$WORK/vac/recipes"
printf '#!/bin/bash\nexit 0\n' > "$WORK/vac-shim/cargo"
chmod +x "$WORK/vac-shim/cargo"
printf 'name: demo\n' > "$WORK/vac/recipes/9999-selftest-vacuous.yaml"
if PATH="$WORK/vac-shim:$PATH" bash "$ROOT_DIR/scripts/qualify-all.sh" --recipes-dir "$WORK/vac/recipes" >"$WORK/t8c.log" 2>&1; then
    fail "qualify-pass-zero" "exited 0 when every recipe was skipped (vacuous pass)"
else
    if grep -q "refusing vacuous pass" "$WORK/t8c.log"; then
        pass "qualify-pass-zero" "refused a run that qualified zero recipes"
    else
        fail "qualify-pass-zero" "failed without the vacuous-pass refusal message"
    fi
fi

# 8b. qualify-all.sh must refuse a '..' path in --recipes-dir (path-traversal guard)
mkdir -p "$WORK/traverse/recipes"
printf 'name: demo\n' > "$WORK/traverse/recipes/01-demo.yaml"
if bash "$ROOT_DIR/scripts/qualify-all.sh" --recipes-dir "$WORK/traverse/recipes/../recipes" >"$WORK/t8b.log" 2>&1; then
    fail "qualify-dotdot-guard" "exited 0 on --recipes-dir containing '..'"
else
    if grep -q "'..' not allowed" "$WORK/t8b.log"; then
        pass "qualify-dotdot-guard" "refused --recipes-dir containing '..'"
    else
        fail "qualify-dotdot-guard" "failed without the '..' refusal message"
    fi
fi

echo ""
if [ "$fails" -ne 0 ]; then
    echo "FAIL: $fails gate self-test assertion(s) failed." >&2
    exit 1
fi
echo "PASS: all 11 forjar-cookbook gate self-test assertions passed."
