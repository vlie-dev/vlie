---
id: SPC-0884
artifact: spec
status: live
revised: 2026-12-23
states:
  [
    REQ-0902,
    REQ-6000,
    REQ-6018,
    REQ-0950,
    REQ-0951,
    REQ-0952,
    REQ-0953,
    REQ-0954,
    REQ-0955,
    REQ-0956,
    REQ-0957,
    REQ-0958,
    REQ-0959,
    REQ-0960,
    REQ-0961,
    REQ-0962,
    REQ-0963,
    REQ-9960,
    REQ-9961,
    REQ-0964,
    REQ-0965,
  ]
---

# Packaging and Publishing the Visual Studio Code Extension

## Status

| Field                | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Partially implemented** (Linux packaging of server release archives from natively built binaries, multi-platform VSIX packaging script, tagged GitHub release packaging, local unpublished VSIX packaging, and package content check are implemented; extension registry publishing is not)                                                                                                                                                                                                                                                                                                                               |
| Owning paths         | `tools/release_version.py`, `tools/release-notes.py`, `tools/release-sbom.py`, `tools/server-notices.py`, `tools/server-notices.hbs`, `tools/third-party/server-notices/`, `about.toml`, `tools/package-server-archive.sh`, `tools/release-smoke.sh`, `tools/release-smoke.ps1`, `tools/release-smoke.py`, `tools/verify-release.sh`, `editors/vscode/scripts/archive-platforms.ts`, `editors/vscode/scripts/package.ts`, `editors/vscode/scripts/package-local.ts`, `editors/vscode/scripts/release-assets.ts`, `editors/vscode/scripts/check-package.ts`, `editors/vscode/.vscodeignore`, `.github/workflows/release.yml` |

## Scope

This specification defines how the Visual Studio Code extension in
`editors/vscode/` is packaged into platform-specific and fallback
`.vsix` archives, built locally for unpublished testing, and checked for
forbidden artifacts. Runtime editor behavior belongs to `SPC-0882`, and
the server LSP contract belongs to `SPC-0880`. Building, signing, and
packaging the eight Rust `vlie` archives is owned by
`.github/workflows/release.yml`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Packaging surface

| Surface                       | Implementation                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Server release archives       | `.github/workflows/release.yml` builds and signs (when secrets exist) the `vlie` binaries natively, packages all 8 `vlie-<version>-<platform>` archives on Linux, and writes `SHA256SUMS` on `v*` tags and `workflow_dispatch` dry runs                                                                                                                                                                                                                                                                                        |
| Multi-platform VSIX packaging | `editors/vscode/scripts/package.ts` and `scripts/release-assets.ts` verify `SHA256SUMS`, extract binaries, and build 8 platform `.vsix` packages (`REQ-0902`, `REQ-0950`, `REQ-0951`, `REQ-0960`)                                                                                                                                                                                                                                                                                                                              |
| Local unpublished VSIX build  | `editors/vscode/scripts/package-local.ts` (`npm run package:local`, `mise run //vscode:package:local`) builds a host-platform or fallback `-local.vsix` (`REQ-0962`, `REQ-0963`)                                                                                                                                                                                                                                                                                                                                               |
| Package content check         | `editors/vscode/scripts/check-package.ts` rejects `.jar` files, bundled JDK/JRE binaries, `extensionDependencies`, and `extensionPack` (`REQ-0926`); a missing, SVG, non-PNG, or smaller-than-128-by-128 `icon` (dimensions read from the PNG IHDR chunk, `REQ-0958`); and any image or inline SVG element in the rendered `README.md` or `CHANGELOG.md` that `vsce` refuses: a non-HTTPS image, or an SVG image whose host (port included) is not in `vsce`'s trusted SVG source list or a GitHub workflow badge (`REQ-0959`) |

### Server release inputs

- **Version convention:** `tools/release_version.py` validates the
  release version, derives its numeric part and stage, and classifies
  suffixed versions as pre-releases. The release workflow checks that
  the tag and workspace version match and that other version tags use
  distinct numeric parts. The VS Code package manifest uses the numeric
  part in `version` and the full version in `vlieVersion`. The
  description, output log, and **Vlie: Show Version** command show the
  full version. VSIX packaging passes `--pre-release` for suffixed
  builds and uses the full version in archive lookups and asset names.

- **Archive matrix:** The release workflow compiles eight server
  binaries on native hosts and produces eight server archives and
  `SHA256SUMS`. VSIX targets `linux-x64` and `linux-arm64` consume the
  matching `linux-*-glibc` archives. `alpine-x64` and `alpine-arm64`
  consume the matching `linux-*-musl` archives. The other targets use
  the server archive's target name. Windows archives are `.zip` and the
  others `.tar.gz`. Each binary is verified with `vlie version` and
  `vlie --version` after platform signing, each `win32` archive is
  opened on its own architecture and runs both commands from the
  extracted binary before publication (a signed one is also verified
  with `tools/verify-windows-release.ps1` against its checksum and the
  expected signer), and both macOS archives are checked again after
  download on an Intel and an Apple Silicon Mac before publication
  (`REQ-9961`). Signature and notarization checks apply to signed
  binaries; an unsigned one gets the checksum, version, and smoke checks
  and is recorded as not verified for signing.

### Native artifact smoke test

The release builds `vlie` without its `vlied` (`SPC-0750`), so the
analysis commands of the probe below fail with the broken-installation
error, and no release publishes.

Every `build` leg runs the smoke test on its native architecture after
PGO and BOLT where applicable, after macOS signing where configured, and
before it uploads the binary. The Windows build legs exercise their
unsigned binaries. The musl legs verify static linkage and run the smoke
test in a native Alpine container with networking disabled.

`tools/release-smoke.sh <binary>` and
`tools/release-smoke.ps1 -Binary <binary>` use Python 3 to run the same
probe against a temporary project. The probe requires
`vlie check --no-sync` to exit 1 with the expected type-mismatch error
for each Java and Kotlin source (`J08001` and `K08001`). The stdio
client requires a successful LSP `initialize`, sends `initialized`,
waits for the workspace indexing trace, then opens both files and pulls
their diagnostics. When a document pull returns
`-32802 ServerCancelled`, the probe resends it with a fresh request ID,
up to five total attempts per pull within the existing LSP session
deadline. Other error responses fail the probe. It requires each
expected error, a successful `shutdown` response, and an `exit` that
terminates the process with status 0. Either phase fails on timeout.

`verify-macos` and `verify-windows` run the same probe on the binaries
they extract from the assembled archives, whether signed or unsigned. A
failed smoke test blocks publication (`REQ-9960`). The startup check
after a real registry installation remains the release evaluation in
`REQ-0961`.

### Release preparation

`python3 tools/release-notes.py prepare` orders version tags by SemVer
and requires the highest tag to be an ancestor of `HEAD`. With a tag the
draft incorporates qualifying first-parent commits since that tag.
Without a tag it uses the Unreleased section and starts version
selection at `0.0.0`.

`--next patch` increments the patch by default. `--next minor` and
`--next major` increment their component and reset lower components to
zero. `--version` selects an explicit version for a stage change and is
required for a major bump from a suffixed version or a minor bump from
pre-alpha. The numeric part must increase. A patch retains the stage of
its minor. Patch selection after `0.0.1` starts the pre-alpha series. An
optional `--channel pre-release|release` checks the channel derived from
the presence of a suffix.

The command prints the dated `## [<version>] - YYYY-MM-DD` changelog
entry by default. `--apply` requires a clean working tree, inserts the
entry below Unreleased, and updates the versions in workspace, editor,
and grammar manifests and their release lockfiles.

### Release job hosts

Each step runs on the host it requires; a step that needs no particular
host runs on `ubuntu-24.04`. Every server binary compiles on a runner of
its own operating system, and none is cross-compiled. Each binary is
built with the Rust channel that `rust-toolchain.toml` pins, installed
by `rustup toolchain install` with `rustup target add <target>`, using
`cargo build --locked --profile dist -p vlie --target <target>` twice:
once instrumented to collect a profile on the training projects, and
once with that profile applied. The four Linux binaries then pass
through BOLT. `SPC-0830` defines the passes. The training needs the
toolchain's `llvm-tools` component (`rustup component add llvm-tools`),
`mise` with the Java, Maven, and Gradle versions `mise.toml` pins to
prepare the training projects, and, on the Linux legs, `bolt-20` and
`libbolt-20-dev` from `apt.llvm.org`.

| Platform            | Rust target                  | Build runner       | C and link toolchain                                                                         |
| ------------------- | ---------------------------- | ------------------ | -------------------------------------------------------------------------------------------- |
| `linux-x64-glibc`   | `x86_64-unknown-linux-gnu`   | `ubuntu-22.04`     | The runner's `gcc` and glibc                                                                 |
| `linux-arm64-glibc` | `aarch64-unknown-linux-gnu`  | `ubuntu-22.04-arm` | The runner's `gcc` and glibc                                                                 |
| `linux-x64-musl`    | `x86_64-unknown-linux-musl`  | `ubuntu-24.04`     | `musl-gcc` from `musl-tools` as linker and `TARGET_CC`, with `-C target-feature=+crt-static` |
| `linux-arm64-musl`  | `aarch64-unknown-linux-musl` | `ubuntu-24.04-arm` | `musl-gcc` from `musl-tools` as linker and `TARGET_CC`, with `-C target-feature=+crt-static` |
| `darwin-x64`        | `x86_64-apple-darwin`        | `macos-15-intel`   | The runner's Xcode `clang` and Apple SDK, with `MACOSX_DEPLOYMENT_TARGET=11.0`               |
| `darwin-arm64`      | `aarch64-apple-darwin`       | `macos-15`         | The runner's Xcode `clang` and Apple SDK, with `MACOSX_DEPLOYMENT_TARGET=11.0`               |
| `win32-x64`         | `x86_64-pc-windows-msvc`     | `windows-2025`     | The image's MSVC `link.exe` and Windows SDK, with `-C target-feature=+crt-static`            |
| `win32-arm64`       | `aarch64-pc-windows-msvc`    | `windows-11-arm`   | The ARM64 image's MSVC `link.exe` and Windows SDK, with `-C target-feature=+crt-static`      |

The `win32-arm64` leg compiles on `windows-11-arm`, the image whose
default MSVC tools target ARM64, rather than cross-building from
`windows-2025`. The macOS legs compile on the Mac whose architecture
matches the target, and the Apple SDK comes from the runner's Xcode,
which also provides `codesign` and `notarytool`.

| Job                                                                        | Host                             | Requirement that fixes the host                                                                                                                  |
| -------------------------------------------------------------------------- | -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| `meta`                                                                     | `ubuntu-24.04`                   | None                                                                                                                                             |
| `build` (Linux legs)                                                       | The runners in the table above   | The target's C library and linker; the musl legs also run the binary in Alpine, and all four legs run the native smoke and version checks        |
| `build` (macOS legs)                                                       | `macos-15-intel`, `macos-15`     | The Apple SDK, `codesign`, and `notarytool`, and running the native smoke and version checks                                                     |
| `build` (Windows legs)                                                     | `windows-2025`, `windows-11-arm` | A Windows host for the MSVC linker, Windows SDK, and unsigned binary smoke test                                                                  |
| `sign-windows`                                                             | `windows-2025`                   | The Azure Artifact Signing action runs on x64 Windows                                                                                            |
| `check-windows`                                                            | `windows-2025`, `windows-11-arm` | Runs `vlie version` and `vlie --version` on the signed binary on its own architecture                                                            |
| `package`                                                                  | `ubuntu-24.04`                   | None: builds the archive with `tools/package-server-archive.sh` and the server SBOM from the final binary                                        |
| `checksums`, `vscode`, `bundle`, `provenance`, `sbom`, `verify`, `release` | `ubuntu-24.04`                   | None                                                                                                                                             |
| `verify-macos`                                                             | `macos-15-intel`, `macos-15`     | Gatekeeper, `codesign`, notarization, and smoke checks of the assembled archive on each architecture                                             |
| `verify-windows`                                                           | `windows-2025`, `windows-11-arm` | Opens each assembled `win32` archive on its own architecture and runs both version commands and the smoke test; verifies the signature if signed |

A native `build` leg never creates an archive. A Linux or macOS leg
uploads its final binary and signing status as `binary-<platform>`. A
Windows leg uploads the unsigned binary, `sign-windows` signs both
binaries and uploads them with a `signing-status` file, and
`check-windows` runs each signed binary. A native job does not rebuild
another target, so a failed native step is retried by re-running that
job alone.

`package` waits for every `build`, `sign-windows`, and `check-windows`
job and runs
`tools/package-server-archive.sh <platform> <version> <binary> <status-file> <dir> <rust-target>`
on the exact bytes the native job checked. A `.tar.gz` holds `vlie`
(mode `0755`, restored because an artifact download drops it) beside
`LICENSE` and `THIRD-PARTY-NOTICES.txt`. A `win32` `.zip` holds
`vlie.exe` beside the same files. The script also writes
`<platform>.signing`, and `checksums` hashes the final archives.
`verify-windows` and `verify-macos` open the assembled archives again on
their own architectures before publication.

`tools/server-notices.py` runs the pinned cargo-about generator against
the locked dependency graph of `vlied`, which includes the `vlie`
package, for the release target. It renders full license texts and their
crate names and versions. It also appends crate license, NOTICE, and
COPYRIGHT files, including those from vendored native libraries, and the
notices and license texts under `grammars/`. It verifies that
`about.toml` matches the license policy and crate exceptions in
`deny.toml`. The CI dependency-policy job runs notice generation for all
eight release targets. Generation fails if a linked dependency lacks a
license entry. SPDX fallback text for licenses other than Apache-2.0 and
BSL-1.0 requires original text or a version-specific supplement under
`tools/third-party/server-notices/` (`REQ-0965`). The generator lists
linked workspace crates beside the repository license text.

### Multi-platform packaging (`npm run package`)

Bundling the platform's `vlie` binary inside each target VSIX removes a
first-start install step and avoids a runtime network download that
fails offline or behind corporate proxies.

`editors/vscode/scripts/package.ts` takes `--assets <dir> [--out <dir>]`
(default `out/`) and performs the following steps:

1. Reads `vlieVersion` from `editors/vscode/package.json` and requires
   `SHA256SUMS` plus all eight `vlie-<version>-<platform>.{zip,tar.gz}`
   archives in `--assets`.
2. Parses `SHA256SUMS` (`parseChecksums` in `scripts/release-assets.ts`)
   and verifies the SHA-256 digest of every archive (`verifyArchive`,
   `REQ-0951`).
3. For each of the eight platforms in `PLATFORMS` (`REQ-0960` — no `web`
   target):

- Clears `editors/vscode/server/`,
- Extracts `vlie` (or `vlie.exe` on Windows) and
  `THIRD-PARTY-NOTICES.txt` into `server/`, applying `chmod 0o755` on
  non-Windows platforms (`extractServer`, `REQ-0902`, `REQ-0952`),
- Runs
  `vsce package --no-dependencies --target <platform> --out <out>/vlie-<version>-<platform>.vsix`
  and adds `--pre-release` for suffixed versions.

1. Removes `editors/vscode/server/` in a `finally` block. GitHub
   pre-alpha releases attach all eight platform packages to the same
   release as the server archives (`REQ-0950`).

Packaging and publishing constraints for these artifacts:

- All eight platform `.vsix` packages must be built on Linux
  (`ubuntu-24.04`) because packaging on Windows drops executable bits
  and `vsce` and VS Code preserve on-disk file modes (`REQ-0952`).
- Because `ovsx` reads only publisher and name from a `.vsix`, each
  platform publish call to Open VSX must pass `--target <platform>`
  explicitly (`REQ-0954`, `REQ-0955`).

`editors/vscode/.vscodeignore` excludes everything except
`dist/extension.cjs`, `server/**`, `syntaxes/**`,
`language-configuration/**`, `package.json`, `README.md`, `LICENSE`,
`CHANGELOG.md`, and `images/icon.png`.

### Local unpublished packaging (`npm run package:local`)

`editors/vscode/scripts/package-local.ts` (`REQ-0962`, `REQ-0963`)
builds an unpublished `.vsix` locally in one command without a server
release or network access beyond already-installed dependencies:

- **With `--server <path>`:** Executes `<path> version` and fails unless
  stdout matches `vlie <version>` for `package.json`'s `vlieVersion`,
  naming both versions on mismatch (`checkVersion`, `REQ-0963`).
  Refusing a version-mismatched `--server` binary preserves the
  invariant that a bundled binary always matches the extension's version
  (since `REQ-6000, REQ-6018` only warns on unbundled binaries);
  developers testing an ahead-of-version server use the fallback package
  with `vlie.server.path`. Maps the host `process.platform` /
  `process.arch` (using an `alpine-*` target when `/etc/alpine-release`
  exists) via `localPlatform`, requires the engine `vlied` (or
  `vlied.exe`) in the binary's directory, copies the pair to
  `server/vlie` and `server/vlied` (with `.exe` on Windows) with mode
  `0o755`, copies a nonempty adjacent `THIRD-PARTY-NOTICES.txt` into
  `server/` when present, or generates it offline for the platform’s
  Rust target using mise’s installed cargo-about and Python and cached
  Cargo dependencies, runs `scripts/check-package.ts`, and packages
  `vlie-<version>-<platform>-local.vsix`.
- **Without `--server`:** Removes `server/` and builds the fallback
  package `vlie-<version>-local.vsix`, which discovers `vlie` via
  `vlie.server.path` or `PATH`.
- **Naming, cleanup, and isolation invariants:**
- `-local` appears only in the output `.vsix` file name, never in
  `package.json`'s `version`, because VS Code and the Marketplace
  require plain `X.Y.Z` and changing the version would break the
  shared-version check (`REQ-6000, REQ-6018`).
- `editors/vscode/server/` is removed in a `finally` block on both
  success and failure so a later `vsce package` cannot pick up a stale
  binary, and `editors/vscode/.gitignore` ignores `*.vsix` and
  `server/`.
- Local packaging produces the bundled VSIX for the installed-client
  checks in SPC-0880. Release publication uses the separate release
  workflow and its signed release assets.

### SBOMs and attestations

`tools/release-sbom.py` writes CycloneDX 1.5 JSON (`REQ-0964`). The
`server` command inventories the packages
`cargo tree --locked -p vlie -e normal --target <target>` resolves,
taking each crate's license expression and `pkg:cargo` identifier from
`cargo metadata --locked --filter-platform <target>` and its checksum
from `Cargo.lock`; it decodes both tools' output as UTF-8. The `vsix`
command combines that server inventory with the packages in
`editors/vscode/package-lock.json` that are neither dev, `devOptional`,
nor optional, each with its `integrity` digest.

Each `package` job writes `vlie-<version>-<archive-platform>.cdx.json`
beside its archive (no archive extension) from the locked dependency
resolution for the target. The `vscode` job writes
`vlie-<version>-<target>.vsix.cdx.json` beside each package, taking the
server inventory of the archive that the package bundles.
`archivePlatform` in `editors/vscode/scripts/release-assets.ts` is the
one mapping from extension target to archive platform, and
`scripts/archive-platforms.ts` prints it for the workflow:

| VSIX target           | Archive platform    |
| --------------------- | ------------------- |
| `linux-x64`           | `linux-x64-glibc`   |
| `linux-arm64`         | `linux-arm64-glibc` |
| `alpine-x64`          | `linux-x64-musl`    |
| `alpine-arm64`        | `linux-arm64-musl`  |
| `darwin-*`, `win32-*` | the same name       |

The `bundle` job requires all 16 inventories and publishes them as
release assets.

On every run, including a manual `workflow_dispatch` run, the
`provenance` job attests every digest listed in `SHA256SUMS` (the eight
archives and eight VSIX files) with `actions/attest-build-provenance`.
One `sbom` job per VSIX target attests that target's VSIX and its
bundled archive against their inventories with `actions/attest`. These
jobs hold `id-token: write` and `attestations: write`. The `verify` job
then downloads the assembled assets and runs
`tools/verify-release.sh "$GITHUB_REF" dist <owner/repo>`, so a manual
run verifies attestations pinned to its own ref without publishing. Only
a signed tag run continues to `release`, which needs `verify`.

`tools/verify-release.sh <tag-or-ref> <dir> [<owner/repo>]` checks
`SHA256SUMS`, requires 8 archives and 8 VSIX files, and for each asset
runs `gh attestation verify` (GitHub CLI 2.68 or later) against the
repository, the `release.yml` signer workflow, and the source ref
(`refs/tags/<tag>` for a bare tag). It then verifies the CycloneDX
attestation and requires its predicate to equal the published
`.cdx.json` file. Before it makes a draft public, `release` downloads
the draft assets and runs the script on them with `refs/tags/<tag>`, so
a failure leaves the release a draft. After publication it runs the
script on a fresh download of the public release. The release notes end
with a section from `tools/release-notes.py verification` that links the
workflow run and the repository's attestations and shows the
verification commands.

A recipient verifies one download with
`gh attestation verify <asset> --repo vlie-dev/vlie --source-ref refs/tags/v<version>`
and the whole release by placing every asset and `SHA256SUMS` in one
directory and running `tools/verify-release.sh v<version> <directory>`.

## Failure paths

| Condition                                                                                                   | Behavior                                                                                                   |
| ----------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `--assets` lacks `SHA256SUMS` or any of the 8 archives                                                      | `scripts/package.ts` exits before packaging, naming missing files (`REQ-0953`)                             |
| Archive SHA-256 differs from `SHA256SUMS` (or missing entry)                                                | `verifyArchive` throws before packaging, naming the archive (`REQ-0951`)                                   |
| Server notice generation fails                                                                              | Archive packaging exits before writing the archive (`REQ-0965`)                                            |
| Server archive has missing or empty notices                                                                 | `scripts/package.ts` refuses to package that target (`REQ-0965`)                                           |
| Local bundled server has an empty adjacent notice file, or offline generation fails when the file is absent | `scripts/package-local.ts` exits before packaging and clears the staged server (`REQ-0962`, `REQ-0965`)    |
| Local `--server` binary has no `vlied` beside it                                                            | `scripts/package-local.ts` exits before packaging and names the missing path (`REQ-0962`)                  |
| Local `--server` binary reports a different version or invalid output                                       | `scripts/package-local.ts` exits before packaging and names both versions (`REQ-0963`)                     |
| Package contains `.jar`, JDK/JRE binary, or extension dependencies                                          | `scripts/check-package.ts` fails before packaging (`REQ-0926`)                                             |
| Package icon is missing, SVG, or under 128 by 128 pixels, or an untrusted SVG is embedded                   | `scripts/check-package.ts` fails before packaging (`REQ-0958`, `REQ-0959`)                                 |
| Fewer than 16 SBOMs, or a missing attestation, SBOM, or digest mismatch on verification                     | `bundle`, `verify`, or the draft verification in `release` fails before the release is public (`REQ-0964`) |
| Tag differs from root `Cargo.toml` version                                                                  | `.github/workflows/release.yml` stops before building server archives (`REQ-0953`)                         |
