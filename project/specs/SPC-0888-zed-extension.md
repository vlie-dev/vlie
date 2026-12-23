---
id: SPC-0888
artifact: spec
status: live
revised: 2026-12-23
states: [REQ-8829]
---

# Zed extension: server launch and settings

## Status

| Field                | Value                                                                                                                                                                                                                            |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Partially implemented** — the extension starts `vlie lsp` for Java and Kotlin, resolves the binary, forwards settings, and builds to WebAssembly in CI. It ships no Tree-sitter queries, no task, and no registry publication. |
| Owning paths         | `editors/zed/` (`extension.toml`, `Cargo.toml`, `src/`, `languages/`, `tests/`, `mise.toml`), `tools/check-zed.py`, and `.github/workflows/zed.yml`.                                                                             |

## Scope

This specification defines the Zed extension's crate, its language server entry, binary resolution, settings forwarding, and CI checks. The contract between a client and `vlie lsp` belongs to `SPC-0880`, and the pinned Tree-sitter grammars to `SPC-0880`'s `grammars/tree-sitter/pins.toml`.

## Boundary

The extension is a thin client: it finds and starts the server and forwards settings, and holds no Java or Kotlin analysis. It lives in this repository under `editors/zed/`, which Zed's registry accepts as a subdirectory package, so it needs no mirror.

## The crate

`editors/zed/` is a Rust crate compiled to `wasm32-wasip2` against `zed_extension_api`. It sits outside the root Cargo workspace (its own `[workspace]` table), carries the workspace's exact `X.Y.Z` version in `extension.toml` and `Cargo.toml`, and holds the Apache-2.0 license.

- `extension.toml` declares the `vlie` language server for the `Java` and `Kotlin` languages, with language ids `java` and `kotlin`, and two grammars whose `repository` and `commit` are those of `grammars/tree-sitter/pins.toml`.
- `languages/java/config.toml` selects `.java` files and `languages/kotlin/config.toml` selects `.kt` and `.kts` files. Each holds only the grammar name, suffixes, comment markers and brackets.
- `src/release.rs` holds the release archive naming, free of the Zed API so unit tests cover it, and `src/lib.rs` implements the Zed extension traits.

## Starting the server

`language_server_command` resolves the binary in the order of `SPC-0880`:

1. **Configured path**: Zed's `lsp.vlie.binary.path`. `lsp.vlie.binary.arguments` replaces the default argument `lsp`, and `lsp.vlie.binary.env` is added to the worktree's shell environment.
2. **Exact-version release**: the archive `vlie-<version>-<platform>` (`.zip` for Windows, `.tar.gz` otherwise) of the GitHub release tagged `v<version>` for the extension's own version, never the latest release. It unpacks into `vlie-<version>-<platform>/` in the extension's working directory, and a binary already there is used with no network access.
3. **`PATH`**: `vlie` as the worktree's `which` finds it.

The platform comes from `zed::current_platform()`, which in remote development reports the remote host, so a remote host gets its own archive. The platform names are `darwin-{x64,arm64}`, `linux-{x64,arm64}-musl`, and `win32-{x64,arm64}`. Linux hosts get the statically linked `musl` build because the sandbox cannot detect the host's libc. A 32-bit x86 host has no archive.

The download needs the user's `download_file` capability (`granted_extension_capabilities`). Zed refuses the download without it, and the extension treats that refusal, a missing release or asset, and a network failure alike: the step is skipped, the installation status is cleared, and resolution continues with `PATH`. When no step yields a binary, the extension returns an error that names the unset path setting, the release version with the reason its step was skipped, `PATH`, and the release page.

## Settings

- `lsp.vlie.settings` is returned from `language_server_workspace_configuration` as is. Zed answers the server's `workspace/configuration` requests from it, so `{ "vlie": { "sync": "automatic" } }` sets `vlie.sync` (`SPC-0880`).
- `lsp.vlie.initialization_options` is returned from `language_server_initialization_options` as is, so the user sets `telemetry` and `trusted` (`REQ-0756`) there. Without it the server decides trust from the user's trust list (`SPC-0160`).

## CI

`.github/workflows/zed.yml` runs on changes to the extension, the grammar pins, the shared tool pins and the workflow, selected by `.github/workflows/ci.yml`. It checks formatting, Clippy with `-D warnings` for `wasm32-wasip2`, the crate's unit tests, the tests of `tools/check-zed.py`, and a release build to `wasm32-wasip2` with `RUSTFLAGS=-D warnings`. `tools/check-zed.py` fails when a grammar's `repository` or `commit` in `extension.toml` differs from `pins.toml`, when the two name different grammars, or when the version in `extension.toml` or `Cargo.toml` differs from the workspace's server version. `mise run //zed:ci` runs the same stages locally.

## Failure paths

- No binary found: `language_server_command` returns the error above and Zed reports it for the server.
- Download refused or failed: the extension continues to `PATH` and reports a failure only if `PATH` has no `vlie`.
- Unreadable `lsp.vlie` settings: the extension behaves as if none were set.
