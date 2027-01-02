---
id: SPC-0831
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-3930,
    REQ-3931,
    REQ-3932,
    REQ-3933,
    REQ-3934,
    REQ-3935,
    REQ-3936,
    REQ-3937,
    REQ-3938,
    REQ-3939,
    REQ-3940,
    REQ-3941,
    REQ-3942,
    REQ-3943,
    REQ-3944,
    REQ-3945,
    REQ-3946,
    REQ-3947,
    REQ-3948,
    REQ-3949,
    REQ-3950,
    REQ-3951,
    REQ-3952,
    REQ-3953,
    REQ-3954,
    REQ-3955,
    REQ-3956,
    REQ-3957,
    REQ-3958,
    REQ-3959,
    REQ-3960,
    REQ-3961,
    REQ-3962,
    REQ-3963,
    REQ-3964,
    REQ-3965,
    REQ-3966,
    REQ-3967,
    REQ-3968,
    REQ-3969,
    REQ-3970,
    REQ-3971,
    REQ-3972,
    REQ-3973,
    REQ-3974,
    REQ-3975,
    REQ-3979,
    REQ-3977,
    REQ-3978,
    REQ-3981,
    REQ-3982,
    REQ-3983,
    REQ-3985,
    REQ-3986,
    REQ-3990,
    REQ-3992,
    REQ-3994,
    REQ-3996,
    REQ-3998,
    REQ-4002,
    REQ-4004,
    REQ-4006,
    REQ-4008,
    REQ-4010,
    REQ-4012,
  ]
---

# Server comparison benchmark

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Owning crates / modules | `crates/tools/vlie-bench-harness/src/lsp_client.rs`, `crates/tools/vlie-bench-harness/src/lsp_client/` (`answers.rs`, `framing.rs`, `in_flight.rs`, `outbox.rs`, `process.rs`, `text.rs`, `tree.rs`), `crates/tools/vlie-bench-harness/src/servers.rs`, `crates/tools/vlie-bench-harness/src/install.rs`, `crates/tools/vlie-bench-harness/src/filesystem.rs`, `crates/tools/vlie-bench-harness/src/java_source.rs`, `crates/tools/vlie-bench-harness/src/facts/`, `crates/tools/vlie-bench-servers/src/servers/`, `crates/tools/vlie-bench-harness/servers/`, `tools/javac-oracle/JavacOracle.java` |
| Governing ADRs          | —                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |

## Scope

`cargo xtask bench servers` measures Vlie alongside other open-source
Java language servers on the same real-world projects, through one
shared Language Server Protocol (LSP) client, judging every response
against ground-truth facts derived from `javac`. This specification owns
the CLI surface, LSP client timestamping, declarative server
descriptions, installation and pinned JDK management, `JavacOracle`
facts derivation and answer checks, scenario catalog (`A`–`Q`),
process-tree resource sampler, progress log, and JSON report/record
format.

Vlie's standalone latency budgets, `bench lsp`, work counters, and other
performance instruments belong to `SPC-0830`.

## Boundary

Downloaded server archives, VSIX packages, Git source tarballs, and
Temurin JDK archives cross a trust boundary and are verified against
committed SHA-256 digests before unpacking or execution; mismatched
downloads are deleted immediately (`REQ-3972`). Source builds (such as
`java-language-server`'s `mvn package`) execute build scripts from the
pinned commit with developer privileges and fetch unpinned Maven
dependencies. Committed TOML descriptions ensure launch commands go
through code review.

## Behaviour

### Surface and file layout

| Surface / path                                                     | Role                                                                                                                                                                                                                                    |
| ------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cargo xtask bench servers`                                        | Entry point in `vlie-bench` (forwarded by `vlie-xtask`)                                                                                                                                                                                 |
| `--server <id>,...`                                                | Comma-separated server description IDs; default: all descriptions in `crates/tools/vlie-bench-harness/servers/`; an ID no description has is an error                                                                                   |
| `--project <name>`                                                 | Single corpus project overriding the default five (`jackson-databind`, `rxjava`, `spoon`, `guava`, `checkstyle`)                                                                                                                        |
| `--group <A-Q>,...`                                                | Comma-separated scenario groups (`A`–`Q`, either case); default: all; another letter is a usage error                                                                                                                                   |
| `--runs <n>`                                                       | Runs per project and server, at least `1`; default `3`                                                                                                                                                                                  |
| `--rounds <n>`                                                     | Rounds per per-request scenario per session (round 0 reported separately, rounds `1..` pooled warm), at least `1`; default `3`                                                                                                          |
| `--positions <n>`                                                  | Positions sampled per per-request scenario per round, at least `1`; default `20`                                                                                                                                                        |
| `--heap <size>`                                                    | Maximum JVM heap (`-Xmx`) for every JVM-hosted server; default `8g`                                                                                                                                                                     |
| `--milestone-timeout <minutes>`                                    | Timeout per startup milestone before `timeout`, from `1` to `10080`; default `30`                                                                                                                                                       |
| `--max-unresolved <n>`                                             | Maximum unresolved-symbol errors `javac` may report before refusing facts; default `0`                                                                                                                                                  |
| `--corpus <dir>`                                                   | Corpus root overriding `tests/.cache/check-corpus`                                                                                                                                                                                      |
| `--label <name>`                                                   | Suffix for the saved record, without `/`, `\` or `..`; default `servers`                                                                                                                                                                |
| `--prune`                                                          | Remove installations not pinned by any server description or `jdk.toml`, then exit                                                                                                                                                      |
| `VLIE_BENCH_TRACE=<dir>`                                           | Optional environment variable writing raw timestamped LSP message traces (`<server>-<session>-<state>.jsonl`) and failed-check diagnostics (`failures.jsonl`)                                                                           |
| `crates/tools/vlie-bench-harness/servers/<id>.toml`                | Committed declarative server descriptions (`vlie`, `jdtls`, `nbcode`, `java-language-server`)                                                                                                                                           |
| `crates/tools/vlie-bench-harness/servers/jdk.toml`                 | Pinned shared Eclipse Temurin JDK 25 release and per-platform SHA-256 digests                                                                                                                                                           |
| `crates/tools/vlie-bench-harness/servers/client-capabilities.json` | Standard LSP `ClientCapabilities` sent to every server in `initialize`                                                                                                                                                                  |
| `tools/javac-oracle/JavacOracle.java`                              | Single-file `javac` compiler API program that extracts project facts                                                                                                                                                                    |
| `~/.cache/vlie/bench/install/`                                     | Downloaded/built server installations and the pinned JDK, keyed by pinned version                                                                                                                                                       |
| `~/.cache/vlie/bench/facts/`                                       | Cached facts JSONL files (`<project>-<xxh3-128>.jsonl`), keyed by sources, model, classpath contents, JDK, and oracle program                                                                                                           |
| `target/bench/<revision>-servers-<label>.json`                     | Saved comparison record (git-ignored, never committed)                                                                                                                                                                                  |
| `target/bench/servers/<server>-<project>/logs/`                    | Stderr logs of the model import (`import.log`) and of each session (`priming.log`, `run<n>-cold.log`, `run<n>-cold.m3.log`, `run<n>-cold.q5.log`, `run<n>-warm.log`, `run<n>-first-<kind>.log`), and live `progress.jsonl` (`REQ-3985`) |
| Exit status                                                        | `0` when everything asked for was measured, whatever the outcome of its samples; `1` when a server or a project was skipped, after the record of the rest is saved, and when nothing could be measured; `2` on CLI usage error          |

```mermaid
flowchart LR
 CLI["cargo xtask bench servers"] --> INST["install.rs (Temurin JDK 25 + servers, SHA-256)"]
 CLI --> PREP["prepare_build (mvn / gradlew)"]
 PREP --> FAC["facts::derive (JavacOracle.java -> facts cache)"]
 CLI --> CLONE["scratch_clone + optional model import (A7)"]
 CLONE --> SESS["Session + lsp_client (stdio / TCP socket)"]
 SESS --> SAMP["Sampler (sysinfo process tree, 100 ms)"]
 SESS --> PROG["logs/progress.jsonl + stderr logs"]
 SESS --> JUDGE["judge.rs + facts/check.rs"]
 JUDGE --> REC["target/bench/rev-servers-label.json"]
```

### The LSP client

`crates/tools/vlie-bench-harness/src/lsp_client.rs` and the modules
under `crates/tools/vlie-bench-harness/src/lsp_client/` form the sole
LSP client in `vlie-bench`, shared by `bench servers` and `bench lsp`:

- **Byte-level clocks (`REQ-3930`, `REQ-3932`, `REQ-3977`):** Using a
  custom byte-clocked client rather than a third-party LSP library
  ensures timestamps are captured on raw bytes before JSON
  deserialization. The writer stamps `Instant::now` before writing the
  first byte of a framed message; the dedicated reader thread stamps
  each `read` return and records both the first-byte and last-byte
  instants of every framed message. A second thread deserializes the
  messages, so the time a large answer takes to parse delays the clock
  of no message behind it. Standard latency is `first - sent`;
  list-shaped responses also measure `last - sent`. Both `stdio` and TCP
  `socket` transports run through the same reader (`Client::over`).
  Client and clock overhead must stay under 1 ms at p50 on an echo
  server so it remains finer than the syntax latency budget.
- **Concurrency and protocol handling:** Tracks arbitrarily many
  in-flight requests by JSON-RPC `id`, supports `$/cancelRequest`,
  replies to server-initiated requests (including
  `workspace/configuration`) via a closure backed by the server's
  description, buffers out-of-band notifications, and maintains
  monotonic document versions per open URI.
- **Framing (`framing.rs`):** A header block needs one usable
  `Content-Length` of at most 1 GiB: a missing length, one that is no
  number, two that disagree, or 16 KiB of output without the end of a
  header block ends the stream. The messages before the break are
  delivered, and every wait after it ends with `WaitError::Malformed`,
  which counts as `error`.
- **Bounded writes (`outbox.rs`):** A writer thread owns the transport.
  A message a server doesn't read within 60 s ends the send with a
  timeout, and a message to a server that has ended ends it with
  `WaitError::Exited`, which counts as `crashed`.
- **Ending a server (`process.rs`, `tree.rs`):** The server's stderr
  goes to a file, so no pipe fills. A server that doesn't connect to its
  socket within the limit, one that doesn't exit after `shutdown`, and
  one whose client is dropped are ended with every process below them.
  The descendants are collected before the server is signalled, first
  with a stop signal, then with a kill, and the tree is read again for a
  bounded number of rounds for children started meanwhile. A process is
  signalled only while its start time is the one in the snapshot, so a
  reused PID isn't touched. The server itself is reaped last. Two kinds
  are left running, because nothing ties them to the server any more: a
  process whose parent had already exited, and what a server that exited
  by itself had started. Where the platform has no stop signal, as on
  Windows, the tree is killed at once.

### Server descriptions and installation

No code path names a specific server (`REQ-3970`). Every server —
including Vlie itself through `vlie.toml` — runs through the same
declarative description format in
`crates/tools/vlie-bench-harness/servers/<id>.toml`
(`crates/tools/vlie-bench-harness/src/servers.rs`) and the same LSP
client so Vlie receives no privileged code path. If a reference server
requires launch or readiness logic that declarative TOML fields cannot
express, add a named hook via a new decision rather than hardcoding
server names in shared code. Review pinned server versions in
`crates/tools/vlie-bench-harness/servers/*.toml` at each Vlie release so
comparisons do not run against stale reference servers.

| Field               | Content                                                                                                                                                                                                                                                                                                                             |
| ------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`, `version`   | Display name and pinned version, which names the installation's directory and so can't consist of dots                                                                                                                                                                                                                              |
| `license`           | SPDX identifier validated against an OSI-approved allowlist (`REQ-3975`)                                                                                                                                                                                                                                                            |
| `jvm`               | Whether the server runs on the shared JDK, heap, and collector; its `launch` must then use `{jdk}`, `{heap}` and `{collector}` (`REQ-3940`, `REQ-3974`)                                                                                                                                                                             |
| `install`           | `kind` (`archive`, `vsix`, `git` with a 40-char commit its `url` contains, or `workspace`), `url`, required lowercase hex `sha256` (`REQ-3972`), `strip`, `build` commands, and `entry` path to an existing file (last component supports `*` wildcard matching one file); a key the kind doesn't take, or doesn't know, is refused |
| `launch`            | `args` and `env` with placeholders (`{install}`, `{entry}`, `{jdk}`, `{heap}`, `{collector}`, `{state}`, `{project}`, `{home}`, `{os}`, `{port}`)                                                                                                                                                                                   |
| `transport`         | `stdio` or `socket` (`port_arg` containing `{port}`)                                                                                                                                                                                                                                                                                |
| `settings`          | `initialization_options` and `configuration` (section-keyed answers to `workspace/configuration` and `workspace/didChangeConfiguration`), with telemetry and auto-updates disabled                                                                                                                                                  |
| `state`             | `persists` (`bool`) and `paths` deleted before cold runs; `validate` requires every path to lie under `{state}` or `{project}`, without a `..`, so no machine-global cache is shared (`REQ-3986`)                                                                                                                                   |
| `import`            | `self` (imports at startup) or `model` with a preparation `command` (e.g., `vlie sync`)                                                                                                                                                                                                                                             |
| `readiness`         | Per-milestone (`initialize`, `syntax`, `semantic`, `diagnostics`, `indexed`, `settled`) JSON-RPC notification matchers (`method`, optional JSON `pointer`, optional `equals`)                                                                                                                                                       |
| `diagnostics_delay` | Quoted upstream diagnostic debounce/scheduling behavior with source reference                                                                                                                                                                                                                                                       |

Committed server descriptions
(`crates/tools/vlie-bench-harness/servers/`):

| ID                     | Server                                               | Pinned version      | License      | Import                | Persists state                                                                      |
| ---------------------- | ---------------------------------------------------- | ------------------- | ------------ | --------------------- | ----------------------------------------------------------------------------------- |
| `vlie`                 | Vlie (`cargo build --profile dist -p vlie -p vlied`) | `workspace`         | `Apache-2.0` | `model` (`vlie sync`) | Yes (`XDG_CACHE_HOME={state}/cache`, `{project}/.vlie/cache`)                       |
| `jdtls`                | Eclipse JDT LS                                       | `1.63.0`            | `EPL-2.0`    | `self`                | Yes (`{state}`, `{project}/**/.project`, `.classpath`, `.settings`, `.factorypath`) |
| `nbcode`               | Apache NetBeans `nbcode`                             | `31.0.1`            | `Apache-2.0` | `self`                | Yes (`{state}`)                                                                     |
| `java-language-server` | `java-language-server`                               | `0.2.49+58daaa29a0` | `MIT`        | `self`                | No (`persists = false`)                                                             |

Installation (`crates/tools/vlie-bench-harness/src/install.rs`) runs
before any measurement clock starts (`REQ-3971`, `REQ-3973`):

- Installs the pinned shared Eclipse Temurin JDK 25 (`servers/jdk.toml`,
  currently `jdk-25.0.5.1+2`) for the host platform (`macos-aarch64`,
  `macos-x64`, `linux-x64`, `linux-aarch64`) under
  `~/.cache/vlie/bench/install/jdk/`. JDK 25 is pinned because Eclipse
  JDT LS requires JDK 25, making it the shared release every compared
  JVM server can run on. Every JVM server uses this JDK rather than
  `JAVA_HOME`/`PATH` (`REQ-3974`), with `--heap` (default `8g`) and
  `-XX:+UseG1GC` (`REQ-3940`).
- Downloads archives/VSIX/Git tarballs via `curl --compressed`
  (`crates/tools/vlie-bench-harness/src/install.rs::fetch_within`) so
  gzip-encoded downloads (such as VS Marketplace VSIXs) are decoded
  before SHA-256 verification, verifies SHA-256 (deleting and skipping
  the server on mismatch, `REQ-3972`), unpacks via `tar` or `unzip`,
  runs any `build` commands with `JAVA_HOME` set to the pinned JDK,
  verifies `entry`, and writes a `.vlie-bench-installed` fingerprint
  marker. An installation whose marker or entry (`bin/java` for the JDK)
  is missing is installed again.
- A download fails when its host doesn't connect, or sends nothing, for
  60 s. It has no limit on its whole length.
- `--prune` removes any cached server or JDK version not pinned by the
  current descriptions, and fails when the cache exists and can't be
  read. When the install cache exceeds 10 GB, a notice is printed once.

### Run lifecycle and milestones

Before any server runs on a project (once per project, untimed):

1. **Build preparation (`REQ-3982`):** `prepare_build` runs
   `mvn -B -q -DskipTests -Dmaven.javadoc.skip=true dependency:go-offline test-compile`
   or `./gradlew --quiet compileJava compileTestJava -x test` inside the
   corpus project (cached by a marker file) so dependencies, plugins,
   generated sources, and classes exist on disk for every server.
2. **Facts derivation:** `facts::derive` runs `JavacOracle.java` on the
   pinned JDK and caches the resulting JSONL file under
   `~/.cache/vlie/bench/facts/`.
3. **Per-server clone and model import (`REQ-3939`):** Copies the
   project to `target/bench/servers/<server>-<project>/project` using
   copy-on-write (`cp -c -R` on macOS, `cp --reflink=auto -R` on Linux).
   For `import.kind = "model"` servers, runs the import command in the
   clone and records `A7` (plus `of which the Maven build phase` parsed
   from `Maven build phase:` on stderr, `REQ-3983`).
4. **Priming:** Deletes all `state.paths` and runs one untimed priming
   session of group `B`, dropping its results. A path that can't be
   deleted skips the server on that project.

For each of `--runs` iterations per server:

1. **Cold session (`REQ-3935`, `REQ-3936`):** Deletes all `state.paths`
   (a run whose state can't be deleted records `B1` as `error` and
   starts no session), reads every file under the clone, installation,
   and JDK to warm the OS page cache, records `N4` state size before
   spawn, spawns the server with `client-capabilities.json` and
   `trace: "off"` (`REQ-3941`), runs the six startup milestones
   (`B1`–`B6`, plus `A1`–`A4`), runs `A5` and all selected scenario
   groups (`C`–`Q`, with round 0 reported separately under `REQ-3978`
   and excluded from warm pools under `REQ-3938`), closes all documents
   to settle memory (`N3`), shuts down (`A6`, `N1`), and records `N4`
   state size after exit.
2. **Standalone sessions:** When groups `M` or `Q` are enabled, spawns
   separate sessions on the post-run state for `M3` (requests before
   indexed, `REQ-3962`) and `Q5` (disk discovery with
   `didChangeWatchedFiles.dynamicRegistration = false`, `REQ-3996`).
3. **Warm session:** If `state.persists` is true, warms the page cache
   again and runs a second session keeping the server's persisted caches
   as the cold session left them, timing all six milestones as `warm`
   (without repeating groups `C`–`Q`). If `state.persists` is false
   (`java-language-server`), no second session runs; warm request
   figures come from rounds `1..` in the same process (`REQ-3937`).
4. **Additional `A3` first-file sessions:** When group `A` is enabled,
   runs a cold session for the smallest class, a test file, and the
   deepest file after the main warm session. Each cold session is
   followed by a warm session with the same first file when the server
   persists its state (`REQ-3953`).
5. **End-to-end `A8` totals (`REQ-3981`):** Synthesizes `A8` for cold
   milestones `B2`–`B6` by adding `A7` for `model` servers and copying
   `B2`–`B6` unchanged for `self`-importing servers.

**Six milestones (`REQ-3933`, `REQ-3934`):** Timed from process spawn in
`milestones.rs`: `B1` (`initialize` answer), `B2` (first passing
`documentSymbol` on the largest file <= 5,000 lines), `B3` (first
passing `definition` on a project call site), `B4` (first diagnostics
reporting a planted `VlieBenchPlanted.java` type error, pulled or
pushed), `B5` (all `readiness.indexed` notifications received + passing
workspace probe), and `B6` (all `readiness.settled` notifications
received + passing workspace probe). A server that reaches `B3` is
marked `imported = true`; otherwise `imported = false` (`REQ-3947`).

**Live progress log (`REQ-3985`):** `Session` appends JSONL records to
`target/bench/servers/<server>-<project>/logs/progress.jsonl` on session
`start`, session `end`, and each recorded `sample` (`t`, `server`,
`project`, `session`, `id`, `figure`, `unit`, `outcome`, `value`,
`round`).

### Outcomes

Every sample ends in one `Outcome`
(`crates/tools/vlie-bench-harness/src/outcome.rs`). Only `passed`
samples contribute timing/memory values; all outcomes are tallied per
scenario (`passed K/N, ...`):

| Outcome       | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `passed`      | Response passed its check against `javac` facts (`REQ-3943`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `failed`      | Response failed its check (`REQ-3943`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `stale`       | Response was computed for an older document version than current when sent (`REQ-3946`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `timeout`     | No response within 60 s (`REQUEST_TIMEOUT`), a message the server didn't read in that time, or milestone not reached within `--milestone-timeout` (`REQ-3944`)                                                                                                                                                                                                                                                                                                                                                                                                               |
| `error`       | Server returned a JSON-RPC error or output that isn't framed as LSP requires, or the harness couldn't read or write a file the sample needs (`REQ-3944`)                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `crashed`     | Server process exited (`WaitError::Exited`) (`REQ-3944`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `not offered` | Capability advertised neither in `initialize` nor via `client/registerCapability`, or missing required sub-kind (`D5` reads `diagnosticProvider.workspaceDiagnostics` and `J3` reads `documentOnTypeFormattingProvider` trigger characters from either source; `I5` requires `codeActionKinds` to advertise `refactor.extract`, a sub-kind of it, or `refactor`; `Q5` records `not offered` if the server still calls `client/registerCapability` for `workspace/didChangeWatchedFiles` with dynamic registration disabled) (`REQ-3945`, `REQ-3990`, `REQ-3996`, `REQ-4004`) |
| `cached`      | Whole-document request resent with no intervening edit (`REQ-3952`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `no site`     | Project contains no position of the category the scenario requires (or per-site in `E17` when a member-select statement has no trailing `;` to remove, in `P1` when a copy can't be broken, in `H4` when a name has at most 3 letters, and in `J1`–`J3` when a file has no place to change); scenario still emits a row (`REQ-4012`)                                                                                                                                                                                                                                         |

`Session::provider_options` (`session.rs`, `REQ-3990`) computes
effective provider options (such as `completionProvider`
`resolveProvider` / `triggerCharacters`, `signatureHelpProvider`
`triggerCharacters`, `diagnosticProvider`, and
`documentOnTypeFormattingProvider`) by taking
`initialize.capabilities[capability]` (`true` becomes `{}`; `false`,
`0`, `null`, or absent becomes `null`) and overlaying `registerOptions`
from every matching `client/registerCapability` notification in arrival
order (mapped via `REGISTERED_AS`). `Session::offers` delegates to
`!provider_options(...).is_null`.

### Expected answers and judgment rules

Expected answers come from `javac` rather than Vlie (avoiding
self-grading) or server majority (which skews whenever a server fails to
import a build). `tools/javac-oracle/JavacOracle.java` compiles each
project's Java sources (excluding `module-info.java`) using the pinned
JDK's `javac` compiler API with source roots and classpath from
`.vlie/project.json`. It emits JSONL facts (`File`, `Decl`, `Block`,
`Comment`, `Ref`, `Select`, `Scope`, `Super`, `Call`, `Import`, `Lit`,
`Tag`, `Label`, `Diag`, `Summary`) cached under
`~/.cache/vlie/bench/facts/` using a 128-bit `Xxh3` key covering the
format version, `JavacOracle.java` bytes, `java -version`, the model's
modules and jar pool, the path and bytes of each classpath archive and
class-directory file (or that it is absent), and source paths/bytes. A
damaged cached file is derived again. The reader rejects unknown fields,
missing required fields and malformed positions or ranges. Serialized
facts are grouped by kind with the summary last. Derivation fails when
`javac` compiles no file or the scan of a file stops. Because
`JavacOracle.java` reads `.vlie/project.json`, derivation fails if
`javac` reports more unresolved symbols than `--max-unresolved`,
guarding against grading all servers against a broken `vlie sync`
classpath (if `--max-unresolved` fires persistently, reading each build
tool's classpath directly is the fallback). Revisit `JavacOracle` facts
or matching rules if more than 1% of samples on a reference project fail
for every compared server simultaneously due to `javac`/server
disagreement.

Position selection
(`crates/tools/vlie-bench-harness/src/facts/positions.rs`, `REQ-3951`)
orders candidate sites in each `Category` by path and byte offset,
taking first, last, and evenly spaced entries up to `--positions` with
UTF-16 columns, producing identical positions for every server on a
given revision.

Judgment rules (`crates/tools/vlie-bench-harness/src/judge.rs`,
`crates/tools/vlie-bench-harness/src/facts/check.rs`) stay deliberately
loose on full ranges, diagnostic codes and wording, and hover prose
beyond declared types so every correct server passes regardless of
cosmetic formatting; subset checks (such as references on a common name)
record the returned count beside pass/fail, and edit expectations
(signature edits, removed imports, planted syntax errors) are derived
from cached facts by construction rather than a second `javac` compile:

- **Locations, symbols, and diagnostics:** A location passes if it names
  the expected file and its range contains the expected identifier;
  symbol lists pass if all expected names appear; diagnostics pass when
  an error covers the expected line (a missing brace passes on an error
  ending at or after the previous token's line).
- **Empty answers:** An answer that carries nothing where the facts
  expect something is `failed`: a syntax answer after an edit needs an
  entry, and `H6` needs at least one symbol for its broad query.
- **Completions (`REQ-3992`, `REQ-4008`):** A completion passes when an
  item's label starts with the expected label; an empty expectation
  passes only on an empty list (comment sites exclude Javadoc comments).
  `check::completion_covers` — which excuses a missing label when
  `isIncomplete: true` and `items` is non-empty (an empty incomplete
  list still fails) — is used only by `E1` (whose empty-prefix list is
  refined by `E2`'s typed keystrokes), whereas `E2` and all single-shot
  completion scenarios (`E7`, `E9`, etc.) require
  `check::completion_has`. `E15` resolves after a prefix that retains
  its label and avoids member types for the import case; `E13` prefers a
  method not declared on `java.lang.Object`.
- **Edits, rename, formatting, and refactoring (`REQ-3994`, `REQ-3998`,
  `REQ-4002`, `REQ-4006`, `REQ-4010`):** For signature edits
  (`C3`/`D2`), `JavacOracle.java` emits `"overrides": true` on `decl`
  facts using `Elements.overrides` and `Elements.hides` across all
  supertypes (catching overrides without `@Override`), and
  `Category::SignatureEdit` (`facts/edits.rs::edit_breaks_every_call`)
  admits only methods with
  `!method.overrides && calls.all(|c| c.overloads <= 1)` so `javac`
  breaks every call site (while `Category::MethodWithCallers` for
  `G8`/`J2` keeps overriding and overloaded methods; if a compared
  project has fewer than 20 qualifying `SignatureEdit` sites, switch
  site validation for that project to compiling each candidate edit with
  `javac`). Removed imports expect errors on uses; `J1` and `J2` plant a
  line that needs formatting, and pass when the answer changes the text
  and a second pass over the result changes nothing; `J3` judges on-type
  formatting after a newline by indentation; `L5` stops on a line and
  checks names referenced up to it; `I2` rename avoids methods
  overriding library methods, verifies the full override family plus
  type imports and constructors by applying the returned edits to
  scratch copies under temp storage (without mutating the watched
  clone), and passes only when every `javac`-resolved occurrence is
  renamed and every other character stays unchanged independent of how
  edits are chunked, verified from cached facts without recompiling per
  sample (following `SPC-0360`'s rename scope; a compared server whose
  own specification defines a different rename scope requires per-server
  expected-edit rules); `I3` passes if any code action inserts the
  expected import; `K3` targets statement labels and matching
  `break`/`continue`; supertypes ignore `java.lang.Object`.
- **Concurrency and file discovery (`REQ-3946`, `REQ-3996`):** `M2`
  cancels each superseded completion and counts `stale` only when an
  answer belongs to an older text than current when sent (ignoring older
  completions unanswered 2 s after the newest, one limit for all of
  them); `M1` counts an error that arrives before the cancellation as
  `error`; `M4` judges each answer of the storm by its own request's
  rule, folding ranges by the blocks of the facts; `Q5` runs in a
  session with `didChangeWatchedFiles.dynamicRegistration = false`, uses
  a 15 s timeout, and records `not offered` if the server still attempts
  `client/registerCapability` for `workspace/didChangeWatchedFiles`.

### Scenarios

Each scenario is declared as a Rust `Spec` value in
`crates/tools/vlie-bench-servers/src/servers/catalog.rs` and implemented
under `crates/tools/vlie-bench-servers/src/servers/scenarios/` rather
than an external data file because paced edits, cancellation, and
file-system events require timed sequences. The full catalog runs by
default (never a random subset) so runs stay comparable over time, using
`--project` and `--group` to narrow interactive runs; if a full
5-project, 4-server run exceeds 24 hours on the reference machine, split
the catalog into a default set and an extended set by a new decision.
The default projects are `jackson-databind`, `rxjava`, `spoon`, `guava`,
and `checkstyle` (pure-Java modules, Maven/Gradle, no native modules,
`REQ-3979`). Each new Java LSP request class Vlie gains adds a scenario
to `CATALOG` and the table below; unit test
`the_catalog_matches_the_specification` enforces exact parity between
`CATALOG` and this table:

| Group | Identifiers and what each measures                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ----- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| A     | A1 spawn to initialize answer; A2 `initialized` to first syntax answer; A3 spawn to first syntax answer, cold and warm, for the largest file up to 5,000 lines, the smallest non-empty class, a test file and the file deepest in its module (`REQ-3953`); A4 each cache state; A5 a file opened after indexed; A6 shutdown to exit; A7 model preparation before the run, for a server that reads a model, with the seconds its compile took as a second figure, read from the sync's `Maven build phase:` line, and 0 where `vlie sync` compiled nothing (`REQ-3983`); A8 each cold milestone from a project with no model, which adds A7 for such a server and repeats the milestone for one that imports the build in its startup |
| B     | B1 initialize answer; B2 first syntax answer; B3 first semantic answer; B4 first diagnostics; B5 indexed; B6 settled (`REQ-3933`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| C     | C1 typing a method body at 10, 50 and 150 ms per keystroke, with processor (CPU) time per keystroke (`REQ-3955`); C2 typing with completion after each edit; C3 signature edit; C4 import added and removed; C5 new buffer; C6 each sync kind the server advertises (`REQ-3954`); C7 2,000-line paste; C8 undo of it; C9 save; C10 100 edits in one second; C11 close and reopen                                                                                                                                                                                                                                                                                                                                                     |
| D     | D1 diagnostics after a body edit; D2 after a signature edit, to every dependent (`REQ-3956`); D3 pull and push; D4 an error fixed; D5 workspace diagnostics; each reports the first diagnostics message apart from correct diagnostics, beside `diagnostics_delay` (`REQ-3957`)                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| E     | E1 member access, empty prefix; E2 member access at one, two and three typed characters, re-querying an incomplete list (`REQ-3958`); E3 static member; E4 unqualified names; E5 a type not imported; E6 constructor after `new`; E7 statement start; E8 annotation; E9 Javadoc tag; E10 lambda parameter; E11 generic chain; E12 method reference; E13 override; E14 string and comment, expecting an empty list; E15 `completionItem/resolve` with the import edit (`REQ-3959`); E16 the largest list; E17 broken code                                                                                                                                                                                                             |
| F     | F1 signature help after `(`; F2 active parameter after `,`; F3 hover on a project symbol; F4 on a library type; F5 on a generic local                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| G     | G1 definition in the project; G2 into a library class; G3 into the JDK; G4 type definition and declaration; G5 implementation with many implementors; G6 references on a local, a private method and a common public name; G7 document highlight; G8 call hierarchy; G9 type hierarchy                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| H     | H1 document symbols, largest file; H2 smallest file; H3 workspace symbol, exact name; H4 prefix; H5 capital-letter abbreviation; H6 empty and broad query; H7 before and after indexed                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| I     | I1 `prepareRename`; I2 rename; I3 `quickfix` code action for an unresolved import; I4 organize imports; I5 extract local; I6 `codeAction/resolve`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| J     | J1 document formatting; J2 range formatting; J3 on-type formatting; J4 an already formatted file                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| K     | K1 folding ranges; K2 selection range; K3 linked editing range; K4 document links; K5 semantic tokens, full; K6 delta; K7 range                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| L     | L1 inlay hints; L2 inlay hint resolve; L3 code lens; L4 code lens resolve; L5 inline values                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| M     | M1 cancellation of a long request, timed from `$/cancelRequest` to the response (`REQ-3961`); M2 five completions in flight, newest wins; M3 requests before indexed, in a session of its own started after the main one ends, on the same clone and the state it left (`REQ-3962`); M4 a mixed storm of 100 requests a second for 30 s; M5 an edit while references run (`REQ-3963`)                                                                                                                                                                                                                                                                                                                                                |
| N     | N1 process-tree resident memory; N2 CPU time per group; N3 memory after every document closes; N4 persisted-state size                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| O     | O1 5,000 edits at 150 ms with a completion every ten, latency and resident memory per 500-edit window (`REQ-3964`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| P     | P1 symbols, completion and diagnostics on copies with a missing closing brace and a missing semicolon (`REQ-3965`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Q     | Q1 a file created on disk; Q2 a file deleted on disk; Q3 a client rename through `willRenameFiles`; Q4 200 files changed at once; Q5 discovery with the watcher capability off (`REQ-3966`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |

Groups `F`–`L` cover every Java editing request advertised by at least
one compared server (`REQ-3960`), and all edits flow through
`textDocument/didChange` (`REQ-3954`). A `willSaveWaitUntil` answer
passes only if it is null or contains text edits that apply to the
current document.

### Resources

`crates/tools/vlie-bench-harness/src/sampler.rs` spawns a background
thread that reads memory and accumulated CPU time every 100 ms via
`sysinfo`, for the server and every process below it (capturing child
Maven/Gradle processes). A figure is the resident memory summed over the
processes: a thread shares its process's memory and isn't counted again,
and a page two processes share counts in each. A process is counted
while its start time is the one it was first seen with, so a reused PID
joins no tree, and it stays counted when its parent exits first. A
reading after the server exited is no sample, and the CPU time of a
child that exited stays in the sum. Each completed editing window uses
the last RSS sample taken within that window. A missing reading records
a failed sample with the memory unit. The growth verdict requires both
the first and last window readings.

- Reports peak process-tree RSS (`N1`) and RSS at each milestone
  (`REQ-3967`).
- After closing all open documents, takes the first reading that every
  later one stays within 2% of for 5 s, or the last reading after 60 s
  (`N3`, `REQ-3968`). An `N1` or `N3` without a reading is still a
  figure in bytes. It records `crashed` when the server exited, `error`
  when its output can't be read any more, and `failed` when it still
  runs.
- Computes user + system CPU seconds per scenario group (`N2`,
  `REQ-3969`) and disk bytes of `state.paths` before spawn and after
  exit (`N4`).

### Report, record, and testing

`crates/tools/vlie-bench-servers/src/servers/record.rs` and `stats.rs`
summarize and serialize every run:

- **Per-request scenarios (`REQ-3948`, `REQ-3949`):** Pools warm
  `passed` samples across runs and prints `p50`, `p95`, `p99`, `max`,
  and sample count `(n=...)`, plus round-0 minimum separately
  (`REQ-3978`). `p95` with `< 20` samples or `p99` with `< 100` samples
  prints as `max <v>`.
- **Per-run scenarios (`REQ-3950`):** Reports minimum across runs with
  spread percentage.
- **Provenance (`REQ-3931`, `REQ-3942`):** Every scenario records
  explicit `start` and `stop` protocol events. `ComparisonRecord` stores
  `conditions` (revision, profile, machine, runner class, CPU model,
  jobs, cache, load), `comparison` (JDK release, heap, collector,
  page-cache state, network state, position rule, runs), per-server
  `id`, `name`, `version`, `settings`, `import` mode and
  `persisted_state` (whether the server keeps state between sessions,
  and that cold runs start without it), and `skipped`: each server or
  project that was asked for and not measured, with the reason. The
  report lists scenarios in catalog order. Saved to
  `target/bench/<revision>-servers-<label>.json`.
- **Unit tests:** the companion crates `vlie-bench-harness-tests`,
  `vlie-bench-interactive-tests`, and `vlie-bench-servers-tests`
  exercise framing, timestamp boundaries, request multiplexing,
  description validation, facts schema and cache keys, deterministic
  position selection, scenario judges, sampler arithmetic, record
  serialization, and budget decisions. The inventory in each owning
  crate's root module links to the tests. The nightly Vlie-only LSP
  budget gate is specified in SPC-0830. Its Java and Kotlin sessions
  share the comparison soak schedule, process-tree sampler, and RSS
  growth threshold.

## Failure paths

| Condition                                                                             | Current behavior                                                                                                                                                                            |
| ------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Download fails SHA-256 check, or stands still for 60 s                                | Download is deleted, server is skipped with a message, other servers still run, and the run exits `1` after saving                                                                          |
| Server fails to install or start                                                      | A server that fails to install is skipped and the run exits `1` after saving the rest; one that fails to start records `B1`                                                                 |
| Project lacks `.vlie/project.json`, has no Java source, or exceeds `--max-unresolved` | No facts are written, project is skipped with diagnostic count, and the run exits `1` after saving the rest                                                                                 |
| Project build tool (`mvn`/`gradlew`) fails in `prepare_build`                         | Error is printed and measurement proceeds with whatever is on disk                                                                                                                          |
| Model import command (`A7`) fails                                                     | `A7` records `error`, `A8` is omitted for that server, and sessions run against whatever clone state exists                                                                                 |
| Request receives no response within 60 s (`Q5`: 15 s)                                 | Sample records `timeout` and the scenario continues                                                                                                                                         |
| Older `M2` completion unanswered 2 s after newest                                     | Dropped without counting `stale`                                                                                                                                                            |
| `M3` or `Q5` request not in `initialize` capabilities                                 | Waits up to 5 s for `client/registerCapability` before recording `not offered`; a server that ends meanwhile records `crashed` or `error`                                                   |
| Milestone notifications/probe fail within `--milestone-timeout`                       | Missing matchers/methods are printed, milestone records `timeout`, and remaining groups still run because `REQ-3962` measures pre-readiness behavior and outcome tallies expose the failure |
| Server exits mid-session, or its output stops being framed                            | Failing sample records `crashed` (`error` for the framing) with stderr saved in `logs/`, and subsequent groups in the same session fail the same way until the next session starts          |
| Install cache exceeds 10 GB                                                           | One-line notice printed to stderr and run continues                                                                                                                                         |
