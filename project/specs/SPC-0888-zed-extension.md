---
id: SPC-0888
artifact: spec
status: live
revised: 2026-12-31
states: [REQ-8829, REQ-0797]
---

# Zed extension: server launch and settings

## Status

| Field                | Value                                                                                                                                                                                                                                                                             |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Partially implemented** — the extension starts `vlie lsp` for Java and Kotlin, resolves the binary, forwards settings, and builds to WebAssembly in CI. It contributes the sync task and documents format on save. It ships no Tree-sitter queries and no registry publication. |
| Owning paths         | `editors/zed/` (`extension.toml`, `Cargo.toml`, `src/`, `languages/`, `mise.toml`), `crates/tools/vlie-xtask-verify/src/check_zed.rs`, and `.github/workflows/editor-zed.yml`.                                                                                                    |

## Scope

This specification defines the Zed extension's crate, its language
server entry, binary resolution, settings forwarding, and CI checks. The
contract between a client and `vlie lsp` belongs to `SPC-0880`, and the
pinned Tree-sitter grammars to `SPC-0880`'s
`grammars/tree-sitter/pins.toml`.

## Boundary

The extension is a thin client: it finds and starts the server and
forwards settings, and holds no Java or Kotlin analysis. It lives in
this repository under `editors/zed/`, which Zed's registry accepts as a
subdirectory package, so it needs no mirror.

## The crate

`editors/zed/` is a Rust crate compiled to `wasm32-wasip2` against
`zed_extension_api`. It sits outside the root Cargo workspace (its own
`[workspace]` table), carries the workspace's full version, including
any stage suffix, in `extension.toml` and `Cargo.toml`, and holds the
Apache-2.0 license.

- `extension.toml` declares the `vlie` language server for the `Java`
  and `Kotlin` languages, with language ids `java` and `kotlin`, and two
  grammars whose `repository` and `commit` are those of
  `grammars/tree-sitter/pins.toml`.
- `languages/java/config.toml` selects `.java` files and
  `languages/kotlin/config.toml` selects `.kt` and `.kts` files. Each
  holds only the grammar name, suffixes, comment markers and brackets.
- `languages/java/semantic_token_rules.json` and
  `languages/kotlin/semantic_token_rules.json` style the legend entries
  beyond LSP 3.17 (`SPC-0880`).
- `src/release.rs` holds the release archive naming, `src/resolve.rs`
  the matching-release pair lookup behind a `Host` trait, and
  `src/settings.rs` the command and the forwarded settings. None of them
  use the Zed API directly, so unit tests run them against fakes.
  `src/lib.rs` implements the Zed extension traits and the `Host` over
  Zed.

## Starting the server

The server is found as follows:

- **Configured path** (first): Zed's `lsp.vlie.binary.path`. Zed
  resolves it itself and never calls the extension, so the process
  starts with only the user's `lsp.vlie.binary.arguments` and
  `lsp.vlie.binary.env`. The user sets `arguments` to `["lsp"]` with the
  path, or Zed runs a bare `vlie`.

When the path is unset, `language_server_command` resolves the rest:

- **Exact-version release** (second): the archive
  `vlie-<version>-<platform>` (`.zip` for Windows, `.tar.gz` otherwise)
  of the GitHub release tagged `v<version>` for the extension's own
  version, never the latest release. It unpacks into
  `vlie-<version>-<platform>/` in the extension's working directory, and
  a binary already there is used with no network access. The archive
  unpacks into a staging directory `vlie-<version>-<platform>.partial/`
  first, the binary is made executable there, and the directory is
  renamed into place only then, so a download that stops part way leaves
  no binary to reuse. A failed attempt removes its staging directory,
  and the next start downloads again. The extension verifies that both
  `vlie` and `vlied` exist as non-empty regular files in the cache or
  staged release directory and makes both executable. The API does not
  expose a workspace trust decision or initialize response. Automatic
  resolution therefore uses the release pair in the extension's own
  working directory. Users choose a system installation explicitly by
  setting the absolute `lsp.vlie.binary.path` after inspecting its
  protocol. The API supports Zed hosts predating native worktree trust.
  `lsp.vlie.settings.vlie.server.source` accepts `auto` and `bundled`
  for the matching release path, or `system` to require an explicit
  binary path and refuse downloads with an error naming
  `lsp.vlie.binary.path`, `lsp.vlie.binary.arguments` (`["lsp"]`),
  `lsp.vlie.settings.vlie.server.source`, and the `v<version>` release
  URL.

The platform comes from `zed::current_platform()`, which in remote
development reports the remote host, so a remote host gets its own
archive. The platform names are `darwin-{x64,arm64}`,
`linux-{x64,arm64}-musl`, and `win32-{x64,arm64}`. Linux hosts get the
statically linked `musl` build because the sandbox cannot detect the
host's libc. A 32-bit x86 host has no archive.

The command's arguments are `lsp.vlie.binary.arguments`, else `lsp`, and
its environment is the worktree's shell environment with
`lsp.vlie.binary.env` over it (matching keys case-insensitively on
Windows). The extension sets `VLIE_BUNDLED_SERVER=1` on its
matching-release command (replacing any existing entry) to suppress
server release notices (`REQ-0797`). The downloaded archive is not
checked against its published `.sha256` file, because Zed unpacks it
without handing it to the extension, so the download relies on HTTPS and
the exact release tag.

The download needs the user's `download_file` capability
(`granted_extension_capabilities`). Zed refuses the download without it,
and the extension treats that refusal, a missing release or asset, and a
network failure alike: the step is skipped, the installation status is
cleared, and resolution returns an error. When no step yields a pair,
the extension returns an error that names the release version with the
reason its step was skipped, the release page, and the
`lsp.vlie.binary.path` and `lsp.vlie.binary.arguments` settings.

## Settings

- `lsp.vlie.settings` is returned from
  `language_server_workspace_configuration` as is. Zed answers the
  server's `workspace/configuration` requests from it, so
  `{ "vlie": { "sync": "automatic" } }` sets `vlie.sync` (`SPC-0880`).
- `lsp.vlie.initialization_options` is returned from
  `language_server_initialization_options` as is, so the user sets
  `telemetry` and `trusted` (`REQ-0756`) there. Without it the server
  decides trust from the user's trust list (`SPC-0160`).

## Refactoring input

Zed's extension API can't answer a custom server request, so the client
declares no `experimental.vlieInputRequest`. The server withholds an
action whose provider requires the input prompt (such as Java change
signature), uses each option's default for other actions, and refuses a
refactoring with an option that has none (`SPC-0370`).

## Format on save, sync and library documents

- **Format on save**: the extension adds no formatter. Zed formats
  through the language server when a language sets
  `"formatter": "language_server"`, and `editors/zed/README.md`
  recommends that with `"format_on_save": "on"` for `Java` and `Kotlin`.
  Zed does not request `textDocument/willSaveWaitUntil`, so
  `vlie.formatOnSave` (`SPC-0880`) has no effect in Zed.
- **Sync task**: `languages/java/tasks.json` and
  `languages/kotlin/tasks.json` each define the task
  `Vlie: sync project`, which runs `vlie sync` with `$ZED_WORKTREE_ROOT`
  as its working directory. A Zed task cannot read the binary the
  extension resolved, so it runs `vlie` from `PATH`, which a downloaded
  binary is not on. `vlie sync` refuses an untrusted folder (`REQ-0756`,
  `SPC-0160`) by the user's trust list, which
  `initialization_options.trusted` does not change. The running server
  does not watch `.vlie/project.json`, so the user restarts the language
  server after the task.
- **Library documents**: the extension handles no URIs. Zed's client
  does not declare `workspace.textDocumentContent` and opens only URIs
  that convert to a file path, so Zed receives the server's read-only
  `file:` copies under `<cache>/vlie/library` (`SPC-0880`), never
  `vlie-lib:` URIs, and go-to-definition into a JDK or Maven class opens
  one.

## CI

The `checks` job of `.github/workflows/editor-zed.yml` runs nightly and
on the changes that `SPC-0880` lists, to which `grammars/tree-sitter/`,
`cargo xtask check-zed`, the root `Cargo.toml` and
`rust-toolchain.toml`, this specification, and the release workflows
add. It runs `mise run //zed:format`, `lint`, `test`, `parity`, and
`build`, the stages of `mise run //zed:ci`: formatting, `--locked`
Clippy with `-D warnings` for `wasm32-wasip2`, the crate's `--locked`
unit tests, the Zed policy tests of the `verify_contracts_api` target in
`vlie-xtask-verify-tests`, `cargo xtask check-zed`, and a `--locked`
release build to `wasm32-wasip2` with `RUSTFLAGS=-D warnings`.
`cargo xtask check-zed` fails when a grammar's `repository` or `commit`
in `extension.toml` differs from `pins.toml`, when the two name
different grammars, or when the version in `extension.toml`,
`Cargo.toml` or `Cargo.lock` differs from the workspace's server
version. The editor CI and development tooling unit test subject run the
Zed policy contracts in
`tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/policy_api.rs`.

## Failure paths

- No binary found: `language_server_command` returns the error above and
  Zed reports it for the server.
- Download refused or failed: the extension removes the staging
  directory and reports the failure.
- Unreadable `lsp.vlie` settings: the extension behaves as if none were
  set.
