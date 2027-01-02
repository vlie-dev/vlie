---
artifact: requirements
topic: release
revised: 2026-12-31
---

# Release requirements

## REQ-0950

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/package.test.ts]

Each distributed VS Code package MUST name a supported platform target
and contain the server binary for that target.

A platform-specific package provides a working server on installation
and allows VS Code to select the package for its workspace host.

## REQ-0951

- class: functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests: [editors/vscode/test/release-assets.test.ts]

The `vlie` binary bundled in each platform package MUST be the official
server release asset for that platform at the extension's version,
verified against the SHA-256 checksum published with that release.

The release pipeline compiles and signs each platform binary on a host
that the step requires, builds the archive from that binary on Linux,
and publishes its SHA-256 checksum alongside the archive, so bundling
only checksum-verified release assets ensures every package ships an
authentic, officially released server binary.

## REQ-0952

- class: functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [editors/vscode/test/release-assets.test.ts,
  editors/vscode/test/release-workflow.test.ts,
  tests/crates/vlie-xtask-tests/tests/it/release/vsix_public.rs,
  tests/crates/vlie-xtask-tests/tests/it/release_archives.rs]

The `vlie` binary in each platform package for macOS and Linux MUST
retain its executable permission bits once VS Code installs the package.

Packaging on Windows strips POSIX executable bits from archive entries,
which prevents the installed extension from launching the bundled server
on macOS or Linux.

## REQ-0953

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A release of the extension MUST NOT be published before the server
release of the same version has published a binary and checksum for
every platform the extension packages.

Each platform-specific extension package bundles the matching server
binary for that shared version, so publishing before all server release
assets are available would produce incomplete or inconsistent packages.

## REQ-0954

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [editors/vscode/test/package.test.ts,
  editors/vscode/test/release-workflow.test.ts]

A release tag `v<version>` MUST build every VS Code extension package of
that version. Pre-alpha packages MUST be distributed through GitHub
Releases. After the registry channel opens, each package MUST also be
published to each configured extension registry.

Triggering one release action per tag keeps all extension registries and
platform targets aligned on a single version.

## REQ-0955

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When registry publishing is enabled, each VS Code extension package MUST
be published to both the Visual Studio Marketplace and Open VSX under
one shared publisher ID that also serves as the Open VSX namespace,
tagged with its platform target.

Editors built on VS Code that cannot access the Visual Studio
Marketplace install extensions from Open VSX; because the Marketplace
publisher ID is permanent and Open VSX requires a matching namespace,
both registries must share the same identifier.

## REQ-0956

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Extension publishing MUST NOT use any long-lived registry token.

The release workflow authenticates to both the Visual Studio Marketplace
and Open VSX via OIDC trusted publishing rather than stored personal
access tokens.

## REQ-0957

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-xtask-release-tests/tests/release_contracts/npm.rs,
  tests/crates/vlie-xtask-tests/tests/it/release_workflow.rs,
  tests/crates/vlie-xtask-tests/tests/it/release.rs,
  editors/vscode/test/package.test.ts]

A suffixed release MUST be marked as a pre-release on GitHub and in any
registry that publishes it. npm MUST publish the full version under
`next` for pre-releases and `latest` for stable releases. VS Code MUST
use the numeric component in the package manifest and its pre-release
flag for suffixed versions. Package formats with a separate pre-release
encoding MUST use that format's notation.

## REQ-0958

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [editors/vscode/test/package-check.test.ts,
  editors/vscode/test/package-local.test.ts]

Each VS Code extension package MUST include a PNG icon of at least 128
by 128 pixels.

`vsce` rejects packages whose icon is an SVG image or smaller than 128
by 128 pixels.

## REQ-0959

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [editors/vscode/test/package-check.test.ts]

Each VS Code extension package's README and CHANGELOG MUST NOT contain
any SVG image except from a badge provider trusted by the Visual Studio
Marketplace.

`vsce` refuses to publish a package that embeds a user-provided SVG
image.

## REQ-0960

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A VS Code extension release MUST NOT include a package for the `web`
platform target.

A web extension cannot spawn a native language server process, so
publishing a `web` package would let users install a non-functional
extension.

## REQ-0961

- class: non-functional
- status: approved
- revised: 2026-12-26
- verification: evaluation
- tests: [editors/vscode/scripts/e2e.ts,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/acceptance.rs,
  tests/crates/vlie-xtask-tests/tests/it/release_workflow.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/smoke.rs]

Before each release, verify that the bundled Vlie server starts after
installation from the release channel on macOS, Windows, Linux with
glibc, and Alpine Dev Containers on x64 and ARM64. Record the results in
the release.

Platform security controls such as macOS Gatekeeper and quarantine
attributes, Windows SmartScreen, and remote-host target resolution can
block or mis-select a bundled native binary unless tested against a real
Marketplace install.

The native binary smoke tests provide pre-publication evidence that the
server can analyze a project and answer an LSP client. The installed
VSIX checks in SPC-0880 exercise Maven and Gradle projects on the three
desktop platforms. The release-channel install evaluation also exercises
editor asset selection and host security controls.

## REQ-0962

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [editors/vscode/test/package-local.test.ts,
  editors/vscode/scripts/e2e.ts]

A single repository command MUST build an installable VSIX package on a
developer's machine from a local `vlie` binary and its sibling `vlied`
without requiring a published server release, an extension registry, or
network access beyond already-installed dependencies.

Providing a self-contained local packaging command lets contributors
build and test the VS Code extension before or outside of an automated
release.

## REQ-0963

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [editors/vscode/test/package-local.test.ts]

A local VSIX build MUST refuse to bundle a `vlie` binary whose reported
`vlie version` differs from the extension's version. The build MUST also
reject a missing sibling `vlied` or a pair with different build IDs.

Because the extension emits a version-mismatch warning only for an
externally supplied server, bundling a mismatched binary would silently
run an incompatible server without alerting the user.

## REQ-9960

- class: functional
- status: approved
- revised: 2026-12-31
- verification: judgement
- verifier: person
- tests:
  [tests/crates/vlie-xtask-release-tests/tests/release_contracts/archive.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/smoke.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/publish.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/installer_smoke.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/notes.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/bundle.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/readiness.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/checksums.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/tools.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/version.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/commands.rs]

A release MUST run in two stages separated by the signed `v<version>`
tag. Before the tag is set, a manual release preparation workflow on a
commit of `main` MUST check manifest version agreement, reject
already-tagged or reused numeric versions, verify changelog notes, a
closed `v<version>` milestone with zero open issues, and a passing CI
run on that exact commit, run VS Code package source checks, build debug
binaries for all eight platforms without optimization or profile
training, assemble the distribution through the shared packaging
workflow, and run the local installer smoke tests (confirming version,
matching client and engine build IDs, reinstall, and corrupted-archive
rejection), Linux package lifecycle checks, and the Linux acceptance
scenario (installing the assembled candidate, trusting, syncing, and
checking mixed Java and Kotlin Maven and Gradle projects, verifying
dependency navigation and diagnostics in VS Code and Neovim, and
querying a Kotlin function's Java caller through MCP).

When a tag `v<version>` whose version is the workspace version is
pushed, the release workflow MUST require a successful preparation run
on that exact `main` commit before starting any build, then publish a
GitHub release holding, for each of `linux-x64-glibc`,
`linux-arm64-glibc`, `linux-x64-musl`, `linux-arm64-musl`, `darwin-x64`,
`darwin-arm64`, `win32-x64` and `win32-arm64`, the archive
`vlie-<version>-<platform>.tar.gz`, or `.zip` for a `win32` platform,
with both `dist`-profile executables, `vlie` and `vlied`, at its root,
beside a `<archive>.sha256` file for each archive and one `SHA256SUMS`
covering the archives, the eight native VSIX packages, and the four
Linux packages.

Before publication, the release workflow MUST exercise each of the eight
optimized release binaries on its native architecture by running the
paired executables. The client MUST report the expected Java and Kotlin
diagnostics through `vlie check --no-sync` with exit status 1 and
through LSP stdio diagnostic pulls after initialization. It MUST
complete LSP shutdown and exit with status 0. The macOS and Windows
verification jobs MUST repeat the smoke test on the binaries extracted
from the assembled archives. The workflow MUST also repeat the Linux
package lifecycle checks and the Linux acceptance scenario on the final
files. The probe and workflow wiring are covered by
[the release smoke tests](../../tests/crates/vlie-xtask-tests/tests/it/release_smoke.rs).

The release MUST include POSIX and PowerShell installers that select the
host archive, verify its checksum, and install the paired binaries. Both
MUST support an explicit version, destination, and local `--assets`
directory, upgrade on repeated invocation, and require an explicit
version to downgrade. By default they MUST select the newest versioned
release and never a nightly build, and they MUST support selecting the
newest nightly build and a nightly build by its date. A failed staging
or engine replacement MUST preserve the installed pair. Preparation
local installer smoke tests MUST confirm the version, matching sibling
build IDs, reinstall, and reject a corrupted archive; native draft
installer smoke tests MUST confirm download from the draft, signed
attestation verification, and the installed final pair's version and
matching build IDs. See
[installer tests](../../tests/crates/vlie-xtask-tests/tests/it/installers.rs)
and
[installer smoke checks](../../crates/tools/vlie-xtask-release/src/release/installer_smoke.rs).
Release notes MUST link the passing preparation acceptance run.

The nightly run on `main` MUST publish its release builds as a
pre-release when every part passed that has to. A failed corpus check,
comparison with the compilers, performance measurement or fuzz target
MUST NOT stop the publication, and one that is cancelled or times out
counts as failed. A failure of any other part, such as a test, a build
or an editor, MUST stop it, and so MUST a report that can't read the
results of the run. The text of the pre-release MUST name what failed,
and the run itself MUST stay failed. A run MUST delete the builds past
the newest seven also when it publishes none. The rule is covered by
[the tests of the nightly workflow](../../tests/crates/vlie-xtask-tests/tests/it/nightly_workflow.rs)
and
[those of its commands](../../tests/crates/vlie-xtask-tests/tests/it/nightly_workflow/channel.rs).

The packaging workflow selects the official server archive for each VSIX
target. Checksums bind the packaged binary to its release archive and
let users verify the published files.

## REQ-0964

- class: functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [editors/vscode/test/release-workflow.test.ts,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/installer_smoke.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/notes.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/sbom.rs,
  tests/crates/vlie-xtask-tests/tests/it/installers.rs,
  tests/crates/vlie-xtask-tests/tests/it/installers/channels.rs,
  tests/crates/vlie-xtask-tests/tests/it/installers/smoke.rs,
  tests/crates/vlie-xtask-tests/tests/it/release.rs,
  tests/crates/vlie-xtask-tests/tests/it/release/sbom_public.rs,
  tests/crates/vlie-xtask-tests/tests/it/release_workflow.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/publish.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/bundle.rs]

A published release MUST include a CycloneDX SBOM for each server
archive and each VSIX package, and a signed attestation that binds each
archive and VSIX digest to the release workflow run and each SBOM to its
asset. The `draft` job MUST verify the downloaded draft assets with
`tools/verify-release.sh` before the `release` job makes the release
public.

The installers MUST verify the archive against the published SHA-256
checksum and verify its build attestation with authenticated GitHub CLI
2.68 or later. If attestation verification is unavailable, they MUST
report checksum-only verification. An attempted attestation verification
that fails MUST reject the installation.

A checksum alone shows that a download matches a published file, not
what the file contains or which workflow produced it. A recipient can
verify the build origin and the inventory of the binary or extension
they install.

## REQ-0965

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-xtask-tests/tests/it/release_archives.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/server_notices.rs,
  editors/vscode/test/release-assets.test.ts,
  editors/vscode/test/package-local.test.ts,
  editors/vscode/test/package.test.ts, .github/workflows/policies.yml,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/archive.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/zip_archive.rs]

Every server archive and VSIX that bundles the server MUST include
`THIRD-PARTY-NOTICES.txt` beside the server executable. It MUST identify
each linked crate and include its license text, applicable crate
notices, and bundled grammar notices. Dependency-policy CI MUST fail if
the notices cannot be generated for any release target.

## REQ-0966

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-xtask-tests/tests/it/release_workflow.rs,
  .github/workflows/code-checks.yml, .github/workflows/release.yml]

A tagged release `v<version>` MUST be installable from source in one
command with
`cargo install --locked --git https://github.com/vlie-dev/vlie --tag v<version> vlie vlied`,
placing `vlie` and `vlied` together in the target root with matching
build identities and `vlie version` matching the tag, without publishing
any workspace crate to crates.io. `[workspace.package]` MUST declare
`rust-version` for the oldest supported Rust toolchain, every workspace
crate MUST inherit it, CI MUST build `vlie` and `vlied` with that
declared toolchain, and release verification MUST exercise
`cargo install` into an empty root on Linux, macOS, and Windows before
publication.

Supporting `cargo install` from the release tag gives Rust users and
platforms without a prebuilt archive a verified source-install and
upgrade path while keeping internal workspace crates unpublished.

## REQ-9961

- class: non-functional
- status: approved
- revised: 2026-12-22
- verification: judgement
- verifier: person
- tests:
  [tests/crates/vlie-xtask-release-tests/tests/release_contracts/archive.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/macos.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/pair.rs]

When the repository holds a platform's signing secrets, the release
workflow MUST sign each `darwin` binary with a Developer ID Application
identity under the hardened runtime and have Apple notarize it, and sign
each `win32` binary with Authenticode and a trusted timestamp. Before a
release publishes, the workflow MUST download the assembled `darwin-x64`
archive on an Intel Mac and the `darwin-arm64` archive on an Apple
Silicon Mac, confirm the archive checksum, and confirm that the binary
runs `vlie version`. For a signed binary, the workflow MUST quarantine
it first and confirm that its signature verifies under the hardened
runtime, comes from a Developer ID Application identity, and is
notarized. The workflow MUST record an unsigned binary as not verified.
The workflow MUST verify each signed `win32` archive after assembly and
before publication with `tools/verify-windows-release.ps1`, against its
checksum and the expected signer, and link the run and result from the
release notes.

Gatekeeper refuses to run an unsigned, unnotarized binary that a browser
downloaded, and SmartScreen warns before one runs on Windows, so an
unsigned server either fails to start or asks the user to trust it.
Verifying the bytes that ship, on each architecture, gives recipients
the same result the release records.

## REQ-9964

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person
- tests:
  [tests/crates/vlie-xtask-release-tests/tests/release_contracts/macos.rs]

When the repository holds none of a platform's signing secrets (such as
macOS Developer ID / notarization credentials or Windows Authenticode
credentials), the release workflow MUST still build that platform's
binary unsigned and emit a workflow warning naming that platform.

Allowing unsigned builds when signing secrets are absent keeps dry runs
and fork builds functional before signing certificates are configured,
while the explicit per-platform warning prevents an unsigned release
from shipping unnoticed.

## REQ-0967

- class: functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [.github/workflows/release-acceptance.yml,
  .github/workflows/release-package.yml,
  .github/workflows/release-prepare.yml,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/linux.rs,
  tests/crates/vlie-xtask-tests/tests/it/linux_packages.rs,
  tests/crates/vlie-xtask-tests/tests/it/release_workflow.rs]

Each release MUST publish a `.deb` and an `.rpm` for x64 and arm64,
holding the binaries of that architecture's published glibc archive, not
a second compile. A package MUST install `vlie` and `vlied` in
`/usr/bin` with the license, declare the minimum glibc version as a
dependency, and be covered by `SHA256SUMS`, a CycloneDX SBOM and signed
attestations. Before the release tag is set, release preparation MUST
install, upgrade, and remove both architectures' packages in current
Debian, Ubuntu and Fedora containers, with `vlie version` matching the
release, and MUST check that a system with an older glibc refuses them
and names the required version. The release MUST repeat these checks on
the final packages before it publishes them.

Debian, Ubuntu, Fedora and RHEL users expect a native package, which
records its files and removes them cleanly, and a refusal at install
time is clearer than a binary that fails to start.
