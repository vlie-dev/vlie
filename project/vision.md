---
id: vision
artifact: vision
status: live
revised: 2026-12-24
---

# Vlie

Vlie is a native Rust code intelligence platform for Java and Kotlin.
Today, a single native `vlie` executable parses, resolves, infers, runs
flow analysis, executes sandboxed Starlark extensions, and serves LSP
3.18 and CLI diagnostics on real Maven and Gradle projects with no JVM
on the analysis path. Building on that engine, Vlie evolves into a thin
`vlie` client paired with a multiplexed `vlied` daemon sharing one
semantic model, one WASI and Starlark extension host with native
capability parity, and one atomic transactional edit engine across
editors, CI, and coding agents.

## Who it is for

| Audience                       | Wants                                                                                                       | What they do today instead                               |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------- | -------------------------------------------------------- |
| Kotlin and Android developers  | Full code intelligence in any editor, bounded memory, instant multi-worktree attach, modern Kotlin and KMP. | Run a full JVM IDE or a heavy JVM language server.       |
| Java backend developers        | Compiler-accurate Java diagnostics, navigation, and refactoring independent of editor choice.               | Run a JVM language server or a full IDE.                 |
| Teams running CI               | One native tool replacing fragmented linters and formatters, with SARIF, GitHub, and GitLab output.         | Chain multiple JVM linters and static analyzers.         |
| AI coding agents and platforms | Single-round-trip Starlark MCP queries, verified atomic edits, auto-configured skills, fast worktrees.      | Grep raw text and apply brittle unverified file edits.   |
| Platform and framework teams   | Sandboxed Rust WASI compiler plugins (Lombok, MapStruct, Kotlin plugins) and repo-local Starlark rules.     | Build JVM IDE plugins or heavy bytecode rewrite tooling. |

Scala, Groovy, and Clojure are outside the primary core; companion JVM
files such as Gradle Kotlin scripts and Maven XML integrate through the
extension host and cross-language bindings.

## Quality goals

1. **Compiler-grade correctness**: match `javac` (Java 8–25 today,
   advancing to Java 27) and `kotlinc` (Kotlin 1.0–2.4 today, advancing
   to Kotlin 2.5) on every in-scope diagnostic at the compiler's line
   and level while continuing analysis across errors like an IDE.
2. **Zero JVM on the analysis path**: `vlie` and `vlied` run natively
   with no JVM; only explicit build-tool synchronization invokes Gradle
   or Maven when build descriptors change.
3. **Incremental speed and multi-worktree efficiency**: Salsa
   incremental queries, content-addressed LMDB stores, build-fingerprint
   reuse, and in-daemon `Arc` sharing keep warm interactive latency
   under 50 ms and sibling worktree warm-attach under 200 ms. On a
   50,000-file workspace the server stays under 2 GB of resident memory
   and a batch check under 4 GB; these budgets leave room for features
   to land first and get tighter with later optimization.
4. **Full capability parity for extensions and scripts**: WASI Rust
   compiler plugins, repository-local Starlark rules, and `vlie_eval`
   agent scripts reach the same analysis, search, navigation, quick-fix,
   refactoring, and transactional edit APIs as native Rust code.
5. **Atomic, verified transformations**: multi-file quick fixes,
   refactorings, bidirectional Java-Kotlin conversion, and agent edits
   validate against an in-memory Salsa overlay and commit all-or-nothing
   with conflict detection and rollback.
6. **Deterministic, CI-native output**: identical inputs yield identical
   diagnostics and edits regardless of thread count, cache warmth,
   container topology, or operating system.

## What it will not do

- It is not a full UI IDE: no graphical debugger UI, layout designers,
  or project wizards.
- It is not a build system: Gradle and Maven resolve dependency graphs
  and Vlie consumes their synced project model.
- It is not an LLM or autonomous agent: it equips coding agents with
  exact semantic facts, skills, auto-configuration, and verified edit
  transactions rather than deciding product intent.
- It does not execute arbitrary user JVM bytecode or JSR-269 processors
  inside the analysis daemon; framework semantics run inside sandboxed
  WASI or Starlark extensions.
- Direct JVM bytecode compilation is intentionally deferred until core
  Java and Kotlin analysis, diagnostics, quick fixes, refactorings,
  plugins, and the multiplexed daemon reach maturity.

## Risks

| Risk                                              | Mitigation                                                                                                                              |
| ------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| Java and Kotlin evolve faster than core passes.   | Maintain oracle conformance suites against `javac` and `kotlinc` plus explicit version-gate tables.                                     |
| Extension host overhead slows hot analysis paths. | Compile heavy processors (Lombok, Kotlin plugins) to WASI with `.cwasm` caching and native Rust pre-filters for Starlark rules.         |
| Multi-project daemon leaks memory or tenant data. | Isolate one Salsa database per workspace, enforce global RSS LRU hibernation and idle sweeps, and scope caches by `(TenantId, RepoId)`. |
| Analysis drifts from compiler verdicts.           | Treat every false positive as a defect with zero tolerance and per-condition gold fixtures with recorded compiler verdicts.             |
| Multi-file agent edits leave broken code on disk. | Require snapshot hashing, in-memory Salsa overlay verification, and journaled atomic commits with rollback.                             |
