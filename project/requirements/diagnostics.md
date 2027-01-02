---
artifact: requirements
topic: diagnostics
revised: 2026-12-31
---

# Diagnostics requirements

## REQ-0511

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

The header of an implemented, final diagnostic card MUST show the full
code followed by the name with no separator, as in `## J03001 Name`.

## REQ-0512

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

A reserved diagnostic card MUST show the pending marker, as in `J03NNN`,
and carry a `> **Reserved.**` note giving the reason it is deferred.

## REQ-0513

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs,
  tests/crates/vlie-testsuite/tests/it/main.rs]

Diagnostic codes MUST be defined in
`crates/base/vlie-diagnostics/src/diagnostics/`, with each descriptor in
the `diagnostics!` table in `kind.rs` and derived metadata in
`meta/mod.rs`.

## REQ-0514

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/main.rs]

Diagnostic messages MUST interpolate arguments as `{0}`, `{1}` and so on
through `Diagnostic::with_args`.

## REQ-0515

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Each diagnostic MUST be emitted from the stage its card's **Emission**
line names: `vlie_parse_queries`, `vlie_resolve`,
`vlie_inference_bodies`, `vlie_cfg_queries` or `vlie_analysis`.

## REQ-0518

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  crates/tools/vlie-xtask-verify/src/verify.rs]

The diagnostics gold harness MUST run each fixture as its own test,
named by its path from the workspace root. Scoped verification MUST run
every affected diagnostic filter and omit filters already covered by
another selected filter.

## REQ-0520

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

When a diagnostic is sound only with a real standard library, its card
MUST stay reserved with that reason.

## REQ-0523

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A diagnostics gold fixture MUST live at
`tests/diagnostics/<lang>/<MM-slug>/<Name>.<lang>` with its gold sidecar
at `<Name>.<lang>.gold`, where `<MM-slug>` names the semantic area the
fixture exercises.

## REQ-1245

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/base/vlie-diagnostics/src/diagnostics/mod.rs]

Every pipeline stage MUST report diagnostics through the one
`Diagnostic` type defined in `vlie-diagnostics`.

## REQ-1246

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs]

Every `DiagnosticKind` variant MUST map to a stable code string, a
variant name, and a human-readable message.

## REQ-1249

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Lexer and parser diagnostic messages MUST NOT interpolate runtime
values; only semantic diagnostics carry dynamic names, types, and
candidates.

## REQ-1250

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/base/vlie-diagnostics/src/diagnostics/mod.rs]

Every new diagnostic MUST be documented in the Diagnostics Reference
before it ships.

## REQ-1251

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/base/vlie-diagnostics/src/diagnostics/mod.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

A full-pipeline gold file MUST list the diagnostics of every stage in
one `## Diagnostics` block sorted by byte offset, showing `(count: 0)`
for a clean file.

## REQ-1252

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/it/single_emitter.rs,
  crates/base/vlie-diagnostics/src/diagnostics/mod.rs]

A semantic layer MUST NOT emit a diagnostic for a condition the syntax
analysis already detects.

## REQ-1265

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a more specific diagnostic at the same location explains the root
cause of another, the service layer MUST drop the less specific
diagnostic.

## REQ-1267

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_suppressed-on-declaration.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_suppressed-for-file.kt,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_suppression_annotation.java,
  tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs]

When a containing declaration carries `@Suppress("code")` in Kotlin or
`@SuppressWarnings("code")` in Java, the service layer MUST NOT report a
configurable diagnostic matching that Vlie diagnostic code inside that
declaration.

Vlie codes select individual diagnostics. Annotations also accept
compiler names under REQ-3427 and REQ-3434, which can select multiple
Vlie diagnostics.

## REQ-1268

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/diagnostics/java/50-unused-code/UnusedLocalVariable_suppressed_by_foreign_names.java,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_kotlinc-name-on-declaration.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_suppressed-by-comment.kt,
  tests/diagnostics/kotlin/46-nullness/PlatformTypeCoercion_suppressed_by_foreign_names.kt,
  tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs,
  tests/crates/vlie-analysis-tests/tests/split_regression.rs]

When the line immediately before a diagnostic's line holds a
`// noinspection <names>` comment, the service layer MUST NOT report a
configurable diagnostic on the diagnostic's line that matches any listed
Vlie code, declared `Vlie` suppression name, or declared `AndroidLint`
issue ID. The comment MUST NOT match javac lint categories, kotlinc
names, `"all"`, or other foreign-tool names.

## REQ-1269

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-project-tests/tests/it/model_api/lint.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_project_config.rs,
  tests/crates/vlie-lsp-tests/tests/it/delivery.rs,
  tests/crates/vlie-tests/tests/it/baseline_cli.rs]

When `DiagnosticsConfig` names a baseline file, the service layer MUST
NOT report a diagnostic the baseline records as pre-existing.

## REQ-1270

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/diagnostic_availability_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/counts.rs]

The service layer MUST compute each diagnostic phase only once the
availability level that phase needs is reached.

## REQ-1272

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/NotAStatement_unresolved_name_at_the_same_position.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocProvidesInvalid.java]

Vlie MUST report at most one Error-severity diagnostic per Java source
position javac reports at, keeping the one of the earliest stage, the
lexer's and the parser's before every later stage's.

javac's `Log` reports one error per file and offset
(`Log.shouldReport`), and a syntax error at a position hides the
follow-on errors there.

A diagnostic javac's doclint reports, one of `-Xdoclint`, is outside
this rule: it neither hides another error nor is hidden, because javac
reports `dc.invalid.uses` and `dc.service.not.found` at one position.

## REQ-1273

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/diagnostic_availability_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs,
  crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

Vlie MUST report every diagnostic its stages find for a file, with no
limit on their number, other than the parser's own per-file cap of 100
syntax errors.

javac's `-Xmaxerrs` and `-Xmaxwarns` limit what one compilation prints,
counted across its files in the order javac reports them, so no per-file
limit reproduces them, and a per-file limit drops findings javac
reports: vavr's `API.java` has 1,694
`leaks.not.accessible.not.required.transitive` warnings, and Vlie
previously truncated them at 1,000.

## REQ-3400

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A finalized diagnostic code MUST NOT change meaning or be reassigned
within a major version.

## REQ-3402

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs]

A Java diagnostic and a Kotlin diagnostic MUST NOT share a code, and the
analyzer never merges or deduplicates them across languages even when
they describe an analogous condition.

## REQ-3403

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A diagnostic's `NN` sequence number MUST be assigned within its category
only when the diagnostic is implemented and finalized; until then its
card shows the pending marker.

## REQ-3405

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/WrongReceiverThroughSafePropertyAccess.kt,
  tests/diagnostics/kotlin/10-type-inference/IncompatibleInferenceBounds_safe-call-forwarded-bound.kt,
  tests/crates/vlie-testsuite/tests/it/main.rs]

A diagnostic's range MUST NOT be empty; a diagnostic on a desugared
construct with no source text of its own is reported on the nearest
CST-backed ancestor.

## REQ-3406

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

When a finalized diagnostic condition is split or merged, the catalog
MUST keep the old code as deprecated and add new codes, and the
surfacing layer maps both during the transition.

## REQ-3407

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Every diagnostic card MUST record its `Emission:`, either as a model
by-product of a named model-building query or as an analysis in a named
checker.

## REQ-3408

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

One root cause MUST produce exactly one diagnostic while analysis
continues for every sibling, with resolution failures yielding
`ResolvedName::Error` and type failures yielding `TypeKind::Error`.

## REQ-3409

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A diagnostic in the `Internal` category (the `90` to `99` band) MUST NOT
be shown to users.

## REQ-3410

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/smoke.rs]

Each severity SHOULD map to an LSP `DiagnosticSeverity` and a CLI exit
contribution as Error to `Error` (1) and non-zero, Warning to `Warning`
(2) and zero by default, Suggestion to `Information` (3) and zero, and
Hint to `Hint` (4) and zero.

## REQ-3411

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

`DiagnosticKind::category` MUST NOT return `Internal` or `Custom` for a
built-in diagnostic; `Custom(String)` is reserved for Starlark extension
rules.

## REQ-3412

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/diagnostics/kotlin/01-syntax/WrappedLhsInAssignment_forbid_feature.kt]

When a declaration carries `@Suppress("<code>")` in Kotlin or
`@SuppressWarnings("<code>")` in Java, or the line immediately before a
statement holds `// noinspection <code>`, the analyzer MUST NOT report
that diagnostic code on the annotated declaration or commented statement
when the diagnostic is configurable.

Annotations and `// noinspection` comments MUST NOT suppress
non-configurable diagnostics—namely internal diagnostics and
default-enabled error-level diagnostics that mirror hard compiler
errors—because silencing a hard error would allow `vlie check` to pass
code that cannot compile. The one exception is the kotlinc names by
which a Kotlin `@Suppress` silences invisible-access and
abstract-member-not-implemented errors (REQ-3427), because kotlinc
compiles that code. A Vlie code and every other mechanism leave those
errors visible.

## REQ-3413

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A diagnostic's `MM` category MUST name the semantic kind of problem it
reports, independent of the stage that detects it.

## REQ-3415

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs]

Each diagnostic's code, name, message, category, default level, default
state and suppression names MUST be defined in exactly one place in the
source.

## REQ-3416

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs]

The identifier a user writes in configuration or suppression for a
diagnostic MUST stay the same when the diagnostic's default level or
theme changes.

## REQ-3417

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs]

Each diagnostic MUST declare its language, its default level, whether it
is on by default, whether a user may change its level, and the compiler
diagnostic it corresponds to or that it has none.

## REQ-3418

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_diagnostics_tests.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_detected_versions.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/versions.rs,
  tests/crates/vlied-tests/tests/it/diagnostics_engine.rs,
  tests/diagnostics/kotlin/01-syntax/WrappedLhsInAssignment.kt,
  tests/diagnostics/kotlin/01-syntax/WrappedLhsInAssignment_forbid_feature.kt]

A diagnostic's default level MUST be able to depend on the language
version and language features of the file it reports on.

## REQ-3419

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A diagnostic's range MUST start at the first character of a significant
token and end at the last character of one, never inside whitespace or a
comment.

A range that starts in the trivia before a construct reports it on the
previous line; on javac's examples that misplaced 56 errors.

## REQ-3420

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-inheritance-java-tests/tests/it/inheritance.rs]

A diagnostic about a conflict between two source locations, such as an
override and the method it overrides or a redeclaration and the first
declaration, MUST carry the second location in its relatedInformation.

## REQ-3421

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A diagnostic that marks unused or redundant code MUST carry the
DiagnosticTag Unnecessary, so an editor can fade the code.

## REQ-3422

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A diagnostic's message MUST state only the problem, with the symbols and
types involved, leaving out fix advice and specification citations,
because a fix belongs to a `quickfix` CodeAction and a citation to the
diagnostic's `codeDescription`.

The reviewer of the change that adds or edits a message judges it.

## REQ-3423

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Rendering a diagnostic's message MUST insert each argument's text
exactly once and unchanged, even when the argument itself contains a
placeholder such as `{1}`.

## REQ-3424

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs]

Every diagnostic's default level MUST be one of four levels: error,
warning, information or hint.

## REQ-3425

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_diagnostics_tests.rs,
  tests/crates/vlied-tests/tests/it/diagnostics_engine.rs]

A user MUST be able to silence any diagnostic whose condition the
reference compiler doesn't report as an error.

## REQ-3427

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_not_a_kotlinc_name_of_the_error.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_suppressed_by_file.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_suppression_ends_with_its_declaration.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_kotlinc-name-for-file.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_kotlinc-name-on-accessors.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_kotlinc-name-on-declaration.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_kotlinc-name-on-expression.kt,
  tests/diagnostics/kotlin/09-generics-and-type-arguments/RedundantProjection_kotlinc-name-on-parameters.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplementedClassSuppressedHasUnsuppressedSibling.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplementedNotSuppressedByCodeOrAll.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/AbstractMemberNotImplementedSuppressedByKotlincName.kt,
  tests/diagnostics/kotlin/15-annotations/OptInUsageError_contract_suppression.kt,
  tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings/UnusedVariable_file_suppression.kt,
  tests/diagnostics/kotlin/29-unused-and-redundant-code-warnings/UnusedVariable_unsuppressed_sibling.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/DivisionByZero_suppressed.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/DivisionByZero_suppression_annotation.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/EmptyRange_suppressed.kt,
  tests/diagnostics/kotlin/32-suspicious-construct-warnings/TrimMarginBlankPrefix_suppressed.kt]

When a Kotlin declaration, expression, accessor, parameter, or file
carries a `@Suppress` annotation naming a kotlinc diagnostic, Vlie MUST
match the name against the descriptor's kotlinc names ignoring ASCII
case and suppress each match in that scope whose per-file base level is
configurable. The names `"warnings"` and `"infos"`, in lower case, MUST
suppress every configurable diagnostic that has a kotlinc name and that
per-file base level. A kotlinc name of an invisible reference, setter,
or type (`INVISIBLE_REFERENCE`, `INVISIBLE_SETTER`) or of an
unimplemented abstract member (`ABSTRACT_MEMBER_NOT_IMPLEMENTED`,
`ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED`,
`ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY`,
`INVISIBLE_ABSTRACT_MEMBER_FROM_SUPER_ERROR`) or an opt-in usage error
(`OPT_IN_USAGE_ERROR`) MUST also suppress Vlie's error for it, which its
Vlie code and `"all"` MUST NOT suppress. Vlie diagnostic codes MUST
match case-sensitively. A use-site annotation MUST apply only within the
scope of its target, including the primary constructor parameter for
`@param:Suppress` and the explicit setter parameter for
`@setparam:Suppress`.

## REQ-3428

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  crates/tools/vlie-oracle/src/oracle/keymap.rs]

A Vlie diagnostic's identifier MUST be Vlie's own, not a javac key or a
kotlinc diagnostic name, while each diagnostic records the compiler
names it corresponds to.

The owner chose this on 2026-11-07: javac's keys are internal and cover
several causes each, kotlinc renames its diagnostics between versions,
and most of Vlie's catalog has no compiler counterpart.

## REQ-3429

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A diagnostic with no compiler counterpart MUST be off by default unless
its condition is almost always a defect in the code that has it, because
a check that fires on correct code teaches users to ignore every
diagnostic.

The reviewer of the change that adds the diagnostic judges it, with the
diagnostic's precision on the corpus as evidence.

## REQ-3430

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Two diagnostics whose conditions contradict each other, so that
following one triggers the other, MUST NOT both be on by default.

A block-bodied lambda flagged as convertible to an expression body, and
the expression body then flagged as convertible to a block, is the case
this rules out.

## REQ-3431

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs]

Turning off all diagnostics without a compiler counterpart MUST leave
the warnings that mirror a javac or kotlinc warning reported.

## REQ-3432

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

A diagnostic that marks the use of a deprecated declaration MUST carry
the DiagnosticTag Deprecated, so an editor can strike the code through.

## REQ-3433

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs]

Each of the four diagnostic levels, error, warning, information or hint,
MUST be the default level of at least one Java diagnostic and at least
one Kotlin diagnostic, because a level no diagnostic uses goes untested
in every consumer.

## REQ-3434

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs,
  tests/diagnostics/java/00-lexical/InconsistentTextBlockIndentation_mixed_tab_and_space_indent.java,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_suppression_annotation.java,
  tests/diagnostics/java/09-generics-and-type-arguments/RawTypeUse_suppression_constants_negative.java,
  tests/diagnostics/java/09-generics-and-type-arguments/UncheckedCast.java,
  tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideReturn_method_suppression.java,
  tests/diagnostics/java/13-overriding-and-inheritance/UncheckedOverrideReturn_class_suppression_negative.java,
  tests/diagnostics/java/25-modules/ModuleNameTerminalDigits_suppressed_negative.java,
  tests/diagnostics/java/25-modules/RequiresModuleDeprecatedForRemoval_suppressed_negative.java]

When a Java declaration carries `@SuppressWarnings` naming a javac lint
category, Vlie MUST suppress the configurable diagnostics it maps to
that category within the declaration. `synchronization` MUST match
`identity` as an alias. The category names `text-blocks` and `always`
MUST leave diagnostics visible. J13018 UncheckedOverrideReturn on a
method overriding an abstract or interface method MUST use the enclosing
class as its suppression context, matching javac 25.

## REQ-7506

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When inference produces a root `TypeKind::Error` for a name, field, type
reference, or unsolved type variable, it MUST report exactly one
diagnostic for that root.

## REQ-7507

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When recovery turns a type into `Error`, the analyzer SHOULD record what
it tried, including the candidate names considered, the import
suggestions, and the reason, so structured output can surface it.

## REQ-7508

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a declaration fails an override, record-constructor, sealed-clause,
or other legality check, the analyzer MUST still enter the member with
its best-effort declared signature, so references to it resolve.

## REQ-7509

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

An annotation error MUST NOT hide the annotated declaration from
analysis.

## REQ-7510

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/frontend/vlie-declaration-resolution/src/import_map.rs]

An unresolved or invalid import MUST NOT stop resolution of the rest of
the import list or of the file's bodies.

## REQ-7511

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

An unresolved-import diagnostic MUST carry the range of its import
declaration, not an empty range at offset zero.

## REQ-7512

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When more than one candidate survives resolution for one name, the
analyzer MUST keep one deterministic candidate for navigation and report
the ambiguity.

## REQ-7513

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

While the project index is still building, an unresolved-symbol
diagnostic SHOULD be provisional and suppressible, so it does not
flicker.

## REQ-7514

- class: functional
- status: approved
- revised: 2026-12-24
- verification: judgement
- verifier: person
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/configuration_diagnostics.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_configuration.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostics.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_cache.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/classpath.rs,
  tests/crates/vlied-tests/tests/it/diagnostics_engine.rs,
  tests/diagnostics/java/33-compilation/IncompleteClasspath.java,
  tests/diagnostics/java/33-compilation/MissingKotlinStdlib.kt,
  tests/diagnostics/java/33-compilation/MissingPlatformLibrary.java,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs]

A missing stdlib class or missing dependency class SHOULD be reported as
a project or classpath configuration problem, not as an error in user
code.

## REQ-7700

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs]

Every built-in diagnostic code MUST be Java-specific (`J`) or
Kotlin-specific (`K`), including internal `J90xxx` and `K90xxx` codes.

## REQ-7701

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The diagnostic catalog MUST cover every compilation-preventing condition
that javac or kotlinc rejects, and it may be finer-grained than either
compiler.

## REQ-7703

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/main.rs]

A Java diagnostic card MUST NOT be merged with, or cross-referenced to,
a Kotlin code, and a Kotlin card likewise to a Java code.

## REQ-7707

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Vlie's diagnostic codes MUST NOT be collapsed to match a compiler's
coarser grouping; codes are split by the fix they call for.

## REQ-7708

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Each javac `compiler.misc.*` reason fragment embedded in
`prob.found.req` or `cant.apply.symbol` SHOULD map to its own Vlie code.

## REQ-7709

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A Kotlin type mismatch caused only by nullability SHOULD be reported
with a dedicated nullability code that carries the `?.`, `!!`, and
null-guard fixes, not the generic type-mismatch code.

## REQ-7710

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

The catalog MUST NOT allocate codes for obsolete K1 factory names:
`IMPORT_FROM_SINGLETON`, `PACKAGE_OR_CLASSIFIER_REDECLARATION`,
`STAR_PROJECTION_NOT_ALLOWED`, `CONSTANT_EXPECTED_TYPE_MISMATCH`, the
`TYPE_INFERENCE_*` family, and `NON_EXHAUSTIVE_WHEN_STATEMENT`.

## REQ-7713

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/base/vlie-diagnostics/src/diagnostics/mod.rs]

When two stages can detect the same root cause, the analyzer MUST report
it once.

## REQ-7750

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/it/main.rs]

Every implemented code's entry in its theme specification MUST state the
condition that fires the code, its message, its detection, its emitting
stage and its recovery, and the code's gold fixtures hold its examples.

## REQ-7751

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A card's Detection field MUST describe Vlie's own stage, model, and
trigger predicate, with any compiler key only in a trailing
`Compiler ref:` clause.

## REQ-7752

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/kotlin_semantic_registry.rs,
  tests/crates/vlie-testsuite/tests/it/main.rs]

Each diagnostic MUST be emitted in exactly one way: as a by-product of
the query that builds its model, or by one analytics pass (the CST
validator, the semantic validator, or the flow validator).

## REQ-7753

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A diagnostic condition MUST be filed at the stage that detects it: a
rule decidable from the CST alone belongs to the CST validator even when
the reference compiler reports it later, and a rule needing a resolved
or typed model belongs to the semantic validator.

## REQ-7754

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

When two same-language cards describe one condition, the reference MUST
keep one canonical card and replace or delete the other with a one-line
cross-reference, dropping no condition.

## REQ-7756

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The recovery in a code's theme specification entry MUST name the poison
value produced, how sibling nodes stay isolated, and any `quickfix` code
action metadata recorded, not only that analysis continues.

## REQ-7800

- class: non-functional
- status: approved
- revised: 2026-12-27
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_semantic_registry.rs]

The semantic validator MUST NOT recompute the `file_import_map` and
`infer_body` results it consumes.

## REQ-7803

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/config.rs]

A user MUST be able to disable, or change the severity of, all
configurable diagnostics belonging to a single theme through
configuration, while leaving any diagnostic in that theme whose
reference-compiler counterpart is an error fixed at error severity
(whereas any diagnostic whose compiler counterpart is not an error can
be silenced or remapped).

## REQ-7907

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A diagnostic that the existing infrastructure cannot detect soundly MUST
stay reserved, with its blocker named on the card, rather than ship as
an approximation that risks false positives.

## REQ-7909

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

The Java catalog MUST NOT carry a code for an error that javac never
emits for Java 8 and later sources, such as `type.var.more.than.once`.

## REQ-9200

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

A diagnostic that the source language's compiler emits as a warning MUST
NOT default to error severity.

## REQ-9202

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-diagnostics-tests/tests/it/diagnostic_descriptor_macros.rs,
  tests/crates/vlie-testsuite/tests/it/main.rs]

A diagnostic’s category MUST match its code’s original `MM` unless its
descriptor explicitly assigns a different current theme. Changing the
current theme MUST preserve the code (`REQ-3416`).

## REQ-9204

- class: functional
- status: approved
- revised: 2026-12-29
- verification: judgement
- verifier: person

The analyzer MUST detect each lint condition in exactly one place.
Checks that depend on cross-file references MUST read the same semantic
per-file reference index that serves editor reference search. Checks
that depend on test-source membership MUST use the shared predicate for
the file's compilation marking.

## REQ-9205

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/crates/vlie-testsuite/tests/it/template_arguments.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/diagnostics/kotlin/14-class-kind-semantics/ValueClassDelegatedProperty_delegate.kt,
  tests/diagnostics/java/14-class-kind-semantics/InterfaceExpectedOrNotExpected_006.java]

A user MUST be able to toggle or suppress each distinct diagnostic
condition without silencing a different condition.

## REQ-9206

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A diagnostic MUST NOT ship unless it can be decided without an analysis
layer that does not yet exist.

## REQ-9207

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_call-to-an-overload-with-declared-type.kt,
  tests/diagnostics/kotlin/10-type-inference/NoInformationForTypeParameter_targeted-generic-overload-probe.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

When a check cannot decide a case soundly, the check MUST NOT emit a
diagnostic for that case.

## REQ-9210

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A consumer MUST be able to obtain every diagnostic for a file from one
call to the diagnostic composer.

## REQ-9918

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/unused_imports.rs,
  tests/diagnostics/java/50-unused-code]

When a Java single-type or single-static import resolves, and names a
simple name that appears neither as an identifier in the file outside
its import and package declarations (excluding annotations on the
package declaration) nor in any comment in the file, the analysis MUST
report J50001 UnusedImport on the import declaration.

An unused import is faded in the editor and can be deleted by the
remove-unused-import code action. Because `package-info.java` places
package annotations on the package declaration itself, imports
referenced by those annotations count as used, matching javac
`-Xlint:all`. Counting names appearing in comments as used preserves
imports referenced only from Javadoc tags such as `{@link}`. On-demand
imports are never reported, and unresolved imports are excluded because
they already report J03001 and removing them would hide the resolution
error.

## REQ-9966

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/diagnostics/kotlin/50-unused-code,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When a Kotlin named import resolves, and nothing in the file resolves to
what it imports, by its name or by convention, and no comment holds the
name it brings into scope, the analysis MUST report K50001 KUnusedImport
on the import directive. A declaration, local, type parameter, nested
classifier or other member of the same name MUST NOT count as a use.
When the analysis cannot decide what a name or a construct of the file
denotes, it MUST NOT report the import.

Kotlin calls an imported operator, delegate accessor or `componentN`
without writing its name, so a name alone can't settle such an import,
and a report on a used one would have the user delete code the file
needs.

## REQ-6594

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/diagnostics/java/50-unused-code,
  tests/crates/vlie-cfg-tests/tests/it/liveness.rs]

When J50002 UnusedLocalVariable is enabled and a reachable Java local
variable declaration declares a local that no expression of its body
reads, the flow analysis MUST report J50002 on the local's name.

A read counts wherever it appears, in a `case` constant, unreachable
code, a lambda, a method reference's receiver or a local or anonymous
class whose body spells the name, so the warning never fires on a local
some code may read. A name starting with `_`, a try-with-resources
variable, a for-each variable, a catch parameter and a pattern binding
are never reported. The code is off by default, because an unused local
is a matter of taste javac never reports.

## REQ-6595

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/diagnostics/java/50-unused-code,
  tests/crates/vlie-cfg-tests/tests/it/liveness.rs]

When J50003 DeadStore is enabled and a reachable write to a Java local
that some expression reads is followed on every path by another write to
it or by the end of its scope before any read, the flow analysis MUST
report J50003 on the assigned local, or on the initializer when the
write is one.

A write in a protected block preserves the preceding value for a handler
that may read it. A write in a `finally` block is reported only when
every reachable copy leaves it unread. A capture by a lambda or a local
or anonymous class prevents a dead-store warning because the capture may
observe the value. The code is off by default.

## REQ-8962

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types_containers.rs,
  tests/diagnostics/java/43-collections-arrays-and-optionals,
  tests/diagnostics/java/43-collections-arrays-and-optionals/OptionalAsFieldOrParameterType_local_override.java,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

When J43001 OptionalAsFieldOrParameterType is enabled and a Java field,
or a method or constructor parameter, is declared with the type
`java.util.Optional`, the analysis MUST report J43001 on the declared
type.

`Optional` is meant as a return type. A parameter of an overriding
method takes the type of the method it overrides, so a method annotated
`@Override` is never reported. A parameter of a method that overrides a
supertype's method by name and parameter count, an array of `Optional`
written with `...` or dimensions after the name, a lambda parameter, a
local variable and a record component are never reported. The code is
off by default.

## REQ-8963

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types_containers.rs,
  tests/diagnostics/java/43-collections-arrays-and-optionals,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

When J43002 ReturnsNullInsteadOfEmpty is enabled and a Java method whose
declared return type is an array, a `java.util.Collection` or a
`java.util.Map` returns the `null` literal, the analysis MUST report
J43002 on the literal.

A subtype of `Collection` or `Map` counts as one, and a `null` counts
through parentheses, casts, conditionals and switch expressions. A
method annotated `@Nullable`, `@CheckForNull` or `@NullableDecl`, on the
method or on its return type, a method that overrides a method only a
library declares, and a `return null` inside a lambda or a class
declared in the body are never reported. The code is off by default.

## REQ-8964

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types_containers.rs,
  tests/diagnostics/java/43-collections-arrays-and-optionals,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

When J43003 OptionalOfCollection is enabled and a Java type, or a call
to an `Optional` method, names `java.util.Optional` with a written type
argument that is an array, a `java.util.Collection` or a
`java.util.Map`, the analysis MUST report J43003 on the type argument.

An empty array, collection or map already says that nothing is there. An
`Optional` of any other type, including one that only wraps a collection
through another generic type, and a type argument that inference
supplies, is never reported. The code is off by default.

## REQ-8965

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types_containers.rs,
  tests/diagnostics/java/43-collections-arrays-and-optionals,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

When J43004 NestedOptionalType is enabled and a Java type names
`java.util.Optional` with a type argument that is itself
`java.util.Optional`, the analysis MUST report J43004 on the inner type
argument.

The inner `Optional` is the type argument, so
`Optional<Holder<Optional<String>>>` is never reported. The code is off
by default.

## REQ-8966

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types_containers.rs,
  tests/diagnostics/java/43-collections-arrays-and-optionals,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs]

When J43005 OptionalAsCollectionElement is enabled and a Java type names
a `java.util.Collection` or `java.util.Map`, or a subtype of one, with a
type argument that is `java.util.Optional`, the analysis MUST report
J43005 on the type argument.

The element, key or value type is the type argument. A generic type that
is neither a collection nor a map is never reported. The code is off by
default.

## REQ-8967

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types.rs,
  tests/crates/vlie-analysis-types-java-tests/tests/it/declared_types_containers.rs,
  tests/diagnostics/java/43-collections-arrays-and-optionals,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/diagnostics/java/43-collections-arrays-and-optionals/MutableStaticFinalCollection_qualified_iterable.java]

When J43006 MutableStaticFinalCollection is enabled and a Java
`static final` field, or interface field, of a collection or map type is
initialized with a `new` expression of a collection or map class, and
the file uses the field's name only as the receiver of a call to a
read-only method or as the iterable of an enhanced `for` statement, the
analysis MUST report J43006 on the initializer.

The read-only methods are `contains`, `containsAll`, `containsKey`,
`containsValue`, `equals`, `forEach`, `get`, `getOrDefault`, `hashCode`,
`indexOf`, `isEmpty`, `lastIndexOf`, `size`, `stream` and `toString`.
Any other use of the name in the file, including a same-named local,
keeps the field silent, and so does an initializer that is not a `new`
expression or has an anonymous class body. Other files are not read. The
code is off by default.

## REQ-8975

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/jdk_method_identity.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/library_calls.rs,
  tests/diagnostics/java/54-simplifiable-library-calls,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlie-testsuite/tests/it/library_call_fixes.rs]

When J54001 TemporaryObjectOnStringParse is enabled and a Java call
`valueOf(s)` with a `String` first argument, with or without a radix, or
a `new` expression of a primitive wrapper with a `String` argument, is
the receiver of that wrapper's own unboxing method (`intValue`,
`longValue`, `shortValue`, `byteValue`, `doubleValue`, `floatValue` or
`booleanValue`), the analysis MUST report J54001 on the unboxing call.

The wrapper is any primitive wrapper with a `parse` method: `Integer`,
`Long`, `Short`, `Byte`, `Double`, `Float` and `Boolean`. A radix is
part of the rewrite only for a wrapper whose `parse` takes one, so a
wrapper with none, `Character`, a different unboxing method than the
wrapper's own, a factory that takes a primitive and a class of the file
that spells the same names are never reported. The `quickfix` code
action calls the wrapper's static `parse` method with the same
arguments. The code is off by default.

## REQ-8976

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/jdk_method_identity.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/library_calls.rs,
  tests/diagnostics/java/54-simplifiable-library-calls,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlie-testsuite/tests/it/library_call_fixes.rs]

When J54002 TemporaryObjectOnToString is enabled and a Java call
`valueOf(v)` or a `new` expression of a primitive wrapper with one
argument of primitive type is the receiver of that wrapper's
`toString()`, or of its `compareTo` with an argument that is not the
`null` literal, the analysis MUST report J54002 on the call.

An argument of boxed type is never reported, because nothing is boxed
only for the call. `compareTo` is reported only where the release has
the wrapper's static `compare`. The `quickfix` code action calls the
wrapper's static `toString(v)`, titled "Call the wrapper's static
toString", or its static `compare(v, other)`, titled "Call the wrapper's
static compare". The code is off by default.

## REQ-8977

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/library_calls.rs,
  tests/diagnostics/java/54-simplifiable-library-calls,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlie-testsuite/tests/it/library_call_fixes.rs,
  tests/diagnostics/java/54-simplifiable-library-calls/ManualPrimitiveHashCode_field_identity.java]

When J54003 ManualPrimitiveHashCode is enabled and a Java cast to `int`
of `v ^ (v >>> 32)`, in either operand order, reads one variable `v` of
type `long` twice, the analysis MUST report J54003 on the cast.

`v` is a local, a non-`volatile` field, or a non-`volatile` field read
through `this`: two reads of a `volatile` field or any other expression
need not agree. A signed shift, another shift distance, another operand,
an operand that is not a `long` and a release without
`Long.hashCode(long)` are never reported. The `quickfix` code action
calls `Long.hashCode(v)`. The code is off by default.

## REQ-8978

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/jdk_method_identity.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/library_calls.rs,
  tests/diagnostics/java/54-simplifiable-library-calls,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlie-testsuite/tests/it/library_call_fixes.rs]

When J54004 HashOfHashCode is enabled and a Java call of
`java.util.Objects.hash` has exactly one argument, which is a call of
`hashCode()` that resolves to `Object.hashCode` or an override of it,
the analysis MUST report J54004 on the `Objects.hash` call.

A call with several arguments, an argument that is not a `hashCode()`
call and a method of the file that spells `hash` are never reported. The
`quickfix` code action replaces the call with its argument. The code is
off by default.

## REQ-8979

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/jdk_method_identity.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/library_calls.rs,
  tests/diagnostics/java/54-simplifiable-library-calls,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlie-testsuite/tests/it/library_call_fixes.rs,
  tests/diagnostics/java/54-simplifiable-library-calls/DoubleDateComparison_field_identity.java]

When J54005 DoubleDateComparison is enabled and a Java `||` joins a call
of `java.util.Date.before` or `after` and a call of `Date.equals`, in
either order, whose receivers read the same variable and whose arguments
read the same variable, the analysis MUST report J54005 on the `||`
expression.

A callee that is declared by a subclass of `Date`, such as an override
of `equals`, `before` or `after` (the fix calls the opposite one), a
different receiver or argument, a `volatile` field, a receiver or
argument that is not a local, a field or a field read through `this`,
and `&&` are never reported. The `quickfix` code action negates the
opposite comparison: `!d.after(x)` for `before`, and `!d.before(x)` for
`after`. The code is off by default.

## REQ-8980

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-hir-java-tests/tests/it/hash_fold_ranges.rs,
  tests/crates/vlie-analysis-hir-java-tests/tests/it/library_calls.rs,
  tests/diagnostics/java/54-simplifiable-library-calls,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlie-testsuite/tests/it/library_call_fixes.rs]

When J54006 ManualHashCombination is enabled and a Java instance method
`hashCode()` with no parameters holds only `int result = <init>;`, then
`result = 31 * result + <term>;` for each further term, and
`return result;`, with at least two terms, and every term hashes a field
of the class by `f.hashCode()`, a null check of `f` around it,
`Objects.hashCode(f)`, a wrapper's static `hashCode(f)` or the field
itself when it is an `int`, `short`, `byte` or `char`, the analysis MUST
report J54006 on the statements from the declaration to the `return`.

The initial value is an `int` literal or the first term. A term that
hashes the contents of an array, a null-guarded `volatile` field whose
two reads cannot be collapsed into one (while single-read `volatile`
terms still fold), any other bit operation, a multiplier other than 31,
a statement beyond the fold, a result kept in a field, a term that is
not a field and a `hashCode` of an anonymous or local class are never
reported. The `quickfix` code action replaces the statements with
`return Objects.hash(f1, f2, ...);` over the same fields in the same
order, importing `java.util.Objects` when the file does not, and its
title says that it allocates an array and boxes primitive fields. The
code is a hint and is off by default.
