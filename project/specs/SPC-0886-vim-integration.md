---
id: SPC-0886
artifact: spec
status: live
revised: 2026-12-31
states: [REQ-8830, REQ-9967, REQ-0797]
---

# Vim integration: coc.nvim extension and ALE linters

## Status

| Field                | Value                                                                                                                                                                                                                                         |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented**                                                                                                                                                                                                                               |
| Owning paths         | `editors/vim/` (`coc-vlie/`, `ale/`, `test/`, `mise.toml`), `.github/workflows/editor-vim.yml`, the `npm-coc-vlie` job of `.github/workflows/release-publish.yml`, and the `run_vim` scope of `crates/tools/vlie-xtask-verify/src/verify.rs`. |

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
`lib/index.js`, `LICENSE`, `README.md` and `package.json`, plus the
eight platform archives and their SHA-256 sidecars in `server/`. It
requires coc.nvim `^0.0.82` and carries the workspace's full version,
including any stage suffix.

- **Activation**: `java` and `kotlin` filetypes and the `vlie.sync`,
  `vlie.restart` and `vlie.openBuildFile` commands. The language client
  also selects `*.kts` files.
- **Workspace root**: the manifest's `rootPatterns` for both filetypes
  are `.vlie.toml`, `settings.gradle(.kts)`, `pom.xml`,
  `build.gradle(.kts)` and `.git`, so the server's root is the project
  and not Vim's working directory.
- **Server lookup**: follows `SPC-0880`. The user-level configured path
  comes first; trusted roots permit project pins and compatible system
  pairs before the matching release. A candidate requires the sibling
  engine and a compatible `version --json` inspection, except for remote
  protocol negotiation. When no pair is accepted, coc-vlie reports the
  searched locations and release page.
- **Release installation**: the extension uses a working cache entry
  first. For a missing or incomplete cache entry, it selects the
  matching archive from the npm package or fetches that exact archive
  and checksum from GitHub if absent. After checking SHA-256, it
  extracts both executables into a temporary directory, checks the
  client version, and renames the directory into storage keyed by
  version and platform. `vlie.server.download: false` disables the
  GitHub fetch and still allows installation from the bundled archive.
  The fetch runs `curl`, so it honors the proxy variables and the
  system's certificates. The matching-release server launches with
  `VLIE_BUNDLED_SERVER=1` so the server does not check for newer
  releases (`REQ-0797`).
- **Protocol negotiation**: range 2–13. Incompatible candidates produce
  a warning and resolution continues. The initialize feature lists
  control custom commands and settings. `vlie.info` displays the running
  version, source and daemon. An incompatible initialize protocol stops
  the client and retries the release in auto mode for a local system
  candidate; an incompatible remote initialize result reports an error.
- **Settings**: `schema/settings.schema.json` records
  `vlie lsp --settings-schema`, and `package.json` declares exactly its
  keys plus the client's own `vlie.enable`, `vlie.server.path`,
  `vlie.server.download`, `vlie.server.env`, `vlie.server.source`,
  `vlie.server.trustedRoots` and `vlie.daemon.address`. Only advertised
  schema keys answer `workspace/configuration` and are sent on change. A
  wrong-typed value is left out. `vlie.server.path` and
  `vlie.server.env` are read from user settings only, as are source,
  trusted roots and daemon address. A non-empty `vlie.daemon.address`
  overrides `VLIE_DAEMON_ADDRESS` and `VLIE_DAEMON_ADDR` in the server
  environment, while an empty value leaves the environment in charge.
  `vlie.sync: "automatic"` takes effect only when the user settings set
  it.
- **Trust**: installation discovery requires every workspace root in the
  user-only list `vlie.server.trustedRoots`. The extension validates
  absolute string entries, resolves filesystem aliases, and compares
  canonical roots. The extension sends no
  `initializationOptions.trusted`, so the server decides from the user's
  trust list (`SPC-0160`).
- **Commands**: `vlie.showReferences` is handled in the client and opens
  coc.nvim's references list; malformed arguments open nothing.
  `vlie.sync` sends the current document's URI when the caller gives no
  argument. `vlie.restartServer` stops and starts the server process,
  and `vlie.showOutput` shows its log. The other server commands run as
  `SPC-0880` states.

- **Refactoring input**: the extension declares
  `experimental.vlieInputRequest` and answers `vlie/inputRequest` with
  `window.requestInput`. coc.nvim answers an empty string for a
  dismissed input, so an empty answer ends the refactoring (`SPC-0370`).
  ALE runs no code action that needs a value.
- **Semantic highlighting**: the client middleware for `full`,
  `full/delta` and `range` semantic tokens links the highlight groups
  `SPC-0880` states before coc.nvim applies a result. It holds a copy of
  the server's legend, because the server registers semantic tokens
  after `initialize`.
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

- **`vlie`** runs `vlie check --format json --quiet --limit 0` on the
  project root when ALE lints a saved file. A `--limit` in
  `g:ale_vlie_check_options` replaces `--limit 0`, and the line that
  counts what it left out becomes a warning at line 1. The linter keeps
  the records of the current buffer and turns zero-based UTF-16 ranges
  into one-based lines and byte columns. The JSON skipped-extension
  notice becomes a warning at line 1, and its matching stderr warning is
  ignored to avoid duplication. Other non-record output, with no
  diagnostic for the buffer, becomes one error at line 1. When
  `vlie_lsp` is selected for the filetype, this linter does not run.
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
- The `checks` and `plugins` jobs of `.github/workflows/editor-vim.yml`
  run the same stages and also fail when the recorded settings schema
  differs from the built server's. `SPC-0880` lists the changes that
  select them, to which this specification and the release workflows
  add. The full runs and the nightly run include them. The `checks` job
  saves the npm downloads on `main`, and `plugins` only reads them.
- `ale#vlie#FindProjectRoot` returns the nearest folder that holds
  `.git`, as a folder or as the file of a worktree or a submodule, for a
  file outside any build.
- Publishing to npm is off until the repository variable `PUBLISH_NPM`
  is `true`. Until then users build the extension from a checkout and
  add its folder to Vim's `runtimepath`.
- When it is on, on a signed `v<version>` tag, the `npm-coc-vlie` job of
  `release-publish.yml` runs after the GitHub release is public. It
  checks the release archives, packs them into `coc-vlie`, and drives
  the packed extension in headless Vim using its bundled Linux x64 pair,
  and publishes that same file with `cargo xtask release publish-npm`.
  Manual runs and pull requests publish nothing.
- A stable version publishes under npm's `latest` dist-tag, which
  `:CocInstall coc-vlie` installs. A suffixed version publishes under
  `next` (`REQ-6064`, `REQ-0957`) and is installed by naming its full
  version, `:CocInstall coc-vlie@<version>`.
- npm authenticates the job by OIDC trusted publishing, configured on
  npm for this repository's `release.yml`, so no registry token is
  stored (`REQ-0956`). npm attaches provenance.
- The script skips a version the registry already holds, stops on any
  registry error other than not found, rejects a successful response
  naming a different version, and checks that the version installs from
  the registry, that the served tarball is the tested one and, after
  publishing, that the dist-tag names it. Pack output must name a
  regular tarball inside the isolated scratch directory.
