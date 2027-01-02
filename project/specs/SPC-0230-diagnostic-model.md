---
id: SPC-0230
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1245,
    REQ-1246,
    REQ-1249,
    REQ-1250,
    REQ-1251,
    REQ-1252,
    REQ-3415,
    REQ-3417,
    REQ-3418,
    REQ-3419,
    REQ-3420,
    REQ-3421,
    REQ-3422,
    REQ-3423,
    REQ-3424,
    REQ-3432,
    REQ-3433,
    REQ-7713,
  ]
---

# Diagnostic model and phase ownership

## Status

| Property                | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Owning crates / modules | `crates/base/vlie-diagnostics/src/diagnostics/` (`diagnostic.rs`, `descriptor.rs`, `keymap.rs`, `kind.rs`, `category.rs`, `meta/mod.rs`, `severity.rs`), `crates/syntax/vlie-syntax/src/positioning.rs`, `crates/syntax/vlie-parse-queries/src/queries.rs`, `crates/frontend/vlie-hir-queries/src/lib.rs`, `crates/frontend/vlie-hir-model/src/source_map.rs`, `crates/frontend/vlie-declaration-resolution/src/import_map.rs`, `crates/infer/vlie-inference-bodies/src/lib.rs`, `crates/infer/vlie-inference-context/src/context/positions.rs`, `crates/analysis/vlie-cfg-queries/src/flow_diagnostics.rs`, `crates/analysis/vlie-cfg-queries/src/initializers.rs`, `crates/analysis/vlie-analysis/src/` (`composition.rs`, `composition/javac.rs`, `semantic.rs`, `hir.rs`, `module_graph/diagnostics.rs`, `external.rs`, `compilation.rs`, `configuration.rs`, `class_files.rs`), `tests/crates/vlie-gold/src/diag.rs`, `crates/app/vlie-lsp-protocol/src/diagnostics.rs` |

The unified `Diagnostic` type, static descriptor table, range trimming,
Java positioning rules, desugared-construct range resolution,
single-pass message interpolation, per-file and compilation-level phase
queries, and gold-test format are implemented across the crates listed
above.

## Scope

This specification defines the unified `Diagnostic` representation, the
static descriptor table and four severity levels, range positioning,
related locations, `DiagnosticTag` metadata, message rendering, phase
ownership across all analysis stages, and the gold-test format. The code
naming scheme and catalog contract live in `SPC-0780`; composition,
deduplication, and suppression live in `SPC-0240`; linting policy lives
in `SPC-0250`; code actions live in `SPC-0370`; CLI output schemas live
in `SPC-0760`; and LSP pull/push delivery lives in `SPC-0262`. Which of
its codes may change between releases is set by `SPC-0785`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Diagnostic type and context

Every pipeline stage reports diagnostics through the single owned
`Diagnostic` struct in
`crates/base/vlie-diagnostics/src/diagnostics/diagnostic.rs` (REQ-1245).
No syntax node or token ever crosses a Salsa query boundary.

```rust
// crates/base/vlie-diagnostics/src/diagnostics/diagnostic.rs
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
 pub kind: DiagnosticKind,
 pub range: rowan::TextRange,
 pub args: Box<[SmolStr]>,
 pub context: Option<Box<DiagnosticContext>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiagnosticContext {
 pub expected_tokens: Box<[SyntaxKind]>,
 pub related: Box<[RelatedInformation]>,
 pub suppression_at: Option<rowan::TextSize>,
 pub counterpart: Option<Counterpart>,
 pub javac_stage: Option<JavacStage>,
 pub reported_at: Option<rowan::TextSize>,
 pub checked_at: Option<rowan::TextSize>,
 pub before_attribution: bool,
 pub replacement: Option<TextReplacement>,
}

pub struct TextReplacement {
 pub range: rowan::TextRange,
 pub text: SmolStr,
 pub title: SmolStr,
 pub names: Box<[TypeName]>,
}

pub struct TypeName {
 pub at: u32,
 pub fqn: SmolStr,
 pub import: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedInformation {
 pub file: FileId,
 pub range: rowan::TextRange,
 pub message: SmolStr,
}
```

- `DiagnosticKind` is a flat `Copy` enum covering every stage's
  taxonomy; each variant maps to a stable code string, variant name, and
  message template via `code`, `name`, and `message` (REQ-1246).
- `args` carries positional template arguments for `{0}`, `{1}`, and so
  on, and is empty for static messages.
- `context` is boxed and `None` for most diagnostics so common
  diagnostics stay compact. Builders (`with_expected_tokens`,
  `with_related`, `with_suppression_at`, `with_counterpart_of`,
  `with_javac_stage`, `with_reported_at`, `with_checked_at`,
  `with_before_attribution`, `with_replacement`) allocate it on demand.
  `replacement` holds the rewrite a `quickfix` code action applies when
  the analysis already computed it, as owned text and the range it
  replaces, the title the editor shows and the types the text names by
  their simple names, each with whether it needs an import; it is no
  part of the message. An occurrence may carry the counterpart of
  another descriptor when its Vlie code expresses a more precise
  condition or repair than the compiler warning. Kotlin annotation
  suppression reads that counterpart in place of its descriptor's
  compiler names (REQ-3427).
- Constructors:
- `Diagnostic::new(kind, range)` and
  `Diagnostic::with_args(kind, range, args)` debug-assert
  `!range.is_empty` (REQ-3405).
- `Diagnostic::at_point(kind, offset)` constructs an empty range at
  `offset` for missing tokens or EOF where no source token exists.
- `Diagnostic::of_compilation(kind, args)` constructs an empty range at
  offset `0` for position-less compilation-level diagnostics, which
  `vlie-analysis` wraps in
  `CompilationDiagnostic { module: Option<SmolStr>, diagnostic: Diagnostic }`.
- **Design rationale**: Configuration, suppression, CLI/LSP/SARIF
  output, and gold tests all key off `DiagnosticKind` codes; per-stage
  error types would require lossy conversions at every consumer. Placing
  `Diagnostic` in `vlie-diagnostics` makes it available to every stage
  while keeping `salsa` out of `vlie-core`.
- **Cost**: Adding a diagnostic edits `vlie-diagnostics`, triggering
  downstream rebuilds, and every `Diagnostic` carries one empty
  `Option<Box<DiagnosticContext>>` pointer when no extras are attached.

### Static descriptor table and severity levels

All built-in diagnostics are declared once in the static `diagnostics!`
macro table in `crates/base/vlie-diagnostics/src/diagnostics/kind.rs`,
below every analysis crate and computed by no Salsa query (REQ-3415,
REQ-3417).

Each table entry specifies, in this order:

- Variant identifier (`name`), code string (`code`), and message
  template (`message`).
- Mandatory compiler counterpart (`counterpart`):
  `=> javac["key", ...]`, `=> kotlinc["NAME", ...]`, or `=> vlie_only`.
  An entry without one doesn't compile, and a `javac` or `kotlinc` list
  names at least one key, so every descriptor either mirrors named
  compiler keys or states that no compiler reports its condition
  (REQ-3417). Java descriptors name bare `javac` keys (without
  `compiler.err.` or `compiler.warn.`); Kotlin descriptors in
  compiler-rule themes `00`–`39` name K2 FIR diagnostic factories, with
  `SYNTAX` for grammar recovery that kotlinc reports through its
  syntax-error factory, and both suffixed names (`_WARNING`, `_ERROR`)
  for a factory kotlinc reports at a level that depends on a language
  feature.
- Optional level (`level = Error | Warning | Information | Hint`,
  default `Error`), or a feature-gated level
  `level = Warning => Error @ "Feature"`, which becomes
  `LevelRule::Gated { feature, before, after }` (`level_rule`, default
  `LevelRule::Fixed(Severity::Error)`).
- Optional `tag = Unnecessary | Deprecated` (`tag`, default `None`).
- Optional `lint = "<category-or-flag>"` (`javac_lint`, default `None`),
  naming the `javac` lint category (such as `"unchecked"`,
  `"deprecation"`, `"always"`, or a compiler flag like `"-Xdoclint"` or
  `"-XDfind=diamond"`), followed by `mandatory`
  (`mandatory_javac_warning`, default `false`) for a warning `javac`
  reports as mandatory, which `-nowarn` leaves in place: the
  `deprecation` category except `J15017`, which `javac` logs as a plain
  warning, the `removal`, `unchecked`, and `preview` categories, and
  `J30003` (`sun.proprietary`). `javac_lint_at` gives the category in
  one version of `javac`, for a warning that a release moved to another.
- Optional `default = off` (`enabled_by_default`, default `true`) for a
  diagnostic reported only once a build option or the configuration
  turns it on: every `javac` warning whose lint category `javac` 25
  keeps off with no `-Xlint` option, every option-gated diagnostic
  (`-Xdoclint`, `-XD*`), the preview-only warnings `J27022` and
  `J33052`, every `kotlinc` warning reported only under `-Wextra`
  (`K20003`, `K29001`–`K29006`) or only through its experimental
  checkers (`K32002`, `-Xuse-fir-experimental-checkers`), the liveness
  advice `J50002` and `J50003`, the declared-type advice
  `J43001`–`J43006`, and the library-call advice `J54001`–`J54006`.
- Optional `doclint = "syntax" | "missing" | "reference"`
  (`doclint_group`, default `None`) for a diagnostic `javac` reports
  only under `-Xdoclint`: `syntax` for the 18 comment-parser errors
  `J28001`–`J28018`, `missing` for the warnings `J28019`–`J28022` and
  `reference` for `J28023`–`J28033`.
- Optional
  `stage = Options | Lexer | Parser | Syntax | Attribution | Flow | Modules`
  (`javac_stage`, default `None`), overriding the default `javac` stage
  implied by the emitting query.
- Optional `suppress = [Tool: "name", ...]` (`suppression_names`,
  default empty), declaring neutral Vlie synonyms
  (`SuppressionTool::Vlie`) and foreign-tool suppression names
  (`ErrorProne`, `NullAway`, `CheckerFramework`, `Pmd`, `SpotBugs`,
  `Sonar`, `Detekt`, `Ktlint`, `Diktat`, `Eclipse`, `AndroidLint`,
  `Semgrep`, `DeepSource`, `Checkstyle`) indexed lazily in
  `SuppressionIndex`
  (`crates/base/vlie-diagnostics/src/diagnostics/suppression_index.rs`).
- Optional `params = ["name": Bool | Int | String | List, ...]`
  (`params`, default `&[]`), declaring the `RuleParamSpec` schema of
  typed per-rule parameters accepted in `[lint.rules."<code>"]`.
  `DiagnosticKind::from_code` resolves a code string back to its
  built-in `DiagnosticKind` so `.vlie.toml` parsing can validate
  built-in rule parameters against `params`.

Additional metadata is derived statically in
`crates/base/vlie-diagnostics/src/diagnostics/meta/mod.rs`:

- `category` uses the descriptor’s explicit `theme` when present.
  Otherwise `Category::from_mm` maps the original `MM` digits to a
  compiler rule, advisory or internal theme. `Category::Custom(SmolStr)`
  carries custom category names outside the built-in numeric bands.
- `language`: derived from the leading `J` (Java) or `K` (Kotlin) code
  prefix. Java and Kotlin codes are never shared (REQ-3402).
- `default_severity`: calls `level_rule.base`, the level with no
  language feature enabled. `level(feature_enabled)` resolves the level
  for a file's enabled features.
- `configurable_at(base)`: returns `false` for `Category::Internal`, for
  the stale project-model notice `J33063` and for a compiler error, a
  `base` of `Error` with a non-`VlieOnly` counterpart and no
  `-`-prefixed option flag; it returns `true` for every non-Error level,
  `Counterpart::VlieOnly` diagnostics, and option-gated compiler errors
  such as `-Xdoclint`. `configurable` is
  `configurable_at(default_severity)`. A feature-gated descriptor is
  therefore configurable in a file where the feature is off (its level
  is `Warning`) and fixed in a file where the feature is on (its level
  is `Error`) (REQ-3418, REQ-3425).
- A suppression matches the exact Vlie code of a diagnostic configurable
  at `base`. Java `@SuppressWarnings` also matches `javac_lint` through
  `suppressed_by_lint_or_code` (with `"synchronization"` as an alias for
  `"identity"` and exceptions for `"text-blocks"` and `"always"`,
  REQ-3434), `"all"` for configurable `Counterpart::VlieOnly`
  diagnostics, and declared suppression names and tool forms via
  `SuppressionIndex` (`REQ-7140`). Kotlin `@Suppress` also matches names
  in `Counterpart::Kotlinc` ignoring ASCII case through
  `suppressed_by_kotlinc_or_code` (`REQ-3427`), kotlinc's severity names
  `"warnings"` and `"infos"` in lower case, `"all"` for configurable
  `Counterpart::VlieOnly` diagnostics, and declared suppression names
  and tool forms case-sensitively. For a diagnostic not configurable at
  `base`, `suppressed_by_kotlinc_or_code` matches only the kotlinc names
  of the invisible-access errors `K04002`, `K04003`, and `K04004`, of
  `K13005` (`KAbstractMemberNotImplemented`) and of `K15001`
  (`KOptInUsageError`). `// noinspection` matches Vlie codes and
  declared `Vlie` or `AndroidLint` names through `suppressed_by_comment`
  (`REQ-1268`), and `@SuppressLint` and XML `tools:ignore` match Vlie
  codes and declared `AndroidLint` issue IDs through
  `suppressed_by_android_lint`. `suppressed_by_marker` requires a
  configurable `Counterpart::VlieOnly` diagnostic. A foreign marker
  matches declared names belonging to its tool, and a Vlie marker uses
  the comment vocabulary. An unnamed marker covers all eligible
  diagnostics for its tool. Every matcher uses the per-file base level
  to decide configurability.

`javac_default_lint(category, release, preview)` in `meta/mod.rs`
describes `javac`'s lint categories rather than Vlie's descriptors:
whether `javac` 25 enables a category with no `-Xlint` option at a
release and preview setting (`dep-ann` from release 9, `strictfp` from
release 17, `preview` only while preview is off, and `always`,
`requires-transitive-automatic`, `opens`, `module`, `removal`,
`identity`, `incubating`, and `options` always).
`vlie_salsa::LintOptions` starts a compilation's `-Xlint` set from it,
and a unit test holds every `javac_lint` descriptor's `default = off` to
it (a warning is on exactly when `javac` 25 enables its category with no
`-Xlint` option, except the preview-only warnings).

#### Kotlin language features and per-file levels

`KOTLIN_FEATURES` (`crates/base/vlie-core/src/kotlin_features.rs`) lists
every Kotlin language feature a descriptor's level depends on, with the
language version that turns it on by default (`None` while no released
version does); a unit test fails when a `LevelRule::Gated` descriptor
names a feature outside it or isn't a Kotlin descriptor.
`KotlinFeatures` is a `Copy` bit set of the features a compilation turns
on or off by name, parsed from kotlinc's `-XXLanguage:+Feature` /
`-XXLanguage:-Feature` arguments (the last one naming a feature wins),
and `TargetVersions::kotlin_features` carries it per file through the
`LanguageVersions` Salsa input.
`TargetVersions::kotlin_feature_enabled(feature)` is `true` when the
feature is turned on by name, or on by default at the file's Kotlin
language version and not turned off by name.

`vlie_salsa::diagnostic_level(db, file, kind)` returns a descriptor's
level in a file before configuration. A `LevelRule::Fixed` descriptor
reads nothing, so asking records no Salsa dependency; only a
`LevelRule::Gated` descriptor reads the file's `LanguageVersions`. Every
per-file consumer resolves levels through it:
`vlie_salsa::check_enabled` (which decides configurability from the
file's level before reading the configuration), suppression filtering in
`vlie_analysis::all_diagnostics`, `vlie check`'s reported severities and
exit status, and the language server's published severities.
Compilation-level diagnostics (`compilation_level`,
`compilation_level_by`) resolve from the compilation's versions or the
descriptor's default level. In the language server, file stages and
delivery share the file's workspace folder configuration, while
compilation gates and build descriptor delivery use the configurations
of the folders the compilation has files in (`SPC-0266`).

`K01066` (`KWrappedLhsInAssignment`, kotlinc
`WRAPPED_LHS_IN_ASSIGNMENT_WARNING` / `WRAPPED_LHS_IN_ASSIGNMENT_ERROR`)
is declared
`level = Warning => Error @ "ForbidParenthesizedLhsInAssignments"`.

`Severity` (`crates/base/vlie-diagnostics/src/diagnostics/severity.rs`)
defines the four LSP `DiagnosticSeverity` levels in severity order:
`Error`, `Warning`, `Information`, and `Hint` (REQ-3424).
`SeverityOverrides::resolve_in(kind, base, origin)` resolves the
effective severity of a diagnostic whose level before configuration is
`base`, in a file of `SourceOrigin::Written` or `Generated` (`resolve`
is the written case): a diagnostic not configurable at `base` resolves
to `base` in every file; a configurable one is `None` in a generated
file unless `[lint].generated` is on, and in a file `[lint].exclude`
selects; otherwise the tiers apply in precedence order: the file's
`[[lint.overrides]]` settings (`SPC-0770`), per-code disable, per-code
override, per-category disable, per-category override, `[lint.groups]`
(language-scoped or `xlint:` group > tier group > broad group, with the
more severe level winning on same-tier overlap and `"off"` losing to any
level), `[lint].enabled = false` (for `Counterpart::VlieOnly` only),
`[lint].severity`, then `base`.
`vlie_salsa::FileDiagnosticsConfig::resolve(db, kind, base, origin)`
applies it to a file's configuration
(`DiagnosticsConfig::resolve_severity` for a written file no path glob
selects).

Default-level coverage across the descriptor table, which
`default_levels_cover_the_recorded_pairs` in
`tests/crates/vlie-diagnostics-tests/tests/it/model.rs` records exactly:

| Language | `Error`   | `Warning` | `Information`              | `Hint`                 |
| -------- | --------- | --------- | -------------------------- | ---------------------- |
| Java     | Populated | Populated | 1 (`J50001 UnusedImport`)  | 2 (`J43006`, `J54006`) |
| Kotlin   | Populated | Populated | 1 (`K50001 KUnusedImport`) | None                   |

### Ranges, related locations, and tags

#### Ranges

A diagnostic's range starts at the first character of a significant
token and ends at the last character of one, never inside whitespace or
a comment (REQ-3419). The CST retains its leading-trivia attachment, and
`all_diagnostics` runs `trim_ranges`
(`crates/analysis/vlie-analysis-symbols/src/lib.rs`) using
`vlie_parse_queries::positioning::significant_range` against the file's
memoized `full_cst`:

- Leading and trailing trivia are trimmed from every diagnostic range
  and from every same-file related location.
- Ranges containing no significant token (such as an unterminated block
  comment) or empty point ranges (`Diagnostic::at_point`,
  `Diagnostic::of_compilation`) are returned unchanged.
- A debug assertion (`is_significant`) rejects any range that starts or
  ends in trivia.
- Composition trims ranges after collecting stage diagnostics, keeping
  Rowan's trivia-attachment rule and the CST gold files intact. Kotlin's
  crate-local diagnostic tests call the same trimming function.

Stage emitters also apply construct-specific positioning helpers from
`crates/syntax/vlie-syntax/src/positioning.rs` so Java ranges cover the
erroneous construct and contain `javac`'s reported position:

- `declaration_header`: from the first modifier or declaration keyword
  through the end of the declaration's name, excluding annotations.
- `declaration_keyword`: the introducing keyword past modifiers
  (`class`, `interface`, `record`, etc.).
- `clause_range` / `clause_keyword`: from `extends`, `implements`, or
  `permits` through the end of the clause list.
- `catch_clause_header`: from `catch` through `)`.
- `member_selection`: widens a selected member name to include its
  preceding `.` and any explicit type arguments between the two.
- `javac_expression_position`: computes `javac`'s tree position (such as
  the binary operator in `a + 1;` for `J01073`). An expression recovery
  left out stands at the next token, or at the end of the file.

When the erroneous construct does not enclose `javac`'s reported offset
(for example, a modifier error `javac` reports at the declaration name,
or a syntax error it reports at the token after a construct), the
emitter keeps the construct as `range` and records `javac`'s offset via
`Diagnostic::with_reported_at`. Where `javac`'s parser stands when it
makes a check on a construct it has read is no such offset:
`Diagnostic::with_checked_at` records it, only to order the errors of a
parse (`SPC-0240`). `Diagnostic::with_before_attribution` records that
`javac` makes a check before it attributes the tree it reports at, only
to choose the error kept at a position (`SPC-0240`). No output format
shows either.

For synthetic or desugared expressions (such as a `for` loop's
`iterator` or `next`, destructuring `componentN` or field access,
try-with-resources `close`, the call or access inside a Kotlin safe
call, or the block around a Kotlin `when` that declares its subject),
`InferenceContext::expr_range` intentionally stays empty because callers
use emptiness to detect synthetic expressions. Diagnostic emitters
instead call `InferenceContext::expr_diagnostic_range`
(`crates/infer/vlie-inference-context/src/context/positions.rs`), which
checks `expr_range`, falls back to `BodySourceMap::report_site`
(`crates/frontend/vlie-hir-model/src/source_map.rs`), and then walks
`Call` and `FieldAccess` receiver chains and `LocalRef` ->
`binding_range` so every diagnostic highlights real, actionable source
text rather than an invisible zero-width synthetic position (REQ-3405).

#### Related locations

Conflict diagnostics carry secondary locations in
`DiagnosticContext::related` (REQ-3420). Cross-file locations are
resolved through `vlie_hir_queries::decl_name_ranges(db, file)`
(`crates/frontend/vlie-hir-queries/src/lib.rs`), a memoized query
mapping item-tree `FileAstId`s to trimmed declaration name ranges so
`ItemTree` stays range-free. Emitters attaching related locations:

- `J05002` attaches the first declaration in the same file.
- `J13004`, `J13005`, and `J13007` attach the overridden method when its
  declaring type is in workspace source.
- `J24011` (`PossibleThisEscape`) attaches call-chain locations paired
  with `javac`'s `possible.this.escape.location` diagnostics.

#### Tags and consumer propagation

`DiagnosticTag` (`Unnecessary` and `Deprecated`) is a descriptor field
in `kind.rs` (REQ-3421, REQ-3432):

- `tag = Unnecessary` is set on redundant/unreachable/unused codes
  including `J20001`, `J15017`, `J15018`, `J29002`, `J29003`, `J29004`,
  `J29006`, `J31008`, `J31012`, `J31017`, `J31018`, `J31019`, `J50001`,
  `K50001`, `K12012`, `K09018`, and `K20003`.
- `tag = Deprecated` is set on `J25040`, `J25041`, `J30001`, and
  `J30002`.
- CLI `json` and `sarif` formatters
  (`crates/app/vlied-output/src/output.rs`) emit `tags` and
  `relatedInformation` (and `json` also emits `reportedAt` when
  `reported_at != range.start`).
- `vlie-lsp/src/diagnostics.rs` emits the descriptor's optional
  `Unnecessary` or `Deprecated` tag, a `codeDescription` link to the
  diagnostic page and `relatedInformation` for resolvable related source
  ranges in the negotiated encoding.

### Messages

- Centralizing message templates in the descriptor table rather than
  formatting at emitting sites guarantees one canonical message per code
  and prevents gold-file churn from ad-hoc call-site rewordings.
- `Diagnostic::message(&self) -> Cow<'static, str>` borrows the static
  template without allocating when `args` is empty, and otherwise
  performs a single forward pass substituting `{0}`, `{1}`, ...
  literally so an argument containing `{1}` is never re-expanded
  (REQ-3423). Unmatched placeholders remain literal.
- `vlie-lsp/src/diagnostics.rs` provides `markdown_message` when the LSP
  client negotiates Markdown markup, wrapping interpolated arguments in
  code spans and escaping template text (REQ-9877).
- Lexer and parser messages are static (REQ-1249), with the exception of
  `J00033` (`IllegalCharForEncoding`, emitted by `lexer_diagnostics`
  with hex bytes and encoding name) and syntax-stage `J01087`
  (`JRestrictedTypeNotAllowed`).

### Phase ownership

A diagnostic's current theme classifies the problem by subject, never by
detecting phase: one phase emits codes across multiple themes and one
theme collects codes from multiple phases (REQ-3413, REQ-3407). There is
no separate lint phase; an advisory diagnostic is simply one with
`Counterpart::VlieOnly` emitted by the stage that holds its facts.

```mermaid
flowchart LR
 L["lexer_diagnostics (vlie-parse-queries)"] --> SYN["syntax_diagnostics (vlie-parse-queries)"]
 P["full_cst.errors (vlie-parse-queries)"] --> SYN
 SC["syntax_check_diagnostics (vlie-parse-queries)"] --> SYN
 SYN --> ALL["all_diagnostics (vlie-analysis)"]
 R["resolution_diagnostics (vlie-name-resolution)"] --> ALL
 T["type_diagnostics (vlie-inference-bodies)"] --> ALL
 F["file_flow_diagnostics (vlie-cfg-queries)"] --> ALL
 S["semantic_diagnostics (vlie-analysis)"] --> ALL
 H["hir_diagnostics (vlie-analysis)"] --> ALL
 M["module_diagnostics (vlie-analysis)"] --> ALL
 E["external::file_diagnostics (vlie-analysis)"] --> ALL
 ALL --> OUT["CLI (vlie check) & LSP (vlie-lsp)"]
 COMP["compilation_diagnostics & class_file_diagnostics (vlie-analysis)"] --> OUT
```

#### Per-file queries composed by `vlie_analysis::all_diagnostics`

| Phase              | Crate                   | Query                                           | Configurable                            | Notes                                                                                                                                                                                                                                                                                                                                           |
| ------------------ | ----------------------- | ----------------------------------------------- | --------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Lexer              | `vlie-parse-queries`    | `lexer_diagnostics`                             | No                                      | Lexical errors plus Java undecodable byte sequences (`J00033`)                                                                                                                                                                                                                                                                                  |
| Parser             | `vlie-parse-queries`    | `parser_diagnostics` (diet) / `full_cst.errors` | No (exceptions in `syntax_diagnostics`) | `parser_diagnostics` serves background indexing; `syntax_diagnostics` reads `full_cst.errors` through `full_parser_diagnostics`, config-gates `K12012`, and downgrades `J01083` to `J01098` below Java 21                                                                                                                                       |
| Syntax analysis    | `vlie-parse-queries`    | `syntax_check_diagnostics`                      | Per code                                | Single-pass CST checks over `full_cst`; combined with lexer + parser errors in `syntax_diagnostics` with `JavacStage` tags                                                                                                                                                                                                                      |
| Name resolution    | `vlie-name-resolution`  | `resolution_diagnostics`                        | Per code                                | Reads `file_import_map(db, file).diagnostics`                                                                                                                                                                                                                                                                                                   |
| Type and inference | `vlie-inference-bodies` | `type_diagnostics`                              | Per code                                | Aggregates implicit-return, Kotlin type-parameter misuse, per-body `inference` (functions + Java field initializers), and Kotlin member delegates                                                                                                                                                                                               |
| Flow analysis      | `vlie-cfg-queries`      | `flow_diagnostics` / `file_flow_diagnostics`    | Per code                                | Per-body CFG reachability, return completeness, switch exhaustiveness, definite assignment, finality, capture, Java and Kotlin liveness (`J50002`/`J50003`, `K29001`–`K29004`), Java field init (`java_field_init_diagnostics`), Java class initializer liveness (`J20002`, `J20001`), and Kotlin non-local jumps (`K19010`/`K19011`, `K19009`) |
| Semantic analysis  | `vlie-analysis`         | `semantic_diagnostics`                          | Per code                                | Single-pass multiplexed CST walk over resolved declarations (`SemanticContext`), including Java processor plugin reports (`J33058`–`J33060`)                                                                                                                                                                                                    |
| HIR analysis       | `vlie-analysis`         | `hir_diagnostics`                               | Per code                                | Surfaces lowering diagnostics from `BodySourceMap::diagnostics` (e.g., `J90002`/`K90002`) and runs `builtin_hir_checks` and `builtin_hir_file_checks`                                                                                                                                                                                           |
| Module analysis    | `vlie-analysis`         | `module_diagnostics`                            | Per code                                | Java JPMS cross-module checks over `module_graph(db)`                                                                                                                                                                                                                                                                                           |
| External captures  | `vlie-analysis`         | `external::file_diagnostics`                    | Per code                                | File-positioned build `javac` annotation-processor diagnostics while the file's `ContentHash` matches                                                                                                                                                                                                                                           |

#### Compilation-level queries (position-less)

| Phase                          | Crate           | Query                                          | Configurable | Notes                                                                                                                    |
| ------------------------------ | --------------- | ---------------------------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------ |
| Configuration advisories       | `vlie-analysis` | `configuration_diagnostics`                    | Per code     | Classpath incompleteness per root and aggregated missing platform libraries per workspace (SPC-1833)                     |
| Compilation options & captures | `vlie-analysis` | `compilation_diagnostics`, `werror_diagnostic` | Per code     | Build-module `javac` option validation, processor discovery, captured position-less processor diagnostics, and `-Werror` |
| Class-file reader notes        | `vlie-analysis` | `class_file_diagnostics`                       | Per code     | Bytecode-level warnings/errors from completed class files (`J33048`–`J33052`, `J33056`–`J33057`)                         |

Ownership invariants:

- **Structural placement**: Filing purely structural checks in
  `vlie-parse-queries` syntax analysis keeps each rule next to the CST
  model that decides it so structural checks do not depend on CFG or
  type-inference stages.
- **Use-site versus declaration-level symbols**: Unresolved use-site
  symbols belong to type inference (`vlie-inference-bodies`), matching
  `javac`'s `Attr` phase, while declaration-level resolved checks belong
  to `vlie-analysis::semantic`.
- **Theme-cohesion exception**: Single-unit CST checks that belong to a
  cohesive semantic theme (such as `J24005` in
  `semantic/java/construction.rs`, and `J25013` and single-unit JPMS
  checks in `semantic/java/modules.rs`) may live in
  `vlie-analysis::semantic` provided `vlie-parse-queries` does not
  duplicate them (REQ-1252).
- Semantic stages emit diagnostics paired with absorbing recovery values
  (`ResolvedName::Error`, `TypeKind::Error`) so sibling code continues
  analyzing (REQ-3408).
- A semantic layer never re-emits a condition that syntax analysis
  already detects (REQ-1252).
- When two stages can detect the same root cause, the analyzer reports
  it once (REQ-7713). For Java, `all_diagnostics` runs all stages
  permitted by the per-file availability cap (`SPC-0240`), matching
  `javac --should-stop=ifError=FLOW` for uncapped files and deduplicates
  to one `Error` per `reported_at` position (`SPC-0240`). For Kotlin, a
  syntax error drops no other stage's diagnostics (`REQ-1209`).
- `flow_diagnostics` tracks enclosing loop and lambda frames in Kotlin
  bodies and reports `K19010` (`KNonLocalBreakInNonInlineLambda`) or
  `K19011` (`KNonLocalContinueInNonInlineLambda`) when a jump crosses a
  non-inline-transparent lambda boundary.

### Gold format

Diagnostics gold files under `tests/diagnostics/<lang>/<MM-slug>/`
contain `## Source` and `## Diagnostics` only (REQ-9406). Each row is
formatted by `vlie_gold::diag::format_row`
(`tests/crates/vlie-gold/src/diag.rs`):

```text
{code:<8} {name:<35} {message:<50} {range:<12} "{text}"
```

```text
## Diagnostics
 (count: 1)
J19001 JBreakOutsideSwitchOrLoop 'break' outside switch or loop 3:9..3:15 "break;"
```

- Ranges are `line:column..line:column`, 1-based from the top of the
  fixture, columns counted in Unicode scalar values, with an exclusive
  end.
- The block lists every stage's diagnostics from `all_diagnostics`,
  sorted by `(range.start, range.end)`, with `(count: 0)` for a clean
  file (REQ-1251).
- When `diag.reported_at != diag.range.start`, an indented
  `reported <line>:<col>` line follows the row.
- Each related location follows as an indented
  `related <start>..<end> "<message>"` line (or `bytes <start>..<end>`
  if the related file is not embedded).
- `tests/pipeline/**` golds use the same `## Diagnostics` rows followed
  by per-layer sections.
- The `vlie-testsuite` harness
  (`tests/crates/vlie-testsuite/tests/diagnostics.rs` and
  `tests/it/counterparts.rs`) also verifies inline expectations, rejects
  trivia-anchored ranges, enforces fresh pinned `javac` verdicts on
  Java-only fixtures, and checks Java counterpart key, line, and range
  containment.

### Adding a diagnostic

1. Allocate the code and document its rule, conditions, message,
   detection, emission stage, and recovery in its theme specification
   under `project/specs/` (REQ-1250).
2. Add one descriptor entry to `diagnostics!` in
   `crates/base/vlie-diagnostics/src/diagnostics/kind.rs` with its code,
   compiler counterpart (or `vlie_only`), message template, and any
   non-default `theme`, `level`, `tag`, `lint`, `mandatory`, `default`,
   `doclint`, or `stage`. A configurable diagnostic's check asks
   `vlie_salsa::check_enabled` before it runs, raises
   `vlie_runtime::counters::record_check` only when it runs, and has a
   fixture in `tests/crates/vlie-testsuite/tests/disabled_checks.rs`
   (REQ-3915).
3. Emit it from the stage its `Emission` line names using
   `Diagnostic::new`, `Diagnostic::with_args`, `Diagnostic::at_point`,
   or `Diagnostic::of_compilation`, using
   `vlie_parse_queries::positioning` helpers for range selection and
   attaching `with_related` or `with_reported_at` where required. Pair
   semantic failures with `ResolvedName::Error` or `TypeKind::Error`.
4. Add gold fixtures under `tests/diagnostics/<lang>/<MM-slug>/`
   covering each listed rule condition (REQ-9433) and regenerate `.gold`
   sidecars with
   `UPDATE_EXPECT=1 cargo test --workspace --test diagnostics -- <MM-slug>`.

## Failure paths

- **Semantic recovery**: A semantic failure emits a diagnostic and
  returns an absorbing error value rather than panicking (`SPC-0200`).
- **Empty range guard**: `Diagnostic::new` and `Diagnostic::with_args`
  panic via `debug_assert!` on empty ranges (REQ-3405); point
  diagnostics and compilation-level diagnostics explicitly use
  `Diagnostic::at_point` and `Diagnostic::of_compilation`.
- **Panics and recursion limits**: An analysis panic caught at a
  diagnostic stage or unit boundary becomes `J90001`/`K90001`
  (`Category::Internal`), and exceeding `vlie_runtime::depth::MAX_DEPTH`
  emits `J90002`/`K90002` (REQ-9888, REQ-9889).
- **HIR integrity**: `vlie_hir_queries::validate_body`
  (`crates/frontend/vlie-hir-queries/src/lib.rs`) checks arena index
  bounds and that every `Expr::SafeCall` targets an `Expr::Call` or
  `Expr::FieldAccess` on lowered bodies for testing and verification
  (`SPC-0610`). `vlie check --strict` reports structural violations on
  stderr as a failed run with exit `2` (`SPC-0750`).
