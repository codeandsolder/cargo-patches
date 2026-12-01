#!/usr/bin/env bash
set -euo pipefail
cargo test --locked -p wreq-util --features tokio-rt --test profile_wire_compat
cargo test --locked -p wreq-util --features tokio-rt --test emulate_firefox firefox150_and_later_remove_the_ecdsa_aes128_cbc_cipher
cargo test --locked -p wreq-util --features tokio-rt --lib zlib_certificate_codec_round_trip
tree=$(cargo tree --locked -p wreq-util --features tokio-rt -e normal,build,dev)
if rg -q "miniz_oxide" <<< "$tree"; then
    echo "unexpected miniz_oxide backend in Wreq utility" >&2
    exit 1
fi
