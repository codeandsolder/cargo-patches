#!/usr/bin/env bash
set -euo pipefail

# The registry archive retains the upstream integration tests but omits their
# private helpers. Restore only those exact sources for the validation workspace.
upstream=$(mktemp -d)
trap 'rm -rf -- "$upstream"' EXIT
git -C "$upstream" init --quiet
git -C "$upstream" fetch --quiet --depth=1 --no-tags https://github.com/tokio-rs/tracing.git 55086231ec4aaeffcaab9932e696f40278f06bd1
test "$(git -C "$upstream" rev-parse FETCH_HEAD)" = 55086231ec4aaeffcaab9932e696f40278f06bd1
git -C "$upstream" archive FETCH_HEAD tracing-mock tracing-test | tar -xf -
# Keep the test helpers on the same registry tracing/tracing-core identity
# as the attributes integration tests. They are never published.
sed -i -E 's#path = "\.\./[^"]+", ##g; /^\[lints\]$/,+1d' tracing-mock/Cargo.toml tracing-test/Cargo.toml
cat >> tracing-attributes/Cargo.toml <<'EOF'

[dev-dependencies.tracing-mock]
path = "../tracing-mock"

[dev-dependencies.tracing-test]
path = "../tracing-test"
EOF
tree=$(cargo tree --locked -p tracing-attributes -e normal,build --prefix none --format '{p}')
printf '%s\n' "$tree"
if printf '%s\n' "$tree" | rg '^syn v[12]\.'; then
    echo 'Only Syn 3 may be present in the production macro graph' >&2
    exit 1
fi
cargo test --locked -p tracing-attributes --tests
