---
id: SPC-0820
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-0312,
    REQ-0707,
    REQ-3750,
    REQ-3751,
    REQ-3753,
    REQ-3754,
    REQ-3755,
    REQ-3756,
    REQ-3757,
    REQ-3758,
    REQ-3759,
    REQ-3761,
    REQ-3763,
    REQ-7020,
    REQ-7022,
    REQ-7024,
    REQ-7025,
    REQ-7026,
    REQ-7028,
    REQ-7030,
    REQ-7031,
    REQ-7033,
    REQ-7035,
    REQ-7036,
    REQ-7037,
    REQ-7038,
    REQ-7039,
    REQ-7040,
    REQ-7041,
    REQ-7042,
    REQ-7043,
    REQ-7044,
    REQ-7045,
    REQ-7046,
    REQ-7047,
    REQ-7049,
    REQ-7051,
    REQ-7053,
    REQ-7055,
    REQ-7057,
    REQ-7075,
    REQ-7076,
    REQ-7077,
    REQ-7078,
    REQ-7079,
    REQ-7925,
    REQ-8870,
    REQ-8871,
    REQ-9312,
    REQ-9401,
    REQ-9430,
    REQ-9708,
    REQ-9711,
  ]
---

# Check-corpus harness

## Status

| Property             | Value                                                                                                                                                                                   |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Partially implemented** — 299-project harness, OpenJDK models, sync fingerprinting, and CI workflows are implemented                                                                  |
| Owning crate         | `vlie-real-project-corpus` (`src/check_corpus/*`, `src/rusage.rs`, `src/checkout.rs`, `build.rs`), `vlie-source-conformance-corpus` (`src/main.rs`, `src/corpus/toolchains.rs`)         |
| CI workflows         | `.github/workflows/corpus.yml` (invoked nightly via `nightly.yml` and `corpora.yml` behind the new-commit gate, and via manual `workflow_dispatch`; never in `ci.yml`), `platforms.yml` |

## Scope

This specification owns the real-world end-to-end corpus harness
(`vlie-corpus check-corpus` and `vlie-corpus check-corpus-report`,
invoked directly by `mise` tasks to avoid nested `cargo run` overhead
and forwarded by `cargo xtask check-corpus`), plus
`cargo xtask corpus toolchains` which provisions the JDKs corpus builds
require.

The harness builds (or receives) the real `vlie` CLI binary, downloads
and models pinned upstream Java, Kotlin, and mixed repositories on
demand, runs
`vlie check --all --no-sync --format json --limit 0 --min-severity error --count-severities --project <dir>`
against each project, compares the errors against committed baselines,
ignoring the JSON skipped-extension notice (SPC-0760), and writes
per-run JSON artifacts and merged CI reports. It does not own the
in-process parser conformance corpus (`SPC-0800`), gold fixtures
(`SPC-0790`), or the compiler conformance oracle (`SPC-0815`).

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Entry points and CLI flags

```bash
mise run corpus-toolchains
mise run corpus-prepare [project]
mise run check-corpus [project]
mise run check-corpus-update-baseline [project]
mise run corpus-oracle [project]

cargo xtask check-corpus [--project <name>] [--language java|kotlin|mixed]
cargo xtask check-corpus --prepare [--resync]
cargo xtask check-corpus --list [--language java|kotlin|mixed]
cargo xtask check-corpus --update-baseline
cargo xtask check-corpus --verify-determinism
cargo xtask check-corpus --no-cache --jobs <n> --profile <release|dist> [--vlie <path>]
cargo xtask check-corpus --record-types
cargo xtask check-corpus --detach

vlie-corpus check-corpus-report --artifacts <dir> --out <dir> [--projects a,b] [--run-url <url>] [--summary-limit <bytes>]
```

| Exit code | `check-corpus` meaning                                                       | `check-corpus-report` meaning                                                            |
| --------- | ---------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| `0`       | Every checked project matched its baseline (or updated cleanly)              | Every expected project is clean, fixed, unsynced, partly synced, or has a stale baseline |
| `1`       | At least one project regressed or failed `--verify-determinism`              | At least one project regressed or has errors with no baseline                            |
| `2`       | At least one project crashed or couldn't be downloaded, checked, or compared | At least one project crashed, wasn't measured, or left no run artifact                   |

A usage error exits `2` and names the argument. `--update-baseline`
conflicts with `--verify-determinism`, which writes no baseline. An
error before any project is checked, such as a selection that matches no
project or a failed build of `vlie`, prints `Error:` on stderr and exits
`1` without a run artifact. `--prepare` exits `1` the same way when a
project is left without a model.

A project that isn't measured never reads as a project without errors. A
failure to download, check, or compare one project is that project's own
report and leaves the other projects' results in place: its artifact has
`crashed: true`, no exit code and no signal, and the reason in `panic`.
`latest.json` then keeps the project's earlier measurement.

```mermaid
flowchart LR
 Projects["299 pinned projects (java / kotlin / mixed)"] --> Prepare["Sequential download + model (git checkout, vlie sync or OpenJDK model)"]
 Prepare --> Build["Build vlie (--profile release) or use --vlie"]
 Build --> Pool["LPT-ordered Rayon pool (memory-bounded --jobs)"]
 Pool --> Cache["Result cache (tests/.cache/check-corpus/.results/)"]
 Cache -->|miss| Vlie["/usr/bin/time + vlie check --all --no-sync --format json --limit 0 --min-severity error --count-severities --jobs <workers> --project <dir>"]
 Vlie --> Compare["Baseline multiset compare + Stats"]
 Cache -->|hit| Compare
 Compare --> Out["Declaration-order stdout + .artifacts/<commit>.json & latest.json"]
 Out --> Merge["CI: vlie-corpus check-corpus-report -> report.json, report.md, summary.md"]
```

### Project catalog (`299` projects)

Projects are declared in
`crates/tools/vlie-real-project-corpus/src/check_corpus/projects/{mod.rs, java.rs, kotlin.rs, mixed.rs}`
(`REQ-7078`), ordered smallest first by source bytes within each
category (followed by compiler and platform trees) and validated by unit
tests for uniqueness and 40-character hex commit pins (`REQ-9711`). No
upstream source file is committed to the repository (`REQ-3712`). The
`vlie_real_project_corpus::projects` library module exposes the same
catalog to the corpus commands and benchmarks; benchmark records use its
language classification (SPC-0830).

The project key is used for `--project`, snapshot directories, and
committed baseline directories. The Kotlin catalog includes
`rainbow-brackets` and `markdown`, and the mixed catalog includes
`platform-gradle-plugin`.

The `java`, `kotlin`, and `mixed` categories are strictly disjoint so
pure-Java conformance runs and `mise run corpus-oracle` remain free of
Kotlin interop noise. Every `Model::Sync` and `Model::SyncExcluding`
corpus project builds with Maven or Gradle alone (no Ant-only projects
such as `lombok`), ensuring `vlie sync` produces a build-tool-vouched
model for corpus and oracle checks. Any project on which `vlie check`
panics stays out of the active project list until fixed because it
cannot hold a stable baseline (`REQ-3759`). The Java catalog excludes
`derive4j` because its release tags require Fugue 2.6.1 or 2.7.0 in
examples and processor tests. Neither is available in Maven Central, and
the declared JCenter repository is retired. Its latest release still
requires 2.7.0. The catalog records the reason when no buildable pin is
available (`REQ-7078`).

| Category (`--language`) | Count | Contents                                                                                                     | Model kind                                                           |
| ----------------------- | ----: | ------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------- |
| `java`                  |    99 | 94 pure-Java Maven/Gradle projects (no `.kt`) + 5 OpenJDK LTS trees (`openjdk-8`, `11`, `17`, `21`, `25`)    | `Model::Sync` (94) and `Model::OpenJdk { feature }` (5)              |
| `kotlin`                |   100 | 100 pure-Kotlin Maven/Gradle projects (no `.java`), including JVM/Multiplatform, Compose, and Android Kotlin | `Model::Sync`                                                        |
| `mixed`                 |   100 | 100 mixed `.java` + `.kt` projects, including the Kotlin compiler, `compose-multiplatform-core`, Gradle      | `Model::Sync` (99) and `Model::SyncExcluding(&["**/testData/"])` (1) |

### Checkout, sync, and OpenJDK modeling

Downloads and model generation run sequentially (`REQ-3751`) because
they mutate shared Git, Maven, and Gradle caches:

- **Git checkout (`download.rs`, `REQ-3763`, `REQ-8871`, `REQ-9711`).**
  Each snapshot is fetched into `tests/.cache/check-corpus/<name>/`
  under the active workspace root. The workspace root is resolved
  through `vlie-xtask-core` by walking upward from the caller's current
  working directory, then from the running executable, and falling back
  to the compile-time manifest root, so a binary seeded into another
  worktree operates on the caller's checkout rather than the donor
  checkout. `--list` prints these absolute paths. The checkout uses
  `git init`, `git fetch --depth 1` of the pinned commit, and
  `git checkout --detach FETCH_HEAD`, so builds whose plugins invoke
  `git` see a real repository. `.vlie-corpus-ref` is written last. A
  snapshot is reused only when that record and the `HEAD` of the
  snapshot's own repository both name the pinned commit; a missing
  `.git` directory, record, or `HEAD`, or another commit in either,
  triggers a clean replacement. Git names objects by their hash and
  verifies them as it fetches, so the pinned commit is the checksum of
  the download, and a checkout whose `HEAD` isn't the pinned commit is
  an error. The commands run through the `git` function that
  `corpus download` uses: it clears the variables that point a Git hook
  at the caller's repository, never prompts for credentials, and fails a
  transfer that stalls for five minutes. `Model::Sync` projects check
  out the entire repository — never a single source subdirectory or a
  hand-maintained sparse list of build files — because `vlie sync`
  depends on the repository's Maven or Gradle build files, wrappers, and
  every referenced module to resolve classpaths, and per-project
  build-file sparse lists drift across differing build layouts. Only
  `Model::SyncExcluding` and `Model::OpenJdk` use `--no-cone` sparse
  checkout with `--filter=blob:none` over HTTP(S) to omit non-built or
  intentionally invalid trees: the Kotlin compiler checkout omits
  `**/testData/` at checkout rather than via baseline `excluded_paths`
  because its 28,000+ intentionally invalid compiler diagnostic tests
  would otherwise still be parsed and analyzed, exhausting runner RAM
  and time; OpenJDK trees keep only `src/` (JDK 9+) or
  `<component>/src/` (JDK 8), plus the make files that hold the modules'
  javac options and exclusions: `make/CompileJavaModules.gmk` for JDK
  9–16 and `make/modules/*/Java.gmk` from JDK 17. jtreg `test/`
  (compiled individually with intentional failures) and the rest of
  `make/` (build tools) are not module sources and more than double peak
  memory (25 GB with jtreg versus ~9.8 GB source-only on `jdk25u`,
  exceeding 16 GB CI runners). A cached sparse checkout of other paths
  than its model asks for is replaced, as one of another commit is.
- **Build-tool sync and staleness (`sync.rs`, `build.rs`, `REQ-3750`,
  `REQ-7057`).** For `Model::Sync` and `Model::SyncExcluding`, the
  corpus binary sends sync warnings to stderr at `warn` level.
  `ensure_synced` calls `vlie_sync_dispatch::sync` (Maven or Gradle
  only), writing `.vlie/project.json` and stamping
  `.vlie/corpus-sync.stamp` with an XXH3-128
  `VLIE_CORPUS_SYNC_FINGERPRINT` computed at build time over
  `crates/workspace/vlie-sync-dispatch`, the `vlie-core` modules that
  shape the model (`javac_args`, `jdk`, `kmp`, `path`, `version`, and
  `file_id`), and `tools/vlie-capture`. The model includes available
  Maven generated roots and compilation-specific flags for unavailable
  generator and annotation processor outputs, and flags Gradle Android
  compilations whose required platform SDK is unavailable. The corpus
  check consumes the same incomplete-compilation diagnostic contract as
  workspace bootstrap (REQ-3750, REQ-7028, SPC-0150). A model is
  re-synced automatically on `--resync`, when it doesn't load, when its
  stamp differs from the current fingerprint, or when any external
  archive or class directory in `jar_pool` or `modules[*].dependencies`
  is absent from disk (`REQ-7057`). A catalog entry can declare Maven
  user properties or Gradle project properties, each with a name, value,
  and reason. The `BuildPropertyTool` type covers these two property
  destinations; Bazel sync settings use target patterns. The harness
  passes properties through validated `SyncOptions` for initial sync,
  explicit resync, and refresh of stale build files. The corpus sync
  stamp includes the catalog properties when present, so adding,
  changing, or removing them also forces a resync of an otherwise
  unchanged checkout (`REQ-3751`). `grpc-java` sets Gradle's
  `skipCodegen=true` to consume its checked-in generated protobuf
  sources without a native generator, and `skipAndroid=true` to select
  the non-Android build declared in its settings. `poi` sets
  `jdkVersion=17` to select its Java 17 compilation toolchain for javac
  capture. `lets-plot` sets `build_release=true`, `architecture=x86_64`,
  and `enable_python_package=false`, so its build takes these settings
  from Gradle properties instead of the `local.properties` file a
  checkout lacks, and configures without a Python installation. Each of
  those staleness conditions removes the stamp and runs
  `vlie_sync_dispatch::sync` with `SyncOptions::resync`, as
  `vlie sync --resync` does, which discards the stale
  `.vlie/project.json` before it runs the build, so a failed resync
  leaves neither behind and an earlier run's leftover output can't stand
  in for the new sync; a project with no model syncs plainly. A refresh
  of a stale model that fails, or whose failure `.vlie/sync-run.json`
  already records, keeps the last model in use and is that project's
  preparation error; the project still has a model, so `--prepare`
  doesn't name it. A model that doesn't load counts as unsynced in the
  check run. `check_one` takes the project's preparation error and keeps
  the `ProjectConfigError`; the preparation error takes precedence, and
  either one opens the project's console report as
  `sync or model load failed: <error>`, whether the check completes,
  crashes, compares for determinism or updates the baseline, and is
  recorded in the artifact's `sync_error`, so the report page for the
  project shows it, saying whether the check ran without a classpath or
  against an earlier model, in a details section every project with a
  `sync_error` gets whatever its status. Without a project model there
  is no classpath, external types fail to resolve, and inference
  short-circuits, so a clean or unchanged result on an unsynced project
  is far weaker evidence than on a synced one and never reads
  identically (`REQ-7030`, `REQ-7925`). Keeping sync failures recorded
  in `sync_error` and non-fatal during check runs avoids blocking or
  slowing the harness on broken upstream builds, at the cost that
  unsynced baselines miss classpath-dependent resolution and inference
  regressions; this trade-off is reversed per project when investing in
  fixing upstream sync, while `--prepare` stops after download and sync
  and fails naming every project left without a model, one whose
  download failed included (`REQ-7051`).
- **Trust and freshness.** The harness vouches for each explicitly
  selected project root checked out at its pinned revision. It refreshes
  stale build models during serial preparation and passes `--no-sync` to
  the parallel check processes.
- **OpenJDK trees (`openjdk.rs`, `REQ-7075`–`7077`).** `openjdk-8`,
  `openjdk-11`, `openjdk-17`, `openjdk-21`, and `openjdk-25` generate
  `.vlie/project.json` fresh on every run from the tree layout and a
  matching feature-version JDK under `~/.local/share/mise/installs/java`
  (failing as unsynced naming the missing JDK version when absent,
  `REQ-7077`). The earlier model is removed first, so a failure leaves
  the tree without one. Rewriting `.vlie/project.json` on every run
  avoids stale models pointing at removed or upgraded `mise` JDK homes
  at the cost of one tree walk. Each OpenJDK tree compiles against its
  own release's JDK image with empty `module_deps`
  (`module_edges_complete: true`) so sibling modules and
  `gensrc`-generated template classes (such as `java.nio.ByteBuffer`)
  come from that exact release's image; compiling with
  `module-info.java` or `--system none` loses those generated classes:
- **JDK 9+:** one patched module (`--patch-module <mod>=<roots>`,
  `module_edges_complete: true`) per `src/<mod>` listed in the installed
  JDK's `release` `MODULES`, ordered `<os>/classes` (`linux` or
  `macosx`), `unix/classes`, `share/classes`, excluding
  `module-info.java`, `**/snippet-files/**`, and earlier-root duplicate
  relative paths. `openjdk/make.rs` reads each module's settings from
  the tree's make files: `<module>_ADD_JAVAC_FLAGS`,
  `<module>_EXCLUDES`, and `<module>_EXCLUDE_FILES` in
  `CompileJavaModules.gmk`, or `JAVAC_FLAGS`, `EXCLUDES`, and
  `EXCLUDE_FILES` in `make/modules/<module>/Java.gmk`. `--add-exports`,
  `--add-reads`, and `--enable-preview` join the module's compiler
  arguments; other options, such as warnings, `-Xlint`, and doclint, are
  ignored. An excluded directory leaves `<dir>/**` out of every root,
  and an excluded file leaves out each path that ends with it, or only
  the file the make file names under `$(TOPDIR)`; a `$(wildcard …)`
  there leaves out what its pattern matches in that directory. A file
  the build leaves out of one root hides no file of a later root. The
  reader is not a make evaluator: it handles assignments, `+=`, line
  continuations, comments, and conditionals, answering `isTargetOs` and
  `isTargetOsType` for the host and reading other unassigned variables
  in a condition as empty. It skips, with a note naming the module, an
  exclusion or option value that only make can expand, the whole `$(…)`
  expression with its arguments. A tree has no model when it is JDK 9–16
  without `make/CompileJavaModules.gmk`, or JDK 17+ without any
  `make/modules/*/Java.gmk`, or when a make file it holds can't be read.
  `jdk.incubator.vector` at Java 21+ also passes `--enable-preview`,
  which no make file states. A full evaluation would need a configured
  build; the reader covers the pinned trees at the cost of missing a
  setting that depends on the build configuration. The exclusions follow
  the host: on macOS the make files leave the X11 directories of
  `java.desktop` out of every root, and on Linux they leave out single
  X11 files.
- **JDK 8:** six unpatched component units (`corba`, `jaxp`, `jaxws`,
  `jdk`, `langtools`, `nashorn`) compile at `-source 8` against the
  matching JDK. The model puts each available archive from
  `lib/tools.jar`, `lib/jconsole.jar`, `lib/dt.jar`, `lib/sa-jdi.jar`,
  `jre/lib/jce.jar`, `jre/lib/jsse.jar`, and `jre/lib/charsets.jar` in
  the jar pool and on every unit's classpath. The JConsole, design-time,
  and serviceability agent archives supply generated classes such as
  `sun.tools.jconsole.Version`, Swing BeanInfo classes, and the remote
  debugger stub. The `jdk` unit orders `jdk/src/<os>/classes`,
  `jdk/src/solaris/classes`, and `jdk/src/share/classes` with the same
  earlier-root duplicate exclusion and excludes `com/sun/jmx/snmp/**`,
  `sun/management/snmp/**`, `sun/dc/**`, and `sun/nio/fs/Solaris*.java`.
- **Toolchain provisioning (`corpus/toolchains.rs`, `REQ-7053`).**
  `cargo xtask corpus toolchains` (`mise run corpus-toolchains`)
  installs Java `8`, `11`, `17`, `21`, `24`, `25`, `26`, and `27` via
  `mise` (`temurin`, falling back to `zulu`), installs a Gradle 8
  distribution (`gradle@8.14.2`, falling back to `gradle@8`) via `mise`
  for builds with plugins incompatible with Gradle 9, including builds
  with a Gradle 9 wrapper, and merges missing JDK versions into
  `~/.m2/toolchains.xml` (saving a timestamped `.bak` copy). If both
  Gradle installations fail or `mise where` fails for the installed
  version, the command exits before reading or writing Maven toolchains.
  Corpus JDKs and Gradle 8 are provisioned on demand by
  `mise run corpus-toolchains` and are never listed in `mise.toml`'s
  `[tools]`, so CI jobs and contributors who do not run the corpus avoid
  installing extra toolchains. `merge` adds a version only when no
  existing `<toolchain>` entry already provides a JDK home whose `bin/`
  directory exists, and prepends new entries ahead of existing ones
  because Maven picks the first matching entry — shadowing stale user
  entries without deleting or altering any existing bytes.

### Execution, concurrency, caching, and baselines

- **Binary selection (`REQ-0707`).** Unless `--vlie <path>` is passed,
  `check-corpus` builds
  `cargo build --profile <profile> -p vlie -p vlied` (default `release`,
  optional `dist`) from the workspace root and runs the binary at
  `target/<profile>/vlie` under that root. An explicit relative `--vlie`
  path is resolved from the caller's current directory.
- **Scheduling and concurrency (`REQ-7022`, `REQ-7024`, `REQ-7045`,
  `REQ-7046`, `REQ-7049`).** Projects are scheduled
  longest-processing-time first using durations from
  `tests/.cache/check-corpus/.artifacts/latest.json` (unmeasured
  projects first, with declaration order when history is absent).
  Explicit `--jobs` is clamped to available cores with a stderr note.
  Default harness `--jobs` is
  `min(cores, max(1, (physical_memory / 2) / max_measured_peak_rss))`,
  falling back to core count when no prior RSS exists; bounding
  `memory_bounded_jobs` to half of physical memory preserves host
  responsiveness and caps multi-process runs where base RSS multiplies
  across concurrent projects (97 MB to 14.1 GB per process, unlike
  intra-process workers sharing Salsa tables). Each `vlie check`
  subprocess receives
  `engine_jobs = max(1, cores / concurrent_projects)` workers so
  `concurrent_projects * workers <= cores`: cross-project parallelism
  returns ~1.0x per core while intra-project parallelism returns ~0.2x,
  so full runs keep 1 worker per project while lone-project runs use all
  cores instead of stalling single-threaded, backed by
  `--verify-determinism` and `check-jobs` to catch worker-count
  nondeterminism. Output is buffered per project and printed to stdout
  in `projects::all` declaration order after the delta summary. Stdout
  carries the deterministic verdict and report while stderr carries
  progress (`[done/total] <name> (<n> in flight, <secs>s elapsed)`) and
  timing.
- With `VLIE_PHASES=1` and `--no-cache`, each project report records
  `escaped_solver_state=<count>` from the engine's inference phase row
  (SPC-0830). The count includes every type that fixup replaces with
  `Error` in a release build. An unmeasured or cached check omits the
  count.
- **Peak RSS and crash capture (`rusage.rs`, `check/run.rs`, `REQ-7026`,
  `REQ-7042`).** `vlie check` runs under external `time`
  (`/usr/bin/time` first, then `PATH`; `-l` on BSD/macOS and `-v` on
  GNU/Linux, probed once per process with direct-spawn fallback) to
  capture per-child peak RSS and GNU `time` terminating signals
  (`Command terminated by signal N`). The shared command builder
  resolves the executable file path and rejects missing or non-file
  paths before starting the reporter, so these failures leave no child
  exit code. The harness splits `time`'s report from the child's own
  stderr and reads each value from its own part. Any exit code other
  than `0` or `1`, or a terminating signal whatever the exit code, marks
  `crashed = true` and causes exit code `2`, under
  `--verify-determinism` for either of its two runs. A crash's stdout
  isn't read, because it can end inside a diagnostic. `panic` holds the
  child's last panic message with up to 200 lines from it on, or the
  last 20 lines when the child names no panic. The report names
  `SIGKILL` as a likely out-of-memory kill.

  An exit code of `0` or `1` is believed only for a run that measured
  something. A diagnostic line that doesn't parse, an `Analyzed` summary
  that is missing or counts no source line, and exit code `1` without a
  listed error each make the project one that couldn't be measured.

  The harness sets no time limit on a check. In CI the job's limit ends
  a check that hangs, which leaves no artifact, so the report gives the
  project the status `no result` and exits `2`.

- **Result cache (`cache.rs`, `REQ-7031`, `REQ-3761`).** Unless
  `--no-cache`, `--verify-determinism`, or `--record-types` is set, the
  measured part of each `CheckRun` is cached under
  `tests/.cache/check-corpus/.results/<key>.json`, keyed by `SALT`
  (`"v7"`), project name, the measuring environment's digest, the digest
  of `vlie` and of the `vlied` beside it, baseline bytes,
  `.vlie-corpus-ref`, `.vlie/project.json` contents, and the corpus sync
  stamp (including catalog build properties). A machine with no
  environment identity has no key, so it never reuses a result, and
  neither does a snapshot without its recorded commit. The binaries are
  hashed once per run. A crash isn't cached. A cached result keeps the
  duration and peak memory of the check that measured it, which schedule
  and bound the next run. It also keeps the counts by severity, and one
  without them isn't reused. A result that can't be stored is a warning.
  Any change to what a run measures requires bumping `SALT` in
  `crates/tools/vlie-real-project-corpus/src/check_corpus/cache.rs`.
- **Baseline schema and comparison (`baseline.rs`, `REQ-0312`,
  `REQ-3753`–`3758`, `REQ-8870`, `REQ-9708`).** Each baseline lives at
  `tests/check-corpus/<name>/baseline.json` under the workspace root,
  including when `--update-baseline` rewrites it:

```json
{
  "entries": [
    { "file": "src/main/java/a/A.java", "line": 12, "code": "J06004" }
  ],
  "excluded_paths": [
    {
      "prefix": "test/transform/resource",
      "reason": "Not part of the build"
    }
  ],
  "environment": {
    "version": 1,
    "machine": "<opaque id>",
    "toolchain": "<os>-<arch>-<jdk digest>"
  }
}
```

The baseline schema forbids `tolerance`, `code_tolerance`, and
`known_false_positives`: false-positive tolerance is zero, because count
bands allow a fixed error and a new false positive of the same code to
cancel out. Paths are relativized against the project's canonical
snapshot root (`REQ-3757`), and lines are converted from 0-based to
1-based. Entry identity is `(file, line, code)` without `column`:
columns churn on upstream formatting changes, whereas pinned commits
(`REQ-9711`) stabilize lines and multiset comparison handles multiple
same-code errors on one line (pinned commits producing drifting entries
across runs of the same commit indicate unstable identity and require
revisiting the key).

Each baseline entry records the observed location and diagnostic code.
It carries no diagnostic message, compiler verdict, source construct, or
attribution to the analyzer mechanism that caused it. The report derives
per-code counts by counting every entry, including repeated identities.

The `spring-integration` baseline records reviewed Kotlin callback and
overload inference discrepancies. The `assertj` baseline records two
Kotlin Java callback discrepancies: collection element inference and
explicit lambda parameter inference. The `spring-ai` baseline records
reviewed Java covariant clone resolution and unchecked generic inference
discrepancies. The `calcite` baseline records nine diagnostics covering
Gradle Action receiver inference.

The committed baseline directories are the inventory of projects with
baselines. A new or updated baseline requires a fresh measurement and a
review of every counted error by code and cause. The pull request
description links each group to an open tracked defect or a matching
reference compiler verdict outside the baseline file. A project with any
uncovered error remains pending. The update is followed by a comparison
in the same measurement environment to verify the reviewed multiset.

The Kotlin catalog includes a baseline for `village-dsl` containing the
two unresolved member extension property accesses on an implicit
dispatch receiver. The reference compiler accepts both accesses; the
tracked resolution defect covers the residual diagnostics. The
`kotlin-retry` baseline records 265 diagnostics: 257 restricted to
Native source sets, two nested generic call inference errors, and six
nullable-receiver diagnostics after guarded assignments. The Native
declaration support, nested-call inference, and smart-cast defects each
have tracked attribution. The `hamkrest` baseline records 12 diagnostics
on recursive-bound call applicability, nullable extension selection,
test assertion ambiguity, generic calls shadowed by a same-named member,
and unbound callable reference attribution. The `svg-to-compose`
baseline records two extension property diagnostics on Java flexible
receiver types. The reference compiler accepts the source locations in
both projects, and each residual cause has tracked attribution. The
`kotlinx-knit` baseline records 41 diagnostics: 35 in Gradle build logic
using SAM-with-receiver conversion, one unresolved reduction on a
chained generic receiver, one captured-variable diagnostic on a non-null
assertion, two unresolved properties on refined extension receivers, and
two ambiguous JVM multifile test assertions. The reference compiler
accepts the source locations with the modeled dependencies and
applicable compiler plugin, and each residual cause has tracked
attribution.

The `turbine` baseline records 482 diagnostics: 453 restricted to Native
compilations with missing platform declarations and their downstream
resolution and type errors, 15 ambiguous JVM `flowOf` calls, and 14
ambiguous JVM `emptyFlow` and test assertion calls. The reference
compiler accepts the common and JVM sources with the modeled
dependencies, and each residual cause has tracked attribution. The model
reports an unresolved metadata provider for non-JVM and web source sets
separately from the counted diagnostics.

The `kscript` baseline records 15 unresolved implicit-receiver extension
calls in assertions on binary Kotlin property references. The reference
compiler accepts the corresponding property-reference reduction with the
pinned dependency archives, and the residual diagnostics have tracked
attribution.

The `rainbow-brackets`, `gradle-changelog-plugin`, and `build-konfig`
baselines contain no diagnostic entries or excluded paths. Any counted
error in these projects exceeds its baseline.

The `springmockk` baseline records two callback parameter inference
errors on overloaded Java consumer methods. The `arrow-meta` baseline
records two interface accessor local initializer diagnostics and one
companion extension receiver diagnostic on an anonymous object override.
The `noir` baseline records 16 diagnostics: 15 on nullable transform
results from `mapNotNull` and their downstream collection operations,
and one on a nested comparator selector. Each group has tracked
attribution; newly observed errors are outside the baselines.

Only `error`-severity diagnostics have a baseline and decide the verdict
of a run. The others are counted and never fail it (`REQ-7033`). The
harness lists every error with
`vlie check --limit 0 --min-severity error`, and `--count-severities`
makes `vlie` count the diagnostics of each severity itself: there are 10
to 100 times as many warnings as errors, too many to serialize, pipe,
and parse for a number. A listed diagnostic of another severity, or a
run without the counts, fails the project's measurement.
`excluded_paths` filters whole-segment directory prefixes (`REQ-3755`),
may exclude a directory only when the upstream project's own build
excludes it rather than to hide diagnostics in real source (`REQ-3756`),
requires a non-blank `reason` for each entry (`load_baseline` rejects a
blank or missing one, naming the file and prefix), and prints drop
counts (flagging zero-hit stale prefixes without failing, `REQ-3753`,
`REQ-3754`). Remaining errors are compared against `entries` as a
multiset of `(file, line, code)`: any unnamed error is recorded in
`added` and fails the run (`REQ-9708`, `REQ-3758`); disappeared baseline
entries are reported as `fixed` without failing. Missing baseline files
and baseline files without an `entries` array deserialize with empty
`entries` so every error fails until regenerated without aborting other
projects. `--update-baseline` runs only on the owner's request and
rewrites `entries` and `environment` while preserving `excluded_paths`
(`REQ-8870`); it starts from an empty baseline only when no file exists,
and a baseline file that does not load fails the update without being
overwritten. An update is refused for a project with an internal error,
`J90001` or `K90001`, outside its `excluded_paths` (`REQ-3759`): the
message names the error's file and the baseline file stays as it was. In
every mode that compares with a baseline, one that does not load fails
its project before the check starts and leaves the other projects'
results in place.

- **Measurement environment (`environment.rs`, `REQ-3761`).** An
  `Environment` is a versioned pair: an opaque machine id and a
  toolchain fingerprint (OS, architecture and an XXH3 digest of the
  `release` file of the JDK a sync selects, found by
  `vlie_sync_dispatch::sync::selected_jdk_in`: `JAVA_HOME` with a javac,
  else the `java` on the path; `no-jdk` when none is found). The machine
  id is `VLIE_CORPUS_MACHINE_ID` when set and non-blank, otherwise a
  random id persisted at `$XDG_STATE_HOME/vlie/corpus-machine-id` (or
  `~/.local/state/vlie/corpus-machine-id`; a relative `XDG_STATE_HOME`
  or `HOME` counts as unset, so the id never lands in a checkout). The
  id is created by linking a private file into place, so concurrent
  first runs agree, and an existing file that cannot be read is never
  replaced; the id holds no hostname, timestamp, credential or absolute
  path. When no id can be read or created, the environment is unknown.
  `run` detects the environment once using the workspace root for JDK
  discovery and passes it to every check. `--update-baseline` stamps the
  baseline's `environment`, and every `ProjectArtifact` records the
  environment that measured it; `merged_over` and the report merge keep
  each project's own stamp. A baseline or previous measurement whose
  environment differs from the current one, or is missing on either
  side, is stale (unknown never proves a match). When both sides are
  known and differ, `Environment::compare` lists every differing field
  (`harness version`, `machine`, `toolchain`) together with the complete
  recorded and current stamps
  (`v<version> machine <machine> (<toolchain>)`). When a legacy baseline
  records no environment, it states that fact and names the complete
  current stamp when available; when the current machine has no
  environment identity, it states that fact and names the complete
  recorded stamp when available; when neither side has an identity, it
  states that both are missing. For a stale baseline `check-corpus`
  prints `baseline is stale: <why>` before error counts and unnamed
  errors, records `baseline_stale` in the artifact, and withholds fixed
  counts and per-code movement; the exact `(file, line, code)` gate is
  unchanged, so an unnamed error still fails. Scheduling durations and
  the local delta use only previous measurements from the current
  environment; the memory-derived job cap uses every previous
  measurement, because peak memory is a safety bound and not a
  comparison, and a project whose previous run is from another
  environment prints
  `previous run (since <commit>) was in another or an unknown environment`
  in place of a delta. The report gives a project with a stale baseline
  and no regression, crash or sync problem the status `stale baseline`,
  counts it in the summary line apart from `clean`, and renders the
  staleness text literally in the project's details—as an inline code
  span, or a fenced `text` block when multiline—before any added errors;
  staleness alone does not change the report's exit status. CI jobs set
  one shared `VLIE_CORPUS_MACHINE_ID` for the runner image, so ephemeral
  runners compare with each other and a baseline recorded on a developer
  machine reads as stale there.
- **Determinism check (`REQ-7041`).** `--verify-determinism` runs
  `vlie check` twice per project (bypassing the result cache) and marks
  the project regressed with `NONDETERMINISTIC` if the
  `(file, line, code)` sequence differs.
- **Statistics and run artifacts (`stats.rs`, `artifact.rs`, `REQ-7030`,
  `REQ-7035`, `REQ-7036`, `REQ-7055`, `REQ-7925`).** Per project,
  `Stats` computes `by_code`, `distinct_file_code`, `distinct_codes`,
  top 5 `top_files`, `parse_failure_files` (theme `01`), and
  `unresolved_per_kloc` (theme `06` per 1,000 analyzed lines).
  `ProjectArtifact.sync` (`SyncStatus::{Synced, Unsynced}` in
  `crates/tools/vlie-real-project-corpus/src/check_corpus/artifact.rs`)
  is set from `vlie_sync_dispatch::load_project_config(dir)`, a model
  that doesn't load counting as unsynced, and the console reports
  `"NOT SYNCED — no classpath"` for a missing or unreadable model,
  `"partly synced"` for a model whose `is_complete()` is false, and
  `"synced"` for a complete model. The run artifact records
  `model_incomplete`, failed builds in `failed_builds`, and builds with
  only unresolved dependencies in `unresolved_builds`. `download_secs`,
  `sync_secs`, and `duration_secs` give each project's wall time apart
  for its download, its sync, and its check, with `peak_rss_bytes` and
  `cache_hit` of the check (`REQ-7033`). A snapshot or model that is
  already current takes only the time to find that out. `severities`
  holds the number of diagnostics of each severity (`error`, `warning`,
  `information`, `hint`), as `vlie check` counts them before it leaves
  out all but the errors, those under `excluded_paths` included. It is
  absent for a crash and in an earlier artifact. `counted`, `by_code`
  and the other statistics are of errors alone. The console prints the
  counts under each project's errors, and the merged report has them in
  its project table. Every run writes
  `tests/.cache/check-corpus/.artifacts/<short-commit>.json` for that
  run's projects, using the workspace repository's HEAD, and merges into
  `latest.json` so partial runs retain every other project's last
  measurement (`REQ-7055`). `latest.json` is replaced atomically; one
  that doesn't load counts as no history, with a warning. The artifact's
  `added_entries` retains the baseline identity and multiplicity.
  `added_diagnostics` records the unmatched diagnostic occurrences in
  the same order, with the original message and 1-based start column
  when supplied by the CLI (`REQ-7035`). Repeated identities consume
  baseline occurrences in column and message order; remaining
  occurrences retain their own messages. Earlier artifacts without this
  field load with no added diagnostic details. The result cache retains
  these fields and is versioned with the artifact data contract. Console
  output leads with each project's delta against its last comparable
  run, regressions first, including added and fixed entries, per-code
  movement and health signals. Unchanged projects occupy one line in the
  default report. Changed projects retain their full blocks in
  declaration order. Baseline updates, determinism checks, and phase
  measurements retain all detail blocks. Collapsed lines retain model
  completeness, distinct counts, health signals, exclusion drop counts,
  and baseline conditions. Crashes report the process ending;
  determinism checks report their outcome. Neither supplies counted
  diagnostics for comparison in this or a later run. A stale baseline
  withholds fixed entries, while comparable run-to-run per-code movement
  remains available. Timing is written to stderr. Affected files are
  shown even for one diagnostic. Coverage lists sorted implemented,
  observed, and never-observed codes, and the artifact records
  `observed_codes`.
- **Detached mode (`mod.rs`).** `--detach` re-spawns the current
  executable without `--detach`, redirecting stdout and stderr to
  `tests/.cache/check-corpus/.artifacts/check-corpus.log` and printing
  the PID and `tail -f` command. The child appends
  `check-corpus exit: <code>` after the report or error.

### CI workflows and merged reporting

`.github/workflows/corpus.yml` checks the corpus of one language,
`java`, `kotlin`, or `mixed`. `nightly.yml` runs on a nightly schedule
(`0 1 * * *`) and on manual `workflow_dispatch`; its `gate` job skips
only scheduled nightly runs when `main` has no new commits since the
last passing run (never skipping a manual `workflow_dispatch` of
`nightly.yml`, and re-running a commit that failed). When the gate
passes, `nightly.yml` invokes `corpora.yml`, which calls `corpus.yml`
for each language in turn. Both `corpora.yml` and `corpus.yml` also
accept manual `workflow_dispatch`; a manual dispatch of `corpus.yml`
selects the language and projects and runs regardless of the nightly
gate (`REQ-7079`). Pull-request `ci.yml` never runs corpus downloads or
checks (`REQ-9401`).

Every job downloads the release builds of `vlie`, `vlied`, and
`vlie-corpus` that the run's `binaries.yml` made. Both workflows call
`binaries.yml` themselves only when they are started by hand
(`standalone`). A run started by hand waits for an earlier one of the
same language and branch. Every artifact is kept for 14 days.

1. **`list` job:** computes the project matrix from
   `vlie-corpus check-corpus --list --language <lang>`, filtered to
   `inputs.projects` unless that is `all`. A name that isn't in the
   language's corpus fails the job.
2. **`check` matrix (`max-parallel: 20`, 120-minute timeout per
   project):** for `java` runs other than projects whose sync runs an
   Android Gradle subproject or nested build (`commonmark-java`,
   `nullaway`), frees the runner's preinstalled Android SDK (~10 GB) for
   extra disk space while keeping it for `kotlin`, `mixed`, and those
   Android-bearing Java projects (`REQ-7079`); installs the `mise` tools
   `java`, `gradle`, and `maven`, plus `kotlin` for Kotlin and Mixed;
   runs `vlie-corpus corpus toolchains`, again when a download fails;
   runs
   `check-corpus --project <p> --vlie target/release/vlie --no-cache --record-types`;
   and uploads the run artifact and log. `--record-types` requests
   attributed source types from the same local project analysis. It
   requires a fresh capture instead of reusing cached diagnostics,
   resolves file names relative to the project, and uploads
   `tests/.cache/check-corpus/.types/<project>.json` separately from the
   diagnostic run artifact. The type array uses SPC-0790's source-range
   and semantic type representation.
3. **`report` job:** runs `vlie-corpus check-corpus-report`
   (`crates/tools/vlie-real-project-corpus/src/check_corpus/report.rs`),
   merging all per-project run artifacts (skipping `latest.json`, files
   that are no run artifact, and determinism checks, which compare
   nothing with a baseline) into `report.json`, `report.md`, and
   `summary.md` (truncated to `--summary-limit`, default `1_000_000`
   bytes for `$GITHUB_STEP_SUMMARY`). Projects rank worst-first:
   `no result`, `crashed`, `regressed`, `no baseline`, `not synced`,
   `partly synced`, `stale baseline`, `fixed errors`, `clean`, linking
   added/fixed entries directly to GitHub blob lines at the pinned
   commit. An expected project without an artifact, also when the
   artifacts directory is missing, has `no result`. An artifact of a
   project that isn't expected is left out. A model with an incomplete
   compilation is `partly synced`. A crashed project's row has no error
   counts. `report.json` holds the measured projects, and
   `without_result` names those with `no result`.

`.github/workflows/platforms.yml` tests what depends on the operating
system, nightly and on manual dispatch. `local-ipc` runs
`cargo test --locked -p vlie-ipc-tests` on Linux, macOS, and Windows.
`windows-daemon` builds `vlie` and `vlied` on Windows and runs the
integration tests of `vlied` and the daemon, engine, and language server
process tests of `vlie`. `base-filesystem` runs the core, runtime,
configuration, and store filesystem tests on macOS and Windows.
`windows-lsp` and `macos-lsp` run the same tests of paths and file
operations in the crates below them. `daemon-upgrade` runs on Linux,
macOS, and Windows. It builds and preserves an ordinary client/engine
pair, builds an alternate pair with `VLIE_TEST_UPGRADE_BUILD`, and runs
`daemon::upgrade::daemon_upgrade_coexistence` and
`daemon::mcp::daemon_management_stops_open_mcp` with `--exact`. The
coexistence test is compiled only for the alternate build and requires
the ordinary client's path in `VLIE_TEST_OLD_CLIENT` when executed.
`end-to-end` runs the `daemon_e2e` scenarios of `vlie` on macOS and
Windows. `release-build` makes and smoke-tests the release build on
ARM64 Linux, x64 macOS, and ARM64 Windows, with the runners and the
toolchain setup of `release-build.yml`. The platform jobs run outside
`ci.yml`, whose jobs run on Linux only. `code-checks.yml` also compiles
the `vlie` integration test target with `VLIE_TEST_UPGRADE_BUILD` and
warnings denied, and runs the allocation tests of `vlie-runtime` with
the `alloc-stats` feature, which every other job leaves off.

### Closed disagreements

Every corpus or oracle disagreement closed by a fix lands with a
hand-written minimal gold fixture carrying a recorded javac verdict (for
pure-Java fixtures) and a `//! from:` reference naming the upstream
source (`REQ-9430`, `SPC-0790`).

## Failure paths

Invalid CLI arguments, unreadable configuration files, missing
toolchains, or unavailable external tools return structured non-zero
exit statuses and actionable error messages rather than panicking.
Partial workspace or per-file failures isolate the failing unit and
report diagnostics cleanly.
