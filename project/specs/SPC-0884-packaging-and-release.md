---
id: SPC-0884
artifact: spec
status: live
revised: 2026-12-30
states:
  [
    REQ-2043,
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
    REQ-9967,
    REQ-0967,
    REQ-9960,
    REQ-9961,
    REQ-0964,
    REQ-0965,
    REQ-0966,
    REQ-0797,
  ]
---

# Packaging and Publishing the Visual Studio Code Extension and the User Guide

## Status

| Field                | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Partially implemented** (Linux packaging of server release archives from natively built binaries, multi-platform VSIX packaging script, tagged GitHub release packaging, `.deb` and `.rpm` packaging for x64 and arm64, local unpublished VSIX packaging, and package content check are implemented; extension registry publishing is not)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Owning paths         | `crates/vlie-xtask/src/release/`, `crates/vlie-xtask/src/server_notices.rs`, `tools/server-notices.hbs`, `tools/third-party/server-notices/`, `about.toml`, `tools/package-server-archive.sh`, `tools/package-linux.sh`, `tools/verify-linux-packages.sh`, `tools/check-linux-package.sh`, `tools/linux-package.env`, `tools/release-smoke.sh`, `tools/release-smoke.ps1`, `tools/verify-release.sh`, `tools/verify-server-pair.sh`, `install.sh`, `install.ps1`, `editors/vscode/scripts/archive-platforms.ts`, `editors/vscode/scripts/package.ts`, `editors/vscode/scripts/package-local.ts`, `editors/vscode/scripts/release-assets.ts`, `editors/vscode/scripts/check-package.ts`, `editors/vscode/.vscodeignore`, `.github/actions/setup-release-toolchain/action.yml`, `.github/workflows/release-prepare.yml`, `.github/workflows/release-package.yml`, `.github/workflows/release.yml`, `.github/workflows/release-build.yml`, `.github/workflows/release-verify.yml`, `.github/workflows/release-publish.yml`, `guide/`, `.github/workflows/guide.yml`, `crates/vlie-xtask/src/guide.rs`, `crates/vlie-xtask/src/guide/` |

## Scope

This specification defines how the Visual Studio Code extension in
`editors/vscode/` is packaged into platform-specific and fallback
`.vsix` archives, built locally for unpublished testing, and checked for
forbidden artifacts. Runtime editor behavior belongs to `SPC-0882`, and
the server LSP contract belongs to `SPC-0880`. Pre-tag release
preparation is owned by `.github/workflows/release-prepare.yml`, shared
packaging of server archives, Linux packages, and `.vsix` files is owned
by `.github/workflows/release-package.yml`, and tagged optimized builds,
signing, attestations, final verification, and publication are owned by
`.github/workflows/release.yml`. It also defines how the user guide in
`guide/` is built, checked and published.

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
| Server release archives       | `.github/workflows/release-build.yml` builds and signs (when secrets exist) both executables natively, and `.github/workflows/release-package.yml` packages all 8 `vlie-<version>-<platform>` archives on Linux and writes `SHA256SUMS` for both release preparation and releases                                                                                                                                                                                                                                              |
| Linux packages                | `tools/package-linux.sh` repackages the glibc archives as `.deb` and `.rpm` for x64 and arm64 (`REQ-0967`)                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Multi-platform VSIX packaging | `editors/vscode/scripts/package.ts` and `scripts/release-assets.ts` verify `SHA256SUMS`, extract each executable pair, and build 8 platform `.vsix` packages (`REQ-0902`, `REQ-0950`, `REQ-0951`, `REQ-0960`)                                                                                                                                                                                                                                                                                                                  |
| Local unpublished VSIX build  | `editors/vscode/scripts/package-local.ts` (`npm run package:local`, `mise run //vscode:package:local`) builds a host-platform or fallback `-local.vsix` (`REQ-0962`, `REQ-0963`)                                                                                                                                                                                                                                                                                                                                               |
| Source installation           | `cargo install --locked --git https://github.com/vlie-dev/vlie --tag v<version> vlie vlied` builds and installs both executables from a release tag using the workspace's declared `rust-version`; no workspace crate is published to crates.io (`REQ-0966`)                                                                                                                                                                                                                                                                   |
| Package content check         | `editors/vscode/scripts/check-package.ts` rejects `.jar` files, bundled JDK/JRE binaries, `extensionDependencies`, and `extensionPack` (`REQ-0926`); a missing, SVG, non-PNG, or smaller-than-128-by-128 `icon` (dimensions read from the PNG IHDR chunk, `REQ-0958`); and any image or inline SVG element in the rendered `README.md` or `CHANGELOG.md` that `vsce` refuses: a non-HTTPS image, or an SVG image whose host (port included) is not in `vsce`'s trusted SVG source list or a GitHub workflow badge (`REQ-0959`) |

### Two-stage release pipeline

A release runs in two stages with the signed tag between them:

1. **Preparation (`.github/workflows/release-prepare.yml`):** started
   manually (`workflow_dispatch`) on a commit of `main` (or any ref at
   an ancestor commit of `origin/main`) before the tag exists. It
   compiles debug binaries only
   (`cargo build --locked -p vlie -p vlied -p vlie-xtask`) using the
   shared `.github/actions/setup-release-toolchain` action, with no
   optimization, no profile training, and no signing. It checks version
   agreement, rejects already-tagged versions, verifies changelog notes,
   a closed milestone with zero open issues, and CI status on that exact
   commit, runs source-only VS Code checks (`check-package`,
   `settings -- --check`, `assets -- --check`), calls
   `.github/workflows/release-package.yml`, and runs the local installer
   checks, Linux package lifecycle checks, and acceptance tests on the
   assembled debug distribution. It publishes nothing.
2. **Tag:** signed and pushed as `v<version>` on that exact `main`
   commit only after preparation passes.
3. **Release (`.github/workflows/release.yml`):** triggered by the `v*`
   tag push. Its `meta` job checks the signed tag, verifies the commit
   is an ancestor of `origin/main`, and requires a successful
   `release-prepare.yml` run for that exact commit (without filtering by
   branch name) before any build starts, failing with an error naming
   `.github/workflows/release-prepare.yml` when none exists and
   propagating any GitHub API error directly. It then calls
   `release-build.yml` (optimized `--profile dist` builds with PGO and
   BOLT using `.github/actions/setup-release-toolchain`, signing, and
   native smoke tests), the same shared `release-package.yml` workflow,
   build provenance and SBOM attestations, `release-verify.yml`
   (final-file checks), and `release-publish.yml` (draft, draft
   installer check, publication, and optional site and npm publishing).
   A manual `workflow_dispatch` run of `release.yml` remains available
   for testing changes to the optimized build itself and never
   publishes.

Each check belongs to exactly one stage, and packaging has a single
definition in `.github/workflows/release-package.yml` used by both
stages. Every matrix job uses `fail-fast: false` and every artifact
upload sets `overwrite: true`, so a failed job in either stage can be
re-run without repeating jobs that passed.

| Check                                                                                              | Stage              | Owning job                                                     |
| -------------------------------------------------------------------------------------------------- | ------------------ | -------------------------------------------------------------- |
| Workspace SemVer validation (`release-version numeric`) and unused tag check (`check-tags`)        | Preparation        | `release-prepare.yml` (`meta`)                                 |
| Shared version agreement across all editor and grammar manifests                                   | Preparation        | `release-prepare.yml` (`meta`)                                 |
| Changelog section and release notes presence (`release-notes notes`)                               | Preparation        | `release-prepare.yml` (`meta`)                                 |
| Milestone `v<version>` uniqueness, closed state, and zero open issues (`check-milestone`)          | Preparation        | `release-prepare.yml` (`meta`)                                 |
| Commit is an ancestor of `origin/main` and manual `ci.yml` passed on that exact commit             | Preparation        | `release-prepare.yml` (`meta`)                                 |
| VS Code package content, settings, and asset source checks                                         | Preparation        | `release-prepare.yml` (`check-vscode`)                         |
| Local installer selection, version/build-ID check, reinstall, corruption, and rollback             | Preparation        | `release-prepare.yml` (`verify-local-installers`)              |
| Linux `.deb` and `.rpm` install, upgrade from `0.0.0`, removal, and older-glibc refusal            | Preparation        | `release-prepare.yml` (`verify-linux-packages`)                |
| Linux acceptance scenario (CLI trust/sync/check, MCP callers, VS Code VSIX, Neovim E2E)            | Preparation        | `release-prepare.yml` (`acceptance`)                           |
| Server third-party notices, SBOMs, and executable bits inside archives                             | Packaging (shared) | `release-package.yml` (`package`)                              |
| Eight-archive completeness and `.sha256` / `SHA256SUMS` generation                                 | Packaging (shared) | `release-package.yml` (`checksums`)                            |
| Packaged VSIX notices, executable modes (`-rwx*` / `.exe`), and VSIX SBOMs                         | Packaging (shared) | `release-package.yml` (`vscode`)                               |
| Linux package glibc floor (`<= 2.35`) and shared library allowlist (`package-linux.sh`)            | Packaging (shared) | `release-package.yml` (`linux-packages`)                       |
| Bundle counts (8 archives, 8 VSIX, 8 signing records, 4 Linux packages, 16 SBOMs) and `SHA256SUMS` | Packaging (shared) | `release-package.yml` (`bundle`)                               |
| Tag matches `v<version>`, on `origin/main`, annotated verified signature                           | Release            | `release.yml` (`meta`)                                         |
| Successful `release-prepare.yml` run for the exact tagged commit                                   | Release            | `release.yml` (`meta`)                                         |
| Optimized `--profile dist` builds, PGO training, BOLT layout, and optional `measure`               | Release            | `release-build.yml` (`build`)                                  |
| Musl static linkage (`readelf`) and Alpine `--network none` smoke test                             | Release            | `release-build.yml` (`build`)                                  |
| macOS Developer ID signing and notarization; Windows Authenticode signing and check                | Release            | `release-build.yml` (`build`, `sign-windows`, `check-windows`) |
| Native CLI/LSP release smoke test and pair version/build-ID check on final binaries                | Release            | `release-build.yml` (`build`, `check-windows`)                 |
| Build provenance and CycloneDX SBOM attestations                                                   | Release            | `release.yml` (`provenance`, `sbom`)                           |
| Assembled bundle checksum, asset count, provenance, and SBOM attestation verification              | Release            | `release-verify.yml` (`verify`)                                |
| Downloaded macOS archive checksum, quarantine, Gatekeeper/notarization, pair, and smoke            | Release            | `release-verify.yml` (`verify-macos`)                          |
| Downloaded Windows archive checksum, Authenticode signature, pair, and smoke                       | Release            | `release-verify.yml` (`verify-windows`)                        |
| Optimized first-use timing benchmark (60-second cached budget and syntax-before-sync)              | Release            | `release-verify.yml` (`first-use`)                             |
| Source installation (`cargo install --locked --git ... vlie vlied`) on three systems               | Release            | `release-verify.yml` (`verify-cargo-install`)                  |
| Draft release upload and `tools/verify-release.sh` verification                                    | Release            | `release-publish.yml` (`draft`)                                |
| Native draft installer download, signed attestation verification, and final pair check             | Release            | `release-publish.yml` (`verify-installers`)                    |
| Public release `tools/verify-release.sh` verification                                              | Release            | `release-publish.yml` (`release`)                              |
| User guide link check, deployment, and live availability check                                     | Release            | `release-publish.yml` (`site`)                                 |
| `coc-vlie` bundle build, headless Vim E2E, npm trusted publish, and registry check                 | Release            | `release-publish.yml` (`npm-coc-vlie`)                         |

### Server release inputs

Release workflows build and install their pinned tools without restoring
or saving GitHub Actions caches. Jobs exchange their build outputs
through artifacts of the same run.

- **Version convention:** `cargo xtask release-version` validates the
  release version, derives its numeric part and stage, and classifies
  suffixed versions as pre-releases. `release-prepare.yml` checks that
  all editor and grammar manifests agree with the workspace version,
  that no existing version tag uses the same numeric version (including
  an already-tagged identical version), that the changelog section
  exists, that the `v<version>` milestone is closed with zero open
  issues, and that full CI passed on that exact `main` commit.
  `release.yml` checks that the pushed tag is signed and matches
  `v<version>` and that `release-prepare.yml` passed on that exact
  commit. The VS Code package manifest uses the numeric part in
  `version` and the full version in `vlieVersion`. The description,
  output log, and **Vlie: Show Version** command show the full version.
  VSIX packaging passes `--pre-release` for suffixed builds and uses the
  full version in archive lookups and asset names. The command accepts a
  version followed by `numeric`, `prerelease`, `stage`, `npm_tag`,
  `package`, `check-tags`, or `check-milestone`. `check-tags` reads
  version tags from standard input and rejects any tag that uses the
  same numeric version, including the exact same version.
  `check-milestone` reads paginated GitHub milestones JSON from standard
  input and requires a unique `v<version>` milestone in the `closed`
  state with zero open issues.

- **Archive matrix:** Both `release-prepare.yml` (debug builds) and
  `release-build.yml` (optimized `dist` builds) compile a `vlie` and
  `vlied` pair on each of eight native hosts, and the shared
  `release-package.yml` workflow produces eight server archives and
  `SHA256SUMS` (`REQ-9967`). VSIX targets `linux-x64` and `linux-arm64`
  consume the matching glibc archives. The Alpine targets consume the
  matching musl archives. Windows archives are `.zip` and the others
  `.tar.gz`. In the release stage, the client version lines and both
  build identities are checked after platform signing and again after
  extraction on macOS and Windows (`SPC-0750`).

### Linux packages

The `linux-packages` job runs
`tools/package-linux.sh <x64|arm64> <version> <archive-dir> <out-dir>`,
which checks the glibc archive against its `.sha256` file and builds
`vlie-<version>-linux-<arch>.deb` and `.rpm` with nfpm (the version
pinned in `mise.toml`) from the archive's files. Nothing is compiled
(`REQ-0967`).

| Property     | `.deb`                                        | `.rpm`                                             |
| ------------ | --------------------------------------------- | -------------------------------------------------- |
| Package name | `vlie`                                        | `vlie`                                             |
| Architecture | `amd64`, `arm64`                              | `x86_64`, `aarch64`                                |
| Dependencies | `libc6 (>= 2.35)`, `libgcc-s1`                | `glibc >= 2.35`, `libgcc`                          |
| Executables  | `/usr/bin/vlie`, `/usr/bin/vlied`             | `/usr/bin/vlie`, `/usr/bin/vlied`                  |
| License      | `/usr/share/doc/vlie/copyright`               | `/usr/share/licenses/vlie/LICENSE`                 |
| Notices      | `/usr/share/doc/vlie/THIRD-PARTY-NOTICES.txt` | `/usr/share/licenses/vlie/THIRD-PARTY-NOTICES.txt` |

A package records the version that
`xtask release-version <version> package` prints: the release version,
with a stage after `~` and its `-` written `.` (`0.0.2~pre.alpha`). The
script fails when a binary needs a glibc newer than the floor that
`tools/linux-package.env` sets for the packages and the container check
(2.35), or a shared library outside glibc and the GCC runtime, so the
declared dependencies cover what the binaries load. The packages carry
no package signature: `SHA256SUMS` and the attestations verify them. No
apt or dnf repository is hosted, so a user upgrades by installing the
newer release's package.

In `release-prepare.yml`, the `verify-linux-packages` jobs, one on each
architecture, run `tools/verify-linux-packages.sh`. In `debian:stable`,
`ubuntu:latest` and `fedora:latest` containers it installs a 0.0.0
package built from the same archive and upgrades to the release's
package. The package database must then record exactly the version that
`xtask release-version <version> package` prints and own both
executables, `vlie version` must match the release, and `vlied` must
start. Removing the package must leave neither executable, nor the
directory that holds the license and notices, not even as a dangling
link, nor a package record in any state. A package database that cannot
be read fails the check. In `debian:11` and `almalinux:9`, whose glibc
is older than the floor, the install must fail, name the floor as the
unmet `libc6` or `glibc` dependency, and leave none of those files or
records. A failure blocks release preparation and therefore tagging.

### Native artifact smoke test

Every `build` leg of `release-build.yml` runs the smoke test on its
native architecture after PGO and BOLT where applicable, after macOS
signing where configured, and before it uploads the pair. The Windows
build legs exercise their unsigned pairs. The musl legs verify both
executables' static linkage and run the smoke test in a native Alpine
container with networking disabled.

`cargo xtask release-smoke <binary>` (invoked directly, or through
`tools/release-smoke.sh <binary>` and
`tools/release-smoke.ps1 -Binary <binary>`, which dispatch to
`VLIE_XTASK` when a prebuilt `xtask` binary is supplied) runs the same
probe against a temporary project built from the embedded fixture in
`tools/test-fixtures/release-smoke/`. The probe requires
`vlie check --no-sync` to exit 1 with the expected type-mismatch error
for each Java and Kotlin source (`J08001` and `K08001`), excluding any
JSON skipped-extension notice from diagnostic comparison. The stdio
client requires a successful LSP `initialize`, sends `initialized`,
waits for the workspace indexing trace, then opens both files and pulls
their diagnostics. When a document pull returns
`-32802 ServerCancelled`, the probe resends it with a fresh request ID,
up to five total attempts per pull within the existing LSP session
deadline. Other error responses fail the probe. It requires each
expected error, a successful `shutdown` response, and an `exit` that
terminates the process with status 0. Either phase fails on timeout.
Both go through the daemon (`SPC-0755`): the probe clears inherited
opt-outs, gives the daemon a temporary directory of its own and an idle
time of 0, and requires from the daemon's log that it ran the check and
the session once each and has left.

`verify-macos` and `verify-windows` run the same probe on the binaries
they extract from the assembled archives, whether signed or unsigned. A
failed smoke test blocks publication (`REQ-9960`). The startup check
after a real registry installation remains the release evaluation in
`REQ-0961`.

### Release acceptance and first-use timing

In `release-prepare.yml`, the Linux `acceptance` job downloads the
assembled debug distribution and the `xtask-linux-x64-glibc` binary from
the preparation build. It runs the scenario in
`tools/acceptance/scenario.md` using `xtask release-acceptance`. Both
`install.sh` and `install.ps1` accept
`--assets <directory> --version <version>` to install a local candidate
into an empty home with checksum verification. Both Maven and Gradle
fixtures contain Java, Kotlin, a pinned library dependency and one type
error. The scenario prepares the Maven model dependencies in an isolated
local repository, retries with the editor harness mirror if Central
fails, and uses that repository offline. Gradle resolves its plugin and
dependencies online into the isolated Gradle home. Both projects declare
the Kotlin standard library (the Gradle Kotlin plugin adds it) and
target Java 21. The installed CLI grants trust, syncs and checks each
project for exactly that diagnostic. The same fixtures run in the
packaged Linux VSIX and in Neovim using the installed CLI, with the
shared editor harness. The MCP tool list and a read-only `vlie_eval`
caller query must identify the Java caller of the Kotlin function in
each project.

Also in `release-prepare.yml`, the `verify-local-installers` matrix runs
`xtask installer-smoke --assets dist <version>` on all six native
runners (plus offline `alpine:3.22` on both Linux architectures) to
verify local platform selection, checksum verification, installation,
version and engine startup, reinstallation, corrupted-archive rejection,
and pair preservation before any tag is created.

In `release-verify.yml`, the `first-use` job downloads the assembled
optimized distribution after `verify` validates its checksums and
attestations, and runs `xtask release-first-use` for Maven, Gradle, and
mixed Android projects with cold and cached build-tool dependencies. It
uploads the phase timings and enforces the 60-second cached diagnostic
budget and the syntax-before-sync invariant on the final optimized
binary (`REQ-2043`).

In `release-prepare.yml`, `meta` requires a unique GitHub milestone
whose title equals `v<version>`, whose state is `closed`, and whose
open-issue count is zero. `release.yml` requires that passing
preparation run before any optimized build starts, and passes its run ID
to `release-publish.yml` so the published release notes link the
acceptance run (`REQ-9960`, `REQ-0961`, `REQ-0966`). The `draft` job
requires `verify` (attestations, native archive verification,
`first-use`, and `verify-cargo-install`). The `release` job requires the
verified draft and the native draft installer checks
(`verify-installers`).

### Release preparation

`cargo xtask release-notes prepare` orders version tags by SemVer and
requires the highest tag to be an ancestor of `HEAD`. With a tag the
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
and grammar manifests, the Neovim plugin's `lua/vlie/version.lua`,
`vlie-skill-version` in every `skills/*/SKILL.md`, and their release
lockfiles.

`cargo xtask release-notes notes <version>` prints the body of that
version's changelog section and fails if the section is absent or empty.
All three release command families run in `vlie-xtask`, which links no
analysis crate.

### Release job hosts

Each step runs on the host it requires; a step that needs no particular
host runs on `ubuntu-24.04`. Every server binary compiles on a runner of
its own operating system, and none is cross-compiled. Both
`release-prepare.yml` and `release-build.yml` share the same
eight-platform matrix and install the pinned Rust channel from
`rust-toolchain.toml` and the target linker settings through
`.github/actions/setup-release-toolchain`. `release-prepare.yml` builds
debug binaries only
(`cargo build --locked -p vlie -p vlied -p vlie-xtask --target <target>`)
with no optimization and no profile training. `release-build.yml` builds
the client with
`cargo build --locked --profile dist -p vlie --target <target>` and
builds `vlied` with `--profile dist` twice: once instrumented to collect
a profile on the training projects, and once with that profile applied.
The Linux engines in `release-build.yml`, except `linux-x64-musl`, then
pass through BOLT. `SPC-0830` defines the passes. The training needs the
toolchain's `llvm-tools` component (`rustup component add llvm-tools`),
`mise` with the Java, Maven, and Gradle versions `mise.toml` pins to
prepare the training projects, and, on the BOLT legs, `bolt-20` and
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

| Job                                                                                      | Host                                                                                               | Requirement that fixes the host                                                                                                                       |
| ---------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `meta` (`release-prepare.yml` and `release.yml`), `check-vscode` (`release-prepare.yml`) | `ubuntu-24.04`                                                                                     | None                                                                                                                                                  |
| `build` (`release-prepare.yml`, debug legs)                                              | The runners in the table above                                                                     | Each target's C library, SDK, and linker for debug builds                                                                                             |
| `build` (`release-build.yml`, optimized Linux legs)                                      | The runners in the table above                                                                     | The target's C library and linker; the musl legs also run the pair in Alpine, and all four legs run the native smoke and version checks               |
| `build` (`release-build.yml`, optimized macOS legs)                                      | `macos-15-intel`, `macos-15`                                                                       | The Apple SDK, `codesign`, and `notarytool`, and running the native smoke and version checks                                                          |
| `build` (`release-build.yml`, optimized Windows legs)                                    | `windows-2025`, `windows-11-arm`                                                                   | A Windows host for the MSVC linker, Windows SDK, and unsigned pair smoke test                                                                         |
| `sign-windows`                                                                           | `windows-2025`                                                                                     | The Azure Artifact Signing action runs on x64 Windows                                                                                                 |
| `check-windows`                                                                          | `windows-2025`, `windows-11-arm`                                                                   | Checks version lines and the build identity of the signed pair on its own architecture and uploads `binary-<platform>`                                |
| `package` (`release-package.yml`)                                                        | `ubuntu-24.04`                                                                                     | None: builds the archive with `tools/package-server-archive.sh` and the server SBOM from the locked dependency graph                                  |
| `linux-packages` (`release-package.yml`)                                                 | `ubuntu-24.04`                                                                                     | None: repackages the glibc archives of both architectures with `tools/package-linux.sh`                                                               |
| `verify-local-installers` (`release-prepare.yml`)                                        | `ubuntu-24.04`, `ubuntu-24.04-arm`, `macos-15-intel`, `macos-15`, `windows-2025`, `windows-11-arm` | Exercises local `--assets` installation, reinstall, and corruption rejection on each native architecture, including offline Alpine on Linux           |
| `verify-linux-packages` (`release-prepare.yml`)                                          | `ubuntu-24.04`, `ubuntu-24.04-arm`                                                                 | Installs each architecture's packages in containers that run natively (`REQ-0967`)                                                                    |
| `acceptance` (`release-prepare.yml`)                                                     | `ubuntu-24.04`                                                                                     | Installs the Linux x64 glibc debug archive and runs the Linux x64 VSIX, Neovim, CLI, and MCP scenarios                                                |
| `checksums`, `vscode`, `bundle`, `provenance`, `sbom`, `verify`, `draft`, `release`      | `ubuntu-24.04`                                                                                     | None                                                                                                                                                  |
| `first-use` (`release-verify.yml`)                                                       | `ubuntu-24.04`                                                                                     | Installs the optimized Linux x64 glibc archive and runs the Maven, Gradle, and Android first-use timing benchmark                                     |
| `verify-macos` (`release-verify.yml`)                                                    | `macos-15-intel`, `macos-15`                                                                       | Gatekeeper, `codesign`, notarization, and smoke checks of the assembled archive on each architecture                                                  |
| `verify-installers` (`release-publish.yml`)                                              | `ubuntu-24.04`, `ubuntu-24.04-arm`, `macos-15-intel`, `macos-15`, `windows-2025`, `windows-11-arm` | Exercises draft-release download, signed attestation verification, and final binary start on each native architecture, including Alpine on Linux      |
| `verify-windows` (`release-verify.yml`)                                                  | `windows-2025`, `windows-11-arm`                                                                   | Opens each assembled `win32` archive on its own architecture and checks the build identity and smoke behavior, and verifies both signatures if signed |
| `verify-cargo-install` (`release-verify.yml`)                                            | `ubuntu-24.04`, `macos-15`, `windows-2025`                                                         | Exercises `cargo install --locked --git ... vlie vlied` into an empty root on each operating system and verifies the installed pair (`REQ-0966`)      |

A native `build` leg never creates an archive. Each build leg also
compiles `vlie-xtask` for its target and uploads it as
`xtask-<platform>` so downstream verification, acceptance, and
installer-smoke jobs run `release-smoke`, `release-acceptance`,
`release-first-use`, and `installer-smoke` without installing a Rust
toolchain. In `release-prepare.yml`, every leg uploads its debug pair
and `unsigned` status as `binary-<platform>`. In `release-build.yml`, a
Linux or macOS build leg uploads its final pair and signing status as
`binary-<platform>`, each Windows build leg uploads the unsigned pair,
`sign-windows` signs both pairs when configured and writes
`signing-status`, and each `check-windows` leg verifies the signed pair
for its own architecture and uploads `binary-<platform>`. A native job
does not rebuild another target, so a failed native step is retried by
re-running that job alone.

`release-package.yml` runs after the build jobs finish. Its `package`
job runs
`tools/package-server-archive.sh <platform> <version> handoff handoff/signing dist <rust-target>`
on each `binary-<platform>` artifact. A `.tar.gz` holds `vlie` and
`vlied` with mode `0755`, restored after artifact download. A Windows
`.zip` holds `vlie.exe` and `vlied.exe`, written by
`cargo xtask release-zip`, which stores deflated entries at the archive
root, accepts relative entry paths only, and fails on a missing file.
All archives also hold `LICENSE` and `THIRD-PARTY-NOTICES.txt` at the
root. The script writes `<platform>.signing` and the server SBOM beside
the archive using `cargo xtask release-sbom server`. Packaging, the
Alpine musl smoke checks (run in pinned `alpine:3.22` containers), and
release acceptance need no Python toolchain. The `checksums` job hashes
the archives. The SBOM lists both workspace packages and the normal
dependency closure of the engine, which includes the client library. The
native verification jobs check the extracted macOS and Windows pairs
before publication.

`cargo xtask server-notices` runs the pinned cargo-about generator
against the locked dependency graph of `vlied`, which includes the
`vlie` package, for the release target. It renders full license texts
and their crate names and versions. It also appends crate license,
NOTICE, and COPYRIGHT files, including those from vendored native
libraries, and the notices and license texts under `grammars/`. It
verifies that `about.toml` matches the license policy and crate
exceptions in `deny.toml`. The CI dependency-policy job runs notice
generation for all eight release targets. Generation fails if a linked
dependency lacks a license entry. SPDX fallback text for licenses other
than Apache-2.0 and BSL-1.0 requires original text or a version-specific
supplement under `tools/third-party/server-notices/` (`REQ-0965`). The
generator lists linked workspace crates beside the repository license
text.

### Multi-platform packaging (`npm run package`)

Bundling the platform's executable pair inside each target VSIX removes
a first-start install step and avoids a runtime network download that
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
- Extracts `vlie` and `vlied` (both with `.exe` on Windows) and
  `THIRD-PARTY-NOTICES.txt` into `server/`, setting mode `0755` on both
  executables on non-Windows platforms (`extractServer`, `REQ-0902`,
  `REQ-0952`),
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
release or network access beyond already-installed dependencies. Version
metadata comes from `cargo xtask release-version` with Cargo in offline
mode:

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
  `vlied.exe`) in the binary's directory, compares the client JSON build
  ID with the sibling engine’s `--build-id`, copies the pair to
  `server/vlie` and `server/vlied` (with `.exe` on Windows) with mode
  `0o755` on Unix, copies a nonempty adjacent `THIRD-PARTY-NOTICES.txt`
  into `server/` when present, or generates it offline for the
  platform’s Rust target with
  `cargo --locked xtask server-notices --offline`, run through mise’s
  installed cargo-about with `CARGO_NET_OFFLINE=true`, so it needs a
  Rust toolchain and cached Cargo dependencies, including those of
  `vlie-xtask`. It packages `vlie-<version>-<platform>-local.vsix`.
- **Without `--server`:** Removes `server/` and builds the fallback
  package `vlie-<version>-local.vsix`, which discovers `vlie` via
  `vlie.server.path` or `PATH`.
- **Content check:** After staging the bundled pair or removing the
  server directory for the fallback, both paths run
  `scripts/check-package.ts` before invoking `vsce`. A failed check
  stops packaging (`REQ-0926`, `REQ-0958`, `REQ-0959`).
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

### Neovim plugin distribution

The Neovim plugin is installed by hand from a GitHub release: the
directory `editors/neovim/` of the release's source archive, and `vlie`
and `vlied` from the release archive of the platform. The release
workflow publishes the plugin to no registry or repository of its own.
`editors/neovim/lua/vlie/version.lua` carries the workspace version
(`REQ-9965`), and the `meta` job of `release-prepare.yml` fails when it
differs.

### Source installation (`cargo install`)

Root `Cargo.toml` sets `publish = false` and declares `rust-version` in
`[workspace.package]`. Every workspace crate inherits
`rust-version.workspace = true`, and no crate is published to crates.io
(`REQ-0966`).

- **MSRV verification:** The `msrv` job of
  `.github/workflows/code-checks.yml` reads `rust-version` from
  `[workspace.package]`, installs that exact toolchain with `rustup`,
  sets `RUSTUP_TOOLCHAIN` to it, and runs
  `cargo build --locked -p vlie -p vlied`.
- **Release-tag installation:** Users install or upgrade both
  executables in one command with
  `cargo install --locked --git https://github.com/vlie-dev/vlie --tag v<version> vlie vlied`.
  Source builds have no PGO profile, BOLT layout, or release
  attestation.
- **Release verification:** The `verify-cargo-install` job of
  `.github/workflows/release-verify.yml` runs on `ubuntu-24.04`,
  `macos-15`, and `windows-2025`. It installs `vlie` and `vlied` into an
  empty temporary root using `--tag` on release tags (or `--rev` on
  manual dry runs) and runs `tools/verify-server-pair.sh` to verify that
  `vlie version` matches the release version and that `vlied` is beside
  it with the same build identity. A failure on any of the three systems
  blocks publication (`REQ-0966`).

### SBOMs and attestations

`cargo xtask release-sbom` writes CycloneDX 1.5 JSON (`REQ-0964`). The
`server` command inventories both workspace packages, `vlie` and
`vlied`, as roots of the distribution along with their normal
dependencies from
`cargo tree --locked -p vlied -e normal --target <target>`. It takes
each crate's license expression and `pkg:cargo` identifier from
`cargo metadata --locked --filter-platform <target>` and its checksum
from `Cargo.lock`. It decodes both tools' output as UTF-8. The `vsix`
command combines that server inventory with the packages in
`editors/vscode/package-lock.json` that are neither dev, `devOptional`,
nor optional, each with its `integrity` digest. Each inventory has a
`serialNumber` derived from its content, which the attest action
requires; equal content gets an equal number.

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

A `.deb` and an `.rpm` hold the binaries of their architecture's glibc
archive and share its inventory.

The `bundle` job requires all 16 inventories and 4 Linux packages, and
includes them and both installer scripts as release assets.

On every run, including a manual `workflow_dispatch` run, the
`provenance` job attests every digest listed in `SHA256SUMS` (the eight
archives, eight VSIX files and four Linux packages) with
`actions/attest-build-provenance`. One `sbom` job per VSIX target
attests that target's VSIX and its bundled archive against their
inventories with `actions/attest`, and the `linux-x64` and `linux-arm64`
jobs attest that architecture's packages against the glibc archive's
inventory. These jobs hold `id-token: write` and `attestations: write`.
The `verify` job then downloads the assembled assets and runs
`tools/verify-release.sh "$GITHUB_REF" dist <owner/repo>`, so a manual
run verifies attestations pinned to its own ref without publishing. Only
a signed tag run with a passing `release-prepare.yml` run continues to
`draft`, which needs `verify`, `first-use`, native archive verification,
and source-install verification (`verify-cargo-install`).

`tools/verify-release.sh <tag-or-ref> <dir> [<owner/repo>]` checks
`SHA256SUMS`, requires for each asset the exact record
`<sha256>  <name>` that `sha256sum` or `shasum -a 256` writes, so a
missing or malformed line fails, requires 8 archives, 8 VSIX files and 4
Linux packages, and for each asset runs `gh attestation verify` (GitHub
CLI 2.68 or later) against the repository, the `release.yml` signer
workflow, and the source ref (`refs/tags/<tag>` for a bare tag). It then
verifies the CycloneDX attestation and requires its predicate to equal
the published `.cdx.json` file. The `draft` job downloads the draft
assets and runs the script on them with `refs/tags/<tag>`. The
`verify-installers` job downloads `xtask-<platform>` (and
`xtask-<musl-platform>` on Linux) and runs `xtask installer-smoke` to
exercise downloading the installer and archive from the draft, verifying
the signed attestation, and confirming the final installed pair starts
on native Linux, macOS and Windows runners, including Alpine on both
Linux architectures. Local installer behavior (reinstallation, rejection
of a corrupted archive, and preservation of the installed pair) runs in
`release-prepare.yml` (`verify-local-installers`) using
`xtask installer-smoke --assets`. The offline installer tests exercise
both POSIX sh and PowerShell 7, including `--assets`, default release
selection, downgrade refusal, attestation availability and failure, and
preservation of the installed pair when staging or replacing the engine
fails. The `release` job requires the draft and installer checks to pass
before publication. After publication it runs the script on a fresh
download of the public release. The release notes end with a section
from `cargo xtask release-notes verification` that links the workflow
run and the repository's attestations and shows the verification
commands, and link the passing `release-prepare.yml` run as the
acceptance run.

A recipient verifies one download with
`gh attestation verify <asset> --repo vlie-dev/vlie --source-ref refs/tags/v<version>`
and the whole release by placing every asset and `SHA256SUMS` in one
directory and running `tools/verify-release.sh v<version> <directory>`.

### User guide site

The user guide is the Markdown tree `guide/src/`, which mdBook builds
into `target/guide/` as `guide/book.toml` says. `SUMMARY.md` lists the
pages, and an entry with no page fails the build. A page
`guide/src/<path>.md` is served at `https://vlie.dev/<path>`.
`mise.toml` pins mdBook and lychee.

`mise run guide-links` builds the site and runs lychee over the HTML
offline, so a link or fragment within the site that resolves to nothing
fails it. Links to other hosts are not checked.

`cargo xtask guide-test` runs the fenced blocks marked
`console verified` with the `vlie` of `--vlie` (by default
`target/debug/vlie`, with `vlied` beside it). The pages reach it by the
name `vlie` on `PATH`, so it must be an executable of that name with an
executable `vlied` beside it. Before the pages run, a copy of each
project is built (`mvn -B -q compile`, `gradle -q classes`), and a
project that does not build fails the run.

- Each page runs in a fresh copy of the Maven project and of the Gradle
  project under `guide/projects/`, its blocks in page order. Each run
  has its own home and XDG directories and no daemon. The Maven
  repository and the Gradle user home are shared by the whole run.
- A line that starts with `$ ` is a command for `sh`, continued while it
  ends with `\`. The lines after it are its marked output, which must
  match everything the command writes to stdout and stderr, apart from
  trailing whitespace. `...` matches any text, and a line of only `...`
  any number of lines. A command with no marked output may print
  anything.
- Every command exits 0, except that `exit=N` in the fence states the
  status of the block's last command. A command has ten minutes.
- The home of a page's run holds an existing `~/.vimrc`, Emacs
  `init.el`, Neovim `init.lua` and Helix `languages.toml`. A page whose
  commands leave one without its former contents fails.
- `VLIE_SOURCE` names the checkout, for the commands that install from
  it.
- A block marked `needs=PROGRAM` is skipped, and reported, when
  `PROGRAM` is not on `PATH`; with `VLIE_TEST_REQUIRE` set it fails the
  run.
- A verified block in a language other than `console`, a word other than
  `verified`, `exit=N` and `needs=PROGRAM` after a `console`, `sh`,
  `bash` or `shell` language, an empty `needs=`, a block with no
  command, and a guide with no verified block are errors.

Each directory under `editors/` has the setup page
`guide/src/editors/<name>.md`, listed in `SUMMARY.md` and linked from
the directory's `README.md` as `https://vlie.dev/editors/<name>`. Every
Markdown page under `guide/src/` other than `SUMMARY.md` is also listed
in `SUMMARY.md`. A page covers installing the client, pointing it at
`vlie`, opening a Maven or Gradle project, the client's settings and
troubleshooting; the README holds the client's details.
`cargo xtask guide-test` fails when a page, its `SUMMARY.md` entry or
its link is missing (both are Markdown link destinations, so text in a
comment or in code does not count), and a unit test of `vlie-xtask` runs
the same check. The pages run their setup in the editor where it runs
headless: the Neovim client attaching to the server, Helix's health
report with the repository's `languages.toml`, Eglot connecting through
`vlie.el` and shutting down the attached server before batch Emacs exits
(with a 60-second shutdown request deadline to allow indexing and store
persistence), Vim loading the ALE linters, coc.nvim running the server
through `coc-vlie` and the copy of the Sublime Text package. Installing
the VS Code and Zed extensions runs inside those editors and is not run.

The page `supported-platforms.md` states the platforms, language
versions, tested JDK, Gradle and Maven versions, editor minimums and
support window. Before it builds a project, `cargo xtask guide-test`
compares each table of the page with its sources, and fails on a
difference; a unit test of `vlie-xtask` runs the same comparison.

| Table                               | Sources                                                                                                                                                               |
| ----------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Operating systems and architectures | The `build` job of `release-build.yml`: every matrix entry, whose `target` must match its `platform`, its Linux runner's glibc and `MACOSX_DEPLOYMENT_TARGET`         |
| Languages                           | `MIN` and `LATEST` of `JavaVersion` and `KotlinVersion` in `vlie-common`                                                                                              |
| JDKs and build tools                | The `java`, `gradle` and `maven` pins of `mise.toml`, and the legacy Gradle and JDK `build-and-test.yml` installs                                                     |
| Editors                             | `engines.vscode`, the Neovim plugin's version check and `engines.coc` of `coc-vlie`; the clients with a `README.md` under `editors/` must be exactly those with a row |
| How long a release gets fixes       | The supported versions table of `SECURITY.md`, whose section links to the page                                                                                        |

`.github/workflows/guide.yml` runs the link check and the verified
commands against the `vlie` the commit builds, after installing Node.js,
Neovim, Vim, Emacs and Helix, with `VLIE_TEST_REQUIRE` set. `ci.yml`
calls it for a pull request that changes `guide/`, a
`.github/workflows/` file the page takes values from, `guide.yml`,
`mise.toml`, `SECURITY.md` or anything under `editors/`, for a merge
group that changes any of those, `ci.yml` or what the Rust checks read,
and for a full run. `nightly.yml` calls it each night.

The `site` job of `release-publish.yml` builds the site of the tagged
commit, checks its links and deploys it with GitHub Pages after the
`release` job, then requires `https://vlie.dev/getting-started` to
answer. It runs while the repository variable `PUBLISH_SITE` is `true`.
That needs GitHub Pages with the GitHub Actions source, the custom
domain `vlie.dev`, and a `github-pages` environment that admits `v*`
tags. A manual release run does not publish.

### Release upgrade notices

The `vlie-config::release` worker requests the public GitHub release
list over HTTPS (20 newest releases per page, with an 8 MiB response
limit), with no user identifier, project data or installed version
(`REQ-0797`). It chooses the greatest valid SemVer in each channel,
excluding draft releases. The user's configuration directory holds
`release-check.json` and an advisory lock. The worker records the
attempt before requesting the list, so concurrent CLI and language
server sessions share a 24-hour limit even when the request fails. The
request has a five-second timeout. The cached versions and the last
version announced for each channel suppress duplicate notices. The
notice gives the release tag link and installation command for
recognizable package-manager, Cargo or installer paths, or the release
download link. The worker makes no change to the installed binaries. All
lookup and state failures are silent. See `SPC-0770` for the opt-out
configuration.

## Failure paths

| Condition                                                                                                      | Behavior                                                                                                                       |
| -------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `--assets` lacks `SHA256SUMS` or any of the 8 archives                                                         | `scripts/package.ts` exits before packaging, naming missing files (`REQ-0953`)                                                 |
| Archive SHA-256 differs from `SHA256SUMS` (or missing entry)                                                   | `verifyArchive` throws before packaging, naming the archive (`REQ-0951`)                                                       |
| Server notice generation fails                                                                                 | Archive packaging exits before writing the archive (`REQ-0965`)                                                                |
| Server archive has missing or empty notices                                                                    | `scripts/package.ts` refuses to package that target (`REQ-0965`)                                                               |
| Local bundled server has an empty adjacent notice file, or offline generation fails when the file is absent    | `scripts/package-local.ts` exits before packaging and clears the staged server (`REQ-0962`, `REQ-0965`)                        |
| Local `--server` binary has no `vlied` beside it                                                               | `scripts/package-local.ts` exits before packaging and names the missing path (`REQ-0962`)                                      |
| Local `--server` binary reports a different version or invalid output                                          | `scripts/package-local.ts` exits before packaging and names both versions (`REQ-0963`)                                         |
| Package contains `.jar`, JDK/JRE binary, or extension dependencies                                             | `scripts/check-package.ts` fails before packaging (`REQ-0926`)                                                                 |
| Package icon is missing, SVG, or under 128 by 128 pixels, or an untrusted SVG is embedded                      | `scripts/check-package.ts` fails before packaging (`REQ-0958`, `REQ-0959`)                                                     |
| A packaged binary needs a newer glibc or an undeclared library, or a package fails its container check         | `linux-packages` fails packaging or `verify-linux-packages` fails release preparation, blocking tagging (`REQ-0967`)           |
| Fewer than 16 SBOMs, or a missing attestation, SBOM, or digest mismatch on verification                        | `bundle`, `verify`, or the verification in `draft` fails before the release is public (`REQ-0964`)                             |
| Broken internal link, or a table of contents entry with no page, in the user guide                             | `guide-links` fails in CI and in the `site` job, before anything is deployed                                                   |
| A source of the supported platforms page changes without the page                                              | `cargo xtask guide-test` fails, naming the section and both tables                                                             |
| A verified command's exit status or marked output changes                                                      | `cargo xtask guide-test` fails, naming the page, project and command                                                           |
| A directory under `editors/` lacks its guide page, `SUMMARY.md` entry or README link                           | `cargo xtask guide-test` fails, naming what is missing                                                                         |
| Tag differs from root `Cargo.toml` version or lacks a passing `release-prepare.yml` run on `main`              | `.github/workflows/release.yml` stops in `meta` before any build starts, naming `release-prepare.yml` (`REQ-0953`, `REQ-9960`) |
| Source install via `cargo install` fails on Linux, macOS, or Windows, or installed pair fails version/ID check | `verify-cargo-install` fails in `.github/workflows/release-verify.yml`, blocking publication (`REQ-0966`)                      |
