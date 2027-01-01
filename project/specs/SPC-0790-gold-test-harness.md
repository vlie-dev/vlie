---
id: SPC-0790
artifact: spec
status: live
revised: 2027-01-01
states:
  [
    REQ-0518,
    REQ-0523,
    REQ-1251,
    REQ-3435,
    REQ-3605,
    REQ-3607,
    REQ-3611,
    REQ-3612,
    REQ-7908,
    REQ-7914,
    REQ-8084,
    REQ-8123,
    REQ-8126,
    REQ-8940,
    REQ-8942,
    REQ-8943,
    REQ-9403,
    REQ-9404,
    REQ-9405,
    REQ-9406,
    REQ-9407,
    REQ-9408,
    REQ-9409,
    REQ-9410,
    REQ-9411,
    REQ-9412,
    REQ-9415,
    REQ-9416,
    REQ-9417,
    REQ-9418,
    REQ-9419,
    REQ-9420,
    REQ-9421,
    REQ-9422,
    REQ-9423,
    REQ-9424,
    REQ-9425,
    REQ-9426,
    REQ-9427,
    REQ-9431,
    REQ-9446,
    REQ-9432,
    REQ-9433,
    REQ-9434,
    REQ-9435,
    REQ-9436,
    REQ-9437,
    REQ-9438,
    REQ-9439,
    REQ-9440,
    REQ-9441,
    REQ-9442,
    REQ-9443,
    REQ-9969,
    REQ-9444,
    REQ-9445,
    REQ-9464,
    REQ-9706,
    REQ-6783,
    REQ-6784,
    REQ-9990,
    REQ-9989,
  ]
---

# Gold-test harness

## Status

| Field         | Value                                                                                                                                                     |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State         | **Live**                                                                                                                                                  |
| Owning crates | `vlie-gold`, `vlie-testsuite`, `vlie-fixtures` (`fixture.rs`), `vlie-salsa` (`TestDb`), `vlie-oracle` (`verdict.rs`), `vlie-xtask`, `vlie-fuzz` (`fuzz/`) |

The core harness — `GoldWriter`, inline annotations, `//!` fixture
headers, incremental `edit::` verification, layer trees, Java
release-pinned javac recorded-verdict capture and staleness checks, Java
condition/counterpart coverage tests, CI job separation, pinned
`$KOTLIN_STDLIB` in CI, reader property tests, and fuzz targets — is
implemented.

## Scope

This specification owns Vlie's gold-file test infrastructure: the
`vlie-testsuite` diagnostics and pipeline runners, the per-layer gold
trees under `tests/layers/`, the multi-file project golds under
`tests/projects/`, fixture headers/annotations/verdicts, incremental
edit checks, descriptor-driven coverage and counterpart tests, and
reader property/fuzz verification. Side-by-side compiler comparison
(`cargo xtask oracle`) belongs to `SPC-0815`, and real-world corpus
harnesses (`corpus` and `check-corpus`) belong to `SPC-0800` and
`SPC-0820`.

## Boundary

Source-observable pipeline outputs belong in layer or diagnostics gold
fixtures (`REQ-9418`). Unit-test coverage is independent of the gold
suites: a gold fixture never replaces or forbids focused unit tests, and
no unit test is omitted or deleted solely because gold fixtures exercise
the same input (`REQ-9419`). Every workspace crate is covered by
isolated unit tests for its public API, invariants, error paths,
incremental recomputation (`REQ-9422`), concurrency/cancellation, and
port contracts using `tests/crates/vlie-test-mocks/` (`REQ-9420`).

## Behaviour

### Suite layout and execution

Every crate with gold tests uses the workspace-level `tests/` fixture
layout, `expect_test::expect_file!`, and shared loading/rendering
helpers in `vlie-gold` (`REQ-8942`, `REQ-8084`). The diagnostics,
pipeline, and layer runners compare the verbatim sidecar text before
delegating ordinary mismatches to `expect_test`. This preserves CRLF
inside fixture source and detects a line-ending-only difference that
`expect_test` would normalize (`REQ-9406`). Only a gold that holds the
rendered text to the byte passes: a missing, empty or truncated one, one
with text after its last section and one that isn't UTF-8 all fail, and
a missing or unreadable gold is named as that.

| Suite                        | Fixture root                          | Sidecar                  | Runner                                             |
| ---------------------------- | ------------------------------------- | ------------------------ | -------------------------------------------------- |
| `vlie-testsuite` diagnostics | `tests/diagnostics/<lang>/<MM-slug>/` | `<Name>.<lang>.gold`     | `tests/crates/vlie-testsuite/tests/diagnostics.rs` |
| `vlie-testsuite` pipeline    | `tests/pipeline/<lang>/<feature>/`    | `<Name>.<lang>.gold`     | `tests/crates/vlie-testsuite/tests/diagnostics.rs` |
| Per-layer gold trees         | `tests/layers/<layer>/<lang>/`        | `<Name>.<lang>.<d>.gold` | `tests/crates/vlie-testsuite/tests/layers.rs`      |
| Multi-file project golds     | `tests/projects/<name>/`              | `project.gold`           | `tests/crates/vlie-testsuite/tests/it/projects.rs` |

- `<lang>` is `java` or `kotlin`.
- `<MM-slug>` mirrors the diagnostic theme catalog (`00-lexical`,
  `14-class-kind-semantics`, and so on) (`REQ-0523`).
- Pipeline feature directories are `01-expressions`, `02-statements`,
  `03-declarations`, `04-patterns`, `05-types`, `06-lexical`, and
  `07-resolution`. The Kotlin newline corpus lives under
  `tests/pipeline/kotlin/02-statements/` (`nl_*` fixtures) (`REQ-8123`).
- Java and Kotlin gold tests share one gold format so outputs compare
  directly (`REQ-8126`).

```bash
cargo test --workspace --test diagnostics # run diagnostics and pipeline suites
cargo test --workspace --test diagnostics -- 01-syntax # run one theme
UPDATE_EXPECT=1 cargo test --workspace --test diagnostics # regenerate .gold sidecars only
UPDATE_EXPECT=1 cargo test --workspace --test layers -- cst:: # regenerate one layer tree
UPDATE_EXPECT=1 cargo test --workspace --test meta -- projects:: # regenerate project golds
```

All eight layer trees (`lexer`, `cst`, `items`, `hir`, `resolve`,
`types`, `flow`, `semantic`) run through one combined `libtest_mimic`
binary in `vlie-testsuite` (`cargo test --workspace --test layers`,
filtering by `<dump>::`). The trials share discovery and platform
indexes while each fixture keeps its own database. The trial of a
diagnostics fixture in the `diagnostics` binary also checks that the
control-flow stages agree and, for a `.java` one, that the JLS 14.22
reachability walk agrees with the control-flow graph (SPC-0620), on the
database that holds the fixture's analysis. Always spell gold commands
with `--workspace` so every target shares the unified workspace feature
set without compiling a second dependency tree. Use
`VLIE_GOLD_EDITS=full|sample|stated|none` (default `full`) to scope
`edit::` trials during local iteration.

`cargo xtask verify --fast`, like the CI of a pull request, runs a part
of the diagnostics and pipeline trials and names it in the file
`VLIE_GOLD_ONLY` points to
(`crates/tools/vlie-xtask-verify/src/verify/selection.rs`): the fixtures
the change edits, fixtures whose gold reports a diagnostic the changed
Rust lines name, the themes of the changed modules, and, when a crate
that all diagnostics rest on changed, a fixed sample of every theme and
all of `tests/pipeline/`. Paths in `VLIE_VERIFY_GOLD_EXTRA`, one on each
line, run too, so a fixture that failed in CI is checked before the next
attempt. A name in the file that is no fixture fails the run, which
names it, and so does a file that lists none. `cargo xtask` lists only
fixtures that exist, so a deleted one is never named. The merge queue
runs every trial.

`tests/crates/vlie-testsuite/tests/diagnostics.rs` is a custom
`libtest_mimic` harness (`harness = false`) that walks
`tests/diagnostics/` and `tests/pipeline/` automatically without
requiring per-fixture test functions (`REQ-3611`). Both `diagnostics`
and `layers` discover fixtures through
`vlie_gold::layer::discover_fixtures`, which fails the run on unreadable
directories or entries, misplaced files outside `<lang>/` (and
`<lang>/<group>/` for diagnostics, pipeline, and grouped `items`
fixtures), wrong-language fixtures (with
`java/33-compilation/MissingKotlinStdlib.kt` explicitly exempted because
`J33062` is a Java theme-33 workspace diagnostic requiring a Kotlin
compilation), orphaned sidecars, and unexpected files (`README.md` at
the tree root excepted). Each fixture runs as its own named trial using
its workspace-relative path with `/` separators (`REQ-0518`).

- **Isolation and timeouts** apply to every diagnostics, pipeline, edit,
  layer dump, and reachability trial. `vlie_gold::fixture_trial` runs
  each check on a reusable worker with Vlie's analysis stack
  (`vlie_runtime::depth::stack_size`). A panic, a `salsa::Cancelled`
  unwind, or a 300-second timeout fails the named trial. The failure of
  a panic holds its message and place, and a gold that differs is named
  as that. On timeout, the runner drops the worker's channels and starts
  a fresh worker for the next trial without waiting for the stalled
  check (`REQ-0518`, `REQ-9431`).
- **CI separation** — `.config/nextest.toml` excludes
  `binary(diagnostics)` and `binary(layers)` so each runner shares
  platform indexes across its fixtures. Nextest starts one process per
  test and sets
  `slow-timeout = { period = "60s", terminate-after = 5 }`. In
  `.github/workflows/build-and-test.yml`, the tests of the crates and
  the gold tests are in different jobs. All of them run prebuilt
  artifacts and no failure stops another job, so a crate's test failure
  cannot hide the gold verdict (`REQ-9446`). The section "Test jobs of a
  CI run" describes how the jobs are chosen. The Gradle model tests, the
  private-network Gradle test, and the Kotlin test-data oracle
  integration test share a nextest group (`real-jvm`) limited to four
  concurrent JVM tool runs, matching the four-core CI runners. Tests
  wait for an available group slot before their per-test timeout starts.
  Nextest priority overrides start real Bazel builds first (reserving
  all runner slots), followed by the private-network tests and the real
  Gradle and Kotlin test-data JVM tests ahead of fast unit tests.
  Selected-crate verification includes `vlie` and `vlied` when testing
  the oracle, whose integration test launches both executables. Missing
  sibling executables fail immediately in CI and relocated test
  archives. Only a local developer run can build them inside the test.
  Gradle model tests run offline on Gradle 5.5.1 with JDK 11 and on the
  current Gradle toolchain. Each Gradle test runs with its own writable
  `GRADLE_USER_HOME` and never reads the user's home or
  `GRADLE_RO_DEP_CACHE`; before running tests, CI prepares one read-only
  Gradle store (`xtask gradle-test-store`, exported as
  `VLIE_TEST_GRADLE_STORE`) holding unpacked native libraries and
  compiled init-script caches that each test copies into its isolated
  home. The Maven compile capture tests in `vlie-sync-dispatch` sync
  offline, once. `cargo xtask maven-test-repository`
  (`mise run maven-test-repository`) downloads the plugins their fixture
  POM pins, falling back to Central's Google-hosted mirror, and proves
  that they serve an offline run; the job of each crate that names
  `maven` runs it before the tests. When the local Maven repository
  lacks a plugin, those tests skip, and fail on CI. Those jobs restore
  the repository from a cache, and a run on `main` saves it after the
  fill succeeds. The Maven private-network fixtures pin the same plugins
  and read the warmed repository as a local tail. Their Central mirror
  names an empty local repository with the original Central repository
  id, so neither plugin lookup nor a refused private parent dependency
  depends on an external repository. The fixture proxy accepts tunnels
  only to its own private HTTPS repository, whose real authentication
  and certificate are exercised by both clients. Bazel sync tests share
  a content-addressed repository cache, and the Android fixture's
  dependencies are prepared before the test deadline in
  `VLIE_TEST_BAZEL_ANDROID_WORKSPACE` with a Bazel disk cache
  (`VLIE_TEST_BAZEL_DISK_CACHE`) keyed on the fixture and `mise.toml` so
  unchanged runs reuse compiled `rules_android` tool outputs without
  recompiling them. The runner's Bazel downloader tries Central's
  Google-hosted mirror and retains the official repositories as fallback
  URLs for the same verified artifacts. Every test job that reads a JDK
  exports `KOTLIN_STDLIB`, the reference `kotlin-stdlib` jar, which CI
  checks against the SHA-256 of `tests/oracle/reference.toml`
  (`REQ-7908`).
- **Integration test binary layout:** Crates with multiple
  standard-harness integration tests combine them into one
  `tests/it/main.rs` binary (`[[test]] name = "it"`) to bound link-time
  rewrites and `target/` size. In `vlie-testsuite` that binary is named
  `meta`. A test file stays a separate binary only when it depends on
  its process: the `harness = false` runners (`diagnostics`, `layers`);
  readers of process-wide counters (`body_scaling.rs`, `counts.rs`,
  `disabled_checks.rs` and `folder_diagnostics.rs` in `vlie-testsuite`,
  `scope_lookup.rs` in `vlie-name-resolution-tests`); tests that confine
  their process to a few directories (`confined_reader.rs` in
  `vlie-vfs-tests`, `confined_configuration.rs` and
  `confined_discovery.rs` in `vlie-project-tests`, `confined_store.rs`
  in `vlie-store-tests`, `confined_writer.rs` in `vlie-workspace-tests`,
  `confined_commands.rs` in `vlied-tests`); the test that sets the
  memory purge hook (`scheduler.rs` in `vlie-runtime-tests`); and the
  test with the server's global allocator (`scale.rs` in
  `vlie-ide-tests`). The local verifier runs every test binary of the
  suite besides the two runners together in its meta step, which applies
  whenever a changed crate or file affects the suite.
- **Configuration root of a test process:** Every test executable links
  `vlie-test-support`, which the C runtime calls before `main`. It makes
  an empty directory that only the user can open, points
  `XDG_CONFIG_HOME` at it, and removes it when the process ends, so no
  test reads the settings of the developer or of another test. When the
  caller has a global mise configuration below its own root,
  `MISE_GLOBAL_CONFIG_FILE` names it, so a test that starts Cargo gets
  the same toolchain. A test executable that a test starts keeps the
  environment it is given. The `config_isolation` meta test fails for a
  test target or a documentation example that doesn't link the crate.

### Test jobs of a CI run

`crates/tools/vlie-xtask-verify/src/verify/jobs.rs` lists the jobs of a
run and writes a test archive for each crate with a job. `binaries.yml`
runs it after the build, through `cargo xtask ci exact-build make`, and
`build-and-test.yml` makes the matrices of its `test` and `gold` jobs
from the list. `cargo xtask test-jobs` prints the same list. No list of
crates or fixtures is kept by hand.

- **Crates** — `binaries.yml` builds every test once, with the features
  unified for the whole workspace, and lists them with
  `cargo nextest list`. A crate whose tests start a tool has a job of
  its own, named after it, or several if its manifest splits its tests.
  The other crates share jobs: one for each 250 tests, at most three for
  the crates that read no JDK and at most six for those that do. The
  crate with the most tests is placed first, each in the job with the
  fewest so far.
- **A split crate** — under `[package.metadata.vlie]`, `test-jobs` says
  how many jobs share the crate's tests, and the table `test-group`
  names tests that have a job of their own: its `name`, the nextest
  `filter` that picks them, and their `test-tools`
  (`crates/tools/vlie-xtask-verify/src/verify/jobs/split.rs`). The other
  jobs get the opposite filter and one slice each of what it picks, so
  all jobs together run each test once, and a new test needs no entry.
  The jobs read the same archive and install only the tools of their own
  tests. `vlie-project-tests` is split into three jobs for its Gradle
  and Maven builds and one for Bazel, which prepares the Android tools.
  `vlie-tests` splits the client integration tests over two jobs. The
  remaining `vlie-sync-dispatch` dispatcher tests run together, and
  `vlie-sync-gradle` splits its tests over two jobs.
- **Gold fixtures** — the fixtures of `tests/diagnostics/` and
  `tests/pipeline/` share jobs of their own, one for each 150 fixtures
  and at most eight. They are dealt out in turn, which spreads the
  fixtures of a topic, whose costs are alike, over all jobs. The command
  writes the fixtures of each job to a file, which the job names in
  `VLIE_GOLD_ONLY`. A Java fixture of `tests/diagnostics/` is checked in
  the same job for agreement of the two reachability judgments. One more
  job runs `layers`, which holds the layer golds only.
- **Selection** — a full run, as in the merge queue and at night, gets
  every job and checks every edit. A pull request gets the changed
  crates and all their transitive dependents, including test, build,
  platform and executable dependencies, with `vlie` and `vlied`
  together. Crates that read changed inputs and dependents of rebuilt
  inputs join the selection. A change to `Cargo.lock` or to the root
  manifest selects every crate and gold fixture, because any of them can
  use what it moved. Other pull requests get the gold fixtures that
  `cargo xtask verify --fast` selects, with `VLIE_GOLD_EDITS=stated`. A
  crate or fixture that isn't selected is in no job.
- **Exact build** — `cargo xtask ci exact-build`
  (`crates/tools/vlie-xtask/src/ci/exact_build.rs`) gives each commit
  one debug build. The name of a build is a hash of the commit, the
  toolchain, the runner image, the flags, and whether it holds the
  tests, and all of them or those of a change. The build explicitly
  compiles the ordinary executables before the workspace test harnesses,
  because integration tests in separate packages do not request the
  executable targets of their dependencies. A run that builds uploads
  the programs, the job list and the test archives, and then an artifact
  of that name, which so proves that the others are there. A later run
  of the same commit finds it and compiles nothing. It takes a build
  only from a run of this repository that GitHub reports for the same
  commit, from an event it can trust as much as its own, and that is
  less than 18 hours old, because the archives are kept for a day. It
  downloads the programs and reads the archives from the run that made
  them. A build holds no test verdict.
- **Compiler cache** — a run without an exact build compiles with
  `sccache`, with incremental compilation disabled, procedural macros
  cached, and a limit of 2 GiB. Only `main` saves the cache, and every
  run restores the one of the toolchain and the commit, or the newest of
  the toolchain. A push to `main` that the merge queue has verified, and
  that changes Rust, fills the cache and runs no test. The queue has
  verified a commit when the required job `CI` of its run passed: the
  report of that run may still be missing or have failed. The summary of
  the job shows the hits, the misses and the calls that can't be cached.
  Linux x64 links with `rust-lld`, the toolchain's default.
- **Archives** — each crate with a job has a nextest archive of its own,
  `nextest-<crate>.tar.zst`, and a job downloads only those of its
  crates (`crates/tools/vlie-xtask-verify/src/verify/archives.rs`). The
  archives are cut from the one build, four at a time, so nothing is
  compiled again. An archive holds the test binaries and the programs of
  its crate, and the programs of other crates that the manifest names as
  `test-binaries` under `[package.metadata.vlie]`. Each executable's
  owning package is a dependency for test selection as well. The client
  tests name `vlie` and `vlied`, the oracle tests name their executable
  and the pair, and the task tests name `xtask` and its test stub. The
  archive planner takes their paths from Cargo's executable artifacts
  even when nextest's test build did not list them. The command reads
  back what each archive holds and fails unless together they hold each
  test binary of the crates with a job exactly once.
  `.github/actions/upload-files` uploads each archive as an artifact.
- **Test environment** — what several jobs read is kept in three caches:
  `runner` holds `cargo-nextest`, `jdk` the default JDK and the Kotlin
  libraries, and `gold` the JDKs of the explicit releases that fixtures
  name. A key holds the lock files and `tests/oracle/reference.toml`, so
  a cache lasts until a pin moves. `test-environment.yml` looks each of
  them up, and fills the ones that are missing with
  `cargo xtask ci prepare-env`. A CI or nightly run calls it once, and
  the tests and the coverage need it. A run of either workflow on its
  own, and the release preparation, call it too.
  `.github/actions/setup-test-environment` restores in a job only the
  layers its tests read, and sets the variables that name them.
- **Tools of a crate** — a crate names what else its tests start, as
  `test-tools` under `[package.metadata.vlie]` in its manifest, and only
  its job installs that. `jdk` and `gold` name the layers of the test
  environment: a crate whose tests look for a JDK, or load a fixture
  through the gold harness, without `jdk` fails the tests of
  `vlie-xtask`. `vlie-gold` alone names `gold`.
  `tests/toolchains/sync/mise.toml` pins the oldest supported Gradle and
  the JDK it runs on. `vlie-sync-dispatch` alone names `android`, whose
  fixture Bazel builds ahead of the tests.
- **Verdict** — a job has 60 minutes. `cargo xtask ci verify-gate`
  decides the required check `CI` from the results of all workflows and
  from the ones the run selected. It fails when one of them fails or is
  cancelled, and when a selected one was skipped, as after a failed
  build.

### Coverage reports

`cargo xtask ci coverage` (`crates/tools/vlie-xtask/src/ci/coverage.rs`)
reports what the unit tests cover and what the gold fixtures cover, as
two reports that are never added up. `coverage.yml` runs it with the
`cargo-llvm-cov` that `mise.toml` pins. The figures are lines, regions
and functions for the workspace, each crate and each module, where a
module is a source file. Branches aren't measured, because the pinned
stable compiler can't measure them.

- **What is counted** — both reports have the same product code: what
  either kind of build instrumented, and each function that only the
  sources show, such as one of a module no binary links or a generic one
  that nothing instantiates, with the lines of its body, none covered.
  `.config/coverage.toml` lists the files that are left out, each with
  its reason. Every item that only a test build compiles is left out
  too, and so is the file of a module that such an item declares. The
  crates and their folders come from the workspace. A crate with the
  tools for tests says `test-crate = true` under
  `[package.metadata.vlie]`.
- **Unit tests** — a crate's figure is what the tests of its own
  libraries and binaries reach, never what a fixture, an integration
  test or the tests of another crate reach. The time of those tests
  stands beside it. The tool crates have a section of their own and no
  part in the total, and module tables, an LCOV file and pages of their
  own. Integration tests are in neither report, which names the number
  of them in each measured crate, as their test programs list them. Unit
  tests that start executables from another package receive the paths of
  their ordinary builds, recorded by Cargo before the instrumented tests
  run. A crate with tests must leave their number and time.
- **Gold fixtures** — the product code that the fixtures of
  `tests/diagnostics/`, `tests/layers/` and `tests/pipeline/` reach, in
  total, for each of these kinds and for Java and Kotlin, each by crate
  and module. It lists the modules of the analysis crates, those that
  the gold runners render fixtures with, that no fixture reaches.
- **Jobs** — `plan` derives them from the workspace and the gold trees:
  one job for each crate whose tests run builds, the other crates dealt
  out to a job for every four of them and at most twelve, with the
  largest test dependency closures assigned first, and a job for each
  kind and language of fixtures, split at 150 fixtures into at most
  eight (`layers` isn't split). Each `measure` job writes parts that
  hold every instrumented line, region and function and which of them
  ran, and `combine` merges them as the union.
- **Failures** — `combine` fails when the plan isn't of the checkout,
  when a planned part is missing, as it names, even when no part
  arrived, there twice, of another commit or unreadable, when a part
  lacks a kind of figure, ran code that it doesn't list or has a file
  that isn't its own, when a full run plans no unit or no gold job, and
  when a crate that has code has no figure. The run report of CI, the
  nightly run and the release preparation fails when the coverage jobs
  passed and left no report with figures.
- **Comparison** — a pull request measures the unit tests of the crates
  it changes, and names the changed lines that no unit test reaches.
  Every figure of every crate, module, kind and language stands beside
  the earlier one. A change is compared with the reports of the nearest
  ancestor on `main` of its first parent, and a night with those of the
  night before. A lower figure is said at the top of the report and
  fails nothing.
- **Where** — `ci.yml` measures a pull request that changes Rust, every
  merge group and every manual run. A push to `main` takes the reports
  of its merge group, found by an artifact named after the Git tree,
  from a run of the same commit that the exact build would trust too.
  While such a run of `ci.yml` is unfinished, the push waits for its
  reports, for at most 150 minutes. It measures itself when the run
  ended without them, as a cancelled group does, or when they aren't
  whole. The release preparation does the same, and the nightly run
  always measures.
- **No waiting** — the required check `CI` doesn't need the coverage
  jobs.
- **Compiler cache** — the instrumented builds have caches of their own,
  one of the unit jobs and one of the gold jobs, of at most 2 GiB each.
  A push to `main` that changes Rust, whether or not the merge queue
  verified it, builds what the unit jobs build, crate by crate, runs no
  test and saves the first: no pull request can read a cache of a merge
  group, and no unit job saves one. The first gold job of a run on
  `main` that measures saves the second. The log and the summary of each
  job that compiles show the hits and misses.
- **Form** — the figures are on the summary page of the run, and the
  report of a CI, nightly or preparation run holds them without the
  tables by module. The artifact `coverage-report` has `report.json`,
  the Markdown, `unit.lcov`, `tools.lcov`, `gold.lcov` and pages to
  browse. The instrumented build stays on its runner. Nothing is sent to
  another service.

## Applied `quickfix` code actions

A diagnostics gold does not apply a code action. The applied result of a
`quickfix` code action is verified on fixtures with the same `//!` headers and
`// ===== file: =====` markers, which the the IDE owner crates tests
load through `vlie_gold::GoldWriter`
(`crates/ide/vlie-ide-code-actions/src/code_actions/harness.rs`). The harness
applies each offered `WorkspaceEdit` and fails when the diagnostic code
that offered it is still reported at the edited position (`REQ-9410`).
`SPC-0370` defines the harness's whole contract.

### Gold formats

#### Diagnostics golds

A diagnostics gold records `## Source` (verbatim fixture text) followed
by a single unified `## Diagnostics` section computed from
`vlie_analysis::all_diagnostics` on the primary file, with a
` (count: N)` header (` (count: 0)` for a clean file) (`REQ-1251`,
`REQ-3612`, `REQ-9406`). Combining every stage into one sorted
`## Diagnostics` block keeps cross-stage diagnostic order tested and
turns a diagnostic moving between stages into one reviewable diff
instead of rewriting two stage blocks:

- Each diagnostic row prints code, name, message, one-based
  `line:column..line:column` range counted in characters across the
  whole fixture (exclusive end), and the covered source text, sorted by
  start position.
- When a diagnostic records a separate `reported_at` position (for javac
  position alignment), an indented `reported <line>:<col>` line follows
  it.
- Each related location prints an indented `related <range> "<message>"`
  line, resolving cross-file positions to the embedded file's fixture
  lines.
- If the fixture triggers compilation-level diagnostics
  (`vlie_analysis::compilation_diagnostics`, `class_file_diagnostics`,
  or `-Werror` via `werror_diagnostic`), a `## Compilation diagnostics`
  section follows `## Diagnostics`.
- If the fixture states post-edit texts, `## After edit of <file>` and
  `## Diagnostics after edit` sections follow (`REQ-9445`).

#### Pipeline golds

A full-pipeline gold under `tests/pipeline/` renders `## Source`,
`## Diagnostics`, `## Lexer`, `## CST`, `## HIR (<fn>)`,
`## Scopes (<fn>)`, `## Inference: <fn>`, and `## FileImportMap` in
fixed order (`REQ-3605`). When the primary file's first top-level class
declares a `test` method, `## Resolution`, `## VisibleNames (Value)`,
and `## VisibleNames (Type)` are appended. The `VisibleNames` sections
list the names visible at the `test` method's root scope less those
declared in a class file or modeled as a Kotlin builtin (types, and
members of such types), because which library declarations a file sees
depends on the JDK and Kotlin standard library the machine has. For the
same reason `## FileImportMap` and `## Resolution` show the index of a
member in its owner only for an owner declared in source, and
`<classpath>` for any other.

`check_pipeline_fixture` computes `vlie_analysis::all_diagnostics`
before calling `.infer` so Salsa cycle-head evaluation matches
production. For Java pipeline fixtures, any `Severity::Error` diagnostic
fails the test (`REQ-9416`).

#### Layer gold trees

Each layer owns one gold tree under `tests/layers/<layer>/<lang>/`. The
shared items tree also accepts one group directory below each language,
so related declaration and HIR fixtures stay together. Every fixture and
sidecar must still satisfy the tree layout and language. Each tree runs
through the combined `tests/crates/vlie-testsuite/tests/layers.rs`
binary via `vlie_gold::layer::layer_trials(layer, dump, render)` with no
crate-local loader or database setup (`REQ-9407`, `REQ-9418`,
`REQ-9421`). Sidecars are named `<Name>.<lang>.<dump>.gold` and hold
`## Source` followed by that layer's dump alone:

| Layer      | Exercised crate         | Trial prefix (`<dump>::`) | Dump suffix (`<dump>`) | Rendered content                                                                                                                                                                                                |
| ---------- | ----------------------- | ------------------------- | ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lexer`    | `vlie-parse-queries`    | `lexer::`                 | `lexer`                | Token stream per embedded file and lexical diagnostics when present                                                                                                                                             |
| `cst`      | `vlie-parse-queries`    | `cst::`                   | `cst`                  | Full-parse green/red CST per embedded file by default                                                                                                                                                           |
| `items`    | `vlie-item-tree`        | `items::`                 | `items`                | `ItemTree` debug dump per embedded file                                                                                                                                                                         |
| `items`    | `vlie-hir-queries`      | `hir::`                   | `hir`                  | Lowered `## HIR` and `## Scopes` of the primary file                                                                                                                                                            |
| `resolve`  | `vlie-name-resolution`  | `resolve::`               | `resolve`              | `FileImportMap`, `Resolution`, `VisibleNames`, and (for Kotlin files declaring typealiases) `TypeAliases` with bounded DAG rendering                                                                            |
| `types`    | `vlie-inference-bodies` | `types::`                 | `types`                | Inferred expression types per function                                                                                                                                                                          |
| `flow`     | `vlie-cfg-queries`      | `flow::`                  | `flow`                 | Per function: edges before types are known (`## Skeleton`), edges the types leave or add (`## Typed flow`), and `vlie_cfg_queries::body_flow_graph` as `Cfg::display` prints it, dead edges included (`## CFG`) |
| `semantic` | `vlie-analysis`         | `semantic::`              | `semantic`             | `semantic_diagnostics` output, then per file the `file_references` uses and any `source_class_notes`                                                                                                            |

Lexer dumps check losslessness and nonempty tokens before rendering. The
diagnostic section records each lexical diagnostic's code, kind, and
byte range. A CST fixture can state `//! cst: full`, `//! cst: diet`, or
`//! cst: both` to render the selected parse queries and their parser
diagnostics. The CST layer renderer in `vlie_gold::lex_parse` records
each parser diagnostic's code, kind, and byte range, followed by message
arguments, expected tokens, and the reported offset when present. The
header is excluded from the fixture's parsed source, and each selected
tree is checked for losslessness.

#### Multi-file project golds

`tests/crates/vlie-testsuite/tests/it/projects.rs` discovers every
project directory under `tests/projects/` through
`vlie_gold::layer::discover_projects` under the `meta` test target
(`REQ-8943`), failing on unreadable entries, stray files, or empty
project directories. For each project it reads all `.java`, `.kt`, and
`.kts` files alphabetically, wraps them in `// ===== file: <name> =====`
markers, runs `GoldWriter::new(...).lex_parse.hir.infer.finish` with the
last file alphabetically as primary, and compares against `project.gold`
(regenerated with
`UPDATE_EXPECT=1 cargo test --workspace --test meta -- projects::`).

### Fixture headers, inline expectations, and recorded verdicts

#### `//!` fixture headers

A fixture may begin with a contiguous block of `//! <key>: <value>`
lines parsed by `vlie_gold::FixtureHeader`
(`tests/crates/vlie-gold/src/header.rs`).
`vlie_fixtures::FixtureHeaderSplit` detects both ASCII-compatible
headers (UTF-8, US-ASCII, ISO-8859-_, windows-125_, Shift_JIS, etc.) and
UTF-16 headers (with a UTF-16LE BOM, a UTF-16BE BOM, or
big-endian/little-endian UTF-16 without a BOM), decoding the header
lines to UTF-8 while keeping the trailing body bytes untouched. The
header parser, verdict capture, the verdict hash and encoding detection
split each line with `vlie_fixtures::fixture_header_line`, which trims
the key and value, so spacing around them does not change what a line
means. Unknown keys, keys without a value, malformed values, duplicate
single-valued keys, combining `release:` with `source:`, or a javac
`verdict:` whose version is no version fail the fixture. Gold
regeneration (`UPDATE_EXPECT=1`) rewrites only `.gold` sidecars and
never edits fixture files (`REQ-9405`). It leaves the gold of a
diagnostics, pipeline or types-layer fixture as it is when one of the
fixture's own checks fails (`vlie_gold::layer::finish_gold_check`), and
the failure says so. An expectation, a verdict or a type record is
therefore corrected before its fixture's gold is regenerated.

| Header key             | Purpose                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `expect: none`         | States that the fixture expects zero diagnostics (`REQ-9403`). Cannot combine with inline annotations, `at:`, or `compilation:`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `at:`                  | Numeric fallback `<code>@<line>:<column>` for diagnostics no line can annotate (such as EOF) (`REQ-9439`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `tests:`               | `<code> <condition>` targeting a rule condition without expecting the diagnostic (used on near misses and `at:` fixtures).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `release:`             | Java target release (`--release N`), reading `lib/ct.sym` at release `N` for all-Java fixtures.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `source:`              | Java `-source N -target N` without `--release`, reading the runtime JDK image (excludes `release:`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `preview: true`        | Enables Java preview features (`--enable-preview`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `language-version:`    | Kotlin language version (for example `2.0` or `2.4`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `api-version:`         | Kotlin API version (for example `2.0` or `2.2`). Defaults to `language-version:` when omitted.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `kotlin-compiler:`     | The kotlinc release that builds the fixture and judges it (for example `2.4.20`). A fixture without it has an unknown Kotlin compiler and the release its language version selects.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `verdict:`             | Recorded compiler verdict written by `cargo xtask verdict` in `vlie_syntax_kind::Verdict` grammar (`REQ-9423`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `from:`                | Upstream test identifier a reduced regression fixture came from.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `varies:`              | Nonempty description of what a second fixture for an already-covered condition varies when its other `//!` headers, file layout, or filename suffix do not already state the variation. Leaves the verdict hash unchanged.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `xlint:`               | Enables javac lint categories (comma/space separated), `-XD` flags, or `-Xdoclint` options.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `enable:`              | Turns on default-off configurable codes without a javac lint category (comma/space separated), such as `J50002`, at their own level. The harness rejects an unknown code, one on by default or not configurable, and one with a javac lint, which `xlint:` turns on.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `disable:`             | Turns off configurable codes by their diagnostic code through the per-rule configuration (comma/space separated). The same code cannot appear in both `enable:` and `disable:`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `lint-exclude:`        | Globs of `[lint].exclude` (space separated), matched against the paths of the fixture's file markers. The files they select keep only their hard errors.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `lint-override:`       | One `[[lint.overrides]]` entry, repeatable and applied in order: a glob, then `<name>=<level>` words, where a name is a code, a theme slug or a diagnostic group and a level is `off`, `hint`, `information`, `warning` or `error`. The harness rejects an invalid glob, an unknown name or level, a code that isn't configurable, and an entry that sets nothing.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `class-output:`        | Accepts `none` and omits the verdict's automatic `-d` and the harness's default output location for `-m` (`REQ-9990`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `module-source-path:`  | Accepts `none`; compiles a fixture containing `<dir>/module-info.java` in javac single-module mode instead of multi-module (`REQ-6783`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `kotlin-module-name:`  | Nonempty Kotlin JVM module name passed to the gold compilation and kotlinc before capturing a mixed-source javac verdict.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `module-options:`      | `:mod <options>` passing per-build-module javac options after `options:` for multi-module fixtures, overriding any fixture-wide `-d` for that module's compilation. Its `-sourcepath sourcepath/<dir>` gives the module that directory as its own source path.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `test-modules:`        | Names the build modules (comma/space separated, as `// MODULE:` lines name them, such as `:a-test`) whose compilation compiles tests: the harness gives every build module of the fixture a compilation and marks these in `FileCompilations::tests`. It leaves the verdict unchanged, because `verdict` compiles each build module apart either way. The harness reports a header error where the two would compile the fixture differently: a named module no file is of, `module-source-path: none`, a `patcharchive/` file, or `// MODULE:` lines that don't state the complete graph `vlie_diagnostics::build_modules` orders for both (every file naming its module and its dependencies, each dependency a module of the fixture, with no cycle).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `no-stdlib-modules:`   | Names the build modules (comma/space separated, as `// MODULE:` lines name them, such as `commonMain`) whose compilation receives an empty archive list (`archives: Some([])`) rather than the shared classpath pool, modeling a common source set compiled without `kotlin-stdlib` beside a refining platform compilation that sees the full classpath. Leaves the verdict hash unchanged; reports a header error when empty or naming a module no file belongs to.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `processors:`          | Bundled Starlark processor plugin IDs (such as `lombok`) enabled in the database’s installed host and `ActiveExtensions` input and run by `verdict` via `reference.toml`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `compilation:`         | Expected position-less compilation-level diagnostic codes.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `workspace-classpath:` | Simulates classpath-incomplete files (`incomplete`), an absent JDK (`no-jdk`), or an absent Kotlin standard library (`no-stdlib`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `cst:`                 | Selects full, diet, or both parse modes with their parser diagnostics for a CST layer fixture.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `options:`             | Extra javac arguments (`VALUE_OPTIONS`, including `-d` to set the compilation's `class_output_dir`, `OWN_WORD_OPTIONS`, `-Werror`, `-nowarn`, `-deprecation`, `-warnunchecked`, or class-name operands) (`REQ-9990`), and Kotlin `-XXLanguage:+Feature` / `-XXLanguage:-Feature` switches, validated against `vlie_diagnostics::KOTLIN_FEATURES` and applied as the fixture's Kotlin language features rather than passed to javac (`REQ-3418`), `-Wextra`, which gives the fixture's compilation kotlinc arguments so the theme-29 warnings run as they do in a module built with it, `-Xuse-fir-experimental-checkers`, which does the same for `K32002`, `-Xreturn-value-checker=...`, under which kotlinc accepts an unnamed local `val _`, `-Xjsr305=...`, `-Xjsr305-annotations=...`, `-Xjspecify-annotations=...`, and `-Xnullability-annotations=...`, which configure Java nullability and mutability annotation modes for Kotlin (`REQ-9721`), `-Xreport-all-warnings`, under which kotlinc also prints the warnings of a file that holds an error, so that the recorded verdict of such a fixture includes them, `-opt-in=<fqn>` and `-Xopt-in=<fqn>`, which supply compilation-level Kotlin opt-in markers, `-nowarn`, which silences Kotlin compiler warnings, `-P` followed by `plugin:org.jetbrains.kotlin.assignment:annotation=<name>`, which configures the assignment compiler plugin for the fixture's compilation, and `-P=plugin:<id>:<option>=<value>`, which configures any compiler plugin; for such an option of the assignment or the sam-with-receiver plugin, the recorder loads the plugin from the compiler's distribution. |

#### Inline expectations and range checks

`vlie_gold::annotations::parse_annotations` reads expectations written
beside the source lines they mark (`REQ-9403`, `REQ-9439`):

- **Caret lines:** `// ^^^ CODE [condition]` marks the column of the
  first `^` on the nearest non-annotation line above.
- **Line markers:** `//~^ CODE` (`//~^^` for two lines up), `//~v CODE`
  (lines below), and trailing `//~ CODE` (same line) match by line at
  any column.
- **Condition tag:** Optional lowercase hyphenated word (`[a-z0-9-]+`)
  naming the rule condition targeted (`REQ-9434`).

For every diagnostics fixture, `check_diagnostics_fixture` enforces:

1. Every fixture must state expectations (annotations, `//! at:`,
   `//! compilation:`, or `//! expect: none`) (`REQ-9403`).
2. Annotations must target lines in the primary (last) file.
3. Reported diagnostics must match stated expectations bidirectionally
   (`match_expectations`); any missing or unstated diagnostic fails the
   fixture regardless of `.gold` contents (`REQ-9404`, `REQ-9438`).
4. Compilation-level diagnostics must match `//! compilation:` exactly.
5. Every reported diagnostic's range must start on a significant token
   (or valid empty-range boundary / EOF), never on whitespace or a
   comment (`GoldWriter::starts_on_significant_token`, `REQ-9408`).

#### Reference compilers

`tests/oracle/reference.toml` pins the compilers Vlie is judged against,
and it is the one place that names their versions. The reference javac
and kotlinc are the newest stable releases. The oldest supported
language versions are Java 8 and Kotlin 2.0.

- `[javac]` names the default javac, and `[javac.releases]` the javac of
  a target release that only its own javac judges: Java 25, whose
  diagnostics the default changes, and Java 26, whose preview features
  no other javac compiles.
- `[processors]` names the processor of each bundled processor plugin,
  and `[processors.releases.<release>]` the one that replaces it for the
  verdicts of a target release.
- `[kotlinc]` names the default kotlinc and the SHA-256 checksum of its
  standard library jar. `[kotlinc.releases]` gives each language version
  the default refuses, 2.0 and 2.1, the newest release that accepts it.
  An API version is refused in the same way, so the older of a fixture's
  `language-version:` and `api-version:` selects its compiler. A
  fixture's `kotlin-compiler:` names another release in place of these,
  whose own language version applies where the fixture states none.
- `mise.toml` and CI read the default Kotlin version from the file. The
  JDK pin of `mise.toml` repeats the default javac version.

The verdict tool, the oracle and the diagnostics harness read the pins
through `vlie_core::ReferencePins`, which selects the compiler of a
fixture from its `release:`, `source:`, `kotlin-compiler:`,
`language-version:` or `api-version:` header. The verdict tool and the
oracle use an installed kotlinc whose `build.txt` names the pinned
version (`KOTLIN_HOME`, then `PATH`, then
`~/.cache/vlie/kotlinc/<version>`), and otherwise download that release
into the cache, checked against its published SHA-256.

#### Recorded compiler verdicts

`cargo xtask verdict <path>` (dispatched by `vlie-xtask` to
`vlie-oracle verdict`, `crates/tools/vlie-oracle/src/verdict.rs`)
records each fixture's verdict from its reference compiler:

- javac judges a fixture that `vlie_fixtures::carries_javac_verdict`
  accepts: all-Java fixtures, which require a verdict, and mixed
  fixtures ending in Java with a `kotlin-module-name:` header, which
  require one too. For the latter, kotlinc compiles the Kotlin sources
  with that module name, the stated `language-version:`, `api-version:`
  and Kotlin-specific `options:` before javac reads the emitted classes.
  Kotlin flags do not reach javac. The `--java` launcher (or
  `$JAVA_HOME/bin/java` / `java` on `PATH`) has to be the javac of the
  fixture's release. A processor is the one `[processors]` pins, or the
  one `[processors.releases.<release>]` pins for that release. A Java
  fixture whose embedded class files or prebuilt JAR contain Kotlin
  metadata reads the pinned default Kotlin standard library, as the gold
  harness's classpath does.
- kotlinc judges a `.kt` or `.kts` fixture that holds no javac verdict,
  with the fixture's Kotlin `options:`, `-nowarn`, `language-version:`,
  `api-version:`, `release:` as `-Xjdk-release`, and
  `kotlin-module-name:`, at the bytecode target of the reference JDK or
  the newest one before it that the compiler knows. It reads the Java
  sources too, a `module-info.java` by its source root and a class path
  JAR that is a named module from the module path as well, since kotlinc
  reads a module's annotations in no other way. For loose embedded
  Kotlin class files without a supplied module index, the recorder
  materializes a scratch `.kotlin_module` from the class files' actual
  package-part metadata using the pinned compiler's serialization. The
  binary classes supply the declarations and any supplied module index
  is read as written. An option of a compiler plugin that the
  distribution holds loads that plugin. Each error and warning kotlinc
  names at a source position is recorded under its diagnostic name. A
  compiler that refuses its arguments gives no verdict, and the command
  fails for the fixture. The compilations run through
  `tools/kotlinc-verdict/KotlinVerdict.java` in JVMs that stay up
  between fixtures (`crates/tools/vlie-oracle/src/verdict/kotlin.rs`),
  which state Java 24 to a kotlinc that refuses the reference JDK's
  version.
- Java fixtures with Kotlin files and no module name get no verdict and
  rely on their gold sidecars.
- Each fixture compiles alone in an isolated scratch directory
  (`REQ-9427`) at its stated `release:` / `source:` / `preview:` /
  `xlint:` / `options:` / `module-options:` / `processors:` level
  (`REQ-9426`). javac runs through
  `tools/javac-verdict/JavacVerdict.java` so diagnostics retain full
  paths across identically named embedded files. The recorder reuses
  JVMs for the selected pinned javac when all compiler paths are
  tool-controlled and absolute. Each request creates a fresh compiler
  task and file manager, reads its own fixture classpath and publishes
  its own result. The pool bounds the number of requests per JVM.
  Explicit compiler options that may depend on the fixture's working
  directory, annotation processors and other configurations that need
  that directory run in an isolated JVM with the fixture's own working
  directory.
- A fixture's build modules (`// MODULE: :a -> :b`) compile in
  dependency order. javac patches a module whose `module-info.java`
  declares the same module name as a dependency with `--patch-module`.
  For kotlinc, a `friend:` edge passes the dependency's output as a
  friend path, modules that `refines:` edges join are the fragments of
  one `-Xmulti-platform` compilation, and a module that states no edges
  depends on nothing.
- Only the `//! verdict:` line is rewritten, where it stands, or added
  at the end of the header with the `//! at:` line numbers moved. A
  UTF-16 header encoding, a byte order mark and non-UTF-8 raw body bytes
  are preserved. A types-layer fixture without a diagnostic verdict
  receives its type sidecar with its existing header. The command
  reports changed fixtures and each recorded key no descriptor maps.
  `--completed <path>` appends each successful fixture's path after
  publishing its sidecar and any changed header, allowing a concurrent
  consumer to process completed records.

The gold loader uses the compiler feature version in a recorded `javac`
verdict as the implicit Java source and compiler level. A `kotlinc`
verdict identifies the Kotlin compiler only. Kotlin and mixed fixtures
with such a verdict keep the default Java compiler and target unless an
explicit Java `release:` or `source:` header selects the target.

In `diagnostics.rs`, the harness verifies without invoking a compiler
that every fixture where `carries_javac_verdict` holds has a
`//! verdict:`, and that each recorded verdict, javac's or kotlinc's,
names the reference compiler and version of the fixture's level and
matches `vlie_fixtures::fixture_source_hash` (first 8 bytes of xxh3-128
over any leading UTF-16 byte order mark, the `release:`, `source:`,
`preview:`, `language-version:`, `kotlin-compiler:`, `xlint:`,
`options:`, `module-options:`, `kotlin-module-name:`,
`module-source-path:`, `class-output:`, `processors:` and `api-version:`
header lines in their raw on-disk encoding, in order, followed by the
raw fixture bytes after the `//!` header; a change to any other header
line keeps the hash), naming `cargo xtask verdict <path>` on failure
(`REQ-9423`, `REQ-9425`). The full comparison of diagnostics with a
verdict applies to javac verdicts. For a kotlinc verdict that accepts a
fixture whose analyzed file is Kotlin, the harness checks that neither
that file nor the compilation has a Vlie `Error` (`REQ-9424`).

Kotlin diagnostics fixtures also record direct kotlinc runs in the same
header grammar, with the compiler version, outcome, fixture hash and
source-positioned diagnostics.

Compiler type records use the sibling `<fixture>.types.json`. Every
diagnostics fixture with a reference verdict and every types-layer
fixture requires the sidecar. The `types: recorded` header also requires
the sidecar, and the harness checks any type sidecar already present.
The compact JSON snapshot uses schema 2, the pinned compiler versions
for the Java and Kotlin sources, the fixture-input hash, normalized
compiler observations, any compiler attribution failures reported during
capture, and tracked exact differences. Attribution failures retain the
available observations and supply capture provenance. They do not excuse
missing or differing types. A compiler that rejects its arguments before
attribution supplies no type observations. An attribution abort records
its concrete failure and retains actual rows available on the rejected
source. A crashed kotlinc worker is retired and the recorder keeps an
existing valid verdict if it has no new complete verdict from that run.
The type record hash incorporates the diagnostic verdict input hash and
header line count, so inserting metadata that shifts source positions
also invalidates the record. `vlie_gold::type_records` validates that
metadata before comparison; a malformed, missing or stale record names
the `cargo xtask verdict <path>` command. Type comparisons read the
committed compiler observations, and `UPDATE_EXPECT` does not change
type records. Schema 1 is readable only by the explicit compiler-free
migration `cargo xtask verdict --compact-types <path>`, which preserves
the decoded model and validates the fixture hash and pinned compilers
before writing. The committed snapshot is generated data; its
observations and known differences each occupy one JSON row per line. A
sorted `files` array stores every logical file name once. Single-file
rows omit the index, and multi-file rows prefix a zero-based file index.
The observation row then holds the source range, role and canonical type
text. A same-line range uses `line:column-end` and a cross-line range
uses `line:column-line:column`. Roles `e`, `d`, `t`, `s` and `x`
designate expression, inferred declaration, invocation arguments,
substituted signature and expected type. Known-difference rows hold the
same position and role, both exact type sets, the issue number and
reason. Empty capture notes and known differences are omitted.

Canonical type text retains full structural meaning. A nominal type uses
its qualified name, optional `<arguments>` with `+` and `-` for variance
and `*` for star, and `{outer}` for the enclosing type. Java primitives,
void, bottom, error and capture references use the `:` prefix, and type
parameters use `'`. Arrays append `[]` to the element type. Functions
use `f(receiver;parameters;result)` or `s(...)` for suspend, with an
empty receiver slot when absent. Other structural types use `i(...)` for
intersections, `u(...)` for unions, `a(...)` for anonymous supertypes,
`t(...)` for tuples, `x(lower,upper)` for flexible bounds, and
`c(lower,upper)` for captures, with an empty lower slot when absent.
Lists separate components by commas. Nullability suffixes `!`, `?` and
`~` denote non-null, nullable and unknown. Primitive, void, bottom and
error default to non-null, and other shapes default to unknown. Names
with punctuation outside ASCII letters, digits, dot, underscore or `$`
use backtick quotes and escaped backticks or backslashes. Invalid or
noncanonical type text, duplicate source rows, bad file indices and
invalid tracked disagreements fail decoding. Structural compiler-row and
legacy JSON decoding bounds nesting at 512 containers, and compact type
parsing similarly bounds nested types. Deep records use a larger
decoding stack, including compiler types from Java fixtures beyond the
JVM's 255 array-dimension limit. Very long expression chains are
represented by a flat observation table. Every attributed operand and
prefix result retains its exact range and type, but the file name is
written once and no expression tree or source text is repeated. The
record grows with the number of observations. The long left-associative
Java chain therefore fits within one megabyte without discarding its
compiler observations.

javac type attribution uses a separate task, with parser-only string
literal folding disabled, so the diagnostic verdict remains independent
of type extraction and the written concatenation operands retain their
source ranges. When annotation processors run, the recorder identifies
the parsed source nodes before attribution. It visits generated wrappers
to reach original descendants and records observations on those original
nodes. Call sites in the written source retain their attributed results
and signatures even when a processor generated their selected members.
Annotation member/value pairs are annotation syntax. Their
value-expression observations use the annotation member's return type as
the expected type, or its component type for a single value of an
array-valued member. The expected role includes the actual contextual
targets of a poly switch or conditional expression's results, boolean
conditions and guards, and integer array indices and dimensions. It also
includes javac's compatibility check of a throw operand against
`Throwable`.

`vlie_inference_bodies::type_records` visits the file's declared and
nested bodies, including Java field initializers, using opt-in inference
facts. Each observation has a logical source file name, one-based UTF-16
start and exclusive end, and a role (expression, inferred declaration,
inferred invocation arguments, substituted signature, or expected type).
Source maps translate local expression and binding sites into file
positions. Leading and trailing trivia are removed from Vlie's syntax
ranges using its lexed token boundaries. The Kotlin compiler recorder
trims trailing trivia from real block source ranges using its light-tree
tokens. HIR nodes with no source pointer, synthetic class initialization
bodies, and statement nodes that do not produce expressions are
excluded, as are type and package qualifiers. Kotlin singleton object
names remain value expressions. Raw FIR flattens a plus tree whose
leaves are all string templates into one concatenation. Its top-level
expression, template leaves, interpolation expressions and contextual
expected type remain observations. The intermediate plus expressions,
selected plus signatures, and intrinsic operand targets have no
corresponding compiler observations. FIR folds signs on an unsuffixed
integer literal into the outer literal, and types delegated constructor
calls on an object under construction as `Unit`. These observations
preserve the remaining written operand values and actual constructor
metadata where available. Kotlin named local classes use the `<local>.`
qualification of their local declaration path. The record includes the
converted `Unit` result of a lambda body and the natural reflective type
of an unadapted callable reference, using the corresponding inference
facts. Invocation signatures include the retained declaration formals
before call-argument projection, the selected arithmetic member's
numeric promotion signature, the selected Kotlin function value's
`invoke` signature, and `String.plus(Any?): String` when inference uses
that intrinsic. Java reference nullability is unknown because javac's
attributed trees do not encode the Kotlin distinction, and Java's null
expression is nullable bottom. In a Kotlin view, a nominal Java platform
type with unknown nullability is written as the flexible pair of its
non-null and nullable bounds. A flexible type with different
constructors or projections retains those differences. Error types,
flexible bounds, use-site projections, capture bounds, and intersections
are represented structurally, rather than read from the type printer.
Intersections and union alternatives are sorted and deduplicated.
Nominal names retain their qualification and Kotlin names are used in
Kotlin source. The same range and role may have several observations.
Duplicate observations are deduplicated; differing sets or an
observation on only one side are disagreements.

`vlie_core::inferred_types` compares the union of the observed source
sites. Each disagreement reports the position and both type sets. A
tracked difference in the sidecar needs a nonempty reason, issue number
and the exact disagreement. New or disappeared differences fail the
fixture. Changing an attributed type without changing diagnostics
therefore still fails a recorded fixture.

The explicit `cargo run -p vlie-gold --bin type_records_report` command
emits one JSONL report row per required fixture, containing the compared
and equal site counts, the exact differences, and any capture or
analysis error. With `VLIE_TYPES_UPDATE_GOLD_HEADER` set, it also copies
a renewed `//! verdict:` line into the `## Source` of each existing gold
and moves the byte offsets of a type dump with it. It refuses a gold
that differs from its fixture in anything else. Its optional
`VLIE_TYPES_MANIFEST` selects an explicit set of source fixtures for a
renewal check. `VLIE_TYPES_STRICT=1` also fails the trial for a missing,
stale, invalid or changed tracked observation, using the same snapshot
agreement check as each individual gold fixture.

`vlie_gold::compare_with_verdict`
(`tests/crates/vlie-gold/src/agreement.rs`) compares a recorded verdict
with Vlie's diagnostics, each placed in the whole fixture, without
invoking a compiler. It returns one sentence per disagreement:

- a recorded key, at either level, that `CompilerKeyMap` neither maps
  nor names as outside the comparison (`SPC-0815`);
- an accepted verdict with a Vlie `Error`, or a rejected one without,
  unless every recorded error is withheld;
- a recorded error key with no Vlie `Error` of a mapped code on its
  line, unless a requirement withholds it;
- a Vlie `Error` on a line with no recorded error, except one in a file
  when the verdict holds an `Error` of `JavacStage::Options`: javac
  stops at a rejected option before it reads a file, and Vlie still
  analyzes the files (`SPC-1833`). The fixture's source diagnostics
  still have independent expectations and gold output.

`GoldWriter::withholding_requirement`
(`tests/crates/vlie-gold/src/withheld.rs`) decides from the analyzed
fixture whether a requirement withholds a recorded error, and names it:

| Requirement            | Withheld                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `REQ-2723`             | a reachability, completion or liveness error in a body that holds an `Expr::Missing`                                                                                                                                                                                                                                                                                                                                                                                                    |
| `REQ-5352`             | an error of a stage after the parser at a construct with a recovery node, a missing qualified name reported by the parser, or an unresolved name as a direct part; inside a reported recovery node; at the body of a declaration reported whole, or at a `switch` with a reported label; an argument-list check after a reported missing creation type; and, where a `module-info.java` with an Error declares no module, such an error on that file's first line or without a position |
| `REQ-4815`             | a generic modifier error on a record component's name when the component's own modifier error is already reported                                                                                                                                                                                                                                                                                                                                                                       |
| `REQ-4187`             | javac's record-feature error on a field or local variable typed with a declared class named `record`, before records are available, where the future-restricted-name warning is reported; its component-list errors at a variable header already reported for the restricted type name `record`                                                                                                                                                                                         |
| `REQ-4076`             | an illegal character where `J00033` is reported                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `REQ-1112`             | an error of a module-dependent check that compares a file with a build module and one without: for a duplicate type, the files that declare it; otherwise any two files of the fixture                                                                                                                                                                                                                                                                                                  |
| `REQ-1113`             | an unresolved name in a fixture with `workspace-classpath: incomplete`                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `REQ-4759`, `REQ-6846` | an error of inherited methods at a class with an unresolved supertype                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `REQ-5053`             | a missing case of a `switch` whose selector has a sealed type with an unresolved type in its `permits` clause or in that of a type below it                                                                                                                                                                                                                                                                                                                                             |
| `REQ-5105`             | an exception never thrown, at a `catch` clause of a `try` whose block has an unresolved call                                                                                                                                                                                                                                                                                                                                                                                            |
| `REQ-9650`             | an unresolved documentation reference in a file with an unresolved import or supertype                                                                                                                                                                                                                                                                                                                                                                                                  |

The rules read the syntax tree, the lowered body and the reported
diagnostics, never a fixture's name. Each withheld error is listed as
`<key>@<line>:<column> <requirement>` under
`## Withheld from the javac verdict` in the gold file, so a change that
withholds another one shows in the gold's diff. A requirement withholds
an error without a position, or one in a Java file that Vlie analyzes.
An error recorded in another file, such as one under `sourcepath/`, is
never withheld.

A diagnostic lies on the line its range starts on and on the line of the
position it records as javac's. It answers the recorded errors of one of
them: its javac line when javac reports a key of its code there, and its
start line otherwise. Line 0 holds what belongs to no file. Each
recorded diagnostic is checked on its own, against the codes its own
key, fragment, and symbol kind map to.

The diagnostics harness runs this comparison for every fixture eligible
for a javac verdict, over the diagnostics of all its files and of its
compilation, after the freshness check passes. A disagreement fails the
fixture's trial, and the failure names the `cargo xtask verdict` command
that captures the verdict again.

### Multi-file fixtures, classpaths, and encodings

A file's marker name is its logical workspace path
(`GoldWriter::logical_path`), which is `src/<fixture>` when it has no
marker; the lexer, CST and parse stages read it through
`vlie_parse_queries::parse_java_at`, so a file named `module-info.java`,
by marker alone, is parsed as a module descriptor even in a single-file
fixture, where the section label is left out.
`vlie_fixtures::split_multi_file_fixture` splits a fixture on
`// ===== file: <name> =====` markers (`TestDb::load_fixture` delegates
to the same splitter). An optional `// MODULE: <id>` or
`// MODULE: <id> -> <dep>, ...` line immediately following a file marker
records build-module identity and dependency edges in
`ModuleAssignments`. For Kotlin fixtures, multi-module fixtures with an
explicit `-d` in `options:` or `module-options:`, and fixtures with
`test-modules:` or `no-stdlib-modules:`, the harness creates one
compilation per build module, preserving dependency, `friend:`, and
`refines:` edges, giving modules listed in `no-stdlib-modules:` an empty
archive list, and recording each module's effective `class_output_dir`.
A dependency prefixed with `friend:` grants internal access and
`refines:` adds a source-set refinement edge. The language of each
embedded file comes from its extension (`.java` or `.kt`, defaulting to
the fixture language). Every fixture loads into a fresh `TestDb`
(`REQ-9437`), with earlier source files registered as workspace context
and the last compiled source file designated as primary (`REQ-3607`,
`REQ-7914`). A fixture that embeds two files of one name, or whose files
of one build module state different dependencies, fails, because the
verdict command and the harness would compile it differently. A
dependency on a build module that no file of the fixture belongs to
fails too, because its edge would be lost without a word.

`GoldWriter::try_new` and `cargo xtask verdict` interpret embedded paths
consistently:

| Path prefix / pattern             | Handling in `GoldWriter` and `cargo xtask verdict`                                                                                                                                                                                                                                                                                  |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `<dir>/.../module-info.java`      | Enables multi-module mode (`--module-source-path` / `ModulePlacement::SourcePath`) unless `//! module-source-path: none` is set (`REQ-6783`).                                                                                                                                                                                       |
| `modulepath/<jar>/...`            | Compiled in `requires` dependency order (`vlie_core::module_path_jars`) into `<jar>.jar` files under the temp dir, cached by their content and the JDK that builds them, and placed on module path (`REQ-6784`, `REQ-9990`).                                                                                                        |
| `classpath/<jar>/...`             | Compiled into cached `<jar>.jar` files and placed on the unnamed-module classpath only. A `.class` or `.kotlin_module` entry holds its hex-encoded bytes, and `META-INF/MANIFEST.MF` is the JAR manifest. A multi-release JAR is read at `release:`, or without it at the release of the javac its verdict records (27 by default). |
| `classpath/<name>.jar`            | A JAR spelled as hex-encoded bytes, written unchanged and placed on the unnamed-module classpath. It holds what compiling sources can't produce, such as an entry whose data can't be decompressed. Content that isn't hexadecimal pairs fails the fixture.                                                                         |
| `classfiles/<path>.class`         | Hex-encoded raw `.class` bytes materialized into a content-hashed directory on the classpath. A directory an earlier run left is checked file by file and each missing or differing class file is written again. Content that isn't hexadecimal pairs fails the fixture.                                                            |
| `classfiles/<path>.kotlin_module` | Hex-encoded bytes of a Kotlin module file in the same directory, through which kotlinc finds a library's top-level declarations.                                                                                                                                                                                                    |
| `patchmodule/<module>/...`        | Passed via `--patch-module <module>=patchmodule/<module>` and recorded as `ModulePlacement::Patch`.                                                                                                                                                                                                                                 |
| `sourcepath/...`                  | Passed via `-sourcepath` in `verdict` and recorded in `SourcePaths` after compiled files in `GoldWriter`; never analyzed as primary (`REQ-9989`). A module whose `module-options:` name `-sourcepath sourcepath/<dir>` reads that directory in its place.                                                                           |
| Other non-source files            | Loaded as `ExtensionConfigFiles` (with config-import links) in `GoldWriter` and written beside sources in `verdict` (for example `lombok.config`).                                                                                                                                                                                  |

- **JDK and Kotlin stdlib:** `GoldWriter` automatically wires the
  reference JDK (`lib/ct.sym` release view for pure-Java `--release`
  fixtures; runtime image otherwise) and `kotlin-stdlib.jar`
  (`vlie_stubs::detect_kotlin_stdlib`, honoring `$KOTLIN_STDLIB`) onto
  `ClasspathInput` (`REQ-7908`, `REQ-9417`). A fixture with a javac
  verdict selects that JDK by the recorded compiler version, from
  `VLIE_TEST_JDK_<major>`, the installed JDK or local cache, and
  compiles its fixture archives with that same JDK. A missing pinned
  compiler is reported as a fixture error. Fixtures must not declare JDK
  or Kotlin stdlib types.
- **Byte-exact and non-UTF-8 fixtures:** Fixtures whose raw bytes matter
  (bare CR, undecodable sequences) are marked `binary` in
  `.gitattributes` alongside their `.gold` sidecars (`REQ-8940`).
  `decode_fixture` decodes bytes using the last `-encoding` in
  `//! options:` via `vlie_vfs::SourceEncoding` and attaches undecodable
  byte ranges via `GoldWriter::set_undecodable`. Any fixture containing
  non-UTF-8 or undecodable bytes must be a single unmarked file with no
  `// ===== after edit` section (because markers and edits are text and
  undecodable offsets index the whole fixture); `cargo xtask verdict`
  writes and compiles raw body bytes directly, and `fixture_source_hash`
  hashes raw bytes so differing invalid bytes produce distinct hashes.
  Because `tools/javac-verdict/JavacVerdict.java` creates its file
  manager outside the compilation context, decoding logs
  `illegal.char.for.encoding` to the file manager's own `Log` rather
  than the scanner's `Log`, so recorded verdicts for invalid bytes in
  code contain both `illegal.char.for.encoding` and `illegal.char` at
  that position (matching Maven/Gradle in-process builds), whereas Vlie
  follows the `javac` CLI launcher and suppresses `J00001` (`REQ-4076`).

### Incremental edit verification

Every diagnostics fixture generates a second trial named `edit::<path>`
(`REQ-9444`). `check_edits` analyzes the fixture in a warm `TestDb`,
applies a sequence of edits, verifies that `all_diagnostics` across
every embedded file matches a fresh `TestDb` holding the post-edit text,
and verifies that reverting each edit restores the original diagnostics.

The edit sequence covers:

1. Every explicit edit stated at the end of the fixture via
   `// ===== after edit =====` (primary file) or
   `// ===== after edit: <name> =====` (named embedded file), whose
   before-and-after diagnostics are also rendered in the fixture's
   `.gold` file (`REQ-9445`). A marker with any other text fails the
   fixture.
2. Inserting a leading newline at the top of the primary file.
3. In multi-file fixtures, inserting a leading newline at the top of the
   first file.

### Coverage, counterpart, and reader-invariant suites

- **Condition coverage
  (`tests/crates/vlie-testsuite/tests/it/coverage.rs`):** Parses
  `### Conditions` tables in `project/specs/SPC-1*.md` and matches them
  against fixture annotation conditions and `//! tests:` headers. Fails
  CI naming each listed condition with no targeting fixture and each
  fixture naming a condition missing from its code's list (`REQ-9411`,
  `REQ-9412`, `REQ-9415`, `REQ-9433`–`REQ-9436`, `REQ-9440`). A typed
  table has columns `Code`, `Condition`, `Kind`, and
  `What the fixture shows`. The kinds are `fires`, `near-miss`,
  `unknown`, `gate`, `binary`, `recovery`, `configured`, and
  `suppressed`. Every diagnostic owes the first five kinds. A compiler
  counterpart with a default error level owes `recovery`; compiler
  warnings and advisories owe `configured` and `suppressed`. The
  descriptor supplies the counterpart and base level. A dash in the
  Condition cell records an inapplicable kind and requires a reason. The
  dash may be a code span (`-`), or an unquoted dash widened by Markdown
  table formatting. Other code spans are literal condition names. The
  runner reports missing kinds, unknown kinds, and missing reasons by
  code. Named `near-miss`, `unknown`, and `configured` conditions
  require an explicit `//! tests:` header in a fixture. Tables without
  the Kind column retain condition-target coverage (REQ-3435), and a
  dash in their Condition cell lists no condition. A row without a
  quoted code, or without a quoted condition in such a table, fails the
  check. No fixed fixture count per code applies.
- **Crate testing inventory
  (`tests/crates/vlie-testsuite/tests/it/crate_testing_docs.rs`):**
  Parses the `# Testing` table
  (`| Invariant | Category (REQ-9420) | Requirement | Test |`) in the
  root module doc (`src/lib.rs`, or `src/main.rs` for a binary-only
  crate) of every workspace crate under `crates/` and the root `vlie`
  package. Fails CI, naming the crate and the row, when a test cell
  names no existing test function (`module::tests::name` or
  `tests/it/file.rs::name`, found as a `fn` after a `#[test]` or
  `#[tokio::test]` attribute, including intervening multiline
  attributes, with the module path resolved through `a/b.rs`,
  `a/b/mod.rs` and inline `mod` blocks) or a gold directory below
  `tests/layers/`, `tests/diagnostics/`, `tests/pipeline/` or
  `tests/projects/`, when a table is malformed or has no rows, and when
  a crate in the test's `REQUIRED` list has no section (`REQ-9464`). The
  parser has tests of its own.
- **Javac counterpart and position alignment
  (`tests/crates/vlie-testsuite/tests/it/counterparts.rs`):** Verifies
  against committed Java verdicts that every targeted Java code's
  descriptor names the javac key javac reports on that line, reports on
  the same line (using a matching gold row's explicit `reported`
  position when available), contains javac's reported position inside
  its range or records it explicitly, and matches the theme
  specification's `javac ref:` entries. A `workspace-classpath: no-jdk`
  fixture hides the JDK from Vlie alone, so a position that another
  diagnostic holds is not compared with an unresolved name. Candidate
  keys are narrowed using the compiler's recorded fragments.
- **Requirement coverage
  (`tests/crates/vlie-testsuite/tests/it/requirements.rs`):** Verifies
  every emitted Java error code is named by a requirement in force.
- **Work-count regression
  (`tests/crates/vlie-testsuite/tests/counts.rs`):** Pins per-phase work
  counts and per-code check executions on `tests/counting/` against
  `counts.txt`.
- **Property tests on CI (`REQ-9441`):**
- Java and Kotlin lexer lossless property tests
  (`prop_lossless_with_error_any_ascii` in
  `tests/crates/vlie-parser-tests/tests/it/java_lexer_error_recovery_diagnostics.rs`
  and `prop_kt_lossless_with_error_any_ascii` in
  `tests/crates/vlie-parser-tests/tests/it/kotlin_lexer_errors.rs`).
- Java and Kotlin parser lossless/no-panic property tests over arbitrary
  ASCII and token soup
  (`tests/crates/vlie-parser-tests/tests/it/parser_properties.rs`).
- Class-file reader panic-freedom property tests over arbitrary and
  mutated bytes
  (`tests/crates/vlie-binary-library-tests/tests/it/class_reader_properties.rs`).
- Seeded property tests that damaged input is read or refused without a
  panic: Kotlin library metadata and archives
  (`tests/crates/vlie-binary-library-tests/tests/it/kotlin_reader_properties.rs`),
  runtime images
  (`tests/crates/vlie-binary-library-tests/tests/it/jimage.rs`), the
  configuration, EditorConfig files and the project model
  (`tests/crates/vlie-project-tests/tests/it/readers.rs`), baselines
  (`crates/workspace/vlie-workspace/src/baseline.rs`), WebAssembly
  components (`crates/ext/vlie-extension-wasm/src/tests.rs`), daemon
  messages (`crates/base/vlie-ipc/src/wire.rs`), MCP lines
  (`tests/crates/vlie-mcp-tests/tests/it/conformance.rs`), and source
  encodings (`crates/workspace/vlie-vfs/src/encoding.rs`).
- Exhaustive single-character edit incremental-reparse equivalence tests
  on fixed Java and Kotlin files in `Full` and `Diet` modes
  (`crates/syntax/vlie-syntax/src/parser/reparse.rs`).
- Java and Kotlin incremental-reparse property tests in `Full` and
  `Diet` modes: one generated edit of a source seeded from the CST gold
  fixtures under `tests/layers/cst/`, at times mixed with token soup,
  must decline or equal a full parse in green tree and errors, and a
  fixed sample of the edits must reparse incrementally
  (`tests/crates/vlie-parser-tests/tests/it/parser_properties.rs`).
- Standalone `TokenCache` arbitrary Unicode character-boundary edit
  equivalence property tests
  (`prop_arbitrary_unicode_edits_match_fresh_lex` and
  `prop_checkpoint_spanning_unicode_edits_match_fresh_lex` in
  `crates/syntax/vlie-lexing/src/token_cache/tests.rs`) comparing
  tokens, offsets, and lexer diagnostics against a fresh lex for Java
  and Kotlin.
- **Fuzz targets (`fuzz/`, `REQ-9442`):** Standalone workspace crate
  `vlie-fuzz` with `libfuzzer-sys` targets for `java_parser`,
  `kotlin_parser`, `class_reader`, `kotlin_library` (module files,
  built-ins resources, klib fragments, and multiplatform structure
  documents), `archive_reader`, `starlark_source`, `project_files`
  (`.vlie.toml`, `.editorconfig`, and `.vlie/project.json`),
  `full_pipeline` (`REQ-9892`), and `extension_manifest`. Every target
  but `extension_manifest` reads its input on a thread with the stack
  that analysis has. The parser targets parse each input in `Full` and
  `Diet` mode, as a compilation unit and a module declaration or as a
  Kotlin file and a script. `full_pipeline` reads its input as a Java
  file, a Kotlin file, a script, or a module declaration. A developer
  can run each with `cargo fuzz run <target>` on a nightly toolchain.
- **Nightly fuzzing (`.github/workflows/fuzz.yml`, `REQ-8935`):**
  `nightly.yml` calls the workflow when `main` has new commits, and it
  can be started by hand. It never runs on a pull request or in the
  merge queue. One matrix job per target runs `cargo fuzz run` on the
  pinned nightly toolchain with `-max_total_time=3600` and
  `-timeout=60`, after building the target. libFuzzer's resident-memory
  limit counts the whole process, with the sanitizer and the loaded
  corpus: it is 4,096 MB for `full_pipeline` and 2,048 MB for the other
  targets. A single allocation is limited to 2,048 MB for every target.
  Fuzzing and corpus minimization run under the same limits. For every
  job, `mise run ci:fuzz-seeds` also collects seed inputs from the
  checkout: the Java or Kotlin files and scripts under
  `tests/diagnostics/` for the parsers, all of them with the selector
  byte for `full_pipeline`, the `vlie-library-index` test archives for
  `archive_reader`, their classes for `class_reader` and their Kotlin
  metadata for `kotlin_library`, the bundled plugins for
  `starlark_source`, `fuzz/seeds/project_files/`, and
  `fuzz/seeds/extension_manifest/`. A target without a seed fails its
  job. The target starts from the checked-in seeds and from the corpus
  of the nights before. After the run, `mise run ci:fuzz-cmin` minimizes
  the corpus with `cargo fuzz cmin`, also when the run found a failure,
  and a run on `main` saves the result in a cache. `ci retire-caches`
  keeps the newest corpus of each target. A failed minimization fails
  the job and saves nothing, so the next night starts from the corpus
  before. A crash, hang, or out-of-memory input fails the job and is
  uploaded as the `fuzz-crash-<target>` artifact.
  `tests/crates/vlie-xtask-tests/tests/it/fuzz_workflow.rs` requires a
  matrix job and seed inputs for every target in `fuzz/Cargo.toml`, runs
  the seed and minimization commands with a stub `cargo fuzz`, checks
  the time limits and the artifact uploads, requires that `mise.toml`
  alone pins the toolchain, and checks that no workflow but `fuzz.yml`
  and `nightly.yml` fuzzes. A change to a workflow or to
  `fuzz/Cargo.toml` selects the `vlie-xtask` tests in
  `cargo xtask verify`.
- **Extension manifest fuzzing (`SPC-0330`):** The `extension_manifest`
  target calls `Manifest::parse` with arbitrary UTF-8 and checks that a
  typed refusal renders a nonempty message. It also checks that adding
  an unknown top-level key to a valid manifest produces a TOML refusal.
  It runs in the nightly hour alone, with the bundled Lombok manifest as
  a seed. Mutated inputs go in a separate writable corpus.

## Failure paths

Invalid CLI arguments, unreadable configuration files, missing
toolchains, or unavailable external tools return structured non-zero
exit statuses and actionable error messages rather than panicking.
Partial workspace or per-file failures isolate the failing unit and
report diagnostics cleanly.
