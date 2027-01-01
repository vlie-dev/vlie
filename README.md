[![Vlie — Fast code intelligence for Java® and Kotlin®](https://vlie.dev/og.png)](https://vlie.dev)

[![Website](https://img.shields.io/badge/website-vlie.dev-blue)](https://vlie.dev)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)
[![CI](https://github.com/vlie-dev/vlie/actions/workflows/ci.yml/badge.svg)](https://github.com/vlie-dev/vlie/actions/workflows/ci.yml)

Compiler-accurate diagnostics, navigation, formatting, verified
refactorings, and scripting for Java® and Kotlin® — across your editor,
CLI, CI, and coding agents, with no JVM at runtime.
[Install the VS Code extension](#visual-studio-code), or use Vlie
[from the command line](#command-line).

## Install

Vlie learns a project's modules and dependencies from its build, in a
step called sync. A sync needs a JDK and the project's build tool:
Maven, Gradle, or Bazel.

### Visual Studio Code

VS Code is the most complete way to use Vlie today. The extension holds
everything it needs, so there is nothing else to install. It isn't in
the Visual Studio Marketplace yet:

1. Download the `.vsix` file for your system from the
   [releases page](https://github.com/vlie-dev/vlie/releases):

   | System              | File ends in                             |
   | ------------------- | ---------------------------------------- |
   | macOS               | `darwin-arm64.vsix` or `darwin-x64.vsix` |
   | Windows             | `win32-x64.vsix` or `win32-arm64.vsix`   |
   | Linux               | `linux-x64.vsix` or `linux-arm64.vsix`   |
   | Alpine Linux (musl) | `alpine-x64.vsix` or `alpine-arm64.vsix` |

   `arm64` is for Apple silicon and other ARM processors, `x64` for
   Intel and AMD.

2. In VS Code 1.91 or later, open the Extensions view, choose **Install
   from VSIX…** in its **…** menu, and pick the file. Or run
   `code --install-extension <file>` in a terminal.
3. Open the folder of your project and trust it. Trust only a project
   whose build you would run yourself.
4. When Vlie says that the project has not been synced, choose **Sync**.
   If it doesn't ask, as in a Bazel project, run **Vlie: Sync** from the
   Command Palette.

To update, install the `.vsix` file of a newer release the same way. The
[VS Code guide](guide/src/editors/vscode.md) covers settings and
troubleshooting.

### Command line

On Linux or macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/install.sh | sh
```

On Windows, in PowerShell 7 or later:

```powershell
Invoke-RestMethod https://raw.githubusercontent.com/vlie-dev/vlie/main/install.ps1 | Invoke-Expression
```

Then sync and check a project whose build you trust, from its root:

```sh
vlie sync --trust
vlie check
```

[Getting started](guide/src/getting-started.md) covers Linux packages,
other ways to install, and how to verify a release.

### Other editors and coding agents

The integrations for
[Neovim, Vim, Emacs, Helix, Sublime Text, and Zed](guide/src/editors.md)
are at an earlier stage and take more setup. `vlie agent setup` connects
[coding agents](guide/src/coding-agents.md).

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
- **Safe refactorings:** previews diffs and verifies cross-language
  edits before writing, with rollback on failure.
- **Ready for coding agents:** wires MCP, Agent Skills, and optional
  post-edit hooks into detected coding agents with `vlie agent setup`.

## Status: pre-alpha

Vlie is in active pre-alpha development (started May 28, 2026).

| Area        | Available today                                                                                                     | Still in progress                                          |
| ----------- | ------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| Java        | Analysis, formatting, and version checks for Java 8–27                                                              | Broader `javac` diagnostic parity                          |
| Kotlin      | Parsing and version checks for Kotlin 2.0–2.5 (reads libraries from 1.0+), smart casts, opt-in checks, Java interop | Broader `kotlinc` diagnostic and type-inference parity     |
| Build tools | Trusted Maven, Gradle, and Bazel (7–9) sync, mixed workspaces, and Android debug variants                           | Additional Bazel rule families and build layouts           |
| Editors     | LSP navigation, completion, diagnostics, formatting, rename, and selected `quickfix` code actions                               | Broader refactoring support and more verified environments |
| Automation  | Incremental CLI checks, JSON/SARIF/GitHub/GitLab reports, MCP server, and agent setup                               | Broader extension APIs and repository rules in check/LSP   |
| Extensions  | Bundled Lombok 1.18, custom Starlark scripts and transforms, WebAssembly extension runtime                          | Broader framework modeling                                 |

## Support

| Category    | Supported                                                                                                                                                                                                                                                               | Guide                                                                |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| Java        | Java 8–27 (including Java 25 compact source files, module imports, flexible constructor bodies)                                                                                                                                                                         | [Java support](guide/src/languages/java.md)                          |
| Kotlin      | Kotlin 2.0–2.5 (including `.kts` scripts and Java interop)                                                                                                                                                                                                              | [Kotlin support](guide/src/languages/kotlin.md)                      |
| Build tools | Maven, Gradle (5.5+ and current), Bazel (7–9)                                                                                                                                                                                                                           | [Build tools and sync](guide/src/build-tools.md)                     |
| Editors     | [VS Code](guide/src/editors/vscode.md), [Neovim](guide/src/editors/neovim.md), [Vim](guide/src/editors/vim.md), [Emacs](guide/src/editors/emacs.md), [Helix](guide/src/editors/helix.md), [Sublime Text](guide/src/editors/sublime.md), [Zed](guide/src/editors/zed.md) | [Editors](guide/src/editors.md)                                      |
| Platforms   | Linux (glibc and musl, x64 and arm64), macOS (x64 and arm64), Windows (x64 and arm64)                                                                                                                                                                                   | [Supported platforms and versions](guide/src/supported-platforms.md) |

## Documentation

Read the [user guide](guide/README.md):

- [Getting started](guide/src/getting-started.md) — install, sync, and
  run your first check
- [Command line](guide/src/cli.md) — check, navigate, format, fix, and
  diagnose workspaces
- [Configuration](guide/src/configuration.md) — `.vlie.toml`,
  `config.toml`, formatting, lints, and inline suppressions
- [Build tools and sync](guide/src/build-tools.md) — Maven, Gradle,
  Bazel, trust, generated sources, and Gradle `buildSrc` support
- [Code actions and refactoring](guide/src/refactoring.md) — rename,
  extract local, change signature, and batch fixes
- [Daemon and worktrees](guide/src/daemon.md) — background `vlied`,
  memory limits, logs, and Git worktree sharing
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
  [CLEAN_ROOM.md](CLEAN_ROOM.md), [AI_POLICY.md](AI_POLICY.md),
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
