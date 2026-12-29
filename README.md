# Vlie

[![Website](https://img.shields.io/badge/web-vlie.dev-blue)](https://vlie.dev)

Vlie is a native Rust language server and command-line analyzer for Java
and Kotlin®. It provides diagnostics, navigation, completion,
formatting, and selected code actions through the Language Server
Protocol (LSP). Code actions respect the source language level of the
file's compilation. Syntax highlighting starts when an open Java or
Kotlin file is parsed and gains semantic detail as the workspace and
classpath load. Go to definition offers the overload candidates when a
Java or Kotlin call is ambiguous or has no applicable overload. Kotlin
call resolution includes member extension properties supplied by
implicit dispatch receivers, with generic receiver arguments and
applicability checked before calls of their values through `invoke`.
Bare Kotlin property reads search accessible members of the implicit
receiver tower, including Java synthetic getter properties.

Kotlin `when` branch analysis resolves bare singleton object names
through sealed hierarchies in source files and classpath libraries.
Kotlin smart casts use a proven non-null safe-cast or safe-call result
to refine the guarded value in subsequent member access, including when
an equality comparison matches a non-null property or parameter.
Captured local smart casts remain stable when escaping writes resolved
before the read preserve the narrowed type, including writes in class
members. Kotlin property getter contracts refine the receiver on the
matching result branch. Definite assignment honors local Kotlin
`lateinit var` declarations, whose initialization is checked at runtime,
while ordinary uninitialized local reads produce diagnostics.

Java callers resolve Kotlin internal member functions and property
accessors under their JVM names when the owning Kotlin compilation's
module name is known. Go to definition and find references follow these
module-suffixed names, and rename preserves the suffix on Java uses.
Changed-file checks also follow Java callers through these names.

Hover and signature help display Javadoc and KDoc from attached library
sources, including the JDK source archive.

Kotlin inlay hints show inferred types for local declarations and
properties, including types inferred from expression-bodied getters, and
the return types of expression-bodied functions. A getter-only property
can declare its type on the getter. In a lambda with a receiver they
show what `this` is, and before the last expression of a multi-line
lambda they show the lambda it is the value of, such as `^let`. Each
kind of hint has its own `vlie.inlayHints.*` setting.

Kotlin analysis includes the companion `serializer` functions generated
for classes annotated with `kotlinx.serialization.Serializable` or a
`MetaSerializable` marker, including generic serializers and named
companions.

Editor color previews recognize constant Android and Compose color
calls, including Kotlin palettes built from unsigned values.

The [user guide](https://vlie.dev) starts with
[Getting started](https://vlie.dev/getting-started): install Vlie, sync
a Maven or Gradle project, check it and open it in an editor.
[Supported platforms and versions](https://vlie.dev/supported-platforms)
says what Vlie runs on and how long a release gets fixes. The pages are
in [`guide/`](guide/README.md).

Vlie's recorded development began on May 28, 2026. The original
development history remains in the project's private repository.
Language names describe the source languages Vlie supports.

## Pre-alpha status

| Area              | Available today                                                                                                                                                                                                                | In progress                                                                              |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------- |
| Java              | Analysis and formatting for Java 8–27, including Java 25 compact source files, module imports, and flexible constructor bodies                                                                                                 | Additional compiler parity                                                               |
| Kotlin            | Parsing and version checks through Kotlin 2.5, smart casts, opt-in checks on resolved calls and properties, and analysis of classpath declarations and extension defaults                                                      | Broader diagnostic and type-inference parity                                             |
| Build integration | Trusted Maven, Gradle, and Bazel (Java and Kotlin JVM targets on Bazel 7–9) sync, including mixed Maven/Gradle workspaces and Android debug variants                                                                           | Additional Bazel rule families (Android), build layouts, and dependency resolution cases |
| Editor tooling    | LSP navigation, completion, diagnostics, formatting, rename, and selected fixes                                                                                                                                                | Broader refactoring support and more verified installation environments                  |
| CI and extensions | JSON, SARIF, GitHub Actions, and GitLab Code Quality diagnostics, compiler-oracle suites, and Starlark processor extensions with API 2.0 and 1.5 compatibility, and transactional Starlark scripts and experimental transforms | Broader extension APIs and framework modeling                                            |

Java, Kotlin, and Kotlin scripts offer **Extract to local variable** for
eligible expressions. The action inserts a local binding before its
statement and can replace safe repeated occurrences in dominated blocks.
Preview or apply any registered range refactoring from the CLI with
`vlie refactor <kind> <path>:<line>:<col>[-<line>:<col>]` (add `--apply`
to write changes, `--option key=value` for provider options such as
`name=<ident>`, or `--list <range>` to list offered refactorings as
commands). Like `vlie rename`, `--apply` needs a trusted Git workspace
without uncommitted changes in the touched files, unless you add
`--allow-dirty`, and never overwrites unsaved editor buffers. Configure
the defaults in `.vlie.toml`.

```toml
[refactor.extract_local_variable]
replace_all_occurrences = false
declare_final = true
use_var = true
```

**Remove unused parameter** and **Move parameter left** or **right**
change a Java method or a Kotlin function together with every Java and
Kotlin call. A removed argument with side effects becomes a statement
before its call. Vlie refuses the action when it can't keep what the
program does, such as for a method reference or an overridden method.
Kotlin parameter moves and removals preserve named arguments and default
values of retained parameters, and update Java callers of
`@JvmOverloads` functions. The service supports inserting defaulted
Kotlin parameters while preserving Kotlin argument bindings and
supplying constant defaults to Java callers when needed.

Java **Change signature**
(`vlie refactor change-signature <path>:<line>:<col> --option name=<new> --option parameters="#1 int b, #0 int a, int bonus = 0"`)
edits a Java method or constructor name, return type, access modifier,
parameters, and `throws` clause across its override family and all Java
and Kotlin callers. In editors, it is offered to clients that support
the `vlie/inputRequest` option prompt.

Hover, signature help, and generated library documents share declaration
formatting. Kotlin signatures display platform nullability, mutable
properties, extension receivers, modifiers, default-value markers,
variadic parameters, and primitive arrays.

Kotlin analysis honors Java source nullability annotations from
recognized packages, including record accessors that return a varargs
component's array. Annotation names resolve through Java imports and the
declaring package. Kotlin overload resolution follows applicable
receiver and import scopes, including functions with default and vararg
parameters. A Kotlin function-type overload takes precedence over a
Kotlin declaration requiring conversion to a Java functional interface
when both apply at the same scope level, except for overrides of Java
methods.

Find references and rename follow Kotlin property overrides, including
related Java getter and setter declarations. Java field renames also
rename trivial getters and setters and their callers by default.
Renaming a Kotlin parameter also renames its named-argument labels, a
Kotlin name that needs backticks is written with them, and an import
alias keeps its name. Configure these options in `.vlie.toml` to control
a workspace rename.

```toml
[refactor.rename]
rename_accessors = true
rename_in_strings_and_comments = false
```

Enable `rename_in_strings_and_comments` to update whole-word matches in
strings and comments in files participating in the rename.

In Kotlin, go-to-definition, find references, and signature help follow
the selected constructor overload, including calls to Java and library
classes. Implicit default constructor calls lead to their class
declarations.

When an editor requests a Kotlin file move across packages, Vlie updates
imports and package-qualified references to top-level functions and
properties.

Find references, reference code lenses, and incoming call hierarchy
include Java and Kotlin uses of the same JVM library member across
compilation-specific archive copies.

While editing Java, the document outline retains later class members
when a missing closing brace leaves a body open before a member with an
access modifier.

Java and Kotlin code lenses show reference and implementation counts.
When a declaration moves or is deleted, the editor needs a fresh lens
list.

The compiler-oracle suites compare selected cases against `javac` and
`kotlinc`. See [the project record](project/README.md) for precise
behavior and coverage.

## Try it

To use Vlie from a coding agent, install it, then run `vlie agent setup`
([details](#coding-agents)).

Install the release for your host on Linux or macOS with:

```sh
curl -fsSL https://raw.githubusercontent.com/vlie-dev/vlie/main/install.sh | sh
```

On Windows, run this command in PowerShell 7 or later:

```powershell
Invoke-RestMethod https://raw.githubusercontent.com/vlie-dev/vlie/main/install.ps1 | Invoke-Expression
```

The installer scripts are also available as assets on each release page.
Both scripts check the archive checksum and verify its build attestation
when authenticated GitHub CLI 2.68 or later is available. If attestation
verification is unavailable, they report that only the checksum was
verified. A failed attestation rejects the installation. They install
the pair to `~/.local/bin` or `%LOCALAPPDATA%\Programs\vlie` on Windows.
Use `--dir` to choose another directory and `--version` to pin a
release, including a deliberate downgrade. Both binaries are staged
before replacing the installed pair, and a failed engine replacement
restores the client. On Windows, the engine can't be replaced while a
background `vlied` runs from it: before you upgrade, close your editors
and wait for `vlied` to exit, by default ten minutes after its last
client. Add the installation directory to your PATH.

On Debian, Ubuntu, Fedora and RHEL with glibc 2.35 or later, you can
instead download the release's `.deb` or `.rpm` for x64 or arm64 and
install it with `sudo apt install ./<file>.deb` or
`sudo dnf install ./<file>.rpm`. It puts `vlie` and `vlied` in
`/usr/bin`. There is no package repository, so upgrade by installing the
newer release's package.

Alternatively, download the archive for your platform from
[GitHub Releases](https://github.com/vlie-dev/vlie/releases). Extract it
and keep `vlie` and `vlied` together in the same directory. Both names
end in `.exe` on Windows. Releases with attestations list the
verification command in their notes
(`gh attestation verify <asset> --repo vlie-dev/vlie`, GitHub CLI 2.68
or later).

On macOS, check a download with
`tools/verify-macos-release.sh <dir> <version> <platform>` from a
checkout of this repository with `jq` and a Rust toolchain (or a
prebuilt `xtask` binary in `VLIE_XTASK`) available. It checks the
archive checksum and both build IDs, verifies both Developer ID
signatures and Apple notarization, and runs the Java and Kotlin CLI and
LSP smoke test. The release notes record the result for Intel and Apple
Silicon and identify unsigned binaries whose signatures could not be
verified.

Or install from a release tag with Cargo (requires Rust 1.100.1 or
later):

```sh
cargo install --locked --git https://github.com/vlie-dev/vlie --tag v<version> vlie vlied
```

A source build has no PGO profile or release attestation, so the release
archives are the faster and verifiable choice.

Or build from a local checkout:

```sh
cargo build --locked --profile dist -p vlie -p vlied
./target/dist/vlie version
```

The build produces the `vlie` command and `vlied`, the engine it runs.
Keep the two from one build in the same directory: without its `vlied`,
`vlie` answers only `--help` and `version`, and reports a broken
installation otherwise. The build takes its revision from the Git
checkout; to build a source tree without one, set `VLIE_BUILD_COMMIT` to
its revision.

`vlie version --json` reports the client's build identity, its sibling's
editor protocol and feature lists, and whether a local daemon is running
or a remote daemon address is configured. It starts no daemon. A failed
sibling inspection gives null protocol and feature fields. The LSP
`initialize` response advertises the server's editor protocol and custom
features, including when a remote daemon serves the session.

Vlie checks GitHub for a newer release in its own stable or pre-release
channel at most once per day. The background request carries no user
identifier, project data or installed version. A notice appears once per
newer version on terminal stderr or in the editor when it uses a system
server. Bundled servers, CI, MCP, structured output, `doctor`, `--quiet`
and offline mode skip the check.

To disable release checks, set `release_check = false` at the top level
of your user `config.toml` (`$XDG_CONFIG_HOME/vlie/config.toml` or
`~/.config/vlie/config.toml`), or set the environment variable
`VLIE_NO_RELEASE_CHECK=1`. The user configuration directory also holds
the small release-check state file.

Use semantic navigation queries from the project root to locate Java and
Kotlin declarations, types, implementations, references, and
hierarchies.

```sh
vlie def 'p.Shape#area'
vlie type-def 'p.Shape#area'
vlie impls p.Shape
vlie refs 'p.Shape#area' --format json
vlie hierarchy 'p.Shape#area' --call --in
vlie hierarchy p.Shape --type --in
```

Ask what a declaration is, what type it has, and what a file holds.

```sh
vlie symbols Shape --scope deps --kind interface
vlie outline src/main/java/p/Shape.java
vlie hover p.Shape
vlie type-at src/main/kotlin/p/Main.kt:12:9
```

Queries read saved files and return results with canonical targets. Use
`--limit 0` to print all results.

`vlie check`, `def`, `type-def`, `impls`, `refs`, `hierarchy`,
`symbols`, `outline`, `hover`, `type-at`, `run`, `eval`, `fmt`, `fix`,
`sync`, `trust`, `mcp` and `lsp` run in a background `vlied`, which
`vlie` starts on first use, one per user and build. During an upgrade,
each build serves its own clients and keeps its own store format while
sharing the workspace collection permit. Compatible checks and the calls
of `vlie mcp` reuse one warm analysis of their workspace and verify
source files and extensions against disk before answering. A compatible
finite check with an attached editor reads its unsaved buffers by
default. Use `vlie check --disk` to analyze saved text. For files with
unsaved edits, the answer identifies the text source (`overlay` or
`disk`). Workspaces have isolated analysis state. Batch checks, watch
checks, and editor diagnostics share severity resolution and
compilation-view merging.

The daemon exits after ten minutes without a client. Daemon settings
live in `config.toml` in `$XDG_CONFIG_HOME/vlie` (by default
`~/.config/vlie`; empty and relative configuration roots are ignored),
or in the corresponding environment variables:

```toml
[daemon]
enabled = true
idle_timeout_secs = 60
# max_memory_mb = 2048
# address = "unix:///path/to/vlied.sock"
# log_level = "info"
```

The environment overrides are `VLIE_DAEMON_ENABLED`,
`VLIE_DAEMON_IDLE_TIMEOUT_SECS`, `VLIE_DAEMON_MAX_MEMORY_MB`,
`VLIE_DAEMON_ADDRESS`, and `VLIE_DAEMON_LOG_LEVEL`. The shorter
`VLIE_DAEMON_IDLE_SECS` and `VLIE_DAEMON_ADDR` aliases also work. A
configured address prevents local daemon startup. Workspace `.vlie.toml`
daemon settings are ignored with a warning. `vlie doctor` displays the
effective settings.

The daemon keeps its memory within `max_memory_mb`, half of physical
memory by default, by hibernating the workspaces used least recently.
`VLIE_DAEMON_MAX_MEMORY_MB` overrides the setting. A hibernated
workspace loads again on its next call. On Linux and macOS the daemon
also exits, once no call is running, when the system reports memory
pressure.

Pass `--no-daemon`, set `enabled = false`, or set `VLIE_NO_DAEMON=1` to
run a command in its own process and leave none behind, as in a CI job
or a container. Ctrl+C ends a command in either mode, including while it
waits for standard input. The
[daemon specification](project/specs/SPC-0755-daemon.md) says how the
two differ.

The daemon logs to `vlie/vlied-<build_id>.log` in `~/.local/state` on
Linux, `~/Library/Logs` on macOS and `%LOCALAPPDATA%` on Windows, and
keeps three files of at most 10 MiB each. `vlie daemon status` prints
the path, and `vlie daemon logs [-f] [--lines N]` prints or follows the
log.

Set `VLIE_LOG` (or `RUST_LOG` when `VLIE_LOG` is unset) to control logs
for any subcommand. Logs go to stderr, default to `warn`, and `-v`
raises the default to at least `info` while preserving target
directives. For example, `VLIE_LOG=warn,vlie_analysis=debug vlie check`
shows analysis logs. `VLIE_LOG=debug vlie --no-daemon check` includes
startup span durations, workspace roots, and file counts for project
detection, workspace bootstrap, and VFS scans. Use `--log-format json`
for line-delimited structured stderr log records with span context. The
default is `human`.

`VLIE_LOG=vlie_analysis::stage=debug vlie check` reports per-file query
spans and completion timings (`elapsed_ns`), including body identities
for lowering, inference, CFG construction, and dataflow.

Use `vlie daemon start` to start it explicitly (`--foreground` keeps it
attached, and `-v` raises the foreground daemon's default log level),
`vlie daemon status --format json` to inspect process metrics,
`vlie daemon list` to list retained and open editor workspaces along
with repository groups, shared interned entry counts, and per-worktree
delta sizes, `vlie daemon trace --output trace.json [--seconds N]` to
record live Chrome trace JSON (openable in Perfetto) without restarting
the daemon, `vlie daemon evict <path>` to release one, `vlie daemon gc`
to reclaim cached memory, and `vlie daemon stop` to shut down after
finite calls finish and editor, MCP and watch sessions end. An open
`vlie lsp` bridge reconnects after a daemon crash or stop, restores
unsaved buffers and refreshes editor results. It exits with an error
after three failed reconnects within a minute. Status counts admitted
editor reconnects. Inspection never starts a daemon.

The daemon shares a bounded analysis pool across its workspaces and
reserves workers for interactive editor queries while batch checks and
background indexing run. A check's `--jobs` setting caps its share of
that pool.

A `vlie` in a container or devcontainer can use a `vlied` on the host or
in a sidecar. Start the daemon with an address, and give the client the
same address:

```sh
# Where the daemon runs:
vlie daemon start --listen tcp://0.0.0.0:7450 --token-file ~/.vlie-token \
  --allow-root /worktrees --token-root /worktrees/wt1 \
  --allow-library-root /home/build/.m2

# In the container:
export VLIE_DAEMON_ADDRESS=tcp://host.docker.internal:7450
export VLIE_DAEMON_TOKEN="$(cat /run/secrets/vlie-token)"
export VLIE_PATH_MAP='/workspace:/worktrees/wt1;/home/container/.m2:/home/build/.m2'
cd /workspace
vlie check
```

An address is `unix:///path/vlied.sock` (also a socket bind-mounted into
the container, used by the same user), `npipe://\\.\pipe\name`, or
`tcp://host:port`. It can also be `address` in the `[daemon]` table of
`config.toml`; `VLIE_DAEMON_ADDRESS`, or its alias `VLIE_DAEMON_ADDR`,
overrides the file, and `--daemon-addr` overrides both. With an address
set, `vlie` never starts a daemon or runs a command itself: a daemon it
can't reach is an error. The two may be different Vlie builds that share
a protocol version.

When the workspace has different paths on each side, declare one or more
`--path-map CLIENT_ROOT:DAEMON_ROOT` options (or a semicolon-separated
`VLIE_PATH_MAP`). The daemon translates CLI paths, project model paths,
MCP source paths, and LSP file URIs. The daemon administrator can repeat
`--allow-root` to limit workspace admission, `--token-root` to limit the
TCP token, and `--allow-library-root` to admit mapped dependency caches
outside the workspace. A confined attachment reads a model prepared
inside the container, runs analysis and formatting within its own
workspace, and refuses build execution, trust changes, and
`fmt --changed-since`. The daemon runs the command with its own
environment and toolchains. TCP needs a token and is not encrypted, so
keep it on the loopback or a container network. The daemon leaves after
its idle time like any other; raise `VLIE_DAEMON_IDLE_SECS` to keep it.

A release's notes list each Windows platform as `signed` or `unsigned`.
For a `signed` `win32` archive, download its `.sha256` file beside it
and run the verification with the signer named in the notes
(`Windows signer`):

```powershell
./tools/verify-windows-release.ps1 -Archive vlie-<version>-win32-x64.zip -Subject '<signer>'
```

It fails unless the checksum matches and both executables have valid
Authenticode signatures, trusted timestamps, and the expected signer.

For a Maven, Gradle, or Bazel project with no synced model, `vlie check`
prints a hint to run `vlie sync --trust` if the workspace is untrusted.
Until a complete model is available for a compilation—including an
unsynced workspace or a synced compilation view whose dependency
resolution, source generation, or nested build did not complete—Vlie
suppresses unresolved dependency, type, method, and import errors on
that incomplete view while continuing to check syntax, local semantic
errors, and complete sibling compilation views of the same file.
Re-running `vlie sync` (or `vlie sync --resync` to discard an
interrupted or partial sync) restores full unresolved-name checks once
the build resolves cleanly. The classpath configuration warning counts
affected files per workspace root. Vlie also reports one workspace
warning when any compilation lacks its JDK or Kotlin standard library.
In a trusted workspace, `vlie check` syncs automatically on the first
check, after build-file changes, and when its model lacks build-file
hashes or information recorded by the running Vlie. Use `--no-sync` to
skip automatic sync and the missing-model hint. The configuration
advisory still reports affected files. When the model is stale and no
sync ran or it failed, `vlie check` and the language server report
"Project model is stale. Run `vlie sync`." on a changed build file or
the model itself.

To sync a project you trust and then analyze the resulting model:

```sh
vlie sync --trust --project-dir /path/to/project
vlie check --all --no-sync --project /path/to/project
```

Configure build arguments for explicit sync, automatic check sync, and
the language server in `.vlie.toml`:

```toml
[sync]
timeout_secs = 3600
offline = true

[sync.maven]
profiles = ["development"]
# daemon = true
properties = { feature = "enabled" }

[sync.gradle]
properties = { feature = "enabled" }
init_scripts = ["gradle/setup.gradle"]

[sync.bazel]
targets = ["//services/..."]
```

Set `daemon = true` under `[sync.maven]` to prefer Maven Daemon (`mvnd`)
when installed on `PATH`, even when the project has a Maven wrapper. The
daemon can stay alive between syncs. If `mvnd` is unavailable or the
setting is omitted or false, sync uses the wrapper or system Maven.

Use `--timeout-secs`, `--offline` or `--online`, `--maven-profile`,
`--maven-property NAME=VALUE`, `--gradle-property NAME=VALUE`,
`--gradle-init-script PATH`, and `--bazel-target PATTERN` to override
settings for a single `vlie sync`. Changing `[sync]` settings or a
configured init script makes the project model stale.

### Proxies, private repositories, and certificates

Maven and Gradle keep their own proxy, mirror, credential, and trust
store settings (`settings.xml`, `gradle.properties`), and Vlie uses them
as they are. A sync runs with the environment of the terminal or editor
that asked for it, limited to system, proxy, JVM, Maven, Gradle, Kotlin,
Android, and Bazel variables. Name any other variable your build reads,
such as a repository password, in `.vlie.toml`:

```toml
[sync]
environment = ["NEXUS_USER", "NEXUS_PASSWORD"]
```

An editor started from the desktop lacks your shell's variables. Set
`vlie.syncLoginShell` to take them from your login shell, or point
`vlie.syncEnvironmentFile` at a file of `NAME=value` lines.

A failed download names the host, what failed (proxy, credentials,
certificate, or a missing artifact), and the settings file to check,
without printing credentials. `vlie doctor` shows which settings file
and proxy apply.

Workspace processors and scripts under `.vlie/extensions/` require
workspace trust. For a workspace you trust, grant consent without
running a build, including in CI:

```sh
vlie trust --grant /path/to/project
vlie check --all --no-sync --project /path/to/project
```

Until trust is granted, diagnostics about generated members may be
incorrect. Use `vlie trust --revoke /path/to/project` to revoke consent.

When the language server opens a Maven, Gradle, or Bazel folder that was
never synced, it asks to sync it. With `vlie.sync` set to `"automatic"`,
a trusted folder syncs at once.

`vlie check` checks working-tree changes relative to `HEAD` and their
workspace dependents by default (falling back to the whole workspace
with a reason on stderr when Git is unavailable, the workspace is
untrusted, or a change cannot be bounded). Pass `--all` or `.` at the
workspace root for a whole-workspace check, `[PATHS...]` for specific
files or directories, `--staged` for staged changes and their
dependents, `--changed-since <REF>` for commits since
`git merge-base HEAD <REF>`, or `--project <DIR>` to point at another
workspace root.

`vlie check` lists at most 50 diagnostics, keeping the most severe, and
says on stderr how many it left out. Pass `--limit <N>` for another
bound, or `--limit 0` to list them all. SARIF, GitHub Actions and GitLab
Code Quality output is whole unless you pass `--limit`. The exit code
counts every diagnostic either way. If source discovery cannot read a
workspace source file or directory, the check reports its path on stderr
and exits with code `2`, including with `--quiet`. A path that
disappears during discovery counts as absent.

Pass `--strict` to validate the CST and HIR structure of every checked
file. Structural violations are reported on stderr and exit with code
`2`, regardless of `--fail-on`. Watch mode stops with the same exit code
on a structural violation.

To check a snippet without writing a file, pipe it in:

```console
echo 'class A { int x = "s"; }' | vlie check --stdin --language java
```

The language is `java` or `kotlin`, and reports name the file `<stdin>`.
Inside a workspace the snippet sees its sources and classpath; elsewhere
it is checked alone against the detected JDK.

To check proposed edits at their workspace paths without saving them:

```console
vlie check --overlay src/A.java=proposed.txt
cat proposed.kt | vlie check --overlay src/B.kt=-
```

Repeat `--overlay` for multiple files. The check applies all proposals
to an isolated snapshot and checks every proposed file along with its
dependents in the working set. Use `--file` to select one file. New
`.java` and `.kt` paths are accepted inside the workspace. Each UTF-8
proposal is limited to 8 MiB, and the combined input to 32 MiB. Scripts
run with `vlie eval` or MCP `vlie_eval` accept the same proposals via
`workspace.diagnostics(overlays = [{"path": "src/A.java", "text": "..."}])`.

`vlie check --base <REF>` (as well as `vlie eval --base <REF>`,
`vlie run --base <REF>`, and unconfined MCP `vlie_eval` with `base`)
analyzes a Git ref in a trusted repository through a read-only overlay
without creating a worktree or mutating the working tree, editor
overlays, or store entries, refusing refs whose build or extension
configuration files differ from the working tree.

`vlie check --dump-cst --file A.java` prints the file's syntax tree as
JSON (node kinds and byte ranges) without running analysis.

`vlie check --fix` applies each enabled, non-suppressed diagnostic's
sole safe quick fix to a fixpoint over in-memory overlays, skips
generated-source roots and files with error-level syntax diagnostics,
drops any pass that would introduce a new error-level diagnostic, and
writes changed files atomically (pass `--allow-dirty` to write to dirty
or non-Git workspaces, `--include`/`--exclude <GLOB>` to select files,
and `--dry-run` to preview edits as a unified diff and exit `1` when any
fix would apply).

Files whose parse reaches the 100-error budget or takes more than five
seconds receive syntax diagnostics only for that file content, in both
the CLI and editor.

If a diagnostic stage panics, Vlie keeps the findings from stages that
complete. `vlie check` labels the affected file’s findings
`[partial analysis]`. The language server marks a partial file report on
its diagnostic items and withholds actions that could remove imports
until analysis completes.

Use `vlie doctor --project /path/to/project` to investigate workspace
setup. It reports the JDKs, Kotlin standard library, build launcher,
workspace trust, model freshness, stores, and configuration without
running a build or writing to disk. Add `--format json` for a report to
attach to a bug.

Workspace indexes for `vlie check` and `vlie lsp` live in the user cache
(`$XDG_CACHE_HOME/vlie/repos`, or `~/.cache/vlie/repos` on Unix when
unset). The Git worktrees of one repository share them, so a new
worktree starts warm from what another one indexed, and an edit in one
never affects the results in another. Each worktree retains recent
toolchain-specific indexes so switching JDK or Kotlin versions can reuse
a warm index when switching back. Entries that no worktree has needed
for a week are removed. `vlie doctor` reports the discovered store
location and size, marking the path unconfirmed when macOS system JDK
discovery is unconfirmed. The persistent-store maintenance API also
reports retained table versions and last compaction, and physically
compacts or clears a store once no live mapping holds it.

Git worktrees of one repository share synced models and, inside `vlied`,
unchanged source texts, item trees, and word filters through a
content-addressed interner keyed by repository group. When a worktree
attaches beside a warm sibling, `vlied` computes the worktree delta,
reads and parses only changed files, keeps each worktree's database,
watcher, editor overlays, and generated-source directories isolated, and
tears down a session and reclaims its unique entries when its root is
removed (`git worktree remove`). When a worktree has no current model
and its build files, `.vlie.toml`, Vlie version, JDK and Kotlin version
match an earlier sync of a sibling, the automatic sync of `vlie check`,
`vlie eval` and `vlie mcp` writes `.vlie/project.json` from that sync
without running Maven or Gradle. A build that names its checkout in a
way Vlie can't rewrite, or writes classes or generated sources outside
it, is synced in each worktree. `vlie sync` always runs the build.

Maven, Gradle, and Bazel still perform the build and code generation.
`vlie sync` runs the trusted build tool to capture modules, compiler
options, classpaths, and source roots, including generated sources
exposed by the build (for Bazel, Java and Kotlin JVM targets on Bazel
7–9 via a bundled Starlark aspect). Bazel sync re-extracts affected
targets after local BUILD or Starlark macro edits when a compatible
complete model is available. Gradle sync uses the project's wrapper when
present and works with older releases such as Gradle 5.5 and 6.0 on a
compatible JDK. It discovers installed JDKs in standard macOS, Linux,
and Windows locations, SDKMAN and mise, and uses them for toolchains and
JVM retry. Gradle sync also exposes compiled Scala, Groovy, and other
JVM compiler outputs whose sources Vlie does not analyze to dependent
Java and Kotlin compilations, including modules with no Java or Kotlin
sources. Vlie then analyzes the model natively. Trust grants are per
workspace and can be granted, listed, or revoked with `vlie trust`.

Maven sync honors custom local repository locations. Installed reactor
siblings remain module dependencies so edits to their sources reach
dependent modules immediately.

Vlie checks the recorded javac options, including the class output
directory required by `-m` or `--module`.

The sync also captures the diagnostics the build's own javac reports,
such as an annotation processor's messages, into `.vlie/captured.json`.
Pass `vlie sync --capture off` (or set `vlie.captureBuildDiagnostics` to
`false` in VS Code) to import the same model with no capture: the sync
builds no capture plugin, replaces an earlier capture with a record that
says capture is off, and shows no build compiler diagnostics until a
capturing sync compiles. A Maven project built since its last change
compiles nothing, so after turning capture back on, change a source file
or run a clean build to capture. An unchanged, built Maven project also
skips source generation: a single module starts no build phase, and a
multi-module one that an earlier sync read starts none either, or stops
at `compile` where its modules depend on each other. `--build` and
`--resync` run generation anyway. `vlie check`'s automatic sync keeps
the last sync's choice.

Generated sources, such as `target/generated-sources/` and
`build/generated/`, are indexed for completion, navigation, and
resolution, and their compilation errors are always reported. Maven sync
assigns GMavenPlus-generated Java stubs to the main or test compilation
according to the stub-generation or root-registration goal. After a
failed or skipped Maven generation or processor compilation phase, sync
records unavailable protobuf, kapt, Groovy stub, and Java annotation
processor outputs on the affected compilations, so unresolved generated
declarations do not produce diagnostics even when their classpaths are
recovered. Lints and compiler warnings on generated sources are off
unless `.vlie.toml` sets `[lint] generated = true`. Configure diagnostic
groups, categories, and rules in `.vlie.toml` under `[lint.groups]`,
`[lint.categories]`, and `[lint.rules]`. `vlie check --list-groups`
shows each group's and theme's codes, whether each is on under your
`.vlie.toml`, and which setting decided it (`--format json` for the same
data as JSON). `[lint.rules]` entries accept either a severity string or
a table with an optional `level` key and typed per-rule parameters
(booleans, integers, strings, or string lists); a built-in rule accepts
only parameters declared on its descriptor (none are declared on
built-in rules), while extension rules pass typed parameters through
unchecked. In a multi-folder editor workspace, each file uses the
diagnostic settings of the deepest workspace folder containing it, or
the first folder for files outside the workspace. Changes to the
folder's `.vlie.toml` take effect without restarting the server.

Configurable diagnostics can be suppressed inline in Java and Kotlin
source with Java `@SuppressWarnings`, Kotlin `@Suppress` (including
`@file:Suppress` and use-site targets), `@SuppressLint`, and
`// noinspection <names>`. Annotations accept Vlie codes, `javac` lint
categories and `kotlinc` warning names, `"all"` (for configurable
Vlie-only advisories, mirroring `javac` and `kotlinc`), preferred Vlie
names (such as `unused`, `nullness`, `optional`,
`return-empty-collection`, `mutable-collection`, `unnecessary-boxing`,
and `simplifiable-library-call`), and foreign-tool names from Error
Prone, NullAway, Checker Framework (`checker` and `checker:key`), PMD
(`PMD` and `PMD.<Rule>`), SpotBugs, SonarQube (`java:S…`, `kotlin:S…`,
`squid:S…`, `javasecurity:S…`, `javabugs:S…`), detekt (`RuleName`,
`detekt:RuleName`, `detekt.RuleName`, and `detekt:<ruleset>:RuleName`),
ktlint (`ktlint:standard:<rule>`), diktat (`<RULE_NAME>` and `diktat`),
Eclipse warning tokens, Checkstyle check names, and Android Lint.
`// noinspection` accepts Vlie codes and declared Vlie or Android Lint
names; `@SuppressLint` accepts Vlie codes and Android Lint IDs.
Non-configurable compiler errors stay visible, except Kotlin's
invisible-access errors, which `@Suppress("INVISIBLE_REFERENCE")` or
`@Suppress("INVISIBLE_SETTER")` silences as `kotlinc` does. Same-line
`// vlie:ignore` comments suppress configurable Vlie-only diagnostics,
optionally restricted to names or codes. Foreign `// NOPMD`,
`// NOSONAR`, `// nosemgrep`, `// skipcq`, and `// CHECKSTYLE:OFF` /
`// CHECKSTYLE:ON` markers suppress advisories that declare names of the
corresponding tool. A colon and rule ID list narrows a foreign same-line
marker, for example `// nosemgrep: rule-id`. Checkstyle markers cover
the intervening range.

Use `vlie rename 'p.Shape#area' size` to preview a semantic rename
across Java and Kotlin as a unified diff. Add `--apply` to write the
changes atomically. The default writer requires a trusted Git workspace
and clean target files. Add `--allow-dirty` to bypass that Git check.

Run `vlie fmt --check` to verify formatting or
`vlie check --format sarif` to export diagnostics. With
`--output <FILE>`, each report atomically replaces the destination file.
Combine `--watch` with `--format sarif` or `--format gitlab` to stream
one compact JSON document per line, or add `--output <FILE>` to keep the
latest batch as a pretty JSON report. See the
[CLI specification](project/specs/SPC-0750-cli-command-surface.md) for
options and exit codes.

To adopt checks on an existing codebase, save a baseline and then report
only new findings:

```sh
vlie check --all --format json --limit 0 --output baseline.jsonl
vlie check --all --baseline baseline.jsonl
```

The baseline matches recorded occurrences by file, diagnostic code, and
message, so moving a diagnostic to another line preserves suppression.
Additional occurrences still count toward `--fail-on`. Set
`baseline = "baseline.jsonl"` under `[lint]` in `.vlie.toml` (resolved
relative to `.vlie.toml`) to apply the same baseline in both
`vlie check` and `vlie lsp`; `--baseline <FILE>` overrides the
configured path on the command line.

Run `vlie init` to write a commented default `.vlie.toml` in the current
directory; `--java-version <N>` and `--kotlin` set those values,
`--build-system gradle|maven|bazel` records the build system in a note,
and an existing file is never overwritten.

The configuration parser accepts Java and Kotlin compiler analysis
options under `[compiler.java]` and `[compiler.kotlin]`. Typed settings
such as Java `lint = ["all"]` or Kotlin `extra_warnings = true`
normalize to compiler flags before the raw `args` list. Analysis
currently uses the synced compiler arguments. See the [configuration
reference][configuration] for the accepted flags and validation rules.

Output is plain when piped. Pass `--color always|never|auto` to
override, or set `NO_COLOR` to turn `auto` off; no command prompts when
it has no terminal.

`vlie fmt --changed-since <REF>` formats existing source files changed
between the merge base of the ref and HEAD. It requires a trusted Git
workspace.

`vlie fmt` and the editor format each file with the same settings. Set
them in the `[format]` table of `.vlie.toml`, with `[format.java]` and
`[format.kotlin]` for one language (`.kts` scripts follow Kotlin), or in
`.editorconfig`; `.vlie.toml` wins. When no project configuration is
found, `vlie check`, `vlie fmt`, and the editor use personal defaults in
`$XDG_CONFIG_HOME/vlie/config.toml` (or `~/.config/vlie/config.toml`).
Pass `--config <PATH>` to `vlie check`, `vlie fmt`, `vlie fix`, or
`vlie refactor` to select one file for the entire run, including the
format settings used to lay out generated edits. See the [configuration
reference][configuration]. `vlie fmt --organize-imports` also organizes
each file's imports before formatting it: it removes duplicate and
unused imports and orders the rest, and `--check` and `--diff` report
both changes. To format a buffer from an editor or hook, pipe it through
`vlie fmt --stdin --stdin-filepath path/to/File.java`: the settings of
that path apply, and the file need not exist. `static_imports = "first"`
(Java) and `alias_imports = "last"` (Kotlin) change where organize
imports, add-import, completion imports, Fix all, and file moves put
static and aliased imports. In Java, organize imports also adds a
missing import when only one type can supply the name, and with
`on_demand_threshold` or `static_on_demand_threshold` set it collapses
imports into `.*` and expands them without changing what a name means.
Java code actions also replace an on-demand import with single imports
and qualify the uses of a static import. Kotlin scripts (`.kts`) support
the import quick fix, organize imports, and Fix all using the Kotlin
layout.

```toml
[format]
line_width = 100

[format.java]
indent_width = 2
static_imports = "first"
on_demand_threshold = 5
static_on_demand_threshold = 3

[format.kotlin]
indent_width = 4
alias_imports = "last"
```

## Scripts

A Starlark script asks the analyzed workspace several questions in one
run. It reads declarations, references, callers, types, hover text, and
diagnostics, and it can't change files. The result is JSON on stdout,
and `print` goes to stderr.

A script learns the API from the binary, one level at a time: `api()`
lists the areas and types, `api("ws.find")` explains one call and
`api(search = "callers")` finds one. It needs no synced or trusted
workspace. The [script API reference](crates/vlie-script/reference.md)
holds the same. Kotlin type aliases are declarations with reusable
targets, and `api("TypeAliasDecl")` describes their fields.

```sh
vlie eval "api()"
vlie eval "[c.declaration.target for c in workspace.find('p.Shape#area').items[0].callers().items]"
vlie run deprecated-callers --arg "files=src/main/**"
vlie run path/to/script.star
vlie run replace-deprecated-call --arg 'target=p.Clock#oldNow' --arg replacement=now
vlie run replace-deprecated-call --arg 'target=p.Clock#oldNow' --arg replacement=now --diff preview.patch
vlie run replace-deprecated-call --arg 'target=p.Clock#oldNow' --arg replacement=now --apply
```

`deprecated-callers` is bundled and lists the callers of every method
and function annotated `@Deprecated`, Java's or Kotlin's. Package your
own under `.vlie/extensions/<dir>/`, with a `vlie-extension.toml` that
declares its name and arguments; it runs once you trust the workspace. A
packaged transform uses `kinds = ["transform"]` and a `[transform]`
table with
`applies_to = ["com.acme.Clock.now", "src/generated/**/*.kt"]`, for
example. File enumeration and bulk diagnostics skip files unless a path
glob matches or the file may mention the qualified name's last segment.
List both spellings when a Java accessor and Kotlin property use
different names, such as `getNow` and `now`. The
[extension specification](project/specs/SPC-0330-starlark-extension-engine.md#scripts)
describes the manifest and every call. The transform host accepts
`main(ctx, args)` returning `ctx.edits`, with experimental primitives
for semantic renames, package moves, imports, and edits to host-issued
source locations. It returns a validated transaction to the embedding
caller, which can stage successive passes. `vlie run` previews a unified
diff without editing source files. Use `--diff <FILE>` for the complete
preview when it exceeds the 60,000-character stdout limit. Use `--apply`
to write the transaction atomically after origin and semantic checks.
`--allow-dirty` permits edits to uncommitted files or workspaces without
Git. The writer also refuses unsaved editor buffers. The CLI and the MCP
tool `vlie_eval` refuse new error-level diagnostics in touched, created,
or dependent files. The bundled `replace-deprecated-call` transform
replaces resolved calls to the selected deprecated method in Java and
Kotlin. The
[example sources](tests/fixtures/transforms/replace-deprecated-call/)
show the target and replacement used above. Both arguments are required.
`api("edits")` lists the calls.

Inline and packaged evaluations can also stage edits on `tx`. The
default read-only mode refuses `tx` calls. Preview them with
`--mode dry-run`, or write them atomically with `--mode commit` in a
trusted workspace. When an editor is attached to the daemon, commit
applies text edits to its open buffers through versioned
`workspace/applyEdit` and writes the remaining files to disk. It refuses
unsupported or independent unsaved buffers. Saved buffers of unsupported
clients use the disk writer. CLI commits report divergent editor text on
stderr as `text_source=overlay`. Commit refuses uncommitted files unless
`--allow-dirty` is explicit. `--verify parse_ok` (the default) checks
syntax; `--verify none` keeps the structural checks; and
`--verify no_new_errors` gates the merged staged set against baseline
error-level diagnostics, returning `tx.diagnostics_delta` (`fixed` and
`introduced`) and rolling back without writing when any new error
appears. After any `tx` staging call, later `ws` reads and `tx.check()`
in the same script see the staged text without modifying disk. Use JSON
format for the transaction status, diagnostics delta, and bounded
unified diff. The transform flags `--apply` and `--diff` are separate
from staging modes.

```sh
vlie eval --mode dry-run --format json "tx.rename_symbol('p.Shape#area', 'surface')"
vlie eval "api('tx')"
```

`tx.change_signature` changes a Java method or constructor together with
its overrides, calls and references in Java and Kotlin, and
`tx.add_parameter` adds a parameter with a default value to a Kotlin
function. One evaluation can combine them, and either the whole change
lands or no file is written:

```sh
vlie eval --mode commit --verify no_new_errors --format json \
  "tx.change_signature('p.Shape#area', name='surface', parameters=['#0', 'boolean exact = true'])"
```

A run stops at a work, memory, or time budget, which the `[starlark]`
table of `.vlie.toml` sets; the same table configures `rule_dirs`
(default `[".vlie/rules"]`) for repository `*.star` rule-file discovery
(repository rules do not yet run during `vlie check` or `vlie lsp`).

The engine also provides the WebAssembly Component Model runtime for
binary extension packs. It admits pinned components through the
versioned WIT interface under deterministic fuel and memory limits. The
[extension interface specification](project/specs/SPC-0333-extension-interface.md)
describes the runtime's current import-only boundary.

## Coding agents

`vlie agent setup` adds Vlie's MCP server entry and Agent Skills to the
coding agents it detects, among 15 supported ones. It prints the diff
and asks before it writes.

```sh
vlie agent detect
vlie agent setup --dry-run
vlie agent setup --agent cursor --scope project --hooks
vlie agent status
vlie agent update
vlie agent uninstall
```

`--hooks` opts into post-edit diagnostics for supported agents. The hook
uses the daemon, reports bounded errors from edited files and affected
callers, and exits silently on a clean result, missing trust or model,
or after two seconds. It never syncs or builds.

`--skills-only` and `--mcp-only` install one of the two, and `--yes`
applies without asking, which a script needs: without a terminal the
command only previews and exits 2. When `VLIE_DAEMON_ADDR`,
`VLIE_PATH_MAP`, or `VLIE_DAEMON_TOKEN_FILE` (or `--daemon-addr`,
`--path-map`, `--token-file`) are set, `setup` and `update` write them
into each agent's MCP environment block without ever writing
`VLIE_DAEMON_TOKEN`. `vlie agent status` checks each entry's `vlied`
connection, and `vlie daemon status` prints a one-line notice when
installed skills or MCP entries are outdated. To edit the files
yourself, see [connect the agent by hand](skills/README.md).

## Agent skills

Scripts can discover the running binary's skills with `skills()`, read
one with `skills("vlie-mcp")`, or find relevant sections using
`skills(search = "find usages of a Java method")`. Search in English and
follow the returned read calls. This works from `vlie eval` and the MCP
tool and uses the skills embedded in the binary.

The [`vlie-cli` skill](skills/vlie-cli/SKILL.md) tells a terminal coding
agent when to sync, check, fix, format, query and refactor Java and
Kotlin code, including cross-language renames. It explains previews,
semantic targets and what to do after each exit code. Its
[worktree guide](skills/vlie-cli/references/worktrees.md) explains
daemon inspection, sibling attachment from a stable shell using
`vlie check --project <worktree>`, and build-model reuse with per-root
trust grants. `vlie agent setup` installs it, or copy the
`skills/vlie-cli` directory into your agent's skills directory.

The [`vlie-mcp` skill](skills/vlie-mcp/SKILL.md) teaches semantic
queries and transaction modes with `vlie_eval`, including API discovery,
batched reads and edits, dry-run previews with diagnostic verification,
staged-state checks, and recovery from conflicts, rollbacks or truncated
results. Its reference recipes cover Java and Kotlin renames, quick
fixes, and API changes. `vlie agent setup` installs it too, or copy the
`skills/vlie-mcp` directory into your agent's skills directory.

## MCP protocol preview

Launch `vlie mcp` as a stdio subprocess from the target workspace, or
pass `--root <DIR>`. The hidden command serves MCP revisions
`2026-07-28` and `2025-11-25`. The tool `vlie_eval` evaluates Starlark
text or runs a packaged script, the resource `vlie://api` says how to
explore the script API with `api()`, and `vlie://scripts/<name>` gives a
packaged script's arguments. A transform runs by its name under the
call's `mode`: `dry_run` returns the diff `vlie run` previews, `commit`
applies it as `vlie run --apply` does, and the default `read_only`
refuses it. The background `vlied` serves the session on the analysis it
keeps for the workspace, so a new agent session doesn't load it again.
When an editor attached to the daemon holds a file of the workspace
unsaved, `vlie_eval` reads the editor's text and says so; pass
`disk: true` for the saved files. To check proposed edits in memory
without writing to disk, call
`workspace.diagnostics(overlays = [{"path": "src/A.java", "text": "..."}])`.
A daemon attachment with `VLIE_PATH_MAP` or root restrictions serves MCP
in a private worker. Read-only calls and dry-run previews use saved
files and the existing model, translate client source paths and
diagnostics, and refuse Git `base` and `commit` individually.

## Editor integrations

The user guide has a setup page for each editor:
[VS Code](https://vlie.dev/editors/vscode),
[Neovim](https://vlie.dev/editors/neovim),
[Vim](https://vlie.dev/editors/vim),
[Emacs](https://vlie.dev/editors/emacs),
[Helix](https://vlie.dev/editors/helix),
[Sublime Text](https://vlie.dev/editors/sublime) and
[Zed](https://vlie.dev/editors/zed).

When `.vlie/project.json` names a `working_set`, the language server
reports diagnostics for the files of those modules and for the files you
have open. A closed file outside the set shows none, though navigation
still reaches it.

Vlie reports failed and incomplete project syncs. The VS Code, Neovim,
and coc.nvim extensions open the server log when you choose **Show Log**
on a failure. Choose **Retry** to run sync again for that folder. In VS
Code, the language status item displays **Vlie: Sync failed** and lists
affected folders until they publish a model or leave the workspace.

- [VS Code](editors/vscode/README.md) has a platform-specific VSIX with
  the matching `vlie` and `vlied` pair. Install the VSIX for the
  workspace host's platform.
- [Vim](editors/vim/README.md) has the `coc-vlie` extension for coc.nvim
  built from a checkout, and ALE linters. The extension downloads the
  matching pair.
- [Zed](editors/zed/README.md) has a WebAssembly extension that starts
  `vlie lsp` from a configured path or the matching release pair.
- [Neovim](editors/neovim/README.md) 0.11 or later has a plugin for its
  built-in LSP client,
  [installed by hand](editors/neovim/README.md#install) from a release's
  files. It resolves a compatible pair, or downloads the matching pair
  when told to, and adds trust, sync, settings, read-only library
  sources and `:checkhealth vlie`.
- [Emacs](editors/emacs/README.md), [Helix](editors/helix/README.md),
  and [Sublime Text](editors/sublime/README.md) provide source
  integrations that use a local `vlie` binary.

VS Code, coc-vlie, and Neovim prefer an explicit server path, followed
by project pins and compatible system installations in trusted
workspaces. The matching bundled or downloaded release is the fallback.
Use `vlie.server.source` (or Neovim's `server.source`) to select `auto`,
`system`, or `bundled`. Compatible system pairs with a running daemon
receive preference. The editor guides describe trust configuration and
how to display the running server's version, source, and daemon.

## Contributing

The installed-client CI checks open the same Maven and Gradle fixtures
in a bundled local VS Code extension and in headless Neovim. They
resolve a pinned dependency from a local repository, sync the project,
check dependency navigation, and wait for the deliberate type error. The
workflows [`editor-vscode.yml`](.github/workflows/editor-vscode.yml) and
[`editor-neovim.yml`](.github/workflows/editor-neovim.yml) contain the
reproduction commands. The release workflow also runs a Linux acceptance
scenario on the assembled release artifacts, including mixed Java and
Kotlin projects and a cross-language MCP caller query. The release notes
link the successful acceptance run. See
[the scenario](tools/acceptance/scenario.md).

After preparing the corpus with `mise run corpus-prepare` and building
optimized `vlie` and `vlied` binaries, run
`cargo xtask bench workspace --files 50000 --out tests/.cache/startup-bench`
to compare cold and warm indexing with the 10 s and 2 s targets. The
benchmark prints the indexed file count and measurement conditions.
Repeated invocations reuse the assembled sources and start with empty
measurement caches. The default of 100,000 files is for memory
measurements.

Run
`VLIE_PHASES=1 cargo run --release -p vlie-corpus -- check-corpus --no-cache`
to report `escaped_solver_state` for each checked corpus project, the
count of types replaced by an error at the inference fixup boundary.

See [CONTRIBUTING.md](CONTRIBUTING.md) to set up a checkout and run
local checks, [WORKFLOW.md](WORKFLOW.md) for issues and pull requests,
and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for community standards.
The [dependency update policy](WORKFLOW.md#dependency-updates) covers
Dependabot and security fixes. See [CONTRIBUTORS.md](CONTRIBUTORS.md)
for the list of authors. Report vulnerabilities privately, as the
[security policy](SECURITY.md) describes.

When editing an Agent Skill in `skills/<name>/SKILL.md`, keep its
summary under 60 words and its body at or below 120 lines, include a
nonempty `keywords` list, and match `vlie-skill-version` to the
workspace package version in `Cargo.toml`. Use live CLI help and API
discovery for flag, signature and type lists. Put longer examples in
`skills/<name>/references/` and write each `vlie` invocation in a fenced
`sh` or `console` block on one line. Fenced `starlark` examples execute
through `vlie eval` in dry-run mode with diagnostic verification against
a fresh Java and Kotlin fixture workspace. Build the engine with
`cargo build -p vlied`, then run
`cargo test -p vlie --test it skills_check` for the focused check. Both
`mise run verify-fast` and `mise run verify` select the client crate
tests and script-host ranking tests when skill files change. See the
[Agent Skills contract][agent-skills].

The nightly and release acceptance jobs also measure a fresh
installation through trust, build sync, and the first correct semantic
diagnostic for Maven, Gradle, and mixed Android projects. Their
first-use timing artifact reports cold and cached build-tool runs
separately. Cached runs must reach the correct diagnostic within 60
seconds, and all runs must deliver syntax diagnostics before sync ends.
On Linux with the assembled release assets, Maven, Gradle and the
Android SDK available, run
`cargo xtask release-first-use dist VERSION report.json`.

The nightly CI run checks server RSS and batch peak RSS on a generated
50,000-file Java and Kotlin workspace. The check runs locally on Linux
with the project JDK, Kotlin standard library, and GNU `time` available.

```sh
cargo build --locked --release -p vlie -p vlied -p vlie-bench
target/release/vlie-bench bench memory --binary target/release/vlie
```

Each checkpoint reports the largest Salsa memo families, Salsa's
lower-bound attributed bytes, and the remaining RSS. The server's
default memory limit is 1907 MiB. With documents open, it starts
releasing idle index pages at three quarters of that limit. Set the
limit with `[analysis].memory_limit` in `.vlie.toml`.

Nightly CI checks the 5 ms keystroke reparse budget on fixed 5,000-line
Java and Kotlin files in both full and diet parse modes. The release
benchmark checks the minimum of 200 edits per file and mode and saves
its measurements under `target/bench/`. Reproduce it with:

```sh
mise run bench-keystroke-check
```

Nightly CI also checks interactive latency, full-document formatting,
and 5,000-edit memory growth on pinned Java and Kotlin corpus projects.
With the release benchmark binaries built and the corpus project
prepared, reproduce the Java check with:

```sh
target/release/vlie-bench bench lsp --project hikaricp --runs 1 --gate
```

The same command with `--project kittinunf-result` measures Kotlin. The
gate writes benchmark records under `target/bench/` and fails on a
budget breach or missing required measurement. The semantic-token
budgets apply when the project has a source file within 100 lines of
1,000 lines.

Reference search also has a dedicated nightly check on generated Java,
Kotlin, and mixed-language workspaces with exact expected locations. It
records the index wait, time to the first partial result, complete
answer, repeated searches, and a search after an edit. Run it with:

```sh
target/release/vlie-bench bench references --gate
```

The gate checks the 50 ms package-private and 200 ms common public
symbol budgets at p95 for repeated searches, and the five-second target
for the first common public search after indexing the mixed workspace.

Release versions carry their stage in a SemVer suffix, such as
`0.0.2-pre-alpha`, `0.1.0-alpha`, `0.22.0-beta`, or `0.23.0-rc`. Stable
versions such as `1.0.0` have no suffix. VS Code uses the numeric
version in its registry and shows the full version in its description,
output log, and **Vlie: Show Version** command.

To run the extension manifest fuzz check locally, install the pinned
nightly and `cargo-fuzz`, then run the same 30-second check as CI.

```bash
rustup toolchain install nightly-2026-12-23 --profile minimal
mise install rust cargo:cargo-fuzz
mkdir -p fuzz/corpus/extension_manifest
mise exec cargo:cargo-fuzz -- rustup run nightly-2026-12-23 cargo fuzz run \
  extension_manifest --no-default-features \
  fuzz/corpus/extension_manifest fuzz/seeds/extension_manifest -- -max_total_time=30
```

CI also fuzzes every target in `fuzz/` for an hour each night. To
reproduce a finding, download the `fuzz-crash-<target>` artifact of the
failed run and pass the file to the target (add `--no-default-features`
for `extension_manifest`).

```bash
mise exec cargo:cargo-fuzz -- rustup run nightly-2026-12-23 cargo fuzz run \
  <target> <crash-file>
```

Release maintainers can preview patch, minor, or major releases with
`cargo xtask release-notes prepare` and select a specific version with
`--version 0.1.0-alpha`. See
[the release workflow](WORKFLOW.md#releases) for channel validation and
applying the version updates.

A manual Release workflow run smoke tests all eight native builds and
the downloaded macOS and Windows archives. To run the same check
locally, use `cargo xtask release-smoke <binary>`,
`tools/release-smoke.sh <binary>` on Linux or macOS, or
`./tools/release-smoke.ps1 -Binary <binary>` on Windows.

Vlie is licensed under [Apache-2.0](LICENSE). Third-party notices are
supplied alongside the corresponding assets. Server archives include
`THIRD-PARTY-NOTICES.txt` at their root, and platform-specific VSIX
packages include the same file beside the bundled server.

Vlie is an independent project, not affiliated with, sponsored by or
endorsed by the owners of the Java and Kotlin trademarks, and the names
only say which languages it supports.

[configuration]: project/specs/SPC-0770-vlie-toml-configuration.md
[agent-skills]:
  project/specs/SPC-0750-cli-command-surface.md#agent-skills
