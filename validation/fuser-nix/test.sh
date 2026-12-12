#!/usr/bin/env bash
set -euo pipefail
cp "$(dirname -- "$0")/validate.rs" validate.rs
cargo test --locked
if cargo tree --locked -e normal,build --prefix none --format '{p}' | rg '^nix v0\.31'; then
    echo 'Fuser unexpectedly requires the old Nix generation' >&2; exit 1
fi
