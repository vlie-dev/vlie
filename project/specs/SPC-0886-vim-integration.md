---
id: SPC-0886
artifact: spec
status: live
revised: 2026-12-24
states: [REQ-8830]
---

# Vim integration: coc.nvim extension and ALE linters

## Status

| Field                | Value                                                                                                                                                                                                             |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented**                                                                                                                                                                                                   |
| Owning paths         | `editors/vim/` (`coc-vlie/`, `ale/`, `test/`, `mise.toml`), `.github/workflows/vim.yml`, the `npm-coc-vlie` job of `.github/workflows/release.yml`, and the `run_vim` scope of `crates/vlie-xtask/src/verify.rs`. |

## Scope

This specification defines the two ways Vim uses Vlie: the `coc-vlie`
extension for coc.nvim and the ALE linters. The contract between a
client and `vlie lsp` belongs to `SPC-0880`, `vlie check` output to
`SPC-0750` and `SPC-0760`, and workspace trust to `SPC-0160`.

## Boundary

Both are thin clients: they start `vlie` and map its answers onto Vim,
and hold no Java or Kotlin analysis.

## The coc.nvim extension

`editors/vim/coc-vlie/` is the npm package `coc-vlie`, installed with
`:CocInstall coc-vlie`. The published tarball holds one bundled
`lib/index.js`, `LICENSE`, `README.md` and `package.json`. It requires
coc.nvim `^0.0.82` and carries the workspace's full version, including
any stage suffix.

- **Activation**: `java` and `kotlin` filetypes and the `vlie.sync`,
  `vlie.restart` and `vlie.openBuildFile` commands. The language client
  also selects `*.kts` files.
- **Workspace root**: the manifest's `rootPatterns` for both filetypes
  are `.vlie.toml`, `settings.gradle(.kts)`, `pom.xml`,
  `build.gradle(.kts)` and `.git`, so the server's root is the project
  and not Vim's working directory.
- **Server lookup**, in the order of `SPC-0880`: the user-level
  `vlie.server.path`; the `v<version>` release; `vlie` on `PATH`. A
  candidate must print `vlie <version>` from `vlie version`. When none
  does, the extension starts nothing and reports every place searched
  and the release page.
- **Release download**: the archive for the platform
  (`linux-{x64,arm64}-{glibc,musl}`, `darwin-{x64,arm64}`,
  `win32-{x64,arm64}`) is checked against its `.sha256` file, only the
  binary is unpacked, its version is checked, and it is moved into the
  extension's storage, keyed by version and platform, in one rename. A
  cached binary is used with no network access.
  `vlie.server.download: false` turns downloads off.
- **Cache repair**: a cached binary that doesn't print the extension's
  own version is downloaded again and replaces the broken copy.
- **Version mismatch**: a server from the setting or `PATH` whose major
  or minor version differs from the extension's, or that reports none,
  is warned about once per activation and keeps running (`REQ-9968`).
- **Settings**: `schema/settings.schema.json` records
  `vlie lsp --settings-schema`, and `package.json` declares exactly its
  keys plus the client's own `vlie.enable`, `vlie.server.path`,
  `vlie.server.download` and `vlie.server.env`. Only the schema's keys
  answer `workspace/configuration` and are sent on change. A wrong-typed
  value is left out. `vlie.server.path` and `vlie.server.env` are read
  from user settings only, and `vlie.sync: "automatic"` takes effect
  only when the user settings set it.
- **Trust**: the extension sends no `initializationOptions.trusted`, so
  the server decides from the user's trust list (`SPC-0160`).
- **Commands**: `vlie.showReferences` is handled in the client and opens
  coc.nvim's references list; malformed arguments open nothing.
  `vlie.sync` sends the current document's URI when the caller gives no
  argument. `vlie.restartServer` stops and starts the server process,
  and `vlie.showOutput` shows its log. The other server commands run as
  `SPC-0880` states.

- **Sync failure prompts**: The client displays the server's error with
  **Show Log** and **Retry**. **Show Log** opens the same Vlie output
  channel as `vlie.showOutput`. The client returns the selected action
  to the server, which handles **Retry** through the workspace trust
  gate.

## ALE

`editors/vim/ale/` goes on Vim's `runtimepath` and defines two linters
for `java` and `kotlin`. The selection is read as ALE reads it: a
buffer-local `b:ale_linters` List, else its Dictionary, else
`g:ale_linters`, per dot-separated filetype.

- **`vlie`** runs `vlie check --format json --quiet` on the project root
  when ALE lints a saved file. It keeps the records of the current
  buffer and turns zero-based UTF-16 ranges into one-based lines and
  byte columns. Output that is not a record, with no finding for the
  buffer, becomes one error at line 1. When `vlie_lsp` is selected for
  the filetype, this linter does not run.
- **`vlie_lsp`** runs `vlie lsp` over stdio, only when selected.
  `g:ale_vlie_settings` supplies the `vlie` settings section, limited to
  the server's schema keys, and `g:ale_vlie_telemetry` the telemetry
  initialization option.

The project root is the nearest directory holding `.vlie.toml`, a Gradle
or Maven build file or `.git`, else the file's directory.
`g:ale_vlie_executable` names the binary (default `vlie`), and
`g:ale_vlie_check_options` adds arguments to `vlie check`.

## Verification and release

- `mise run ci:vim` checks formatting, lint and types, runs the unit
  tests, checks the package and settings, and runs
  `editors/vim/test/run.sh`: ALE in both modes and the packed extension
  in coc.nvim, in headless Vim against a server built from the checkout,
  with pinned ALE and coc.nvim releases.
- `.github/workflows/vim.yml` runs the same stages and also fails when
  the recorded settings schema differs from the built server's. `ci.yml`
  calls it on merge groups and Dependabot pull requests for changes to
  `editors/vim/`, this specification, `SPC-0880`, `mise.toml`, `ci.yml`,
  `vim.yml` or `release.yml`, and on the full runs.
- On a signed `v<version>` tag, the `npm-coc-vlie` job of `release.yml`
  runs after the GitHub release is public. It builds `coc-vlie`, drives
  the packed tarball in headless Vim against the released Linux x64
  server, and publishes that same file with `tools/publish-coc-vlie.sh`.
  Manual runs and pull requests publish nothing.
- A stable version publishes under npm's `latest` dist-tag, which
  `:CocInstall coc-vlie` installs. A suffixed version publishes under
  `next` (`REQ-6064`, `REQ-0957`) and is installed by naming its full
  version, `:CocInstall coc-vlie@<version>`.
- npm authenticates the job by OIDC trusted publishing, configured on
  npm for this repository's `release.yml`, so no registry token is
  stored (`REQ-0956`). npm attaches provenance.
- The script skips a version the registry already holds, stops on any
  registry error other than not found, and checks that the version
  installs from the registry, that the served tarball is the tested one
  and, after publishing, that the dist-tag names it.
