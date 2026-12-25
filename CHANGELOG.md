# Changelog

All notable changes to Vlie will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/),
and this project adheres to [Semantic Versioning](https://semver.org/).

Before 1.0, a release (`0.0.N-pre-alpha` or minor) may break a public
surface (diagnostic codes, `.vlie.toml`, the command line, output
schemas, extension APIs, LSP custom requests) only with an entry under a
**Breaking** heading in its section.

## [Unreleased]

### Breaking

- Vlie is two binaries: the `vlie` command runs `vlied`, the engine
  beside it. Install both from one build in the same directory; a lone
  `vlie`, or one beside a `vlied` of another build, reports a broken
  installation. `vlie version --json` also prints `build_id`.

### Fixed

- Formatting keeps the space between a Java varargs `...` and the
  parameter name.
- A Kotlin interface written first in a supertype list counts among the
  inherited members, so its unimplemented members are reported.
- Signature help works in a Kotlin call that has a trailing lambda.
- The language server no longer publishes type errors for unresolved
  names while it is still indexing and loading the classpath.
- `vlie check` exits `2` for a project path that is missing or is not a
  directory, instead of reporting a clean run.

### Added

- Completion offers override stubs in Java and Kotlin class bodies, and
  named arguments in Kotlin calls.
- `vlie run` and `vlie eval` run read-only Starlark scripts over a
  workspace, and `vlie mcp` serves them to agents. The bundled script
  `deprecated-callers` lists the callers of deprecated declarations.
- `vlie check`, `run`, `eval`, `fmt`, `sync`, `trust` and `lsp` run in a
  background `vlied`, started on first use and gone after ten minutes
  without a client. Set `[daemon] idle_timeout_secs` in
  `~/.config/vlie/config.toml` to change the time, or pass `--no-daemon`
  (`VLIE_NO_DAEMON=1`) to do without it.
- `vlie daemon start`, `status`, `list`, `evict`, `gc` and `stop` manage
  the local daemon, including graceful shutdown and foreground
  operation.
- Vim integration: the `coc-vlie` extension for coc.nvim, published to
  npm with each release, and ALE linters for `vlie check` and
  `vlie lsp`.

### Changed

- Windows release binaries are signed with Authenticode through Azure
  Artifact Signing and a trusted timestamp, and the release workflow
  verifies the signed archives before publishing.
  `tools/verify-windows-release.ps1` verifies a downloaded archive.
- The language server's default `[analysis].memory_limit` is 1907 MiB
  instead of 476 MiB, so it keeps more analysis results in memory on
  large workspaces.

### Known issues

- The v0.0.1 Alpine x64 and ARM64 VSIX packages have not been installed
  and verified in Dev Containers.

## [0.0.1] - 2026-12-21

First public pre-alpha of Vlie, a native language server and
command-line analyzer for Java and Kotlin.

### Added

- `vlie check` reports diagnostics in text, JSON, and SARIF. Use
  `vlie fmt --check` to verify formatting in CI.
- `vlie lsp` serves diagnostics, navigation, completion, formatting,
  rename, and selected code actions over LSP for Java and Kotlin.
- `vlie sync --trust` imports modules, compiler options, classpaths, and
  generated source roots from Maven and Gradle projects, including mixed
  workspaces and Android debug variants. Analysis uses the imported
  model.
- Java analysis and formatting cover Java 8–25. The Kotlin frontend
  parses and checks language versions through 2.4. Compiler-oracle
  suites compare selected cases with `javac` and `kotlinc` as coverage
  expands.
- Starlark rules and the bundled Lombok extension support custom
  analysis.
- GitHub release assets include a server archive and a platform-specific
  VSIX for Windows, macOS, and Linux on x64 and ARM64. Linux has
  separate glibc and musl builds. Each VSIX bundles the matching server
  for its workspace host.

### Security

- Updated the VS Code test toolchain to `cross-spawn` 7.1.2 and
  `serialize-javascript` 7.1.5 while retaining the VS Code 1.91 test
  host.
