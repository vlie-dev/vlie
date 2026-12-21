# Changelog

All notable changes to Vlie will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Changed

- **Breaking:** Vlie now refuses to run a workspace's Gradle or Maven build
  until the user trusts its canonical root in the per-user trust list
  (`$XDG_CONFIG_HOME/vlie/trust.toml`, or `~/.config/vlie/trust.toml`), or the
  editor sends `initializationOptions.trusted: true` (#1006). Untrusted syncs
  exit `2` on the CLI with an actionable refusal message without prompting; CI
  jobs running `vlie sync` in fresh checkouts must pass `vlie sync --trust`,
  and editors that do not send `initializationOptions.trusted` must trust each
  workspace once via `vlie sync --trust`.
- In trusted workspaces, `vlie check` now checks xxHash3 build-file hashes
  recorded in `.vlie/project.json` before answering, automatically syncing
  under an exclusive `.vlie/sync.lock` when build files changed and caching
  failed-sync hashes so broken builds fail once rather than on every call; pass
  `--no-sync` to skip the check and answer from the last synced model (#1006).
- **Breaking:** `vlie sync` now exits `2`, not `1`, when a sync fails and
  leaves no model, so exit `1` always means a check that reported diagnostics.
  A Maven run that describes no project and reports no classpath is such a
  failure, stated with Maven's own reason, and no longer replaces the last
  model with conventional source roots (#1006).
- A sync refreshes a workspace with the build tool it was last synced with, so
  a root that holds both a `pom.xml` and Gradle files keeps the tool chosen
  with `--build-system` until the other one is named (#1006).

### Added

- `vlie trust`, `vlie trust --revoke [<dir>]`, `vlie sync --trust`,
  `vlie check --no-sync`, `vlie_common::user_config_dir`, and VS Code
  `initializationOptions.trusted` forwarding (#1006).

- Lossless Java and Kotlin lexers and parsers with incremental relexing and
  reparsing, diet parsing that stubs out block bodies, and CST validators
  gated by the target language version.
- A class-file reader that decodes Kotlin metadata, reads the JDK and caches
  each file's stubs on disk, and a persistent LMDB store for the workspace and
  library indexes.
- The Salsa database, a virtual file system with a file watcher, and the
  declaration and HIR models for Java and Kotlin.
- Name resolution, one type system for Java and Kotlin, and type inference
  that follows chapter 18 of the Java Language Specification.
- Control-flow graphs, dataflow and SSA, with definite-assignment and
  reachability diagnostics.
- `vlie sync`, which runs a Maven or Gradle build once and writes the project
  model to `.vlie/project.json`.
- `vlie check`, which analyzes a project without a JVM, reads `.vlie.toml`,
  prints text, JSON, SARIF 2.1.0 or agent output and takes `--watch`,
  `--file`, `--min-severity` and `--fail-on`.
- The Java and Kotlin diagnostics catalogs, with one descriptor per code, and
  Java diagnostics that match javac 25 on its catalog and the Java corpus
  (#756, #784, #853, #864).
- `vlie lsp`, a Language Server Protocol 3.18 server for Java and Kotlin
  (#774, #802).
- The Visual Studio Code extension under `editors/vscode/` and the TextMate
  and Tree-sitter grammars every plugin shares under `grammars/`, kept in this
  repository as ADR-0475 decides.
- A sandboxed Starlark extension runtime and a Lombok extension under
  `extensions/lombok/`.
- A gold-test suite for every diagnostic, conformance harnesses against the
  reference parsers, the check-corpus runner over real-world projects (#492),
  the javac and kotlinc oracle (#714) and benchmarks against other Java
  language servers (#833).
- The design record under `project/`, the contributor guides, issue and pull
  request templates, CI, and mise running the repository as one monorepo
  (#822).

### Changed

- Renamed Java diagnostic `J14006` from `JRecordWithNonFinalField` to
  `RecordInstanceField` (affects SARIF rule names and diagnostic metadata; the
  rule rejects every non-`static` record field, including `final` ones) (#540).
