---
id: SPC-0815
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-7071,
    REQ-9700,
    REQ-9701,
    REQ-9702,
    REQ-9703,
    REQ-9704,
    REQ-9705,
    REQ-9707,
    REQ-9712,
    REQ-6043,
    REQ-6044,
    REQ-9722,
    REQ-9723,
    REQ-9724,
    REQ-9428,
    REQ-9429,
    REQ-9745,
    REQ-9747,
    REQ-9789,
    REQ-9790,
    REQ-9791,
    REQ-9792,
    REQ-9793,
    REQ-9794,
    REQ-9795,
    REQ-9797,
    REQ-9798,
    REQ-6808,
    REQ-9808,
    REQ-9809,
    REQ-9949,
    REQ-9998,
    REQ-3767,
    REQ-3769,
    REQ-3771,
    REQ-6929,
    REQ-7063,
    REQ-7064,
    REQ-7065,
    REQ-7066,
    REQ-7067,
    REQ-7069,
  ]
---

# Conformance oracle

## Status

| Property             | Value                                                                                                                                                                         |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Partially implemented** — Java file, project, and javac-examples modes and Kotlin `testData` mode are implemented                                                           |
| Owning crate         | `vlie-oracle` (`crates/vlie-oracle/src/oracle/*`, `crates/vlie-oracle/src/jdk.rs`), invoked via `vlie-oracle oracle` or `cargo xtask oracle`                                  |
| Shared helpers       | `crates/vlie-common/src/kotlin_testdata.rs`, `crates/vlie-common/src/verdict.rs`, `tools/javac-verdict/JavacVerdict.java`, `crates/vlie-oracle/src/oracle/FullPathJavac.java` |

## Scope

This specification owns the conformance oracle (`vlie-oracle oracle`,
forwarded by `cargo xtask oracle`), which runs `vlie check` alongside
`javac` and `kotlinc` on the same Java and Kotlin inputs and writes
structured parity reports comparing acceptance, line positions,
diagnostic codes, and severity levels.

It does not own gold fixtures or `cargo xtask verdict` (`SPC-0790`),
parser conformance corpora (`SPC-0800`), or the `check-corpus` baseline
gate (`SPC-0820`). Standing differential testing over generated or
mutated programs is not part of the oracle or its CI workflows
(`REQ-9712`): the standing compiler-parity sources are
`--javac-examples`, `--kotlin-testdata`, `--project`, and `check-corpus`
(`SPC-0820`), while differential campaigns over mutated fixtures run on
demand locally.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Entry points and modes

`vlie-oracle oracle` exposes four mutually exclusive comparison modes
(plus `--isolate` on the default mode). It resolves `--vlie` against the
current working directory before starting (falling back to
`target/release/vlie`, then `target/debug/vlie`), because each
`vlie check` invocation runs with its generated project directory as
working directory. It exits `0` when it writes a report.

```bash
cargo xtask oracle path/to/file-or-dir
cargo xtask oracle --isolate path/to/dir
cargo xtask oracle --kotlin-testdata [--suite all|kotlin|mixed] tests/.cache/kotlin/compiler/testData/diagnostics/tests
cargo xtask oracle --project path/to/synced-project...
cargo xtask oracle --javac-examples tests/.cache/java/test/langtools/tools/javac/diags/examples
```

| Mode                  | Inputs                                                  | Compilers invoked                                                                                          | Staging directory               | Report path                                            |
| --------------------- | ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- | ------------------------------- | ------------------------------------------------------ |
| Default / `--isolate` | `.java` and `.kt` files or directories                  | Pinned `javac` (`-Xlint:all`), reference `kotlinc`                                                         | `target/oracle/run`             | `--out` (default `target/oracle/report.json`)          |
| `--kotlin-testdata`   | Upstream Kotlin `compiler/testData/diagnostics` `.kt`   | Reference `kotlinc` (per module, or single `-Xmulti-platform` run for refining fragments, passing `.java`) | `target/oracle/kotlin-testdata` | `--out` (default `target/oracle/report.json`)          |
| `--project`           | Synced Java projects with `.vlie/project.json`          | Pinned `javac` via `FullPathJavac.java` (or JDK)                                                           | Per-project scratch (cleaned)   | `<out>/<name>/<setting>/report.json`                   |
| `--javac-examples`    | OpenJDK `test/langtools/tools/javac/diags/examples` dir | Pinned `javac` via `JavacVerdict.java` + `CaptureKit`                                                      | `target/oracle/examples/run`    | `--out` (default `target/oracle/examples/report.json`) |

`--out` takes effect in every mode, and a relative path is read against
the workspace root. With `--project` it names the output directory,
`target/oracle/project` by default; each run clears
`<out>/<name>/<setting>` before writing there. `--suite` and `--shard`
are accepted only with `--kotlin-testdata`, and `--java` is rejected
with it. Every generated `.vlie/project.json` states the current project
model version and `module_edges_complete: true`.

```mermaid
flowchart LR
 Inputs["Inputs (files, testData, synced project, or javac examples)"] --> Stage["Stage project / plan compilations"]
 Stage --> Compiler["Reference compiler (javac / kotlinc)"]
 Stage --> Vlie["vlie check --all --format json --min-severity warning --limit 0 --project <dir>"]
 Compiler --> Parse["Parse errors and warnings (1-based line/col)"]
 Vlie --> Parse
 Descriptors["vlie_common::DiagnosticKind::ALL"] --> KeyMap["Runtime KeyMap (bare, fragment, kind)"]
 Parse --> Compare["Pair by file, line, key, and level"]
 KeyMap --> Compare
 Compare --> Report["JSON report + console summary"]
```

### Shared pairing model and key map

`vlie-oracle` drives the `vlie` binary strictly as a black-box CLI tool
and adds no Salsa query, so oracle execution cannot affect analyzer
computation or invalidation. In default file mode, default-level parity
is verified by descriptor unit tests rather than running reference
compilers twice per input.

The default, `--isolate`, `--kotlin-testdata`, and `--project` modes all
compare diagnostics through `oracle::report::compare`
(`crates/vlie-oracle/src/oracle/report.rs`), using the shared parsers in
`oracle::parse` and the runtime key map `vlie_common::CompilerKeyMap`
(`crates/vlie-common/src/diagnostics/keymap.rs`), which `oracle::keymap`
looks parsed diagnostics up in.

- **Parsed levels.** Only `error` and `warning` diagnostics enter
  comparison on either side; compiler notes and Vlie
  `information`/`hint` diagnostics are dropped (`REQ-9722`). Vlie's
  0-based line and column coordinates are converted to 1-based
  coordinates, with line `0` reserved for compilation-level diagnostics
  (`REQ-9998`).
- **Property-labeled summary (`REQ-9700`).** `Report` records `versions`
  (`REQ-9704`), `summary`, `files`, `lines`, `unmapped_keys`,
  `vlie_only`, and `failed_runs` (the tool runs that left no valid
  verdict, outside every count). Every summary count names the property
  it measures:
- **Acceptance (`REQ-9701`, `REQ-9705`):** per file, `agree`,
  `false_positive` (compiler accepts, Vlie emits an error), or
  `false_negative` (compiler emits an error, Vlie accepts), alongside
  `files_compiler_accepts` as the false-positive denominator. Warnings
  do not affect acceptance.
- **Position (`REQ-9702`):** per `(file, line)`, `paired`,
  `compiler_only`, or `vlie_only`. Each entry retains every reported
  key, level, and javac's extracted `compiler.misc.*` fragment and
  `kindname.*` symbol kind.
- **Code (`REQ-9703`):** per paired line, `match` when any compiler key
  maps to a Vlie code reported there, `differ` when every compiler key
  is mapped and none matches, and `unmapped` when no key matches and at
  least one compiler key has no descriptor mapping. `candidates` lists
  every mapped Vlie code for that line's compiler keys (`REQ-9724`).
- **Level (`REQ-9747`):** per paired line, `agree`, `false_positive`
  (compiler warns, Vlie errors), or `false_negative` (compiler errors,
  Vlie warns). On a warning-only compiler line, any Vlie error produces
  `false_positive` regardless of whether a matching warning is also
  present; otherwise comparison uses a matching `(compiler, vlie)` pair
  when one exists (preferring a pair whose levels agree), and each
  side's highest severity when no pair matches.
- **Vlie-only diagnostics (`REQ-9745`).** Any Vlie diagnostic whose
  descriptor declares `Counterpart::VlieOnly` is partitioned into
  `Report::vlie_only` before pairing and excluded from all parity
  metrics.
- **Related-location pairing (`REQ-3771`).** When a Vlie diagnostic
  carries `relatedInformation`, any related location spanning a compiler
  diagnostic's line answers that compiler diagnostic if the Vlie code
  claims both the compiler diagnostic's key and a distinct compiler key
  reported on the Vlie diagnostic's own line (for example
  `possible.this.escape.location` paired with `J24011` from
  `possible.this.escape`). Matching uses line spans rather than columns
  because javac expands tabs up to 8 columns. Compiler location
  diagnostics not spanned by any Vlie related location stay
  `compiler_only` (location keys are never skipped), and synthetic
  paired entries affect line pairing only, never file acceptance. In
  `--project` mode, `relatedInformation` file paths are normalized to
  absolute project paths alongside primary diagnostic paths before
  calling `report::compare`.
- **Runtime `KeyMap` (`REQ-9429`, `REQ-9724`, `SPC-0230`).** Strictly
  derived at runtime from `vlie_common::DiagnosticKind::ALL` with no
  hand-maintained key-map file so it cannot drift from descriptors:
- `Counterpart::Javac(keys)` strips `compiler.err.` and `compiler.warn.`
  prefixes at lookup time so one descriptor covers both levels.
  Narrowing syntax `key(fragment)` matches the first `compiler.misc.*`
  fragment; `key[kind]` matches the first `kindname.*` argument. Lookup
  tries fragment narrowing first, then symbol-kind narrowing, then bare
  `key`, and finally falls back to all codes narrowed under `key` when
  no bare mapping exists. Narrowing relies on `javac -XDrawDiagnostics`
  keeping its `compiler.misc.*` fragment and `kindname.*` first-argument
  format stable (guarded by parser unit tests on recorded `javac`
  output; if a `javac` upgrade breaks that format, counterparts must
  fall back to keying on message text).
- `Counterpart::Kotlinc(names)` maps kotlinc internal diagnostic names
  directly.
- Each descriptor contributes at least one compiler key or explicitly
  declares `Counterpart::VlieOnly`. The oracle counts compiler keys
  absent from `KeyMap` in `unmapped_keys`.
- `CompilerKeyMap::outside_comparison` names the keys that say nothing
  of the source, each with its reason, and every comparison leaves their
  diagnostics out: `incubating.modules`, which says that javac was
  started with an incubator module.
- The check of a fixture against its recorded verdict (`SPC-0790`)
  classifies a key only javac reports as withheld when a requirement
  keeps Vlie from reporting it there, and records the requirement:
  `REQ-2723` for the seven codes flow analysis reports for no body with
  a recovery node (`J20001`, `J20003`, `J20006`, `J20007`, `J22001`,
  `J50002`, `J50003`), `REQ-5352` for an error that follows from an
  Error value, and `REQ-4076`, `REQ-1112`, `REQ-1113`, `REQ-4759`,
  `REQ-6846`, `REQ-5053`, `REQ-5105` and `REQ-9650` for the errors the
  table in `SPC-0790` lists. Any other key only javac reports fails the
  fixture. The oracle's own counts hold a withheld key as `missed`.

### Default and `--isolate` file mode

In the default mode (`crates/vlie-oracle/src/oracle/mod.rs`), inputs are
copied into `target/oracle/run`. Without `--isolate`, all files share
one generated `.vlie/project.json` (with one module per input path) and
share compiler batches: Java files are grouped into batches of distinct
file base names (because plain `javac -XDrawDiagnostics` prints base
names only) and compiled with
`-XDrawDiagnostics -Xlint:all -proc:none -Xmaxerrs 1000000 -Xmaxwarns 1000000`;
Kotlin files run in one `kotlinc -Xrender-internal-diagnostic-names`
batch.

With `--isolate`, each file gets its own generated project under
`target/oracle/run/projects/p<N>` and its own compiler run so sibling
inputs cannot leak declarations across tests.

Each generated project receives a `.vlie.toml` (`all_lints_toml`) passed
via `--config` that enables every configurable javac lint category
(leaving `-`-prefixed opt-in categories like `-Xdoclint` or `-XD*` off),
preventing any enclosing `.vlie.toml` from altering results
(`REQ-9722`). Whenever Kotlin files are staged, the oracle resolves
`kotlinc` on `PATH` through symlinks, adds
`<kotlinc-home>/lib/kotlin-stdlib.jar` to every module's classpath, and
sets `KOTLIN_STDLIB` for `vlie check` so both tools analyze against the
same standard library (`REQ-9723`). Compiler batches and `vlie check`
projects run in parallel with Rayon (`--jobs 1` per `vlie check` when
multiple projects run concurrently).

Selected crate tests that include `vlie-oracle` also select `vlie` and
`vlied`, so the end-to-end compiler-verdict test has both binaries built
before its execution timeout starts.

The report names the Kotlin compiler version from the selected
installation's `build.txt`, with `kotlinc -version` as the fallback when
the metadata is unavailable (REQ-9704). A comparison with no Kotlin
inputs records `not run`.

### Kotlin compiler test data (`--kotlin-testdata`)

`--kotlin-testdata` (`crates/vlie-oracle/src/oracle/kotlin_testdata.rs`,
`REQ-9707`, `REQ-6043, REQ-6044`) reads upstream Kotlin compiler
diagnostic tests in place from the local cache using
`vlie_common::parse_kotlin_testdata`.
`crates/vlie-common/src/kotlin_testdata.rs` is the single `testData`
parser and marker stripper shared by both `vlie-corpus`
(`check_common.rs`) and `vlie-oracle` (`kotlin_testdata.rs`) to prevent
section and directive drift:

- Strips `<!NAME!>` and `<!NAME;... !>` diagnostic markers from `.kt`
  files.
- Splits multi-file and multi-module bundles, including mixed `.kt` and
  `.java` tests. The header determines each section's kind. Both
  `// FILE:` and `//FILE:` open a file, even when the file name starts
  with `MODULE:`. Only `// MODULE:` opens a module. Module headers of
  the form `// MODULE: name(deps)(friends)(refines)` keep normal
  dependencies, friend edges, and `dependsOn`/refines edges separate and
  retain empty fragments that participate in `refines`. The oracle drops
  `.kts` files, non-JVM tests (`// TARGET_BACKEND:` /
  `// IGNORE_BACKEND*`), and multiplatform bundles that declare a
  non-JVM platform fragment (such as `js`, `m2-js`, `commonJS`,
  `native`, or `wasm`).
- Honors `// LANGUAGE:`, `// LANGUAGE_VERSION:`, `// API_VERSION:`,
  `// OPT_IN:`, and `// JVM_TARGET:` directives, passing the resulting
  flags to `kotlinc` and recording them in each staged project's
  `.vlie/project.json` (`CompilerConfig`).
- Filters bundles by `--suite <all|kotlin|mixed>` (`all` default,
  `kotlin` for pure-Kotlin bundles, `mixed` for bundles containing both
  `.kt` and `.java` files).
- Isolates each test bundle into
  `target/oracle/kotlin-testdata/projects/t<N>` with
  `module_edges_complete: true`, `kotlin-stdlib.jar` on every module's
  classpath, and `all_lints_toml` as `.vlie.toml`. When any module
  declares `refines` or `friends` edges, the staged project records each
  module as a compilation under one module with `kmp_depends_on`,
  `friend_compilations`, `depends_on`, and `target_platform` (`common`
  for refined fragments and `jvm` for leaf fragments).
- Adds the install's `annotations-13.0.jar` to every module's classpath
  in the Vlie project and to `kotlinc`'s `-cp`, ahead of the outputs of
  a module's dependency modules, for exactly the bundles that need it: a
  source names a class of `org.jetbrains.annotations` in an import or by
  its qualified name, and no source of the bundle declares that package.
  Comments and string literals don't count, so a mention there doesn't
  stage the jar. A bundle that declares the package brings its own
  definitions, which both tools compile as sources. Any other bundle
  runs with the standard library alone. `kotlinc` resolves the package
  from no other source, so a bundle that uses it without the jar would
  fail to compile for a reason of setup, and the filter hides no
  compiler verdict.
- Treats a bundle that needs `annotations-13.0.jar` as an invalid
  comparison when the install ships none: neither tool runs it, the run
  prints its name and counts it as `invalid`, and the report lists it
  under `invalid_comparisons`. It enters no figure, and a run holding
  only such bundles still writes its report.
- The annotated Java generic integration test in
  `crates/vlie-oracle/tests/it/kotlin_testdata.rs` uses the ordinary
  shared content-addressed library cache (SPC-0740) and its own
  configuration directory. The oracle stages the fixture's sources and
  classpath for each comparison.
- Partitions modules into compilation units by connected components of
  `refines` edges, ordered by their highest declaration index, and runs
  `kotlinc -Xrender-internal-diagnostic-names` on each unit holding
  `.kt` files, passing both `.kt` and `.java` files of the unit. A
  multiplatform unit runs once with `-Xmulti-platform`,
  `-Xfragments=<names>`, `-Xfragment-refines=<from>:<on>`, and
  `-Xfragment-sources=<fragment>:<path>`, mapping diagnostics back to
  their staged files across all fragments in the unit. `-cp` carries
  prior `deps` and `friends` outputs (after `annotations-13.0.jar` when
  present), `-Xfriend-paths=` carries prior `friends` outputs only, and
  `-Xjava-source-roots=` exposes the source roots of prior Java-only
  dependency units.
- Decides each run's verdict in `kotlin_testdata/runs.rs`. A `kotlinc`
  run is a verdict only when it exits `0`, or exits `1` after printing
  an error diagnostic on a staged source file; a printed path names a
  staged file only when it matches the file's path by whole components
  and no other staged file of the compilation unit (for `vlie check`,
  the match is over the whole bundle). A signal, any other exit status
  (such as `2` for an internal compiler error), an error exit with no
  source error, or a run that can't start or be read is a failed run. A
  `vlie check` run is a verdict only when it exits `0` or `1`; any other
  exit status, a signal, or a run that can't start is a failed run.
- Leaves a bundle with a failed run out of every figure: its files stay
  out of the acceptance denominator and the diagnostics of both tools on
  it enter no count. The report lists each failed run in `failed_runs`
  with its bundle, the tool (`kotlinc` or `vlie`), and the reason, and
  the run prints them.
- Compares diagnostics reported on `.kt` files of the valid comparisons
  through `report::compare`, leaving the repository untouched.

### Whole projects (`--project`)

`--project <dir>...` (`crates/vlie-oracle/src/oracle/project.rs`)
compares synced Java projects against `javac` by planning compilations
directly from `.vlie/project.json` through `vlie_project` rather than
invoking Maven or Gradle builds directly, so the oracle cannot drift
from `vlie sync`, avoids running build or test plugins offline, and
keeps compiler diagnostics cleanly separated from build output:

- **Compilation planning and order (`REQ-9789`).** Builds a dependency
  graph over every module's effective compilations (main, test, and
  custom compilations) from `depends_on`, ordered `classpath`
  compilation entries, build `--module-path` output owners, and scoped
  `module_deps`. Compilations run in topological order so each run
  writes class files into `<out>/<project>/<setting>/classes/` for
  dependent runs to read. Each compilation compiles the files
  `CompilationConfig::filter_for` selects under its roots: its own
  `source_filter` where it has one, else what the root's `excludes`
  leave (REQ-9903). Files outside that selection are omitted.
- **Classpath, foreign outputs, and module path (`REQ-7064`,
  `REQ-7065`).** When `compilation.classpath` records the build's
  ordered classpath, the run preserves that exact order (substituting
  each project compilation's output directory followed by its
  non-`javac` `other_outputs`). Otherwise archives come first and
  transitive read compilations follow. Because `--project` reads
  build-produced `other_outputs` (including `kotlinc` and `ajc` classes)
  rather than running those compilers itself, accuracy depends on a
  fresh sync build. The build's own `--module-path` (from
  `vlie_salsa::JavacOptions`, with relative entries resolved against the
  module directory and normalized so `..` segments match compilation
  output directories) is mapped to run outputs first; for modular
  compilations holding `module-info.java`, `split_module_path`
  additionally promotes only modules transitively required by the
  descriptor or `--add-modules` (keeping unrelated automatic modules on
  the class path to avoid split-package clashes). A modular test tree
  declaring its main module's name replaces any build `--patch-module`
  for that module with a patch pointing at the main run's output.
- **Language levels and toolchains (`REQ-9808`, `REQ-7063`).** Each run
  compiles at its `--release` or `-source`/`-target`. Levels outside the
  pinned javac's accepted range (`8..=major`) clamp to the nearest
  accepted level and are recorded in `moved_levels`. Level clamping
  applies only to the oracle's pinned `javac` run while Vlie continues
  analyzing at the model's declared level, preserving a single pinned
  reference compiler (`REQ-9794`) because different `javac` releases
  disagree on more than language level (with the caveat that features or
  APIs added only in a newer release show up as `javac` errors at the
  clamped level). When `java_home` differs in feature version from the
  pinned JDK, a non-`--release` run at target 9+ passes `--system <jdk>`
  instead of invoking the toolchain's own `javac` so the single pinned
  reference compiler is preserved even when `--add-exports` precludes
  `--release`; non-`--release` compilations targeting below Java 9 keep
  the reference platform because `javac` rejects `--system` below target
  9 and modular JDKs have no `rt.jar`. A run using `--enable-preview` at
  an older level invokes that toolchain's own `javac` (reading dependent
  classes from the build's `java_output` so rewritten non-preview class
  files remain readable); each override is recorded in `platforms`.
- **Compiler flags, `FullPathJavac.java`, and failure capture
  (`REQ-3767`, `REQ-9809`, `REQ-9949`).** Every run passes
  `-XDrawDiagnostics -Xmaxerrs 1000000 -Xmaxwarns 1000000 -implicit:none -XDshould-stop.ifError=FLOW -encoding UTF-8`,
  the build's `--enable-preview`, `--add-exports`, `--add-modules`,
  `--patch-module` (with relative paths after `module=` resolved against
  the module directory in both `--patch-module <m>=<p>` and
  `--patch-module=<m>=<p>` spellings, plus `--add-reads` and
  `--limit-modules` for modular runs), and an explicit `-Xdiags:compact`
  or `-Xdiags:verbose` computed by `diagnostics_form`
  (`vlie_salsa::JavacOptions::compact_method_diags`). Passing an
  explicit `-Xdiags:` flag is required because plain
  `javac -XDrawDiagnostics` sets `rawDiagnostics`, which turns off
  `Resolve.compactMethodDiags`, so omitting it would compare mismatched
  diagnostic forms against Vlie. Plain `javac -XDrawDiagnostics` also
  prints only `PathFileObject.getShortName` (base name) and has no flag
  for raw keys with full paths, which would duplicate diagnostics across
  same-named files such as `package-info.java` or repeated test
  fixtures. Runs therefore invoke `FullPathJavac.java` (compiled once
  per JDK), which calls
  `com.sun.tools.javac.main.Main.compile(args, context)` with a
  `DiagnosticListener` registered on `Context` (and
  `--add-exports jdk.compiler/com.sun.tools.javac.{api,file,main,util}=ALL-UNNAMED`)
  rather than `javax.tools.JavaCompiler.getTask`: `Main.compile` accepts
  `@argfile` and full CLI options unchanged, while the listener sits
  behind `Log`'s filtering (`-Xmaxwarns`, deferred lints,
  `@SuppressWarnings`), replaces `formatSource`'s base name with
  `source.getName` in raw formatter output, and falls back to
  `file:line:col: key` when the raw formatter returns `null`.
  `oracle::parse::parse_javac_line` splits on `": compiler."` and parses
  `(line, column)` from the right (`rsplitn(3, ':')`) so full paths
  containing `:` (such as Windows drive letters) remain intact. Full
  output is saved under `javac/<run>.log`. Any run exiting outside
  `0`/`1` (`CMDERR`, `SYSERR`, `ABNORMAL`) is recorded in `failed_runs`
  (extracting plain `error:` and `- compiler.err.` lines, falling back
  to exit code or signal, and printing the `failed` run count in the
  console summary), because those exits print plain `error:` text even
  under `-XDrawDiagnostics` and compile nothing — which would otherwise
  read as zero compiler diagnostics and turn every Vlie finding into a
  false Vlie-only line; exit code `4` (`ABNORMAL`) re-runs with `-XDdev`
  to capture the compiler exception trace.
- **Lombok and captured processor diagnostics (`REQ-7069`).** Runs
  default to `-proc:none`. Relative entries on a compilation's
  `-processorpath` are resolved against the module directory (matching
  how `javac` reads relative paths in the build) before probing archives
  and before passing `-processorpath` to `javac`. When an entry on the
  resolved processor path declares
  `lombok.launch.AnnotationProcessorHider$AnnotationProcessor` in
  `META-INF/services/javax.annotation.processing.Processor` (checked via
  `vlie_stubs::archive_service_providers`, independent of JAR filename),
  the run switches to `-proc:full` with that resolved processor path and
  `-processor` listing only the processors declared by that archive so
  sibling processors on the same `-processorpath` stay off, recording
  the run in `lombok_runs` and counting Vlie-only lines in
  `lombok.`-referencing files in `lombok_vlie_only_lines`. Lombok is the
  only processor enabled during oracle runs because it rewrites ASTs in
  place so `javac`'s verdict on the compared files depends on it,
  whereas other annotation processors emit new files outside the
  compared compilation. For other processors that remain off during
  oracle runs, `captured_processor_diagnostics` loads
  `.vlie/captured.json` and merges captured processor
  `ERROR`/`WARNING`/`MANDATORY_WARNING` diagnostics into the compiler
  side so they pair with Vlie's replayed processor diagnostics. A Lombok
  release that renames its processor class requires updating the
  constant. `lombok_vlie_only_lines` tracks any remaining Vlie-only
  lines in Lombok-using files relative to the bundled Lombok extension
  (`SPC-0331`).
- **Compilation-level diagnostics, `-Werror`, and failed builds
  (`REQ-7066`, `REQ-7067`, `REQ-7071`).** Unattributed javac diagnostics
  from a run that compiled become line-0 diagnostics on `<module <id>>`
  and pair with Vlie's compilation-level diagnostics (matched by
  `module` field, falling back to `ProjectConfig::descriptor_of` only
  for `default`). Because `-Werror` is omitted from javac runs so
  downstream classes are still emitted, a compilation whose build passes
  `-Werror` synthesizes `compiler.err.warnings.and.werror` at line 0
  when the run has warnings and no errors; synthesizing it (rather than
  running a second `javac` pass with `-Werror`) is exact because
  `javac`'s `JavaCompiler.errorCount` adds that error solely when
  `-Werror` is set with warnings > 0 and errors == 0 and changes no
  other diagnostic. Upstream `failed_builds` from `.vlie/project.json`
  are printed and copied into `ProjectReport::failed_builds`. A build
  that synced with dependencies unresolved is recorded apart, in the
  report's `unresolved_builds`, not in `failed_builds`.
- **Two lint settings (`REQ-9792`, `REQ-3769`).** Each project runs
  twice: at `default` (passing the build's `-Xlint*`, `-Xdoclint*`, and
  `-nowarn` flags to javac against Vlie's default config) and at `all`
  (dropping build lint flags, passing `-Xlint:all` to javac against
  `all_lints_toml`).
- **Setup separation (`REQ-9791`).** `split_setup` partitions
  `compiler_only` lines into `setup_lines` (all keys in `SETUP_KEYS`,
  such as `cant.resolve*`, `doesnt.exist`, `module.not.found`,
  `cant.access`, `package.not.visible`), `setup_cascade_lines` (other
  compiler-only lines in files containing a setup line), and
  `javac_only_lines` (remaining Vlie misses). Unattributed compiler
  diagnostics are listed per run under `unattributed`.

### javac diagnostic examples (`--javac-examples`)

`--javac-examples <dir>`
(`crates/vlie-oracle/src/oracle/examples/mod.rs` and `pair.rs`) runs
Vlie against OpenJDK's `test/langtools/tools/javac/diags/examples` tree:

- **Header and role handling.** Parses `// key:`, `// options:`
  (substituting `${jdk.version}` with the pinned JDK major version), and
  `// run:`. Skips only `// run: jsr199 -filemanager` tests that
  simulate file-manager I/O failures (listing them in `skipped`). Hidden
  `-XD` options pass through to both javac and the generated project's
  `java_compiler_args` and `.vlie.toml` option lints (`REQ-6808`).
  Substitutes `-Xdoclint:all/private` for `DocCommentProcessor`. Seven
  driver role subdirectories (`processors`, `sourcepath`,
  `modulesourcepath`, `patchmodule`, `additional`, `modulepath`,
  `classpath`) are staged and precompiled to match javac's example
  driver; for `processors`, an extra `-proc:only` pass stages generated
  classes for Vlie and `CaptureKit` captures processor diagnostics into
  `.vlie/captured.json`.
- **Verdict helper execution.** Compiles each example through
  `tools/javac-verdict/JavacVerdict.java` with `-Xlint:all`, explicit
  `diagnostics_form` (`REQ-3767`), `-proc:none` (unless `processors` is
  present), and the example's options (uncapping
  `-Xmaxerrs`/`-Xmaxwarns`). `JavacVerdict.java` passes
  `--should-stop=ifError=FLOW` unless overridden, passes bare non-option
  operands as `classes`, translates doclint `proc.messager` messages
  back to `dc.*` keys from the JDK resource bundles, falls back to
  `com.sun.tools.javac.Main` when option validation throws, and emits a
  trailing `vlie.verdict.parsed` note indicating whether javac judged
  source files (`REQ-6929`). A nonzero helper exit with no compiler
  diagnostics records the helper's stderr in `setup_failure`.
- **Per-diagnostic verdicts (`REQ-9797`, `REQ-9798`, `REQ-9998`,
  `REQ-9747`).** Pairs each javac error/warning with Vlie's diagnostics
  (using `Span::marks`, `reportedAt`, and `Related::marks`) into
  `match`, `misplaced`, `wrong_code`, `missed`, or `no_code`. Each
  `javac` diagnostic records its `level` (`error` or `warning`) and an
  optional `level_verdict` (`agree`, `false_positive` when javac warns
  and Vlie errors, or `false_negative` when javac errors and Vlie
  warns):
  - **Independent warning-only source-line check:** every distinct
    non-zero `(file, line)` where `javac` reports at least one warning
    and zero errors, yet Vlie reports at least one error, is recorded in
    `ExampleReport::warning_only_error_lines` and assigns
    `level_verdict = false_positive` to every `javac` warning on that
    line (even when a matching Vlie warning is also present or the key's
    code verdict is `missed` or `no_code`).
  - **Counterpart and fallback checks:** outside warning-only error
    lines, `match` and `misplaced` compare `javac`'s level against the
    exact counterpart candidates returned by pairing (positional mark,
    sibling-key follow, related-location primary, or line-0 mapped
    code), preferring an agreeing level among those candidates;
    `wrong_code` on a non-zero line falls back to the highest Vlie
    severity on that line; `missed` and `no_code` carry no
    `level_verdict`. Line-0 position-less diagnostics compare only
    against their own mapped codes so unrelated line-0 errors do not
    contaminate line-0 warnings.
  - **Counting units:** `level_agree`, `level_false_positive`, and
    `level_false_negative` tally per-diagnostic `level_verdict` values
    across all compared `javac` diagnostics, whereas
    `warning_only_lines_with_vlie_error` counts distinct non-zero
    warning-only source lines carrying a Vlie error. Both are written to
    the JSON report and printed in the console summary.

  The oracle and gold harness share a resolution of javac's one-based,
  tab-expanded UTF-16 columns to byte offsets (tabs advance to the next
  eight-column stop). The oracle converts those offsets to UTF-16
  columns (SPC-0760), and the gold harness converts them to Unicode
  scalar columns before positional comparisons. A `javac` diagnostic is
  classified `misplaced` when a Vlie diagnostic on the same file and
  line has a code naming `javac`'s key, none of them marks `javac`'s
  position (`Span::marks` — inside `[start, end)`, equal to `start` when
  empty, or equal to `reportedAt`), and at least one does not already
  mark another `javac` diagnostic of its codes on that line; when Vlie's
  matching diagnostic already answers another `javac` diagnostic on that
  line (two `javac` diagnostics on one line, one Vlie diagnostic), the
  extra `javac` diagnostic is classified `missed` rather than
  `misplaced`. A code naming two javac keys on the same line matches the
  second key when it marks the first (`REQ-9797`); a related location
  matches a distinct javac location key when its primary diagnostic
  matches another key (`REQ-9798`); line-0 position-less javac
  diagnostics match a mapped Vlie code anywhere in the example
  (`REQ-9998`). Vlie diagnostics on files that javac never parsed
  (`vlie.verdict.parsed == 0`) are separated into `unjudged` rather than
  `vlie_only` (`REQ-6929`), because when `javac` aborts at option
  validation it gives no verdict on source files and counting Vlie's
  file-level findings as `vlie_only` would misreport real findings as
  false positives. Results are tallied per key and written to the report
  path.

### Reference JDK, caching, network, and CI

- **Pinned javac (`REQ-9793`, `REQ-9794`).** Every mode that invokes
  `javac` (default/`--isolate` with Java inputs, `--project`, and
  `--javac-examples`) resolves the exact version of the
  [reference javac](SPC-0790-gold-test-harness.md#reference-compilers).
  Every mode that invokes `kotlinc` runs the reference kotlinc of the
  same section, and in the default and `--isolate` modes a Kotlin input
  whose `//!` header states a `language-version:` compiles with the
  compiler of that version, at that version, in a Vlie module of that
  language version. `jdk::reference_jdk` checks `--java`, `JAVA_HOME`,
  `PATH`, and `~/.cache/vlie/jdk/<version>` in order, accepting a JDK
  only when `javac -version` matches the pinned version verbatim. No
  JDK, build tool, or corpus source is vendored in the repository.
- **Network access (`REQ-9795`).** If no installed or cached JDK matches
  the pin (and `--java` was not passed), `jdk::download` queries the
  Adoptium v3 API (`https://api.adoptium.net/v3/assets/version/...`),
  downloads the Temurin archive, verifies its SHA-256 checksum against
  the API response, unpacks it (`.zip` on Windows, `.tar.gz` elsewhere)
  into a staging directory, and atomically renames the JDK home into
  `~/.cache/vlie/jdk/<version>`. The oracle performs no other network
  requests.
- **Developer tasks and CI.** `mise.toml` defines `corpus-oracle`,
  `oracle-javac-examples`, and `oracle-kotlin-testdata` (invoking
  `vlie-oracle` directly to avoid nested `cargo run` overhead, while
  `cargo xtask oracle` forwards the same CLI entry point).
  `.github/workflows/oracle.yml` runs `vlie-oracle` nightly and on
  manual dispatch across the suites `javac` (`--javac-examples`),
  `kotlin` (`--kotlin-testdata --suite kotlin`), and `mixed`
  (`--kotlin-testdata --suite mixed`). It downloads the release builds
  of `vlie`, `vlied`, `vlie-corpus`, and `vlie-oracle` that the run's
  `binaries.yml` made, and calls `binaries.yml` itself only when it is
  started by hand (`standalone`). `mise run ci:oracle-matrix`
  (`crates/vlie-xtask/src/ci/oracle.rs`) lists the jobs. `--shard K/N`
  makes a `--kotlin-testdata` run take every `N`th matching test,
  starting with the `K`th, in file-name order; CI runs `kotlin` in 8
  shards and `mixed` in 2 on separate runners, because one `kotlinc` run
  per test doesn't fit a job's time limit. A dispatch with a `subpath`
  runs each suite in one shard. Each job fails when the oracle does, and
  uploads its log and JSON report as one artifact
  (`oracle-<suite>-<K>-of-<N>`), which is kept for 14 days.

## Failure paths

- Missing `kotlinc` on `PATH` (or missing
  `<kotlinc-home>/lib/kotlin-stdlib.jar` after resolving symlinks, such
  as through a version-manager shim) fails immediately naming the
  missing path.
- Missing `vlie` binary (neither `--vlie` nor
  `target/{release,debug}/vlie`) fails with build instructions; an
  invalid `--vlie` path fails naming the path.
- Compiler diagnostics naming files outside the staged input set are
  dropped rather than misattributed.
- Two known reference-compiler behaviors remain javac's own rather than
  Vlie defects:
- Below release 9, javac emits `has.been.deprecated` on imports of
  same-compilation source classes marked only `@Deprecated` depending on
  command-line file order (`SPC-1830`, `REQ-5722`).
- `javac` can emit `compiler.err.cant.attach.type.annotations` on class
  files whose type annotations reference `runtimeOnly` classes absent
  from the compile classpath (whereas a project's own javac 21 build
  accepts them); `--project` classifies those lines as `setup` rather
  than failing the build.

## Attributed type comparison

File, whole-project, javac example and Kotlin test-data runs capture
inferred types from the same reference compiler releases and compilation
options used for their verdicts. The javac helper reads attributed
trees; the kotlinc plugin reads resolved FIR, including attributed
expressions from rejected source files. The oracle's local `vlie check`
requests a separate type-record output using the same project model and
analyzed files. The diagnostic stream and its pairing are independent of
type comparison.

The shared source-range and semantic type representation is described in
SPC-0790. Each `inferred_types` report entry names a logical source
file, the number of distinct range/role positions in the union
(`compared`), the number that agree (`equal`), and the number that have
a missing or different type (`differing`). `differences` lists those
positions and both sets of types, including an empty set on the side
that lacks an observation. Compiler error status does not exclude an
attributed type. A failed capture is an error of the comparison; its
absence does not amount to agreement on an empty set of types. The
`compiler_records` and `vlie_records` arrays retain each side's complete
source observations in the report artifact, including equal positions.
Java example reports also retain partial compiler attribution notes and
name any failed capture separately from diagnostic setup failures. The
oracle measures no added timing locally; the nightly run owns timing.
