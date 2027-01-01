---
id: SPC-0800
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-3700,
    REQ-3701,
    REQ-3702,
    REQ-3708,
    REQ-3709,
    REQ-3710,
    REQ-3712,
    REQ-3713,
    REQ-3718,
    REQ-7091,
    REQ-7852,
    REQ-7918,
    REQ-8078,
    REQ-8079,
    REQ-8080,
    REQ-8016,
    REQ-8120,
    REQ-8122,
    REQ-8164,
    REQ-8176,
    REQ-8936,
    REQ-8938,
    REQ-8941,
  ]
---

# Parser conformance corpus check

## Status

| Field         | Value                                                                                                                                                                          |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| State         | **Live**                                                                                                                                                                       |
| Owning crates | `vlie-source-conformance-corpus` (`src/corpus/`), `vlie-fixtures` (`src/kotlin_testdata.rs`, `src/fixture.rs`), `vlie-xtask` (`crates/tools/vlie-xtask/src/main.rs` forwarder) |

`cargo xtask corpus` (`download`, `dump`, `check`, `compare`, and
`toolchains`), sparse checkouts of pinned upstream commits, multi-file
unit extraction, parallel parse/syntax/round-trip/structural/HIR
checking, `tests/corpus-allowlist.json`, the offline `javac` parse-only
manifest (`tests/corpus-javac-manifest.json`) with its false-positive,
false-negative, and error-position comparison, and `schema_version: 4`
JSON reporting are implemented.

## Scope

This specification owns `cargo xtask corpus` (forwarded by `vlie-xtask`
to `vlie-corpus corpus`): downloading pinned Java and Kotlin upstream
source corpora into local caches, extracting compilation units, running
in-process lexer, parser, syntax-analysis, lossless round-trip,
structural, and HIR checks, applying `tests/corpus-allowlist.json`,
comparing Java parse verdicts with the `javac` parse-only manifest and
generating that manifest offline (`corpus dump`), emitting the JSON
report, and comparing two reports (`corpus compare`). The end-to-end
`vlie check` project corpus (`check-corpus`) belongs to `SPC-0820`, and
the side-by-side compiler oracle (`cargo xtask oracle`) belongs to
`SPC-0815`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Upstream sources and local cache

Upstream sources are never committed or vendored into this repository
because they carry GPL and EPL licenses (`REQ-3712`).
`cargo xtask corpus download` fetches one commit of each upstream
repository into gitignored `tests/.cache/java/` and
`tests/.cache/kotlin/`
(`crates/tools/vlie-source-conformance-corpus/src/corpus/mod.rs`,
`download.rs`) (`REQ-8120`). Each `UpstreamSource` names the full hash
of its commit, the only revision ever asked for, and a `git_ref`: the
release tag the commit is known by, or the hash itself. The `git_ref`
labels messages and the `javac` manifest; a tag that moves changes
nothing.

| Language | Repository                    | Cache prefix   | `git_ref`       | Commit                                     | Paths                                                                                                                                  |
| -------- | ----------------------------- | -------------- | --------------- | ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------- |
| Java     | `openjdk/jdk`                 | _(cache root)_ | the commit hash | `db008b3396628199168463ea44de5402b936736e` | `test/langtools/tools/javac`, `test/langtools/jdk`, `test/jdk/java`, `test/jdk/javax`, `test/jdk/sun`, `test/jdk/com`, `test/lib-test` |
| Java     | `junit-team/junit5`           | `junit5/`      | `r5.11.0`       | `6b8e42b7a7d1606962341a61941c60b045646278` | `jupiter-tests/src/test/java`, `documentation/src/test/java`, `documentation/src/test/java21`                                          |
| Java     | `google/guava`                | `guava/`       | `v33.2.0`       | `73856da06403d5d087007d3924c168c822dea23c` | `guava-tests/test`                                                                                                                     |
| Java     | `spring-projects/spring-boot` | `spring-boot/` | `v3.3.0`        | `a25e1ebe41bc02c5e7341ed1464d61c496cffe7c` | `spring-boot-project/spring-boot/src/test/java`, `spring-boot-project/spring-boot-autoconfigure/src/test/java`                         |
| Kotlin   | Upstream Kotlin compiler      | _(cache root)_ | `v2.4.0`        | `add726ca8c82922b6ab4cb2a27ae738d6a780817` | `compiler/testData`                                                                                                                    |

The download is a shallow, blobless `git fetch` of the commit and a
sparse checkout of the files with the source's extension under its
paths. Git verifies every object it receives against the hash that names
it, down from the pinned commit, so a file that is not the pinned one
fails the download. A path that holds no such file at the commit fails
it too. A transfer that stalls for 300 seconds is an error, and a failed
source is asked for three times in all, with a pause of 10 and then 20
seconds. The command needs `git` on `PATH`.

The checkout happens in a `.vlie-corpus-staging-<lang>-<owner>-<repo>`
directory beside `tests/.cache/<lang>/`, outside every scanned language
root, and is removed when it fails, which leaves the cache as it was.
After a complete checkout the record of the source is removed, the files
the source owns (its `name` directory, or for an unnamed source the
first path component of each of its paths) are replaced, and the record
`.vlie-corpus-ref-<owner>-<repo>` in `tests/.cache/<lang>/` is written
last. It holds the commit hash and the source's paths, one per line. The
cache then holds exactly the files of the pinned commit, and an
interrupted replacement is fetched again.

A source is current when its record names the pinned commit and the
declared paths and each path exists. A repeat download skips a current
source. `corpus dump`, and `corpus check` of the whole cache, fail with
the download command to run unless every source is current.

### Command surface and `mise` tasks

One `cargo xtask corpus` entry point drives every conformance subcommand
(`REQ-8936`), forwarding to `vlie-corpus corpus`
(`crates/tools/vlie-xtask/src/main.rs`,
`crates/tools/vlie-source-conformance-corpus/src/corpus/mod.rs`):

```text
cargo xtask corpus download [java|kotlin|all]
cargo xtask corpus dump [--out <path>]
cargo xtask corpus check [path] [--json-out <path>] [--failures-dir <path>]
cargo xtask corpus compare <baseline.json> <candidate.json>
cargo xtask corpus toolchains
```

- `path` accepts an absolute path, a path prefixed with `tests/.cache/`,
  or a path relative to the cache with the `java/` or `kotlin/` root
  prefix. Explicit absolute paths work even when `tests/.cache/` does
  not exist. Both forms resolve to the same allowlist paths and
  stale-entry scope for a given corpus file or directory. External
  sources keep their absolute paths in the report and have no
  cache-relative allowlist.
- `dump`
  (`crates/tools/vlie-source-conformance-corpus/src/corpus/dump.rs`)
  writes the `javac` parse-only manifest (see below) for every `.java`
  file of the Java cache to `--out`, which defaults to
  `tests/corpus-javac-manifest.json`. It is the only subcommand that
  starts a JVM, runs
  `tools/javac-parse-manifest/JavacParseManifest.java` on the `java` on
  `PATH`, and fails with an actionable error when a source of the Java
  cache is not current or a JDK is missing (`REQ-7080`).
- `--json-out` defaults to `tests/.cache/corpus-report.json`. `check`
  removes an earlier report at that path before it scans, so a run that
  stops early, even by an abort, leaves no report that `compare` could
  take for its result.
- `--failures-dir` defaults to `tests/.cache/corpus-failures`. After a
  project's HIR failures are attached, `check_project` brings the files
  of each reported unit in line with its final result
  (`check/failures.rs`). A unit with a round-trip failure or any
  `structural_failures` entry (CST checks and the
  `hir_unexpected_missing:` and `hir_arena_violation:` entries) gets
  `<project>__<unit>-<hash>.source` (the unit's source),
  `.reconstructed` (the text the tree reconstructs, only for a
  round-trip failure; removed otherwise), and `.failures.txt` (one
  failure message per line). A unit that passes has its own files
  removed, and a run that finds no failure creates no directory. The
  JSON report carries only the failure messages; the artifacts carry the
  text. A write error is a warning that does not fail the check
  (`REQ-8938`).
- `corpus compare`
  (`crates/tools/vlie-source-conformance-corpus/src/corpus/compare.rs`)
  loads two reports through `StoredReport` (`check/stored.rs`) and
  prints `mismatches: <baseline> -> <candidate> (net <delta>)`, each
  newly failing unit, and the number and the first 25 of the baseline's
  files and units missing from the candidate (`REQ-7918`).
  `StoredReport::parse` requires `schema_version` (which must equal the
  writer's `4`), `totals`, `projects`, and every compared field, so
  malformed JSON, a file that is not a report, a renamed field, another
  schema version, or a report without any project is an error rather
  than a clean report. A mismatch is any of `totals.failed_units`,
  `totals.panics`, `totals.read_errors`,
  `totals.hir_unexpected_missing`, `totals.hir_arena_violations`, and a
  project whose `javac.outcome` is `false_positive`, the findings that
  fail `corpus check`. Failures are keyed by
  `(project path, unit name)`: a round-trip or structural failure
  (including HIR failures attached to the unit), a unit panic, a HIR
  panic (its `<unit>/<function>` label resolves to the longest unit name
  that prefixes it), or a read error (empty unit name). A project's HIR
  violations that no unit carries are keyed as `<hir>`, and a `javac`
  false positive as `<javac>`. A unit is newly failing when it fails in
  the candidate but not in the baseline, including a unit absent from
  the baseline. A file of the baseline that the candidate does not cover
  counts as missing, and so does a unit of a file both cover, whether it
  passed or failed, so a report from a narrower scan cannot pass. The
  command exits non-zero on any newly failing or missing unit, and when
  the candidate's mismatch count is not strictly lower than the
  baseline's; two reports with zero mismatches pass because there is
  nothing to reduce.
- `corpus toolchains` installs JDK majors
  `8, 11, 17, 21, 24, 25, 26, 27` through `mise` (Temurin, falling back
  to Zulu). It next installs `gradle@8.14.2`, trying `gradle@8` if that
  installation fails. If neither installs or `mise where` cannot locate
  the successful installation, the command fails before touching Maven
  toolchains. Otherwise it merges missing JDKs into
  `~/.m2/toolchains.xml` and backs up an existing file before writing
  (`crates/tools/vlie-source-conformance-corpus/src/corpus/toolchains.rs`).
  A file that is not well-formed XML with a `<toolchains>` root is an
  error and stays as it is, and so is a merge whose result is not
  well-formed.

| `mise` task                                      | Underlying command                                                                    | Purpose                                                        |
| ------------------------------------------------ | ------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| `mise run corpus-download` / `-java` / `-kotlin` | `cargo xtask corpus download all\|java\|kotlin`                                       | Download upstream source corpora into `tests/.cache/`          |
| `mise run corpus-dump`                           | `cargo xtask corpus dump`                                                             | Regenerate the `javac` parse-only manifest from the Java cache |
| `mise run corpus-check`                          | `cargo run --release -p vlie-source-conformance-corpus -- corpus check`               | Run corpus checks across all cached Java and Kotlin corpora    |
| `mise run corpus-check-path <lang>/<path>`       | `cargo run --release -p vlie-source-conformance-corpus -- corpus check "$usage_path"` | Run corpus checks for one file or directory under `.cache/`    |
| `mise run corpus`                                | Depends on `corpus-download`, `corpus-check`                                          | Download corpora and run the corpus check                      |
| `mise run corpus-toolchains`                     | `cargo xtask corpus toolchains`                                                       | Install JDKs and Gradle 8, then update Maven toolchains        |

### Project and unit extraction

`crates/tools/vlie-source-conformance-corpus/src/corpus/check_common.rs`
builds a `CorpusProject` for each scanned `.java` or `.kt` file:

```rust
pub(crate) struct CorpusProject {
 pub(crate) path: String, // relative to tests/.cache/, forward slashes
 pub(crate) language: Language, // bundle file extension; reporting metadata only
 pub(crate) units: Vec<SourceUnit>,
 pub(crate) skipped_reason: Option<String>,
}

pub(crate) struct SourceUnit {
 pub(crate) name: String, // ordinal bundle section key (`<n>/files/...`, `<n>/modules/<mod>/module`, `<n>/modules/<mod>/files/...`) or standalone unit name
 pub(crate) source: String, // marker-stripped text for Kotlin units, verbatim for Java units
 pub(crate) language: Language, // authoritative dispatch language
}
```

Extraction rules:

- Directory scans (`collect_files`) walk only `.kt` files under
  `tests/.cache/kotlin/` and `.java` files under `tests/.cache/java/`.
  An absolute directory outside the cache selects both extensions
  recursively within that directory. A directory inside the cache must
  be the cache itself or fall under a language root. A scan of the cache
  itself, with or without a `path`, requires every pinned source of both
  languages to be current. A scan of a file or directory below it prints
  a warning when a source of its language is not. Directory traversal
  errors fail the scan. Passing a file with another extension (such as
  `.kts`) explicitly sets
  `skipped_reason: Some("unsupported file extension: <ext>")`. A run
  that checks no unit, because its selection is empty or every file is
  skipped, fails and names the first skipped file with its reason.
- Unreadable files record `skipped_reason: Some("read error: <err>")`,
  which increments `totals.read_errors` and fails the run (`REQ-3700`).
  Readable files containing non-UTF-8 byte sequences decode lossily with
  `U+FFFD` replacement, matching `vlie-vfs`, rather than failing as read
  errors.
- Both `.java` and `.kt` files first check Vlie's
  `// ===== file: <name> =====` multi-file fixture markers
  (`vlie_fixtures::split_multi_file_fixture`).
- Otherwise, files are split via
  `vlie_fixtures::split_kotlin_testdata_sections` (shared with
  `vlie-oracle`):
  - **Single `.java` file (no markers):** one `Language::Java` unit
    named by the file basename.
  - **Single `.kt` file (no markers):** one `Language::Kotlin` unit
    named `"file"` after stripping inline `<!TAG!>...<!>` diagnostic
    markers via `vlie_diagnostics::strip_kotlin_diagnostic_markers`.
  - **Multi-section `.kt` bundle (`// FILE:` / `// MODULE:`):** `.java`
    sections become `Language::Java` units verbatim; `.kt` and
    `MODULE:<name>` sections become `Language::Kotlin` units with
    diagnostic markers stripped; `.kts` sections and other extensions
    (such as `.js`) are dropped (`REQ-8941`). If no units remain, the
    project is skipped as `"kts-only-bundle"`. If every remaining unit
    is Java, the project is skipped as `"all-java-bundle"`.
  - **Multi-section `.java` file (`// FILE:`):** `.kts` sections are
    dropped; `.kt` sections become `Language::Kotlin` units and other
    sections become `Language::Java` units.
- Every downstream check dispatches on `SourceUnit.language`, never on
  `CorpusProject.language` (`REQ-3702`). Projects are sorted
  lexicographically by `path` before reporting.

### Unified check pipeline

`crates/tools/vlie-source-conformance-corpus/src/corpus/check/mod.rs`
runs projects in parallel on an owned Rayon thread pool sized with
`vlie_runtime::depth::stack_size`, executing units within each project
sequentially:

1. **Project-level HIR lowering
   (`crates/tools/vlie-source-conformance-corpus/src/corpus/check/hir.rs`):**
   Builds one production `vlie_salsa::VlieDatabase`, registers every
   Java and Kotlin unit in document order, sets the workspace input and
   full semantic availability, and collects every method and constructor
   of every class, nested classes included, and every top-level Kotlin
   function via `vlie_def::queries::item_tree` (per-unit item-tree
   collection and per-function `vlie_hir_queries::function_body` both
   run inside `catch_salsa_panic`, which isolates panics while
   re-raising non-`PropagatedPanic` Salsa cancellations):

   - Panics during item-tree collection or `function_body` lowering
     record a `FilePanic` in `hir_panics` and leave subsequent units
     checked.
   - `Expr::Missing` nodes are tolerated only when
     `BodySourceMap::expr_source` identifies a pointer to
     `SyntaxKind::ERROR` (`REQ-2606`); any other `Expr::Missing` counts
     as `hir_unexpected_missing` and appends a
     `hir_unexpected_missing: <function>:` entry to the unit's
     `structural_failures`.
   - `vlie_hir_queries::validate_body(&result.body)` checks HIR arena
     invariants (index bounds and the `Expr::SafeCall` target variant);
     failures count as `hir_arena_violations` and append
     `hir_arena_violation: <function>:` entries to the unit's
     `structural_failures`.

2. **Per-unit parse and checks (`check_unit`,
   `crates/tools/vlie-source-conformance-corpus/src/corpus/check/unit.rs`):**

   - Runs each unit's checks inside `std::panic::catch_unwind`
     (`isolate_unit`); a panic records a `FilePanic` with stage `"unit"`
     in `project.unit_panics` instead of a unit report, counts in
     `totals.panics` and `totals.units`, and leaves the project's other
     units checked (`REQ-3700`).
   - Parses each unit in `ParseMode::Full` using `parse_java_module`
     (for `module-info.java` or `*/module-info.java`), `parse_java`, or
     `parse_kotlin`.
   - Collects diagnostics from the lexer, parser, CST syntax analysis
     (`vlie_parse_queries::analysis::run_checks` over every built-in
     syntax check with default `TargetVersions`, whatever the check's
     default state, so opt-in checks still run and are counted in
     `totals.opt_in_diagnostics`), and HIR lowering. Each
     `DiagnosticRecord` carries the producing pass (`lexer`, `parser`,
     `syntax_analysis`, or `hir_lowering`). Lexer diagnostics are absent
     from `parse.errors()`. The Java parser suppresses errors that a
     lexer fault explains (`SPC-0430`).
   - Counts the `ERROR` nodes of the tree (`UnitReport.error_nodes`).
     When a unit has any, no lexer or parser error, and no blanket
     `"diagnostics"` allowlist entry (the unit's entry from
     `Allowlist::find_entry`, asked with
     `AllowEntry::suppresses(None)`), it appends
     `<n> ERROR node(s) in a unit without a lexer or parser error` to
     the unit's `structural_failures` (`REQ-8122`).
   - Records `first_parse_error`, the earliest lexer or parser
     error-severity offset before allowlist suppression, and
     `parse_errors_allowlisted` when an allowlist entry withholds every
     such error.
   - **Round-trip check (`REQ-8079`):** Verifies
     `root.text() == unit.source.as_str()`, recording the first
     differing byte offset in `roundtrip_failure` on mismatch. Every
     token of a Kotlin corpus unit stays in the tree, so a Kotlin unit's
     text round-trips (`REQ-8016`).
   - **Structural check
     (`vlie_parse_queries::structural::validate_cst`):** Verifies that
     no node has the kind of a trivia token. The ranges need no check:
     the tree derives each of them from the lengths of the tokens below
     it, so they are contiguous and ordered by construction.
   - Merges HIR diagnostics into the unit's `diagnostics` list, then
     partitions out any diagnostic suppressed by the allowlist
     (`"diagnostics"` or code-specific `"diagnostics:<CODE>"`) and
     records the suppressed count in
     `UnitReport.diagnostics_suppressed`.

| Check                                  | Fails `corpus check`? | Reported field(s)                                                                                                                                                   |
| -------------------------------------- | --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Source read errors                     | Yes                   | `totals.read_errors`, `project.skipped_reason`                                                                                                                      |
| Unit panics                            | Yes                   | `totals.panics`, `project.unit_panics`                                                                                                                              |
| Lexer, parser, syntax, HIR diagnostics | No (counted only)     | `totals.diagnostics`, `totals.diagnostic_files`, `totals.diagnostic_error_files`, `totals.opt_in_diagnostics`, `totals.opt_in_diagnostic_files`, `unit.diagnostics` |
| Lossless round-trip                    | Yes                   | `totals.failed_units`, `unit.roundtrip_failure`                                                                                                                     |
| Structural invariants                  | Yes                   | `totals.failed_units`, `unit.structural_failures`                                                                                                                   |
| HIR panics                             | Yes                   | `totals.hir_panics`, `totals.panics`, `project.hir_panics`                                                                                                          |
| HIR unexpected `Expr::Missing`         | Yes                   | `totals.hir_unexpected_missing`                                                                                                                                     |
| HIR arena validation                   | Yes                   | `totals.hir_arena_violations`                                                                                                                                       |
| `javac` false positives                | Yes                   | `totals.javac_false_positives`, `project.javac`                                                                                                                     |
| `javac` false negatives                | No (counted only)     | `totals.javac_false_negatives`, `project.javac`                                                                                                                     |
| `javac` position mismatches            | No (counted only)     | `totals.javac_position_mismatches`, `project.javac`                                                                                                                 |

Upstream compiler test suites intentionally include invalid source
files. `corpus check` reports their diagnostics without failing the
command (`REQ-3701`), with two exceptions: a lexer or parser error on a
Java file `javac` accepts that no allowlist entry lists (`REQ-8078`),
and an `ERROR` node in a unit that has no lexer or parser error and no
blanket `diagnostics` allowlist entry (`REQ-8122`). A unit with a
round-trip failure, structural failures, an unexplained `ERROR` node, or
any combination counts once in `totals.failed_units`.
`totals.diagnostic_files` counts every file (project) with at least one
unsuppressed diagnostic at any severity that a default compiler run
reports (descriptor `enabled_by_default()`; the measure `REQ-3713`
targets at zero), while `totals.diagnostic_error_files` counts files
with at least one such error-severity diagnostic. An unsuppressed
diagnostic whose descriptor is off by default (an off-by-default `javac`
lint such as dangling doc comments, or an option-gated `-Xdoclint`
diagnostic) counts in `totals.opt_in_diagnostics` and its file in
`totals.opt_in_diagnostic_files` instead, never in `diagnostics`,
`diagnostic_files`, or `diagnostic_error_files`; a file with both kinds
counts once in each file total. The text report prints the opt-in totals
on their own line, and `corpus compare` never treats them as a mismatch.
Any source read error, panic, failed unit, HIR panic, unexpected
`Missing`, HIR arena violation, or `javac` false positive causes the
command to exit non-zero (`REQ-3700`, `REQ-8078`, `REQ-8122`,
`REQ-8176`). A Kotlin or Java file that Vlie parses with an `ERROR` node
and no lexer or parser error is a parser fault, so it fails the check
until the parser is fixed or the file is listed as intentionally
invalid.

### `javac` parse-only manifest

`tests/corpus-javac-manifest.json` records which Java files of the
pinned sources `javac` rejects while parsing (`REQ-8078`, `REQ-8080`).
`corpus dump` produces it offline from a Java cache whose sources are
all current (otherwise it fails and asks for `corpus download java`),
parsing the files in sorted path order: `JavacParseManifest.java` parses
each file through `JavacTask.parse()` on the running JDK with
`--release` set to that JDK's feature release and preview features
enabled, so a preview construct is judged by its syntax. javac runs with
`-Xmaxerrs` raised to `Integer.MAX_VALUE`, so a batch of files never
loses rejections after the default 100 errors. It prints each rejected
file's earliest syntax error as a UTF-8 byte offset with its `javac`
diagnostic key. The manifest holds `schema_version` (`1`),
`java_release`, the number of parsed `files`, `sources` (each pinned
Java repository and `git_ref`), and `rejected` (sorted `path`,
`position`, `key` entries); a file not listed is accepted.
`corpus check` and `vlie check` never start a JVM (`REQ-7080`,
`REQ-7081`).

`corpus check` loads the manifest through `JavacManifest::load`
(`crates/tools/vlie-source-conformance-corpus/src/corpus/check/javac.rs`)
before scanning. A missing, malformed, or unsupported manifest, an entry
outside `java/`, or `sources` that differ from the pinned
`upstream_sources("java")` refs is an error, so the manifest must be
regenerated whenever a pinned Java source moves. A scan of the whole
cache prints a warning when the cache holds another number of `.java`
files than the manifest's `files`, because a file `javac` never judged
counts as accepted.

For each project under `java/` whose single unit holds the whole text of
the `.java` file (`CorpusProject::whole_java_file`; bundles split into
sections are not compared), Vlie's verdict is the earliest lexer or
parser error offset of that unit. The outcome is:

| Outcome                      | Condition                                                                                               |
| ---------------------------- | ------------------------------------------------------------------------------------------------------- |
| `agree`                      | Neither rejects, or both reject with first error offsets at most 50 bytes apart (or `javac` gives none) |
| `false_positive`             | Vlie reports a parse error on a file `javac` accepts and no allowlist entry withholds every such error  |
| `allowlisted_false_positive` | As `false_positive`, but an allowlist entry withholds every Vlie parse error (`REQ-7852`)               |
| `false_negative`             | Vlie reports no parse error on a file `javac` rejects                                                   |
| `position_mismatch`          | Both reject and the first error offsets are more than 50 bytes apart                                    |

`corpus check` prints the files of `false_positive` and of
`allowlisted_false_positive` (each with the allowlist `match` that lists
it, the entry `Allowlist::find_entry` returns), so a listed file is
never hidden. A file `javac` accepts is listed with an exact-path entry,
never with a prefix entry that could also cover a valid file.

The 50-byte tolerance is a reporting threshold on files both parsers
reject; it never excuses a parse error on a file `javac` accepts
(`REQ-8080`). `false_positive` fails the check, so no Java file `javac`
accepts may carry a Vlie parse error unless the allowlist lists it with
a reason (`REQ-8078`). `false_negative` and `position_mismatch` are
counted and listed in the report without failing the check.

### Allowlist

`Allowlist::load`
(`crates/tools/vlie-source-conformance-corpus/src/corpus/check/report.rs`)
reads `tests/corpus-allowlist.json` (`REQ-3718`):

```json
{
  "schema_version": 1,
  "entries": [
    {
      "match": "<exact-path-or-prefix-object>",
      "unit": null,
      "suppress": ["diagnostics:J15016"],
      "reason": "<required explanation>"
    }
  ]
}
```

- `match` is either a non-empty exact path string or
  `{ "prefix": "..." }` (non-empty) relative to `tests/.cache/` with
  forward slashes and the language root (`java/` or `kotlin/`). Each
  path component must be nonempty and cannot be `.` or `..`. A prefix
  can end in `/`, including the root alone.
- `unit` optionally restricts an entry to one `SourceUnit.name`.
- `suppress` is a non-empty list whose entries are `"diagnostics"` or
  `"diagnostics:<CODE>"` (for example `"diagnostics:J15016"`).
- Exact-path entries take precedence over prefix entries regardless of
  definition order; among entries of the same kind, the first defined
  wins (`REQ-3709`).
- `Allowlist::load` returns an error, and `corpus check` exits non-zero
  before scanning, when the file is unreadable, fails strict schema
  validation (`schema_version` must be `1`, `entries` is required,
  unknown fields are rejected, `match`/`suppress`/`reason` must be
  non-empty and valid), or holds an entry whose `reason` is missing,
  empty, or whitespace-only (`REQ-3708`); a broken allowlist never
  degrades into an empty one.
- After checking, `Allowlist::warn_stale` prints a warning to stderr for
  every entry whose `match` matched no project in the scan although the
  scan covered its path (`REQ-3710`). A scoped run
  (`corpus check <path>`) distinguishes single-file scopes (exact
  equality against that file path, plus prefix entries covering that
  file) from directory scopes (entries under the directory or prefixes
  covering it), so entries elsewhere in the corpus — including files
  sharing a filename prefix such as `A.java.java` when checking `A.java`
  — are never reported as stale.
- Confirmed intentionally invalid upstream files are listed with a
  `reason` so triage never treats their diagnostics as false positives
  (`REQ-7852`, `REQ-3713`).

### JSON report (`schema_version: 4`)

The text report lists at most 25 read errors, panics, `javac` false
positives, unit failures, and diagnostic codes, and 50 files with
diagnostics. Each list is headed by its total and ends with the number
of entries it leaves out. The JSON report holds every entry.

`write_json_report` writes pretty-printed JSON with:

- `schema_version`: `4`.
- `totals`: `projects`, `projects_skipped`, `units`, `units_skipped`,
  `read_errors`, `panics` (unit panics plus HIR panics), `failed_units`,
  `diagnostics`, `diagnostics_suppressed`, `diagnostic_files`,
  `diagnostic_error_files`, `opt_in_diagnostics`,
  `opt_in_diagnostic_files`, `hir_functions`, `hir_panics`,
  `hir_unexpected_missing`, `hir_arena_violations`, `javac_compared`,
  `javac_false_positives`, `javac_allowlisted`, `javac_false_negatives`,
  `javac_position_mismatches`.
- `projects[]`: `path`, `language`, `units[]`, `unit_panics[]` and
  `hir_panics[]` (each `{ path, unit, stage, reason }`),
  `hir_functions`, `hir_unexpected_missing`, `hir_arena_violations`,
  `javac`
  (`{ outcome, vlie_position, javac_position, javac_key, allowlist_entry }`
  for a compared Java file, otherwise `null`), `skipped_reason`.
- `units[]`: `name`, `language`, `diagnostics[]`
  (`{ stage, code, message, start, end }`, `stage` one of `lexer`,
  `parser`, `syntax_analysis`, `hir_lowering`), `diagnostics_suppressed`
  (diagnostics withheld by an allowlist entry, summed into
  `totals.diagnostics_suppressed`), `first_parse_error`,
  `parse_errors_allowlisted`, `error_nodes`, `roundtrip_failure`,
  `structural_failures[]`, `skipped_reason`
  (`"unsupported language: ..."`).

## Failure paths

Invalid CLI arguments, unreadable configuration files, missing
toolchains, or unavailable external tools return structured non-zero
exit statuses and actionable error messages rather than panicking.
Partial workspace or per-file failures isolate the failing unit and
report diagnostics cleanly.
