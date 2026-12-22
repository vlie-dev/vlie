---
id: SPC-0884
artifact: spec
status: live
revised: 2026-12-22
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
    REQ-9961,
    REQ-0964,
  ]
---

# Packaging and Publishing the Visual Studio Code Extension

## Status

| Field                | Value                                                                                                                                                                                                                                                                                      |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state | **Partially implemented** (server release archives, multi-platform VSIX packaging script, tagged GitHub release packaging, local unpublished VSIX packaging, and package content check are implemented; extension registry publishing is not)                                              |
| Owning paths         | `tools/release-sbom.py`, `tools/verify-release.sh`, `editors/vscode/scripts/package.ts`, `editors/vscode/scripts/package-local.ts`, `editors/vscode/scripts/release-assets.ts`, `editors/vscode/scripts/check-package.ts`, `editors/vscode/.vscodeignore`, `.github/workflows/release.yml` |

## Scope

This specification defines how the Visual Studio Code extension in `editors/vscode/` is packaged into platform-specific and fallback `.vsix` archives, built locally for unpublished testing, and checked for forbidden artifacts. Runtime editor behavior belongs to `SPC-0882`, and the server LSP contract belongs to `SPC-0880`. Building and signing the eight Rust `vlie` archives is owned by `.github/workflows/release.yml`.

## Boundary

This specification governs the owning workspace crate(s) listed in `## Status`. Callers interact exclusively through the public traits, Salsa queries, and data structures documented in `## Behaviour`; cross-layer dependencies follow the workspace layer hierarchy enforced by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Packaging surface

| Surface                       | Implementation                                                                                                                                                                                    |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Server release archives       | `.github/workflows/release.yml` builds and signs (when secrets exist) all 8 `vlie-<version>-<platform>` archives plus `SHA256SUMS` on `v*` tags and `workflow_dispatch` dry runs                  |
| Multi-platform VSIX packaging | `editors/vscode/scripts/package.ts` and `scripts/release-assets.ts` verify `SHA256SUMS`, extract binaries, and build 8 platform `.vsix` packages (`REQ-0902`, `REQ-0950`, `REQ-0951`, `REQ-0960`) |
| Local unpublished VSIX build  | `editors/vscode/scripts/package-local.ts` (`npm run package:local`, `mise run //vscode:package:local`) builds a host-platform or fallback `-local.vsix` (`REQ-0962`, `REQ-0963`)                  |
| Package content check         | `editors/vscode/scripts/check-package.ts` rejects `.jar` files, bundled JDK/JRE binaries, `extensionDependencies`, and `extensionPack` (`REQ-0926`)                                               |

### Server release inputs

- **Version convention:** The extension shares the server's plain `major.minor.patch` version (both root `Cargo.toml` and `editors/vscode/package.json`; `REQ-6000, REQ-6018`). During GitHub-only pre-alpha, `0.0.N` denotes a pre-release. Afterwards odd minor numbers designate pre-releases and even minor numbers designate releases.
- **Archive matrix:** The release workflow produces eight native server archives and `SHA256SUMS`. VSIX targets `linux-x64` and `linux-arm64` consume the matching `linux-*-glibc` archives. `alpine-x64` and `alpine-arm64` consume the matching `linux-*-musl` archives. The other targets use the server archive's target name. Windows archives are `.zip` and the others `.tar.gz`. Each binary is verified with `vlie version` and `vlie --version` after platform signing, a signed `win32` archive is verified with `tools/verify-windows-release.ps1` against its checksum and the expected signer before publication, and both macOS archives are checked again after download on an Intel and an Apple Silicon Mac before publication (`REQ-9961`). Signature and notarization checks apply to signed binaries; an unsigned one gets the checksum and version checks and is recorded as not verified.

### Multi-platform packaging (`npm run package`)

Bundling the platform's `vlie` binary inside each target VSIX removes a first-start install step and avoids a runtime network download that fails offline or behind corporate proxies.

`editors/vscode/scripts/package.ts` takes `--assets <dir> [--out <dir>]` (default `out/`) and performs the following steps:

1. Reads `version` from `editors/vscode/package.json` and requires `SHA256SUMS` plus all eight `vlie-<version>-<platform>.{zip,tar.gz}` archives in `--assets`.
2. Parses `SHA256SUMS` (`parseChecksums` in `scripts/release-assets.ts`) and verifies the SHA-256 digest of every archive (`verifyArchive`, `REQ-0951`).
3. For each of the eight platforms in `PLATFORMS` (`REQ-0960` — no `web` target):

- Clears `editors/vscode/server/`,
- Extracts only `vlie` (or `vlie.exe` on Windows) into `server/`, applying `chmod 0o755` on non-Windows platforms (`extractBinary`, `REQ-0902`, `REQ-0952`),
- Runs `vsce package --no-dependencies --target <platform> --out <out>/vlie-<version>-<platform>.vsix`.

1. Removes `editors/vscode/server/` in a `finally` block. GitHub pre-alpha releases attach all eight platform packages to the same release as the server archives (`REQ-0950`).

Packaging and publishing constraints for these artifacts:

- All eight platform `.vsix` packages must be built on Linux (`ubuntu-24.04`) because packaging on Windows drops executable bits and `vsce` and VS Code preserve on-disk file modes (`REQ-0952`).
- Because `ovsx` reads only publisher and name from a `.vsix`, each platform publish call to Open VSX must pass `--target <platform>` explicitly (`REQ-0954`, `REQ-0955`).

`editors/vscode/.vscodeignore` excludes everything except `dist/extension.cjs`, `server/**`, `syntaxes/**`, `language-configuration/**`, `package.json`, `README.md`, `LICENSE`, and `CHANGELOG.md`.

### Local unpublished packaging (`npm run package:local`)

`editors/vscode/scripts/package-local.ts` (`REQ-0962`, `REQ-0963`) builds an unpublished `.vsix` locally with no server release and no network access beyond installed npm dependencies:

- **With `--server <path>`:** Executes `<path> version` and fails unless stdout matches `vlie <version>` for `package.json`'s `version`, naming both versions on mismatch (`checkVersion`, `REQ-0963`). Refusing a version-mismatched `--server` binary preserves the invariant that a bundled binary always matches the extension's version (since `REQ-6000, REQ-6018` only warns on unbundled binaries); developers testing an ahead-of-version server use the fallback package with `vlie.server.path`. Maps the host `process.platform` / `process.arch` (using an `alpine-*` target when `/etc/alpine-release` exists) via `localPlatform`, copies the binary to `server/vlie` (or `server/vlie.exe`) with mode `0o755`, runs `scripts/check-package.ts`, and packages `vlie-<version>-<platform>-local.vsix`.
- **Without `--server`:** Removes `server/` and builds the fallback package `vlie-<version>-local.vsix`, which discovers `vlie` via `vlie.server.path` or `PATH`.
- **Naming, cleanup, and isolation invariants:**
- `-local` appears only in the output `.vsix` file name, never in `package.json`'s `version`, because VS Code and the Marketplace require plain `X.Y.Z` and changing the version would break the shared-version check (`REQ-6000, REQ-6018`).
- `editors/vscode/server/` is removed in a `finally` block on both success and failure so a later `vsce package` cannot pick up a stale binary, and `editors/vscode/.gitignore` ignores `*.vsix` and `server/`.
- Local packaging stays separate from CI dry runs so the release workflow never accepts unsigned or unreleased binaries; revisit only if frequent releases make local builds unused for a month.

### SBOMs and attestations

`tools/release-sbom.py` writes CycloneDX 1.5 JSON (`REQ-0964`). The `server` command inventories the normal dependency closure of the `vlie` package for one Rust target from `cargo metadata --locked --filter-platform`, with each crate's license expression, `pkg:cargo` identifier, and the checksum recorded in `Cargo.lock`. The `vsix` command combines that server inventory with the production packages of `editors/vscode/package-lock.json` (dev, optional, and bundled-away packages excluded), each with its `integrity` digest. Each `build` job writes `vlie-<version>-<platform>.cdx.json` beside its archive, and the `vscode` job writes `vlie-<version>-<platform>.vsix.cdx.json` beside each package. The `bundle` job requires all 16 inventories and publishes them as release assets.

On a signed tag run only, the `provenance` job attests every digest listed in `SHA256SUMS` (the eight archives and eight VSIX files) with `actions/attest-build-provenance`, and one `sbom` job per platform attests that platform's archive and VSIX against their inventories with `actions/attest-sbom`. These jobs hold `id-token: write` and `attestations: write`; the `release` job needs all of them. Before it makes a draft public, `release` downloads the draft assets and runs `tools/verify-release.sh <tag> <dir> <owner/repo>`, and it runs the same script on a fresh download after publication. The script checks `SHA256SUMS`, requires 8 archives and 8 VSIX files, and for each asset runs `gh attestation verify` against the repository, the `release.yml` signer workflow, and the `refs/tags/<tag>` source ref. It then verifies the CycloneDX attestation and requires its predicate to equal the published `.cdx.json` file.

A recipient verifies a download with the same procedure: download the assets and `SHA256SUMS` of a release into one directory, authenticate `gh`, and run `tools/verify-release.sh v<version> <directory>`. A single asset verifies with `gh attestation verify <asset> --repo vlie-dev/vlie`.

## Failure paths

| Condition                                                                               | Behavior                                                                               |
| --------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| `--assets` lacks `SHA256SUMS` or any of the 8 archives                                  | `scripts/package.ts` exits before packaging, naming missing files (`REQ-0953`)         |
| Archive SHA-256 differs from `SHA256SUMS` (or missing entry)                            | `verifyArchive` throws before packaging, naming the archive (`REQ-0951`)               |
| Local `--server` binary reports a different version or invalid output                   | `scripts/package-local.ts` exits before packaging and names both versions (`REQ-0963`) |
| Package contains `.jar`, JDK/JRE binary, or extension dependencies                      | `scripts/check-package.ts` fails before packaging (`REQ-0926`)                         |
| Fewer than 16 SBOMs, or a missing attestation, SBOM, or digest mismatch on verification | `bundle` or `tools/verify-release.sh` fails and the release stays a draft (`REQ-0964`) |
| Tag differs from root `Cargo.toml` version                                              | `.github/workflows/release.yml` stops before building server archives (`REQ-0953`)     |
