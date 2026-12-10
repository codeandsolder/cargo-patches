#!/usr/bin/env bash
# Feed exact patch-source inventories through the shared release-age policy.
set -euo pipefail
[[ $# == 2 && $2 =~ ^[a-f0-9]{40}$ ]] || { echo 'usage: quarantine-sources.sh PROVIDER BASE_SHA' >&2; exit 2; }
provider=$(cd -- "$1" && pwd -P)
base=$2
scratch=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/patch-source-quarantine.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
repo="$scratch/inventory"
mkdir -- "$repo"
git show "$base:packages.json" > "$scratch/before.json"
cp -- packages.json "$scratch/after.json"
# Validate the complete family namespace before using any key as a path.
families=$(jq -ers 'if all(.[]; type == "object") then (.[0] + .[1] | keys) else error("Invalid family inventory") end | if length > 0 and all(.[]; test("\\A[a-z][a-z0-9-]*\\z")) then join("\n") else error("Invalid family") end' "$scratch/before.json" "$scratch/after.json")
mapfile -t family_list <<< "$families"
write_inventory() {
    local inventory=$1 family
    for family in "${family_list[@]}"; do
        mkdir -p -- "$repo/$family"
        jq -er --arg family "$family" '
            (if has($family) then .[$family] else [] end)
            | if type == "array" then . else error("Invalid family entries") end
            | map(select(has("version")) |
                if (.name | type == "string" and test("\\A[a-zA-Z0-9_-]+\\z")) and
                   (.version | type == "string" and test("\\A[0-9]+\\.[0-9]+\\.[0-9]+(-[a-zA-Z0-9.-]+)?\\z"))
                then "\n[[package]]\nname = \(.name | @json)\nversion = \(.version | @json)\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
                else error("Invalid registry source inventory") end)
            | sort | "version = 4\n" + join("")' "$inventory" > "$repo/$family/Cargo.lock"
    done
}
git -C "$repo" init --quiet
git -C "$repo" config user.name 'Patch source quarantine'
git -C "$repo" config user.email quarantine@example.invalid
git -C "$repo" config commit.gpgsign false
write_inventory "$scratch/before.json"
git -C "$repo" add --force --all
git -C "$repo" commit --quiet -m 'Baseline registry source inventory'
write_inventory "$scratch/after.json"
cd -- "$repo"
bash "$provider/policy-wasm/host.sh" quarantine HEAD 72 auto
