#!/usr/bin/env bash
set -euo pipefail
cp "$(dirname -- "$0")/validate.rs" validate.rs
tree=$(cargo tree --locked -e normal,build --prefix none --format '{p}')
if rg '^syn v[12]\.' <<<"$tree"; then
    echo 'Unexpected old Syn in native derive graph' >&2
    exit 1
fi
cargo test --locked --lib
