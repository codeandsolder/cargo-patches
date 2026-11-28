#!/usr/bin/env bash
set -euo pipefail
cargo test --locked -p wreq-util --features tokio-rt --test profile_wire_compat
cargo test --locked -p wreq-util --features tokio-rt --test emulate_firefox firefox150_and_later_remove_the_ecdsa_aes128_cbc_cipher
