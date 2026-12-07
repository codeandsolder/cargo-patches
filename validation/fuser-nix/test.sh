#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' 'pub use fuser::Filesystem;' > validate.rs
cargo check --locked
if cargo tree --locked -e normal,build --prefix none --format '{p}' | rg '^nix v0\.31'; then
    echo 'Fuser unexpectedly requires the old Nix generation' >&2; exit 1
fi
