---
artifact: requirements
topic: corpus
revised: 2026-12-31
---

# Corpus requirements

## REQ-0312

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Every check-corpus baseline's `known_false_positives` list MUST stay
empty.

## REQ-3700

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/it/corpus_check.rs,
  crates/tools/vlie-source-conformance-corpus/src/corpus/check_common.rs,
  crates/tools/vlie-source-conformance-corpus/src/corpus/check/unit.rs,
  crates/tools/vlie-source-conformance-corpus/src/corpus/check/mod.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

`corpus check` MUST fail when any unit panics, cannot be read, fails
round-trip, violates a structural invariant, panics in HIR lowering,
produces an unexpected HIR `Missing`, or holds an `ERROR` node in a unit
with no lexer or parser error and no blanket allowlist entry. The check
MUST scan the requested file or directory and fail on directory
traversal errors.

## REQ-3701

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/tools/vlie-source-conformance-corpus/src/corpus/check/mod.rs,
  crates/tools/vlie-source-conformance-corpus/src/corpus/check/unit.rs,
  crates/tools/vlie-source-conformance-corpus/src/corpus/check/report.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

Lexer, parser, and syntax-analysis diagnostics found by `corpus check`
MUST NOT fail the command; they are counted and reported. The one
exception is a lexer or parser error on a Java file that `javac` accepts
in parse-only mode and that the allowlist does not list, which fails the
command (`REQ-8078`).

## REQ-3702

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-source-conformance-corpus/src/corpus/check/unit.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

Every corpus check MUST choose its language from `SourceUnit.language`,
never from `CorpusProject.language`, which is reporting metadata only.

## REQ-3708

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/tools/vlie-source-conformance-corpus/src/corpus/check/report.rs,
  tests/crates/vlie-corpus-tests/tests/it/cli.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

The corpus xtask MUST reject, at startup, an allowlist entry whose
`reason` is missing or empty. Both exact and prefix matches MUST use
forward-slash paths rooted at `java/` or `kotlin/` with no empty, `.` or
`..` components. Only prefixes may end with `/`.

## REQ-3709

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-source-conformance-corpus/src/corpus/check/report.rs]

When several allowlist entries match one path, an exact-path entry MUST
take precedence over a prefix entry regardless of definition order, and
among entries of the same form the first defined wins.

## REQ-3710

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-source-conformance-corpus/src/corpus/check/mod.rs,
  crates/tools/vlie-source-conformance-corpus/src/corpus/check/report.rs]

When an allowlist entry's `match` path does not exist in the corpus, the
corpus xtask MUST print a warning naming it.

## REQ-3712

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

The repository MUST NOT contain upstream corpus source files, which are
GPL or EPL licensed; reports carry diagnostic metadata and byte
positions, not copied source.

## REQ-3713

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

After allowlisting every confirmed intentionally invalid file,
`corpus check` SHOULD report zero unexpected diagnostic files.

## REQ-3718

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/tools/vlie-source-conformance-corpus/src/corpus/check/report.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

Every intentional corpus diagnostic suppression, in both languages, MUST
be recorded in the one file `tests/corpus-allowlist.json`.

## REQ-3750

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_completeness.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/resolution_input_tests.rs]

When `vlie sync` fails for a corpus project, `check-corpus` MUST report
the failure and still check the project with the classpath available.
When the build declares an Android SDK that is unavailable, the corpus
check MUST use the affected compilation's incomplete classpath and
retain unresolved-name diagnostics on complete sibling compilations.

## REQ-3751

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/sync.rs,
  tests/crates/vlie-corpus-tests/tests/it/project_catalog.rs]

`check-corpus` MUST NOT download or sync two projects at the same time,
because both mutate shared caches; only the checks run concurrently. A
project whose build files changed since its model was written MUST be
synced again in that same serial step, and each concurrent check MUST
answer from the model the step left without starting a sync of its own.

When a catalog entry declares a build property, all syncs of that
project MUST pass it to the designated build tool. Each property MUST
have a reason, and a change to the catalog properties MUST invalidate
the previous model.

## REQ-3753

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/baseline.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

Every `excluded_paths` baseline entry MUST carry a non-blank `reason`,
which the baseline loader enforces, and `check-corpus` prints each
prefix's drop count on every run.

## REQ-3754

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/baseline.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs]

When an `excluded_paths` prefix matches nothing on a run, `check-corpus`
MUST report it as stale, and when a baseline entry matches no error of a
run in the baseline's environment, it MUST report the entry as fixed.
Neither fails the run.

## REQ-3755

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

An `excluded_paths` prefix MUST match whole path segments only, so
`src/test` never captures `src/testing`.

## REQ-3756

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A baseline MUST exclude a directory only when the upstream project's own
build excludes it; a diagnostic reported in real source because of a
mismodeled directory stays counted.

## REQ-3757

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Baseline `file` paths and `prefix` values MUST be relative to the
project's cache directory, so a baseline is portable across machines
with different cache locations.

## REQ-3758

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/baseline.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs]

When a project reports an error that its baseline's `entries` don't name
by file, line and code, `check-corpus` MUST treat the run as a
regression, whatever the number of errors. An error whose code no entry
holds is one of these.

## REQ-3759

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A corpus project on which `vlie check` panics MUST stay out of the
active project list until the panic is fixed, because it cannot hold a
stable baseline.

## REQ-3761

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: judgement
- verifier: person

A `check-corpus` comparison MUST use runs from the same machine, and
treat a baseline recorded elsewhere or with no recorded identity as
stale, because a machine's network egress and installed JDKs change the
classpath it measures. When a baseline is stale, the check MUST name the
known recorded and current environment stamps (and any missing identity
side) before reporting errors. Staleness MUST NOT excuse an error the
baseline does not name.

## REQ-3763

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/download.rs]

`check-corpus` MUST download and check each corpus project's whole
repository, not a subdirectory of it.

## REQ-3767

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [SPC-0815]
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_generic_function_type.java,
  tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_compact_over_raw_diagnostics.java]

Each javac run of `cargo xtask oracle --project` and `--javac-examples`
MUST pass the `-Xdiags:` form, `compact` or `verbose`, that javac gives
its method resolution errors in under the compilation's own arguments,
the build's recorded compiler arguments or the example's options, read
by the rule `vlie_salsa::JavacOptions::compact_method_diags` reads,
because javac 25's `Resolve` turns the compact form off under
`-XDrawDiagnostics`, which the project run passes to print parseable
keys and a Maven or Gradle build never passes, so a run without it
compared javac's verbose form with the compact form Vlie reads from the
build, `cant.apply.symbol` at the call against `J11003` at the argument.

## REQ-3769

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [SPC-0815]
- tests: [crates/tools/vlie-oracle/src/oracle/project.rs]

The javac run of `cargo xtask oracle --project` at javac's default lints
MUST pass the build's own `-Xlint` options from the compilation's
recorded arguments, which its run at `-Xlint:all` leaves out, because
Vlie reads the same options to decide which warnings it reports, so a
default run without them compares javac's defaults with the build's lint
set, and a build's `-Xlint:-<category>` after `-Xlint:all` would turn
off a category Vlie's all-lints configuration keeps on.

## REQ-3771

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [SPC-0815]
- tests:
  [tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_field_initializer.java,
  tests/diagnostics/java/24-initialization-and-construction/PossibleThisEscape_first_in_source.java]

The project comparison of `cargo xtask oracle --project` MUST count a
javac diagnostic as paired with a Vlie diagnostic when one of the Vlie
diagnostic's related locations spans javac's line, its code claims
javac's key, and javac reports another key the code claims on the Vlie
diagnostic's own line, judged by line as the comparison pairs every
other diagnostic, because javac counts a tab as up to eight columns, and
because javac reports each call a `possible.this.escape` warning follows
as a `possible.this.escape.location` diagnostic of its own, where Vlie
gives one `J24011` with a related location per call, so those lines read
as javac's alone.

## REQ-7918

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/it/compare_contract.rs,
  tests/crates/vlie-corpus-tests/tests/it/cli.rs]

`corpus compare` MUST read two `corpus-report.json` files, print the net
mismatch delta, and fail when any unit fails in the candidate report
that did not fail in the baseline, when a file or unit of the baseline
is missing from the candidate, or when the mismatch count shows no net
reduction (two reports without any mismatch pass). A file that is not a
corpus report MUST be rejected.

## REQ-7020

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

When a change alters how `cargo xtask check-corpus` runs but not what it
analyzes, the harness MUST produce identical per-project counted
diagnostics, added entries, fixed entries and exit code before and after
the change.

## REQ-7022

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

The product of concurrent harness projects and engine worker threads per
project MUST NOT exceed the machine's core count.

## REQ-7024

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

When projects run concurrently, the harness MUST emit each project's
report whole and in project order, so that two runs of the same commit
with identical inputs and history produce byte-identical stdout.

## REQ-7025

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

While projects run concurrently, the harness MUST show a live progress
line on stderr giving projects done, projects in flight and elapsed
time.

## REQ-7026

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

When any project crashes, the harness MUST exit with code 2, and when no
project crashes but any project regresses, it exits with code 1,
whichever worker ran the project.

## REQ-7028

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/frontend/vlie-declaration-index/src/decl_queries.rs,
  crates/workspace/vlie-sync-gradle/src/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  crates/workspace/vlie-sync-maven/src/generated.rs,
  crates/workspace/vlie-sync-maven/src/processor_availability_tests.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/generator.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model_completeness.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/generated.rs,
  crates/workspace/vlie-sync-maven/src/recovery_tests.rs]

The source set a corpus project is checked against MUST include the
generated-source roots its build declares, such as
`target/generated-sources/annotations`. A Maven compilation whose
declared generator output is unavailable after a skipped or interrupted
source generation or annotation processor compilation phase MUST be
marked incomplete independently of its resolved classpath. When the
build compiles a generated root in both main and test, each compilation
MUST see its own source declaration once, including when test also reads
main's output. A reader MUST see the nearest visible declaring view of
the same physical source along its compilation and module edges,
including Kotlin source-set refinement.

## REQ-7029

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/workspace/vlie-workspace/src/bootstrap/dedup/tests.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/dedup.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/generated.rs,
  crates/app/vlied-format/src/organize.rs,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs]

A source file whose content is identical to a file already analyzed in
the same project from another source root SHOULD be analyzed once.

## REQ-7030

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/report/tests.rs,
  tests/crates/vlie-corpus-tests/tests/it/project_report_contract.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

The harness report MUST state for each project whether it was checked
with a synced project model, so that a result on an unsynced project
does not read the same as one on a synced project.

## REQ-7031

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/cache.rs]

When the `vlie` binary content, project tree, effective config,
allowlist, measurement environment and harness-version salt all match an
earlier run, the harness SHOULD report that project's result from cache.
A machine with no environment identity MUST NOT reuse a cached result.

## REQ-7033

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/cache.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/report/tests.rs,
  tests/crates/vlie-corpus-tests/tests/it/project_report_contract.rs,
  tests/crates/vlie-tests/tests/it/check_limit.rs]

Each harness run MUST write one JSON artifact giving, per project, wall
time split into download, sync and check, peak RSS, diagnostic counts by
severity, sync status and cache hit or miss.

## REQ-7035

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

The harness report MUST give, for each project, the raw error count, the
number of distinct `(file, code)` pairs and the number of distinct
codes. The run artifact MUST preserve each added error's diagnostic
message and start column when supplied by the CLI. The comparison and
baseline identity remain `(file, line, code)`, including multiplicity.

## REQ-7036

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs]

The harness report MUST name, for each project, the files carrying the
most diagnostics.

## REQ-7037

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/artifact.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/report/tests.rs,
  tests/crates/vlie-corpus-tests/tests/it/project_report_contract.rs]

The harness MUST report the implemented diagnostic codes, the codes
observed at least once across the corpus, and the implemented codes
never observed.

## REQ-7038

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

The harness MUST report, for each project, the share of files with at
least one syntax error and the unresolved references per thousand lines.

## REQ-7039

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The per-run artifact SHOULD carry the engine's own `CheckTimings` split
and each project's lines per second and files per second.

## REQ-7040

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

The harness's default human output MUST lead with the difference against
the most recent earlier run recorded in a run history keyed by commit
SHA.

## REQ-7041

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs]

When run with `--verify-determinism`, the harness MUST check each
project twice and report any difference between the two results.

## REQ-7042

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs]

When a project's `vlie check` crashes, the harness MUST record the panic
message and backtrace for that project in the run artifact.

## REQ-7043

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

The harness report SHOULD list regressions first, then added entries
with their files, per-code deltas, fixed entries, health signals and
timings, collapsing each unchanged project to one line.

## REQ-7044

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

When given `--language`, the harness MUST check only the corpus projects
tagged with that language.

## REQ-7045

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

The harness SHOULD start projects in descending order of their last
recorded duration.

## REQ-7046

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

The harness's default number of concurrent projects MUST be derived from
measured per-project peak memory as well as from the core count.

## REQ-7047

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs,
  crates/tools/vlie-source-conformance-corpus/src/main.rs,
  tests/crates/vlie-corpus-tests/tests/it/cli.rs]

When run detached, the harness MUST deliver on completion the exit code,
the report and the difference against the most recent earlier run's
report.

## REQ-7049

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

`check-corpus` MUST give each `vlie check` subprocess the machine's core
count divided by the number of projects it checks at once, and at least
one worker, so a project checked alone gets every core. A run of
elasticsearch alone with one worker didn't finish in 38 minutes; with
sixteen it finishes in 314 seconds.

## REQ-7051

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/mod.rs]

`check-corpus --prepare` MUST download each selected project at its
recorded commit, run `vlie sync` on it, one project at a time, and fail
naming every project that has no project model afterwards, without
building or running `vlie check`.

## REQ-7053

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests: [crates/tools/vlie-source-conformance-corpus/src/corpus/toolchains.rs]

`cargo xtask corpus toolchains` MUST install, through mise, each JDK
version a corpus project's build asks for, and add to
`~/.m2/toolchains.xml` an entry for each such version that no existing
entry provides with a JDK home that exists, keeping every byte of an
existing file and a copy of it beside the file.

## REQ-7055

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/artifact.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs]

The run history `check-corpus` reads its delta report, scheduling and
concurrency from MUST hold each project's last measurement, whichever
run took it, so a run that checks some projects compares each with that
project's own previous run and leaves the others' measurements in place.

## REQ-7057

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/sync.rs]

`check-corpus` MUST sync a project again when its model names an archive
or class directory outside the project that doesn't exist; a class
directory inside the project is a module's output, which exists once
that module is built. The build tools' caches are pruned independently
of the corpus, and on one machine the stored models named 617 deleted
archives of elasticsearch's 797, so every comparison on them measured a
classpath with holes.

## REQ-7063

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests:
  [crates/workspace/vlie-workspace/src/bootstrap/platform/selection_tests.rs,
  crates/tools/vlie-oracle/src/oracle/project.rs]

When a compilation's model names a toolchain Java Development Kit (JDK)
of another feature version than the reference javac's,
`cargo xtask oracle --project` MUST compile it with the reference javac
and `--system` naming that JDK where it compiles without `--release` at
a target of 9 or later, and with that JDK's own javac where the
reference javac refuses the compilation outright, which it does for
preview features at an older release, listing each such run in the
report with the platform or javac it used.

javac 25 refuses `--enable-preview` at release 21 with
`compiler.err.preview.not.latest` and writes no classes, so 20 of
elasticsearch's compilations and every compilation reading them failed,
and it rejects `--system` below target 9 with
`option.not.allowed.with.target`.

## REQ-7064

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests: [crates/tools/vlie-oracle/src/oracle/project.rs]

`cargo xtask oracle --project` MUST put on a run's class path the class
directories its model names for compilers other than javac, the run's
own compilation's and those of each compilation it reads, after the
classes the comparison's own javac runs wrote for them.

A Java file that calls a Kotlin or AspectJ class compiles in the build
because the build's javac reads kotlinc's or ajc's output, and the
comparison's javac reads only its own.

## REQ-7065

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests: [crates/tools/vlie-oracle/src/oracle/project.rs]

Where a compilation's model records its classpath order,
`cargo xtask oracle --project` MUST give javac that classpath in that
order, each compilation entry as the classes the comparison wrote for it
followed by its other compilers' class directories.

javac reads the first copy of a class on the class path, and the
comparison put every archive before every module's classes, so guava's
tests read an older bundled `PublicSuffixPatterns` the build never
reads.

## REQ-7066

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests: [tests/diagnostics/java/33-compilation/WarningsWithWerror.java,
  tests/diagnostics/java/33-compilation/WarningsWithWerror_default_warning.java,
  tests/diagnostics/java/33-compilation/WarningsWithWerror_no_warning_negative.java]

`cargo xtask oracle --project` MUST count each diagnostic javac prints
with no file in a run that compiled as a line of the run's build module
at line 0, count `compiler.err.warnings.and.werror` there when the
module's compiler arguments pass `-Werror` and the run ended with a
warning and no error, and pair those lines with the compilation-level
diagnostics `vlie check` prints against that module's build descriptor.

The comparison leaves `-Werror` out, because a run with it stops before
writing the classes later runs read, so javac never printed
`warnings.and.werror` and Vlie's `J33002` showed as a line Vlie alone
reports; javac's `JavaCompiler.errorCount` adds that error exactly when
the run has a warning and no error.

## REQ-7067

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests: [crates/tools/vlie-oracle/src/oracle/project.rs,
  crates/workspace/vlie-project-model/src/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-project-tests/tests/it/nested_builds.rs,
  crates/workspace/vlie-sync-core/src/nested/merge_tests.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_merge.rs,
  crates/workspace/vlie-sync-core/src/nested.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/nested_discovery.rs]

When the sync of a nested build fails, the model `vlie sync` writes MUST
record the build's path and the start of its build tool's error, which
`cargo xtask oracle --project` prints and reports as a build that failed
upstream.

A nested build such as Spoon's `spoon-dataflow` has its own wrapper and
can fail independently of the outer build. Recording that failure
explains why its files use the outer model during measurement.

## REQ-7069

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/tools/vlie-oracle/src/oracle/project.rs]

`cargo xtask oracle --project` MUST compile a compilation whose recorded
javac arguments give a processor path holding an archive that declares
Lombok's processor
`lombok.launch.AnnotationProcessorHider$AnnotationProcessor` with
`-proc:full`, that processor path, and `-processor` naming the
processors that archive declares, and report those runs and the lines
`vlie check` alone reports in their files that reference `lombok.`
separately as known.

Lombok rewrites the ASTs that javac judges by adding the builders and
accessors that the sources call, so compiling with `-proc:none` reports
each call as `cant.resolve` (for example, micronaut-core's `test-suite`
produced 7 setup errors its build never reports). When no Lombok
extension is active, Vlie does not read the annotation processor's
rewritten output, so lines that `vlie check` alone reports in a
Lombok-using file are classified as known differences rather than false
positives of the analysis.

## REQ-7071

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7066]
- tests: [tests/diagnostics/java/33-compilation/WarningsWithWerror.java,
  tests/diagnostics/java/33-compilation/WarningsWithWerror_default_warning.java,
  tests/diagnostics/java/33-compilation/WarningsWithWerror_no_warning_negative.java]

The project comparison MUST count a Vlie diagnostic of a compilation as
a whole as a line of the build module `vlie check --format json` names
in its `module` field, reading the module from the build descriptor it
is printed against only for the default compilation, because several
build modules can share one descriptor, as every spring-framework module
whose Gradle build file is named after its project falls back to
`.vlie/project.json`, and a descriptor then names the first of them,
which moved `J33002` of `:spring-core` to `:framework-api`.

## REQ-7073

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

`cargo xtask oracle --project` MUST count each diagnostic that the
build's annotation processors reported—as recorded in
`.vlie/captured.json` with its processor name or a `proc.` key—as
javac's diagnostic at its file and position (or at its build module's
line when it names no file), and leave the capture's other diagnostics
to its own javac runs, because those oracle javac runs keep the build's
annotation processors disabled (except Lombok's processor when declared
on the processor path) while Vlie reports processor messages from the
same capture (for example, jenkins' sezpoz `Indexer` warns
`"should be marked @Retention(RetentionPolicy.SOURCE)"` at
`Extension.java:75` during the build, and without counting captured
processor diagnostics, the comparison treated Vlie's J33026 there as
Vlie-only).

## REQ-7075

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/it/project_catalog.rs]

`check-corpus` MUST check the OpenJDK source tree of every long-term
support release from Java 8 on, each at the commit of a general
availability tag, as a corpus project of its own, beside the projects
that build with Maven or Gradle.

The JDK's sources are modern, generic-heavy and module-aware code
written by the people who define the rules Vlie checks, and the five
releases exercise the language-level gates on one code base.

## REQ-7076

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/openjdk.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/openjdk/settings/tests.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/download.rs]

The model of an OpenJDK corpus tree MUST compile each source file that
the JDK build compiles for the host's operating system, once and on an
installed JDK of the tree's own feature version, and no other file from
the directories it compiles.

javac rejects a second copy of a class as a duplicate, and compiling a
module with its `module-info.java` descriptor omits classes that the JDK
build generates into the JDK's image, so a model that compiles any other
set of files would measure compilation errors that the actual JDK build
never encounters.

## REQ-7077

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/openjdk.rs]

`check-corpus` MUST report an OpenJDK corpus tree whose feature version
no installed JDK has as a project with no model, naming the missing
version.

A tree checked on another release's JDK reads that release's generated
classes, so its errors would measure the mismatch, and a report that
names the version tells the reader which JDK to install.

## REQ-7078

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/it/project_catalog.rs]

`check-corpus` MUST organize its projects into three disjoint language
categories — `java`, `kotlin`, and `mixed` — with 100 projects in each
category (counting compiler and platform trees), except for projects
whose builds cannot produce complete models at a buildable pin. The
catalog MUST state the reason for each such exclusion. `java` projects
MUST hold no `.kt` source files, `kotlin` projects no `.java` source
files, and `mixed` projects both. All projects MUST be fetched on demand
at pinned 40-character commits with no upstream source files committed
to this repository.

Separating pure-Java, pure-Kotlin, and mixed Java+Kotlin repositories
keeps language-specific debugging free of cross-language noise while
giving Java↔Kotlin interoperability its own 100-project suite.

## REQ-7079

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs,
  tests/crates/vlie-xtask-tests/tests/it/nightly_workflow.rs]

One GitHub Actions workflow (`corpus.yml`) MUST run the `java`,
`kotlin`, or `mixed` corpus, on manual dispatch and from the nightly
run, keeping the runner's preinstalled Android SDK available for
`kotlin`, `mixed`, and Java projects whose sync runs an Android build,
and freeing it for other `java` jobs for extra disk space. It MUST
retain the source-attributed semantic type records from each project's
analysis as a separate nightly artifact.

One workflow keeps action commit pins, tool versions, matrix execution,
and report generation in one place while letting each language category
run and queue independently.

## REQ-7925

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/tools/vlie-real-project-corpus/src/check_corpus/check/tests.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/report/tests.rs,
  tests/crates/vlie-corpus-tests/tests/it/project_report_contract.rs,
  crates/tools/vlie-real-project-corpus/src/check_corpus/sync.rs]

When a corpus project has no project model, `check-corpus` MUST mark its
result `NOT SYNCED - no classpath`.

When a project's sync fails or its model doesn't load, `check-corpus`
MUST print the error in the project's report and record it in the run
artifact's `sync_error`.
