# Vlie

Vlie is a native Rust language server and command-line analyzer for Java
and Kotlin®. It reads your Maven, Gradle, or Bazel project through a
trusted sync of the build and shares one analysis engine across your
editor, terminal, CI, and coding agents.

Start with [Getting started](getting-started.md): install Vlie, sync a
project, check it, and open it in an editor.
[Supported platforms and versions](supported-platforms.md) says whether
Vlie supports your setup.

## What is in this guide

- [Command line](cli.md) — checking sources, navigation queries,
  formatting, baselines, and troubleshooting
- [Configuration](configuration.md) — `.vlie.toml`, user `config.toml`,
  lints, formatting, and inline suppressions
- [Build tools and sync](build-tools.md) — Maven, Gradle, Bazel,
  workspace trust, build diagnostics, and generated sources
- [Refactoring and quick fixes](refactoring.md) — rename, extract local,
  parameter edits, change signature, and batch fixes
- [Java support](languages/java.md) and
  [Kotlin support](languages/kotlin.md) — language versions, type
  analysis, editor features, and cross-language interop
- [Editors](editors.md) — setup pages and shared language-server
  behavior
- [Daemon and worktrees](daemon.md) — background `vlied`, memory
  management, logs, and Git worktree sharing
- [Containers and CI](containers-and-ci.md) — CI output formats and
  remote daemon attachments
- [Scripts and rules](scripts-and-rules.md) — Starlark queries,
  transforms, transactions, and WebAssembly extensions
- [Coding agents and MCP](coding-agents.md) — `vlie agent setup`, Agent
  Skills, and `vlie mcp`

The source, releases, and issue tracker are on
[GitHub](https://github.com/vlie-dev/vlie).

Vlie is an independent project, not affiliated with, sponsored by, or
endorsed by the owners of the Java and Kotlin trademarks, and the names
only say which languages it supports.
