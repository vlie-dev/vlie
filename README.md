# Vlie

[![Website](https://img.shields.io/badge/guide-vlie.dev-blue)](https://vlie.dev)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
[![CI](https://github.com/vlie-dev/vlie/actions/workflows/ci.yml/badge.svg)](https://github.com/vlie-dev/vlie/actions/workflows/ci.yml)

Vlie is a fast, memory-efficient native code intelligence platform for
Java® and Kotlin® — with compiler-accurate diagnostics, navigation,
formatting, verified refactorings, and scripting across your editor,
CLI, CI, and coding agents, and no JVM at runtime.
[Install Vlie](#install-and-quick-start) in one command, sync a Maven,
Gradle, or Bazel project, and run `vlie check` — or follow
[Getting started](guide/src/getting-started.md).

## Why Vlie

- **Fast and light on memory:** starts fast with bounded memory and no
  JVM on the analysis path.
- **Java and Kotlin together:** resolves types, calls, overrides,
  navigation, and renames across both languages in one workspace,
  verified against `javac` and `kotlinc`.
- **One engine everywhere:** shares analysis, formatting, and diagnostic
  settings across your editor, terminal, CI, and coding agents.
- **Warm across Git worktrees:** shares cached indexes across sibling
  worktrees so new branches and parallel agent checkouts open warm
  without cross-talk.
- **CLI and scripting for CI and agents:** incremental checks on changed
  files and their dependents, SARIF/GitHub/GitLab reports, Starlark
  queries and bulk transforms, and bundled Lombok support.
- **Safe refactorings and coding-agent setup:** previews diffs and
  verifies edits before writing with rollback on failure, and wires MCP,
  Agent Skills, and post-edit hooks with `vlie agent setup`.

## Example

```console
$ vlie check
src/main/java/Broken.java:2:17: error[J08001]: Incompatible types: 'String' cannot be converted to 'int'. Convert the value, or change the declared type.

$ vlie rename p.Shape#area surface
# previews the cross-language Java + Kotlin diff; pass --apply to write atomically

$ vlie agent setup
# connects MCP, Agent Skills, and optional post-edit hooks to detected coding agents
```

## Status: pre-alpha

Vlie is in active pre-alpha development (started May 28, 2026).

| Area        | Available today                                                                                                     | Still in progress                                          |
| ----------- | ------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Java        | Analysis, formatting, and version checks for Java 8–27                                                              | Broader `javac` diagnostic parity                          |
| Kotlin      | Parsing and version checks for Kotlin 2.0–2.5 (reads libraries from 1.0+), smart casts, opt-in checks, Java interop | Broader `kotlinc` diagnostic and type-inference parity     |
| Build tools | Trusted Maven, Gradle, and Bazel (7–9) sync, mixed workspaces, and Android debug variants                           | Additional Bazel rule families and build layouts           |
| Editors     | LSP navigation, completion, diagnostics, formatting, rename, and selected quick fixes                               | Broader refactoring support and more verified environments |
| Automation  | JSON, SARIF, GitHub Actions, and GitLab reports; Starlark scripts and transforms; MCP server and agent setup        | Broader extension APIs and repository rules in check/LSP   |
| Extensions  | Bundled Lombok 1.18, custom Starlark scripts and transforms, WebAssembly extension runtime                          | Broader framework modeling                                 |

## Install and quick start

Install `vlie` and `vlied` on Linux or macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/install.sh | sh
```

On Windows (PowerShell 7 or later):

```powershell
Invoke-RestMethod https://raw.githubusercontent.com/vlie-dev/vlie/main/install.ps1 | Invoke-Expression
```

In the root of a Maven, Gradle, or Bazel project you trust, sync the
build model and check the project:

```sh
vlie sync --trust
vlie check
```

To connect a coding agent, run `vlie agent setup` (see
[Coding agents and MCP](guide/src/coding-agents.md)). For Linux
packages, Cargo installs, and release verification, see
[Getting started](guide/src/getting-started.md).

## Support

| Category    | Supported                                                                                                                                                                                                                                                               | Guide                                                                |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| Java        | Java 8–27 (including Java 25 compact source files, module imports, flexible constructor bodies)                                                                                                                                                                         | [Java support](guide/src/languages/java.md)                          |
| Kotlin      | Kotlin 2.0–2.5 (including `.kts` scripts and Java interop)                                                                                                                                                                                                              | [Kotlin support](guide/src/languages/kotlin.md)                      |
| Build tools | Maven, Gradle (5.5+ and current), Bazel (7–9)                                                                                                                                                                                                                           | [Build tools and sync](guide/src/build-tools.md)                     |
| Editors     | [VS Code](guide/src/editors/vscode.md), [Neovim](guide/src/editors/neovim.md), [Vim](guide/src/editors/vim.md), [Emacs](guide/src/editors/emacs.md), [Helix](guide/src/editors/helix.md), [Sublime Text](guide/src/editors/sublime.md), [Zed](guide/src/editors/zed.md) | [Editors](guide/src/editors.md)                                      |
| Platforms   | Linux (glibc and musl, x64 and arm64), macOS (x64 and arm64), Windows (x64 and arm64)                                                                                                                                                                                   | [Supported platforms and versions](guide/src/supported-platforms.md) |

## Documentation

Read the published [user guide](https://vlie.dev) (sources in
[`guide/`](guide/README.md)):

- [Getting started](guide/src/getting-started.md) — install, sync, and
  run your first check
- [Command line](guide/src/cli.md) — check, navigate, format, fix, and
  diagnose workspaces
- [Configuration](guide/src/configuration.md) — `.vlie.toml`,
  `config.toml`, formatting, lints, and inline suppressions
- [Build tools and sync](guide/src/build-tools.md) — Maven, Gradle,
  Bazel, trust, generated sources, and Gradle `buildSrc` support (outer
  modules are preserved and an incomplete model is reported if
  `buildSrc` extraction fails)
- [Refactoring and quick fixes](guide/src/refactoring.md) — rename,
  extract local, change signature, and batch fixes
- [Daemon and worktrees](guide/src/daemon.md) — background `vlied`,
  memory limits, logs, Git worktree sharing, and native watcher fallback
  when client watch registration or removal fails or times out, with
  source, external build input, and configuration refresh after handoffs
- [Containers and CI](guide/src/containers-and-ci.md) — CI reports,
  baselines, and remote container daemons
- [Scripts and rules](guide/src/scripts-and-rules.md) — Starlark
  queries, transforms, transactions, and WebAssembly extensions
- [Coding agents and MCP](guide/src/coding-agents.md) — `vlie agent`,
  Agent Skills, and `vlie mcp`

For internal architecture, specifications, and compiler-oracle coverage,
see the [project record](project/README.md).

## Help, contributing, and license

- **Help and issues:** report bugs or ask questions on
  [GitHub Issues](https://github.com/vlie-dev/vlie/issues).
- **Contributing:** see [CONTRIBUTING.md](CONTRIBUTING.md),
  [WORKFLOW.md](WORKFLOW.md), and
  [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). Authors are listed in
  [CONTRIBUTORS.md](CONTRIBUTORS.md).
- **Security:** report vulnerabilities privately as described in
  [SECURITY.md](SECURITY.md).
- **License:** Apache-2.0; see [LICENSE](LICENSE). Release archives and
  VSIX packages include `THIRD-PARTY-NOTICES.txt`.

Java is a registered trademark of Oracle and/or its affiliates. Kotlin
is a registered trademark of the Kotlin Foundation. Vlie is an
independent project and is not affiliated with, sponsored by, or
endorsed by either organization.
