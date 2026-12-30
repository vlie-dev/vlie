# Build tools and sync

Maven, Gradle, and Bazel still perform builds and code generation.
`vlie sync` runs the trusted build tool to capture modules, compiler
options, classpaths, and source roots (including generated sources) into
`.vlie/project.json`. Vlie then analyzes the model natively.

## Workspace trust and automatic sync

Because sync runs build scripts, Vlie requires explicit workspace trust:

```sh
vlie sync --trust --project-dir /path/to/project
vlie check --all --no-sync --project /path/to/project
```

Trust grants are per workspace. Manage them without running a build via
`vlie trust --grant [DIR]` and `vlie trust --revoke [DIR]`. Workspace
extensions under `.vlie/extensions/` also require trust; until trust is
granted, diagnostics involving generated members may be incomplete.

In a trusted workspace:

- `vlie check` syncs automatically on the first check, after build-file
  changes, and when its model lacks build-file hashes or information
  that the running Vlie records. Pass `--no-sync` to skip automatic sync
  and the missing-model hint.
- When the model is stale and no sync runs or sync fails, `vlie check`
  and the language server report
  `"Project model is stale. Run vlie sync."` on a changed build file or
  on the model itself.
- When an editor opens a Maven, Gradle, or Bazel folder with no synced
  model, the language server offers to sync it (or syncs automatically
  when `vlie.sync` is `"automatic"` in a trusted folder).

### Incomplete models

Until a complete model exists for a compilation — including an unsynced
workspace or a compilation whose dependency resolution, source
generation, or nested build did not complete — Vlie suppresses
unresolved dependency, type, method, and import errors on that
incomplete view while still checking syntax, local semantic errors, and
complete sibling views of the same file. The classpath configuration
warning counts affected files per workspace root, and Vlie reports one
workspace warning if any compilation lacks its JDK or Kotlin standard
library.

Fix the underlying build and run `vlie sync` (or `vlie sync --resync` to
discard an interrupted or partial sync) to restore full checks.

## Sync configuration

Configure build arguments for explicit sync, automatic sync, and editor
sync in `.vlie.toml`:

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

Override settings for a single run with CLI flags: `--timeout-secs`,
`--offline` or `--online`, `--maven-profile`,
`--maven-property NAME=VALUE`, `--gradle-property NAME=VALUE`,
`--gradle-init-script PATH`, and `--bazel-target PATTERN`. Changing
`[sync]` settings or a configured init script marks the project model
stale.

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

## Maven

- Honors custom local repository locations.
- Keeps installed reactor siblings as module dependencies so source
  edits reach dependent modules immediately.
- Set `daemon = true` under `[sync.maven]` to prefer Maven Daemon
  (`mvnd`) when available on `PATH`, even if the project has `mvnw`.
  Otherwise sync uses the wrapper or system Maven.
- Checks recorded `javac` options, including the class output directory
  required by `-m` or `--module`.
- Skips source generation on an unchanged, already-built project (a
  single module starts no build phase; a multi-module project already
  read by an earlier sync starts none or stops at `compile` where
  modules depend on each other). Pass `--build` or `--resync` to force
  generation.
- Assigns GMavenPlus-generated Java stubs to the main or test
  compilation according to the stub-generation or root-registration
  goal.
- Records unavailable protobuf, kapt, Groovy stub, and Java annotation
  processor outputs after a failed or skipped generation phase so
  unresolved generated declarations do not produce false diagnostics
  even when classpaths recover.

## Gradle

- Uses the project's `gradlew` wrapper when present, including legacy
  releases such as Gradle 5.5 and 6.0 on a compatible JDK.
- Discovers installed JDKs in standard macOS, Linux, and Windows
  locations, SDKMAN, and mise for toolchains and JVM retry.
- Supports mixed Maven and Gradle workspaces and Android debug variants.
- Prepares task-backed Kotlin classpath providers, preserves Android
  compiler-selected artifacts and test friends, and links custom
  source-set archives to their producing compilations.
- Reports a missing required Android SDK for each affected compilation.
- Skips classpath and source JAR resolution for unused modules that have
  no language roots and no unanalyzed compiler outputs.
- Exposes compiled Scala, Groovy, and other JVM compiler outputs to
  dependent Java and Kotlin compilations, including modules with no Java
  or Kotlin sources.

## Bazel

- Syncs Java, Kotlin, and Android JVM targets on Bazel 7–9 using a
  bundled Starlark aspect and resolved compiler actions.
- Incrementally re-extracts affected targets after local `BUILD` or
  Starlark macro edits when a compatible complete model exists.
- Scope imports with `[sync.bazel] targets` or repeatable
  `--bazel-target <PATTERN>` flags.

## Build diagnostics capture

`vlie sync` captures diagnostics reported by the build's own `javac`
(such as annotation processor messages) into `.vlie/captured.json`.

Pass `vlie sync --capture off` (or set `vlie.captureBuildDiagnostics` to
`false` in VS Code) to import the same model without building a capture
plugin. Earlier captures are replaced with a record stating capture is
off, and `vlie check`'s automatic sync preserves the last sync's choice.
Because an already-built Maven project compiles nothing, change a source
file or run a clean build after turning capture back on.

## Generated sources and working sets

Generated sources (such as `target/generated-sources/` and
`build/generated/`) are indexed for completion, navigation, and
resolution. Compilation errors in generated sources are always reported;
lints and compiler warnings stay off unless `.vlie.toml` sets
`[lint] generated = true`.

When `.vlie/project.json` defines a `working_set`, the language server
reports diagnostics only for files in those modules and open files.
Closed files outside the working set report no diagnostics, though
navigation still reaches them.
