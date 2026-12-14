# Cargo patch queues

Main is the reviewed source of truth: pinned upstream commits, minimal patches, and import tooling.
CI qualifies changed or previously unqualified families on pull requests and main. Successful main qualification publishes changed family trees together with an exact validation record; existing immutable tags remain untouched.
Generated branches are machine-owned, fast-forward only, and each changed snapshot receives a new immutable family tag. Never edit generated branches or move tags.

Packages requiring the same Cargo type identity belong in one family snapshot. Netty's sibling HTTP/2 path dependency therefore resolves to the same Git source as Wreq's direct HTTP/2 dependency.
Library dependencies that require coordinated package identities use explicit family tags, not main, and group all references to the same family in one Renovate PR. Renovate's default Git SHA tracking targets the default branch and is unsuitable here; use native Cargo tag updates with a family-specific versionCompatibility filter (preserves the full tag). Use the shared preset `github>codeandsolder/cargo-patches:renovate-consumer`. Historical utility tags are intentionally not updated independently; active utility development belongs in codeandsolder/wreq-util-exp. Consumer CI must validate builds and tests before adopting a tag. CI validates source import, exact patch application and Cargo manifest discovery; families with a checked workspace in `validation/<family>` also run their native or semantic regression gate against the actual staged sources. Validation workspaces never enter the generated branch; the consumer integration gate remains mandatory.
Renovate tracks exact registry versions and Git branch/revision pairs in the source recipes. The import obtains the SHA-256 from the authoritative Cargo sparse index and checks the archive against it; the resolved checksum is recorded in publication provenance. The shared release-age gate checks new registry source versions against the baseline inventory, including OSV exceptions. Patch application and family tests must pass before any automated update can merge.

## Content-addressed qualification and publication

The native Rust publisher separates qualification from publication. Every
family is identified by its exact recipe, tracked patch blobs, complete
tracked validation workspace, common importer/policy/toolchain sources,
compiler identity, runner image, native package inventory and build flags.
Families are imported and tested in separate disposable trees; sibling path
dependencies belong to the same family, and external dependencies are pinned
by the recipe or locked validation graph. Validation inputs must be regular
tracked files. Common code outside the family directories invalidates all
families. Documentation-only changes do not invalidate qualification.

The machine-owned `ci/qualified-families` branch is the durable main
qualification ledger. Its `evidence.json` records the qualified main revision
and each family's input key and exact published generated commit. A family
can reuse qualification only when both the key and published branch/tag
identity match. Missing evidence, changed inputs or changed publication
force validation; failed and cancelled runs cannot update the ledger.
PRs have read-only repository access. The first run after adopting a new
global identity executes every family, so bootstrap remains a full validation.

Main qualification creates an incremental Git bundle of the exact newly
qualified trees, with a publication manifest binding the source revision,
old refs and proposed new refs. The write-capable publication job downloads
that artifact rather than reimporting anything. It verifies main is still
current, the expected previous refs and immutable next tags match, and all
branch updates retain their exact parents. It atomically publishes the
generated branches, tags and evidence ledger. A failed push changes none
of them. Retired families disappear from the new evidence inventory but
their historical publication refs are retained. The next main validation
uses the last qualified main source as its release-age baseline, not a
possibly cancelled previous push.

Routine PR and branch runs cancel superseded revisions. Atomic publication
is additionally serialized. Local full qualification (with the managed
compiler cache configured) is available through
`cargo run --locked -- check --full`; normal `check` reuses exact evidence.
The qualified artifact is prepared with `prepare DIRECTORY` and published
only by the main workflow using `publish DIRECTORY`. Do not manually edit
the qualification ledger or generated refs.

## Workspace-root patch overrides

For an application or workspace-root `[patch]` override, use the protected `generated/<family>` branch instead of a tag. Commit the Cargo.lock resolution: normal locked builds retain the exact published commit, while Renovate lockfile maintenance can advance it through Cargo without extracting or rewriting the patch table. Consumer CI must verify the intended patched source remains selected; a registry version may otherwise supersede it. Do not mix branch and tag references for the same type-sharing family in one dependency graph.

Example:

```toml
[patch.crates-io]
compression-codecs = { git = "https://github.com/codeandsolder/cargo-patches.git", branch = "generated/compression-backend" }
```

Retired families are removed from the source recipes and no longer published or maintained. Existing immutable publication tags and their generated snapshots remain intact.

## OAR OCR feature ownership

The `oar-image-features` family imports both matching OAR 0.11.0 registry
crates and their exact ORT 2.0.0-rc.15 library and bindings. `image-formats` is independently selectable (enabled by the
standalone defaults); an RGB-buffer consumer can disable defaults and
select only its own encoded formats through `image`. Both OAR packages
retain Rayon for image processing, without the unused imageproc text
and FFT subsystems. ZIP explicitly selects its own zlib-rs backend so
Indra NPZ loading does not depend on accidental PNG/TIFF feature
unification. Formula recognition and Indra are also independently selectable, enabled by
the standalone defaults. Ordinary text OCR, high-level layout and table
analysis do not need either pipeline. Formula-specific builder methods and
registry entries exist only when their feature is enabled. Shared reading
order helpers are independent of Indra. Recognition algorithms and model
provisioning are unchanged.
The validation workspace exercises raw RGB, narrow PNG/PNM, and full
format configurations through the actual OAR utility APIs.

ORT's `tls-rustls-platform` feature explicitly retains platform certificate
verification with Rustls for build-time binary downloads and optional runtime
model downloads. OAR selects this for `download-binaries`; its own runtime
downloader retains WebPKI verification. ORT uses the existing SHA-2 0.11
implementation for binary integrity and optional model cache keys. Family
validation exercises the actual TLS-selection and streaming hash helpers
without weakening certificate verification, and checks the dependency graph
for absence of native TLS and the separate HMAC/SHA-256 crate.

## Shared imaging glyph atlas

The `imaging-glyph-atlas` family imports the pinned Imaging workspace intact,
with explicitly checked package manifests, alongside exact registry Glifo,
Vello CPU and Vello GPU versions. Sibling path dependencies close the renderer
family over one Glifo identity: applications need no root patch overrides for
these three packages. All consumers of Imaging's public types must select the
same family tag. Family validation resolves both CPU and GPU adapters without
any root patches and asserts the single local identity of each atlas owner. Its regression gate exercises ordinary GPU glyph reuse,
subpixel placement, retained-scene isolation, and leased glyph residency on a
working WGPU adapter (Mesa Vulkan is sufficient). The atlas is populated on
first use; fixed-cell consumers can pin just their required glyph subset.

The WGPU 31 migration temporarily ports Vello, Vello GPU, Glyphon, the font
renderer and Vello’s optional WGPU profiler together. Texture binding dimensions
are inferred except for explicitly array-bound resources, including one-layer
atlases; full view descriptors preserve identity component swizzles. Both Vello
adapters and the comparison renderers resolve one WGPU major, including the
optional profiler. The temporary source patches can be retired independently
when their upstream releases adopt WGPU 31.

Vello GPU uploads propagate mapped-buffer failures as render errors, including
transient pass buffers and texture staging. A partially recorded frame is never
submitted after a staging failure; the first failure is retained until the
renderer is replaced. This covers the window before asynchronous device-loss
notification. The family regression destroys a real device and verifies that
rendering returns a retained error rather than panicking.

The Wayland modernization family also patches ui-events-winit 0.3.0 to
stop implicitly enabling Winit's default features. Event conversion must not
select the application windowing backends or a client-side decoration engine;
the window host explicitly selects X11, Wayland and raw-window-handle support.

The same family exposes Winit's owned Wayland connection for clipboard clients.
Smithay clipboard uses that connection without reconstructing a raw display
backend, reports worker initialization and selection errors, and preserves the
primary-selection protocol's independent availability. The validation workspace
checks the type boundary and that event translation cannot enable the old title
renderer.

Color glyphs use full-color PNG/BGRA strikes or color-layer vector rendering;
monochrome embedded strikes cache coverage independently of the brush. The
Hybrid sink applies non-default opacity/blend to isolated color glyphs and
resolves uncached CPU pixmaps into scene-owned GPU textures before rendering.
The regression fixtures cover PNG, COLR, raw BGRA and embedded coverage masks
with both cached and retained rendering.

## Prometheus absolute counter observations

The prometheus-text family exposes GenericCounter::set_absolute for cumulative
kernel, hardware and other externally owned counters. It atomically replaces
the source observation without changing the Prometheus counter type or
introducing an exporter-owned accumulation epoch. Source resets remain visible;
negative and non-finite observations are rejected without modifying the
previous value. Do not mix absolute observations with local increments or
local counter flushes. Both floating-point and integer counters are covered
by the family validation, with and without protobuf.

## Linux IPMI transport ownership

The `ipmi-transports` family implements its local Linux file transport using
Rustix poll and typed ioctls instead of Nix. The raw UAPI message layouts use
C `long` for sequence IDs, a full generic address buffer and bounded owned
response slices. Its validation compares sizes, field offsets and ioctl
opcodes with the native Linux headers and exercises real poll/error behavior
without requiring a BMC. Remote RMCP and timestamp feature selection remains
independent. The same family validates fixed IPMI SDR linearization wire codes,
signed 10-bit coefficients, analog reading formats, and truncated or malformed
sensor records; fixed engineering values are exposed as f64, and dynamic/OEM
conversions without reading-specific factors are rejected rather than fabricated. SDR iteration is
fallible and cycle-safe; the independent cursor permits interleaved sensor
reads and per-command deadlines. Sensor commands retain the owner logical
unit rather than always selecting LUN zero.

## Shared zlib backend ownership

The compression-backend family tracks compression-codecs 0.4.49 and
selects flate2's zlib-rs backend explicitly, without the default
miniz_oxide implementation. Runtime CPU detection remains enabled.
The Wreq utility fork (codeandsolder/wreq-util-exp) selects the same backend;
its Wreq/provider pin and browser profiles are unchanged. Consumer
workspaces must also override compression-codecs and select their
coordinated zlib-rs source so neither dependency re-enables miniz_oxide.

## OTLP wire-only messages and FUSE syscall ownership

The `otlp-wire` family exposes `trace-messages` for consumers that serialize
and decode OTLP traces without creating an OpenTelemetry SDK pipeline. It
retains the upstream generated protobuf structures and preserves the SDK
transform features for SDK consumers. A wire round-trip and dependency-tree
check cover the narrow feature boundary.

The `fuser-nix` family upgrades Fuser's Nix dependency to 0.32 so consumers
can share the same syscall wrapper generation. Its consumer validation checks
the updated API and the absence of the old Nix generation. It also exposes
`Session::run_until` for event-driven, joined FUSE session shutdown independent
of foreign references to a detached mount. Validation holds an open mount
descriptor during shutdown for single-reader, shared-device multi-reader and
cloned-device multi-reader sessions. `Session::take_unmounter` transfers mount
ownership independently of the event loop so callers can coordinate unmount
helper process creation; validation proves the mount survives session shutdown
until the transferred owner unmounts it.

## Tracing attribute macro Syn 3 migration

The tracing-attributes family imports the exact 0.1.31 registry archive and
uses Syn 3 (the patched minimum Rust version is 1.71). It delegates function
signature emission to Syn's printer, retains the function modifier and type
attributes, and uses the new explicit inferred-type AST variant. This avoids
a second Syn major version in production consumers when combined with the
existing openssl-macros family. Validation restores the two private upstream
test helper crates from the archive's exact source commit, uses a single
registry tracing identity, and runs the upstream integration tests plus
signature preservation regressions. The upstream UI tests are stable-only.
The private helpers are used only during validation and are not published.

## Exact incircle predicate scratch usage

The `robust-exact-predicates` family imports robust 1.2.0 without changing
predicate arithmetic or error bounds. The first adaptive expansion has at
most 96 components. The two 1152-element expansion buffers and tail-only
scratch are initialized only if the final subtraction-tail correction is
needed. Final expansion buffer swaps exchange borrows, not arrays. The
family gate runs the upstream geometric fixture suite and exact square
circumcircle perturbations across a wide exponent range, including no_std.

## Dashboard and native dependency consolidation

The \`leptos-modernization\` family keeps the dashboard's published Leptos/Tachys
identities while replacing the obsolete paste, poison-result and drain-filter
helpers with maintained macros or standard-library operations. Poisoned locks
still panic, and keyed-list compaction retains only occupied children. The
family aligns the actual Base64, RNG, SHA-2, iterator, HTTP, directory-walking,
configuration-case and browser-network dependency owners; qualification covers
server rendering, nonce encoding, configuration keys, WASM split identity and
hydration compilation. \`cargo-schema-jiff\` retains Cargo's manifest/profile
schema and registry timestamp behavior on Jiff 1. \`cpu-discovery-deps\` aligns
Archspec's iterator and Sysctl's error/traversal dependencies.
\`clang-runtime-loading\` uses the common Libloading generation and exercises
actual Clang library loading. The existing \`fuser-nix\` family also replaces
Nix's field-offset helper and Fuser's standalone page-size crate with standard
Rust and its existing Unix syscall dependency.
