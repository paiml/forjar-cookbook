#!/bin/sh
# Install the tools recipes run INSIDE the qualification target (task
# resources call `forjar ...` and `b3sum ...`; canary run 47063631185 failed
# 75 76 79 80 81 83 84 98 on "command not found"). Each download is checked
# against its pinned sha256 before it is installed: a moved asset fails the
# image build instead of changing what qualifies.
#
# Env (the Dockerfile ARGs): FORJAR_VERSION FORJAR_SHA256 B3SUM_VERSION
# B3SUM_SHA256. PREFIX (default /usr/local/bin) lets the test install into a
# scratch directory. Tested by crates/cookbook-examples/tests/test_image.rs.
set -eu

: "${FORJAR_VERSION:?pin FORJAR_VERSION}"
: "${FORJAR_SHA256:?pin FORJAR_SHA256}"
: "${B3SUM_VERSION:?pin B3SUM_VERSION}"
: "${B3SUM_SHA256:?pin B3SUM_SHA256}"
prefix="${PREFIX:-/usr/local/bin}"

work="$(mktemp -d)"
cd "${work}"

# fetch URL FILE SHA256: download, then fail unless FILE has that sha256.
fetch() {
    curl -fsSL -o "$2" "$1"
    printf '%s  %s\n' "$3" "$2" | sha256sum -c -
}

fetch "https://github.com/paiml/forjar/releases/download/v${FORJAR_VERSION}/forjar-${FORJAR_VERSION}-x86_64-unknown-linux-musl.tar.gz" forjar.tgz "${FORJAR_SHA256}"
fetch "https://github.com/BLAKE3-team/BLAKE3/releases/download/${B3SUM_VERSION}/b3sum_linux_x64_bin" b3sum "${B3SUM_SHA256}"

tar -xzf forjar.tgz forjar
install -m 0755 forjar "${prefix}/forjar"
install -m 0755 b3sum "${prefix}/b3sum"

cd /
rm -f "${work}/forjar.tgz" "${work}/forjar" "${work}/b3sum"
rmdir "${work}"

"${prefix}/forjar" --version
"${prefix}/b3sum" --version
