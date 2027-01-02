---
id: SPC-0240
artifact: spec
status: live
revised: 2026-12-30
states:
  [
    REQ-1209,
    REQ-1228,
    REQ-1265,
    REQ-1267,
    REQ-1268,
    REQ-1269,
    REQ-1270,
    REQ-1272,
    REQ-1273,
    REQ-3427,
    REQ-3434,
    REQ-5351,
    REQ-5352,
    REQ-7140,
    REQ-8740,
    REQ-8742,
    REQ-8743,
    REQ-8765,
    REQ-9767,
    REQ-9787,
  ]
---

# Diagnostic composition, deduplication, and suppression

## Status

| Property                | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented** — per-file composition, deduplication, config and feature-level gating, source suppression, multi-compilation merging, and panic isolation are implemented                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| Owning crates / modules | `crates/analysis/vlie-analysis/src/composition.rs` (`all_diagnostics`), `composition/javac.rs` (javac's passes), `crates/analysis/vlie-analysis-suppression/src/suppression.rs` (`suppressions`, `is_suppressed`), `crates/analysis/vlie-analysis/src/driver.rs` (`diagnostics_for`, `diagnostics_for_streaming`, `diagnostics_resuming`), `crates/base/vlie-salsa/src/lib.rs` (`check_enabled`), `crates/base/vlie-salsa/src/inputs.rs` (`DiagnosticsConfig`), `crates/base/vlie-diagnostics/src/baseline.rs` (`Baseline`), `crates/app/vlie-lsp-protocol/src/diagnostics.rs`, `crates/app/vlie-lsp-session/src/delivery.rs`, `crates/app/vlie-lsp-protocol/src/registration.rs`, `crates/ide/vlie-ide-diagnostic-reports/src/lib.rs` (reporting) |

Core per-file composition (`vlie_analysis::all_diagnostics`), Java
`javac`-aligned syntax-error mark filtering and one-Error-per-position
deduplication, unlimited per-file reporting, configuration and
compiler-option gating (`vlie_salsa::check_enabled`), source suppression
(`@SuppressWarnings`, Java `@Deprecated` and `@deprecated`, `@Suppress`,
`@file:Suppress`, `// noinspection`, same-line markers, and Checkstyle
ranges), multi-compilation view merging, and unit-level panic isolation
are implemented across the crates listed above.

## Scope

This specification defines how Vlie composes per-stage diagnostic
queries into one deterministic diagnostic list per file, applies
deduplication, configuration gating, source suppression, and
multi-compilation view merging, and isolates analysis panics. The
`Diagnostic` struct, descriptor table, and stage ownership live in
`SPC-0230`; code naming lives in `SPC-0780`; `.vlie.toml` configuration
parsing lives in `SPC-0770`; and LSP pull/push transport lives in
`SPC-0262`.

## Boundary

Per-file diagnostic composition lives in `vlie-analysis`:

```rust
// crates/analysis/vlie-analysis/src/composition.rs
pub fn compute_file_diagnostics(db: &dyn Db, file: SourceFile, level: AvailabilityLevel) -> DiagnosticReport;

pub fn all_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]>;

// crates/analysis/vlie-analysis-suppression/src/suppression.rs
#[salsa::tracked(lru = 128, returns(clone))]
pub fn suppressions(db: &dyn Db, file: SourceFile) -> Arc<[Suppression]>;
```

`vlie check` and `vlie lsp` use the analysis driver (`SPC-0130`) to
collect a report for each source view. `compute_file_diagnostics`
returns ordered diagnostics, a `partial` flag for interrupted work, and
a `capped` flag for a reduced per-file level. `all_diagnostics` requests
full availability and returns the resulting diagnostic list. Both
consumers resolve each view's per-file base level via
`vlie_salsa::diagnostic_level` and display severity via
`FileDiagnosticsConfig::resolve` with the view's
`vlie_salsa::source_origin`, and merge the views of each physical file.
During startup, the editor uses the stages available at the current
level.

## Behaviour

### Per-file composition pipeline

The steps that decide what a user sees run in one order, the first six
in `vlie-analysis` for each view and the rest in
`vlie-ide-diagnostic-reports` for each file:

1. The language's own passes: for Java, javac's syntax-error rules, one
   report per feature, and one report per missing source-path class.
2. The incomplete-classpath filter and the default-build filter.
3. The configuration and compiler-option gate (`check_enabled`).
4. Source suppression.
5. For Java, one Error per position.
6. Internal errors of failed stages, then the sort by range.
7. The configured severity and its floor, then the merge of views.
8. The baseline.

Suppression precedes the per-position rule, so a suppressed finding
never hides another. The baseline is last, so it records and matches
what the steps before it leave. A baseline entry therefore never matches
a finding that configuration or a source suppression removes.

Each condition has one emitter. Composition has no pass that drops a
finding because another stage reported the same one: two equal findings
stay two, which the gold files show and
`tests/crates/vlie-testsuite/tests/it/single_emitter.rs` rejects,
outside the fixtures it lists in which the compiler itself reports one
place more than once.

```mermaid
flowchart TD
 IN["SourceFile"] --> SP{"Source-path file?"}
 SP -- "Yes" --> EMPTY["Return empty Arc"]
 SP -- "No" --> COLLECT["Collect stages: syntax, resolution, types, flow, semantic, hir, modules, external"]
 COLLECT --> TRIM["trim_ranges (significant_range + sort syntax prefix)"]
 TRIM --> LANG{"Language?"}
 LANG -- "Java" --> JPASS["place_not_a_statement, drop_syntax_errors_javac_drops, keep_first_use_of_each_feature, keep_first_source_path_miss"]
 LANG -- "Kotlin / .kts" --> FILTER["Classpath-incomplete & default-build filters"]
 JPASS --> FILTER
 FILTER --> FINISH["finish: check_enabled, then suppressions, then Java 1-Error-per-position"]
 FINISH --> REPORT["StageFailures::finish: append internal errors, stable sort by (start, end)"]
```

The caller decides which files reach composition: only files a
`DiagnosticScope` (`vlie_ide_diagnostic_reports`, `SPC-0220`) admits, as
open, explicitly requested, or closed with a prior report, are composed,
and `syntax_diagnostics` is never computed for any other file.

`compute_file_diagnostics` composes the memoized stage queries outside
Salsa. It collects syntax at `OpenFilesParsed`, adds resolution at
`FullyParsed`, and includes the remaining stages at `FullSemantic`.

Diagnostic composition emits a collection span for each actual
composition, including when its component stage memos are warm. Each
memoized stage emits its own analysis span only on execution.

**Per-file availability cap (`REQ-8742`)**: A full CST with a saturated
parse-error list (100 or more recorded errors, since the parser
suppresses further emissions) or a full-parse query taking more than
five seconds caps the requested level at `OpenFilesParsed`. Both the
parse and syntax caps thus select only `syntax_diagnostics`. The
effective level is the minimum of the requested level and the cap.
Actual full-parse execution records elapsed time through database-owned
instrumentation outside Salsa state, including execution requested by
declaration hashing and other features. A slow observation is retained
for the file and content hash across memo hits, snapshot clones and
database rebuilds. An edited content hash does not match the retained
observation, and file removal drops it. Untracked diagnostic composition
and scheduling consult the observation; neither tracked results nor
tracked control flow depend on time. The workspace availability stays
unchanged. The composition guard returns an empty report for `Lexical`
and source-path-only requests before measuring a full parse.

1. **Source-path guard**: A file read only from a build module's source
   path is compiled by no compilation and receives an empty, complete
   report.
2. **Stage aggregation**: Concatenates the successful results from
   `syntax_diagnostics`, `resolution_diagnostics`, `type_diagnostics`,
   `file_flow_diagnostics`, `semantic_diagnostics`, `hir_diagnostics`,
   `module_diagnostics`, and `external::file_diagnostics` in fixed
   order. No stage reads another stage's diagnostics.
3. **Range trimming (`vlie_analysis_symbols::trim_ranges`)**: Trims
   every diagnostic range and same-file related range to significant
   tokens (`vlie_parse_queries::positioning::significant_range`),
   debug-asserts `is_significant`, and sorts the syntax prefix by
   `(range.start, code)` so lexer errors precede parser errors at the
   same offset.
4. **Independent stages**: In Java and Kotlin alike, no stage hides
   another stage's findings (REQ-1209, REQ-5351). A body with a type
   error keeps its flow errors, and a failed parse below the per-file
   cap runs resolution, typing, and flow on the recovered tree. A
   cascade is absorbed where it starts, by a recovery node
   (`Expr::Missing`, `TypeRef::Error`) or an error value
   (`ResolvedName::Error`, `TypeKind::Error`), and composition drops
   nothing because a syntax error is present (REQ-5352, `SPC-0200`).
   kotlinc analyzes a file with syntax errors the same way. Its command
   line hides the warnings of a compilation that has an error unless
   `-Xreport-all-warnings` is set, and Vlie reports them.
5. **Java composition passes**:

- **Reference policy**: The composed list matches
  `javac --should-stop=ifError=FLOW`, measured by the oracle under that
  stop policy (REQ-9767). A module-graph error does not stop class
  analysis. Matching `javac --should-stop=ifError=FLOW` rather than
  `javac`'s default stop avoids hiding real errors (such as missing
  returns, definite-assignment errors, or later classes in the same
  file) in ways that depend on file order or which mistake comes first
  and would flicker in an editor. Four passes apply:
- `place_not_a_statement`: sets `reported_at` on `J01073`
  (`JNotAStatement`) to `javac_expression_position(&expr)` so inner name
  errors are not shadowed by per-position deduplication.
- `drop_syntax_errors_javac_drops` (REQ-9787): walks the
  `Error`-severity syntax findings in javac's report order: those of the
  parse (`JavacStage` `Lexer`, `Parser` and `Syntax`) before the
  `Attribution` ones, each by the offset javac's parser stands at, then
  by rank, then by `range.start`. The offset is `checked_at` for a check
  on a construct already read and `reported_at.max(range.start)` for any
  other finding. `Lexer` findings rank first, an error found where it is
  reported second, and one found later third; of the checks made at one
  token, the innermost construct's, which starts last, comes first.
  Where the parser found a `;` missing before that token, the checks
  come right before it, because javac makes them before it looks for the
  `;`, as in `var a = 1, b = 2` without one. Two rules drop a finding. A
  `Syntax` error is dropped if its position is at or before the mark,
  and every `Lexer` or `Syntax` error, dropped or not, sets the mark to
  its position: `reported_at` for a check on a construct already read,
  else `range.start`. The mark holds back `J00017` too, a `Lexer`
  finding that javac's parser makes, and that finding sets the mark to
  its `reported_at`, so the parts of `1.2.3.4` are one fault. `Parser`
  and `Attribution` findings neither read nor move the mark. A finding
  of any stage is dropped if one kept before it has its `reported_at`,
  because javac's log keeps one error per offset. In a compilation unit,
  the end of the file stands past every lexer error before it, so a file
  that ends after an illegal character, an unclosed comment or an
  unclosed literal reports `J01053` beside it; after a module
  declaration, where javac expects nothing but the end, it isn't
  reported. (In `syntax_diagnostics`, lexer findings default to
  `JavacStage::Lexer`, parser errors to `JavacStage::Syntax`, and CST
  checks to `JavacStage::Attribution`, and a token a CST check finds
  missing yields to a parser error at the same offset.)
- `keep_first_use_of_each_feature`: keeps only the first occurrence per
  `(code, feature_name)` for single-report Java version gates,
  preferring syntax-stage detections over later stages.
- `keep_first_source_path_miss`: keeps `J06010`
  (`SourceFileWithoutClass`) once per compilation scope
  (`same_compilation` over `CompilationScope`: recorded compilation,
  else build module, else workspace, excluding source-path files) per
  class, preferring declaration signatures over bodies and earlier files
  eligible for full semantic analysis in workspace order. Capped earlier
  files do not suppress a later eligible finding.

1. **Project-context filters**:

- **Incomplete classpath**: For files and compilation views marked in
  `db.classpath_completeness`, drops unresolved-symbol and
  missing-import-target diagnostics on the incomplete view, including
  missing on-demand packages and missing static-import owners, while
  complete sibling compilation views of the same file retain full
  diagnostics. The input marks catch-all files, convention-detected
  sources in Maven or Gradle workspaces with no loadable synced model,
  and synced compilation views whose model is incomplete (`SPC-0150`).
  Syntax and structural diagnostics remain active.
- **Unbuilt files (`REQ-9760`)**: For files excluded by
  `db.default_build`, drops the diagnostics whose level in the file
  (`vlie_salsa::diagnostic_level`) is `Error`, a warning that a language
  feature makes an error included, and keeps the others. Such a file
  never counts as the earlier file of `keep_first_source_path_miss`.

1. **Finalization (`finish`)**:

- Debug-asserts strict language separation (only `J*` codes for Java,
  only `K*` codes for Kotlin/KotlinScript).
- **Configuration and option gating**: Retains diagnostics where
  `vlie_salsa::check_enabled(db, file_id, d.kind)` holds, respecting
  `.vlie.toml` `[lint.*]`, `--min-severity`, per-compilation `javac`
  options (`-Xlint`, `-XD*`, `-Xdoclint`, `-nowarn`), and
  per-compilation kotlinc arguments (`-Wextra`, which `-nowarn`
  silences). Configurable checks also gate themselves early in their
  owning stage to avoid wasted work.
- **Source suppression**: Evaluates `suppressions(db, file)` and drops
  matching diagnostics using each diagnostic's per-file base level
  (`vlie_salsa::diagnostic_level(db, file_id, d.kind)`), so a
  feature-gated diagnostic is suppressible only in files where its base
  level is configurable.
- **Java one-Error-per-position deduplication (REQ-1272)**: Retains at
  most one `Error`-severity diagnostic per `d.reported_at` offset,
  keeping the earliest stage's error (syntax first). One check comes
  before the attribution of the tree it reports at
  (`Diagnostic::before_attribution`): the `return` of a value to a
  `void` method or lambda target. Its error is kept over every error at
  that offset but one of `javac`'s lexer or parser (`JavacStage`
  `Lexer`, `Parser` or `Syntax`), whichever stage of Vlie found the
  other. An initializer, argument, condition, operand or thrown value is
  attributed before its check, so it keeps the value's own error. The
  choice drops errors and reorders none. Among the syntax stage's own
  errors at one offset, one found there stays before one about a
  construct that starts earlier, as `J01006` for a missing name before
  `J01077` for its declaration. Warnings are not collapsed, and doclint
  errors (`doclint_group`) are neither collapsed nor hide another error,
  as `javac` reports them outside its `Log` check.
- **No per-file count cap (REQ-1273)**: Composition imposes no
  diagnostic count limit; the parser's own error budget (`REQ-1745`) is
  the sole bound. `javac`'s `-Xmaxerrs` and `-Xmaxwarns` count across a
  whole compilation in `javac`'s class-queue and stage order, which a
  per-file composition cannot reproduce without coupling each file's
  diagnostics to unrelated files, while arbitrary per-file caps drop
  real findings on large files (for example, more than 1,000 warnings)
  and cause stage-order-dependent error eviction. The project model
  therefore ignores `-Xmaxerrs` and `-Xmaxwarns`, `DiagnosticsConfig`
  carries no per-file cap, and delivery bounding or pagination belongs
  in `vlie-lsp` rather than per-file composition.

1. **Report assembly (`StageFailures::finish`)**. Appends internal
   errors for recovered panics after the compiler filters. It stably
   sorts all findings by `(d.range.start, d.range.end)`, preserving
   stage order on ties (`REQ-9893`).

### Suppression

`suppressions(db, file)` is a memoized per-file query in
`crates/analysis/vlie-analysis-suppression/src/suppression.rs` with an
LRU capacity of 128 that returns an `Arc<[Suppression]>`. When the
file's final basename carries a case-insensitive `.xml` extension
(`Path::extension()`), the query scans the raw text in a single pass via
`suppression/xml.rs` for `tools:ignore` attributes without parsing a
Java or Kotlin syntax tree; dotless names such as `xml` are not treated
as XML. For Java and Kotlin files, the query walks the file's full
syntax tree once through `suppression/annotations.rs` (annotations and
Java deprecations) and `suppression/comments.rs` (line comments,
same-line markers, and Checkstyle ranges). Each record holds a
`TextRange` scope, a `Box<[SmolStr]>` of names, and a
`SuppressionSource` that selects the vocabulary. No syntax node leaves
the query.

An annotation suppresses by the class it names and not by its text: the
name is resolved in the scope it stands in, through imports, import
aliases and type aliases, to `java.lang.SuppressWarnings`,
`kotlin.Suppress`, `java.lang.Deprecated`, or
`android.annotation.SuppressLint`. A class's members aren't in scope in
its own annotations (`SPC-0600`), so an annotation class it declares
doesn't change what they name. A project class of the same simple name
suppresses nothing, and neither does a type alias of one or of no class.
Any other name that resolves to no class counts by its text when it is
written unqualified or with the annotation's own package, so that a file
without a classpath keeps its suppressions. A Java annotation covers the
declaration it annotates: a record component's and a parameter's own
covers that component or parameter, one after a method's type parameters
covers the method, and one that ends a file covers nothing. The names
are the argument's constant values: a literal, a constant, a
concatenation, an array, and Kotlin's spread, named, vararg and
`arrayOf` forms. The query therefore depends on the declarations and
bodies that hold those constants, and an edit there computes it again.

| Mechanism                                   | Scope                                                           | Matched names                                                                                                                                                                                                 |
| ------------------------------------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Java `@SuppressWarnings`                    | Owning declaration                                              | Vlie code, javac lint category (including `synchronization` for `identity`), `"all"` for configurable `vlie_only` checks, or any declared suppression name and tool form (`REQ-1267`, `REQ-3434`, `REQ-7140`) |
| Java `@Deprecated` or Javadoc `@deprecated` | Deprecatable type, method, constructor, field, or enum constant | `deprecation`                                                                                                                                                                                                 |
| Kotlin `@Suppress`                          | Annotated declaration or expression                             | Vlie code, kotlinc counterpart name, `"all"` for configurable `vlie_only` checks, or any declared suppression name and tool form (`REQ-1267`, `REQ-3427`, `REQ-7140`)                                         |
| Kotlin `@file:Suppress`                     | Entire file when the annotation is at the file root             | Vlie code, kotlinc counterpart name, `"all"` for configurable `vlie_only` checks, or any declared suppression name and tool form                                                                              |
| Kotlin `@get:Suppress` or `@set:Suppress`   | Explicit getter or setter on the annotated property             | Vlie code, kotlinc counterpart name, `"all"` for configurable `vlie_only` checks, or any declared suppression name and tool form                                                                              |
| Kotlin `@property:Suppress`                 | Annotated property declaration                                  | Vlie code, kotlinc counterpart name, `"all"` for configurable `vlie_only` checks, or any declared suppression name and tool form                                                                              |
| Kotlin `@param:Suppress`                    | Annotated primary constructor parameter                         | Vlie code, kotlinc counterpart name, `"all"` for configurable `vlie_only` checks, or any declared suppression name and tool form                                                                              |
| Kotlin `@setparam:Suppress`                 | Explicit parameter of the annotated property's setter           | Vlie code, kotlinc counterpart name, `"all"` for configurable `vlie_only` checks, or any declared suppression name and tool form                                                                              |
| Java or Kotlin `@SuppressLint`              | Annotated declaration, expression, or use-site target           | Vlie code or declared `AndroidLint` issue ID (`REQ-7140`)                                                                                                                                                     |
| XML `tools:ignore="<ids>"`                  | Annotated XML element from opening `<` through closing `</tag>` | Vlie code or declared `AndroidLint` issue ID, comma-separated (`REQ-7140`)                                                                                                                                    |
| `// noinspection <names>`                   | Immediately following line                                      | Vlie codes and declared `Vlie` or `AndroidLint` names, separated by commas or whitespace (`REQ-1268`, `REQ-7140`)                                                                                             |

Same-line comments `// NOPMD`, `// NOSONAR`, `// nosemgrep`,
`// skipcq`, and `// vlie:ignore` cover the line containing the comment.
Foreign markers select configurable Vlie-only diagnostics with a
declared name belonging to PMD, SonarQube, Semgrep, or DeepSource,
respectively. A colon followed by comma- or whitespace-separated rule
IDs restricts matching to those declared names, including PMD
`PMD.<Rule>` and SonarQube `squid:S…` aliases for declared bare PMD
rules and `java:S…` keys, respectively. Text after a foreign marker
without a colon is a reason. `// vlie:ignore` accepts the same names as
`// noinspection`; without names it covers every configurable Vlie-only
diagnostic on the line. `// CHECKSTYLE:OFF` begins a Checkstyle-only
range through the line before `// CHECKSTYLE:ON`, or through the end of
the file if there is no closing marker. Marker spellings and rule names
are case-sensitive. Only line-comment tokens are interpreted. Compiler
mirrors and non-configurable diagnostics stay visible under all markers.

The Java category names `text-blocks` and `always` leave those warnings
visible. A line ends at a line feed, a carriage return, or both.

Declared suppression names come from each descriptor's `suppress` field
in `crates/base/vlie-diagnostics/src/diagnostics/kind.rs` (`SPC-0780`)
and are resolved through a static `LazyLock` index (`SuppressionIndex`
in `crates/base/vlie-diagnostics/src/diagnostics/suppression_index.rs`)
built once from `DiagnosticKind::ALL`; files with no suppressions never
touch it. Annotation matching supports exact declared names plus
tool-specific forms: Checker Framework `checker` and `checker:key`, PMD
`PMD` and `PMD.<Rule>`, SonarQube `java:S…`, `kotlin:S…`, `squid:S…`
(aliased to `java:S…`), `javasecurity:S…`, and `javabugs:S…`, detekt
1.x/2.x `RuleName`, `detekt:RuleName`, `detekt.RuleName`, and the rule's
declared `detekt:<ruleset>:RuleName` (rejecting other rule sets), ktlint
`ktlint:standard:<rule>`, diktat `<RULE_NAME>` and `diktat`, Eclipse
warning tokens (`static-access`, `resource`, `restriction`), Checkstyle
check names, and Android Lint issue IDs. `"all"` in `@SuppressWarnings`
and `@Suppress` silences every configurable `Counterpart::VlieOnly`
diagnostic in scope and leaves javac and kotlinc compiler-mirror
warnings visible, matching JDK 25 `javac` and `kotlinc`.

Kotlin annotations compare names in `Counterpart::Kotlinc` ignoring
ASCII case. `"warnings"` and `"infos"`, in lower case, silence each
diagnostic with a kotlinc counterpart whose per-file base level is
`Warning` or `Information`. Vlie codes, `"all"`, and all declared Vlie
and foreign-tool suppression names match case-sensitively. A missing
accessor, missing setter parameter, or unsupported use-site target gives
the annotation no suppression scope.

`is_suppressed(suppressions, diagnostic, base)` tests whether a matching
scope contains `diagnostic.suppression_offset()`. A scope excludes its
end offset, so the declaration right after it isn't covered. This offset
defaults to the range start. Emitters can override it with
`Diagnostic::with_suppression_at`. For example, `J13018` on an interface
or abstract method override uses the enclosing class so a class-level
suppression applies (REQ-3434).

A diagnostic configurable at the file's base level can be suppressed. A
Kotlin `@Suppress` also silences the invisible-access errors `K04002`,
`K04003`, and `K04004` (`INVISIBLE_REFERENCE`, `INVISIBLE_SETTER`) and
`K13005` (`ABSTRACT_MEMBER_NOT_IMPLEMENTED`,
`ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED`,
`ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY`,
`INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR`) and the opt-in usage error
`K15001` (`OPT_IN_USAGE_ERROR`) by their kotlinc names alone: kotlinc
compiles code that suppresses them, as libraries do to use another
module's `internal` declarations or proxy interfaces whose methods are
satisfied at runtime. Their Vlie codes, `"all"`, every other source
suppression mechanism, and `.vlie.toml` leave them visible.
`INVISIBLE_MEMBER` is no kotlinc diagnostic and silences nothing.
Internal diagnostics and all other compiler errors remain visible,
including feature-gated diagnostics whose resolved base level is a
compiler error. Unmatched names have no effect (REQ-3427, REQ-8765).

### Multi-compilation merging, availability gating, and consumer filtering

- **Multi-compilation views**: When one file belongs to multiple
  compilations, `vlie_ide_diagnostic_reports` resolves each view's base
  level (`vlie_salsa::diagnostic_level`) and configured severity with
  `vlie_salsa::source_origin` before deduplicating identical findings.
  The most severe view supplies the reported diagnostic and its fixes. A
  finding reported by a subset of views carries their compilation
  labels.
- **Consumer severity resolution**: CLI batch, watch, and LSP use the
  shared service reporting functions. They apply
  `FileDiagnosticsConfig::resolve` and the configured severity floor,
  dropping disabled findings. LSP selects the configuration from the
  containing workspace folder (`SPC-0266`). A compilation or class-file
  finding carries its severity from the check that emits it, which reads
  the configurations of the files it speaks for (`SPC-0250`). When
  several compilations of a module report the same finding, the merged
  one has the most severe level of theirs, so a compilation without the
  finding has no say in its level or in whether it meets the floor. The
  service includes completed class-file findings and `-Werror` from CLI
  analysis; open-file LSP delivery uses compilation-option findings.
  When a working set is active (`REQ-9907`), `report_compilations`
  filters module-owned compilation findings (compiler options, completed
  class-file findings, and `-Werror`) through the caller's working-set
  admission predicate before descriptor grouping, while preserving
  workspace-level configuration advisories (`J33061` and `J33062`);
  multi-root workspaces unwrap root-qualified module keys to their model
  module IDs before matching against the owning folder's selection.
- **Baseline suppression (`REQ-1269`)**: After consumer severity
  resolution and multi-compilation merging, `vlie check` (including
  `--watch`) and `vlie lsp` filter recorded occurrences from delivered
  source and compilation reports using the shared `Baseline` matcher
  carried on `DiagnosticsConfig` (`SPC-0760`, `SPC-0770`). In
  `vlie check`, `--baseline <FILE>` overrides `[lint].baseline`. Because
  `all_diagnostics` and `check_enabled` do not read
  `DiagnosticsConfig::baseline`, editing the baseline file updates
  delivered diagnostics without invalidating memoized analysis results.
- **LSP availability gating (`SPC-0262`)**: For clients supporting
  dynamic capability registration,
  `vlie-lsp-protocol/src/registration.rs` registers
  `textDocument/diagnostic` once `AvailabilityLevel::FullSemantic` is
  reached. `file_diagnostics_from_reports` renders the driver's per-view
  reports.

## Failure paths

- **Stage panic isolation (`REQ-1228`, `REQ-9888`)**. The untracked
  composer runs each available stage under its own panic boundary. A
  panicking stage contributes one first-line `J90001` or `K90001` naming
  the failed stage, and the composer runs the usual merge passes on the
  surviving findings. A panic in post-processing preserves the findings
  accumulated so far and adds an internal error for diagnostic
  post-processing. The composer appends internal errors after compiler
  filtering, suppression, and deduplication, then sorts the combined
  list. A report with a recovered panic is partial.
- **Unit fallback (`SPC-0130`)**. The driver also catches panics outside
  the stage boundaries and gives the affected unit a partial report.
  Both boundaries use the same cancellation probe on
  `salsa::Cancelled::PropagatedPanic`: a pending write or a stale lazy
  source load (`Db::has_stale_load`) cancels the work. An ordinary or
  propagated panic without cancellation uses fixed diagnostic text and
  sends the panic payload to the log.
- **Cancellation**. A local cancellation or a pending write causes
  `diagnostics_for` and `diagnostics_for_streaming` to return
  `DriverError::Cancelled`. The streaming callback may already have
  received a prefix in schedule order. `diagnostics_resuming` lets the
  other units finish the round and retries the batch on the next
  available snapshot.
- **Non-configurable compiler errors**: Hard compiler errors
  (`!kind.configurable_at(base)`) cannot be disabled or downgraded by
  `.vlie.toml` or source suppressions (`SPC-0100`), except that a Kotlin
  `@Suppress` silences `K04002`–`K04004`, `K13005` and `K15001` by their
  kotlinc names.
