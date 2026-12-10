#!/usr/bin/env bash
# Exercise the real pinned policy using synthetic package recipes and HTTPS fixtures.
set -euo pipefail
[[ $# == 1 ]] || { echo 'usage: quarantine-sources.test.sh PROVIDER' >&2; exit 2; }
provider=$(cd -- "$1" && pwd -P)
script=$(realpath "$(dirname -- "$0")/quarantine-sources.sh")
bash "$provider/policy-wasm/wasmer.sh" >/dev/null
scratch=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/patch-quarantine-test.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$scratch/repo" "$scratch/bin"
cat > "$scratch/bin/curl" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
url=${!#}
printf '%s\n' "$url" >> "$(dirname -- "$0")/calls"
case "$url" in
    https://crates.io/api/v1/crates/affected|https://crates.io/api/v1/crates/unrelated)
        young=$(date -u -d '1 hour ago' +%Y-%m-%dT%H:%M:%SZ)
        jq -cn --arg young "$young" '{versions:[{num:"1.0.0",created_at:"2020-01-01T00:00:00Z"},{num:"1.0.1",created_at:$young},{num:"1.0.3",created_at:"2020-01-01T00:00:00Z"}]}'
        ;;
    https://api.osv.dev/v1/querybatch)
        jq -c '{results:[.queries[] | if .package.name == "affected" and .version == "1.0.0" then {vulns:[{id:"RUSTSEC-test"}]} else {} end]}'
        ;;
    https://api.osv.dev/v1/vulns/RUSTSEC-test)
        printf '%s' '{"id":"RUSTSEC-test","affected":[{"package":{"name":"affected","ecosystem":"crates.io"},"ranges":[{"type":"SEMVER","events":[{"introduced":"1.0.0"},{"fixed":"1.0.1"}]}]}]}'
        ;;
    *) echo "Unexpected request: $url" >&2; exit 97 ;;
esac
printf '\n200\n'
MOCK
chmod +x "$scratch/bin/curl"
cd "$scratch/repo"
git init -q
git config user.name Fixture
git config user.email fixture@example.invalid
git config commit.gpgsign false
cat > packages.json <<'JSON'
{"existing":[{"name":"affected","version":"1.0.0"},{"name":"retired","version":"1.0.0"},{"name":"git-only","rev":"old"}]}
JSON
git add packages.json
git commit -qm baseline
base=$(git rev-parse HEAD)
run() {
    local expected=$1 status=0
    : > "$scratch/bin/calls"
    PATH="$scratch/bin:$PATH" bash "$script" "$provider" "$base" > "$scratch/out" 2>&1 || status=$?
    if [[ $expected == reject && $status == 0 || $expected != reject && $status != "$expected" ]]; then
        cat "$scratch/out" >&2
        printf 'Expected status %s, got %s\n' "$expected" "$status" >&2
        exit 1
    fi
}
# Git revisions and removed source entries must not create release-age queries.
cat > packages.json <<'JSON'
{"existing":[{"name":"affected","version":"1.0.0"},{"name":"git-only","rev":"new"}],"git-family":[{"name":"git-new","rev":"new"}]}
JSON
run 0
[[ ! -s "$scratch/bin/calls" ]]
# A registry update past quarantine is eligible.
cat > packages.json <<'JSON'
{"existing":[{"name":"affected","version":"1.0.3"}]}
JSON
run 0
[[ $(cat "$scratch/bin/calls") == https://crates.io/api/v1/crates/affected ]]
# Preserve both the exact predecessor for OSV and new-family admission.
cat > packages.json <<'JSON'
{"existing":[{"name":"affected","version":"1.0.1"}],"new-family":[{"name":"unrelated","version":"1.0.1"}]}
JSON
run 10
[[ $(<"$scratch/out") == *"OSV security override:"*"affected"*"1.0.1"* ]]
[[ $(<"$scratch/out") == *"unrelated 1.0.1:"* ]]
cat > packages.json <<'JSON'
{"existing":[{"name":"affected","version":"1.0.1"}]}
JSON
run 0
[[ $(<"$scratch/out") == *"OSV security override:"*"affected"*"1.0.1"* ]]
# Invalid family and source values must fail before invoking release metadata.
cat > packages.json <<'JSON'
{"existing\n../../escape":[{"name":"affected","version":"1.0.3"}]}
JSON
run reject
[[ ! -s "$scratch/bin/calls" ]]
cat > packages.json <<'JSON'
{"existing":[{"name":"affected","version":"1.0.3\n"}]}
JSON
run reject
[[ ! -s "$scratch/bin/calls" ]]
printf 'Patch source quarantine integration tests passed.\n'
