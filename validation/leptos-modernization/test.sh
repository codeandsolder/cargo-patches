#!/usr/bin/env bash
set -euo pipefail
cp "$(dirname -- "$0")/validate.rs" validate.rs
cargo test --locked --lib
cargo check --locked --no-default-features --features hydrate --target wasm32-unknown-unknown
for target in x86_64-unknown-linux-gnu wasm32-unknown-unknown; do
    if [[ "$target" == wasm32-* ]]; then features=(--no-default-features --features hydrate); else features=(); fi
    if cargo tree --locked -e normal,build --target "$target" "${features[@]}" --prefix none --format '{p}' |
        rg '^(paste v|or_poisoned v|drain_filter_polyfill v|base64 v0\.22|rand v0\.9|tower-http v0\.6|itertools v0\.14|sha2 v0\.10|convert_case v0\.6|walkdir v2\.|gloo-net v0\.6)'; then
        echo 'Modernized dashboard unexpectedly retains an obsolete dependency' >&2
        exit 1
    fi
done
