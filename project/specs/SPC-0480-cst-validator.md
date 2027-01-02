---
id: SPC-0480
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1273,
    REQ-1860,
    REQ-1861,
    REQ-1862,
    REQ-1863,
    REQ-1865,
    REQ-1866,
    REQ-1867,
    REQ-4066,
    REQ-4353,
    REQ-1912,
    REQ-1950,
    REQ-5516,
    REQ-5518,
    REQ-5519,
    REQ-7605,
    REQ-8146,
    REQ-8147,
    REQ-8149,
    REQ-8150,
    REQ-8171,
    REQ-8172,
    REQ-8173,
    REQ-5418,
  ]
---

# The CST validator (syntax analysis)

## Status

| Aspect         | Current state                                                                                                                                                                                                                                                    |
| -------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | **Implemented** — single-pass `SyntaxCheck` runner, `SyntaxContext`, 51 built-in Java checks (including `StructureCheck`, `ControlFlowCheck` with `REQ-8171`, and 9 version-gate checks), and 59 built-in Kotlin checks (including 5 version and feature checks) |
| Owning crate   | `vlie-syntax` (`analysis/mod.rs`), `vlie-syntax-check-java` (`src/`), `vlie-syntax-check-kotlin` (`src/`)                                                                                                                                                        |
| Related specs  | `SPC-0400` (parsing pipeline), `SPC-0430` (parser), `SPC-0470` (parse queries), `SPC-0180` (target language versions), `SPC-0240` (diagnostic composition), `SPC-1000` (Java diagnostics catalog), `SPC-1500` (Kotlin diagnostics catalog)                       |

## Scope

The CST validator—named syntax analysis in code
(`crates/syntax/vlie-syntax/src/analysis/`)—runs over the finished full
CST after `full_cst` and before name resolution or type inference,
reporting structural, lexical-range, and language-version errors that
require tree context and no type information (`REQ-1866`). Salsa query
execution belongs to `SPC-0470`, version-gate thresholds belong to
`SPC-0180`, and individual diagnostic definitions belong to the Java
(`SPC-1000`) and Kotlin (`SPC-1500`) catalogs. The CST invariant that
corpus verification and `vlie check --strict` check, that no node has
the kind of a trivia token, belongs to
`vlie_parse_queries::structural::validate_cst` (`SPC-0800`, `SPC-0750`).

- **Stage rationale**: Keeping structural checks in a dedicated
  post-parse stage avoids leaving tree-context errors unreported and
  avoids bolting structural validation onto the parser or name resolver,
  where those rules do not belong architecturally.
- **Layer boundary and trade-off**: `vlie-parse-queries` composes the
  shared syntax framework and the Java and Kotlin check crates with the
  parsing and Salsa infrastructure. It has no dependency on name
  resolution or type inference. Any check or lint that requires symbol
  resolution, name lookup, or supertype walks belongs in
  `vlie-cfg-queries` or `vlie-analysis` rather than duplicating scope or
  field-access resolution in `vlie-parse-queries`. This design trades
  one extra full-CST walk per validated file and splits semantically
  dependent checks across layers in exchange for keeping syntax analysis
  fast and dependency-free. Revisit the dedicated stage only if too few
  checks stay purely syntactic or if profiling shows the extra CST walk
  costs a measurable share of time to first diagnostic.

## Boundary

Core abstractions in `crates/syntax/vlie-syntax/src/analysis/mod.rs`:

```rust
pub trait SyntaxCheck: Send + Sync {
 fn name(&self) -> &'static str;
 fn languages(&self) -> &'static [Language];
 fn interested_kinds(&self) -> &'static [SyntaxKind] { &[] }
 fn codes(&self) -> &'static [DiagnosticKind];
 fn visit(&self, node: &SyntaxNode, parent_map: &ParentMap, file: FileId, language: Language, out: &mut Vec<Diagnostic>) {}
 fn visit_with_context(&self, node: &SyntaxNode, parent_map: &ParentMap, context: &SyntaxContext, file: FileId, language: Language, out: &mut Vec<Diagnostic>);
}

pub fn run_checks(root: &SyntaxNode, parent_map: &ParentMap, file: FileId, language: Language, checks: &[Box<dyn SyntaxCheck>], target_versions: TargetVersions) -> Vec<Diagnostic>;
pub fn run_enabled_checks(root: &SyntaxNode, parent_map: &ParentMap, file: FileId, language: Language, checks: &[Box<dyn SyntaxCheck>], target_versions: TargetVersions, enabled: &dyn Fn(DiagnosticKind) -> bool) -> Vec<Diagnostic>;
```

- The traversal calls `visit_with_context` for each matching node. Its
  default delegates to the context-independent `visit`; `visit` itself
  defaults to doing nothing for checks that require an active traversal.
  The `kind_scoped_check_with_default_context` adapter gives checks that
  support direct visits an empty traversal context at the default target
  versions. Both kind-scoped adapters delegate full traversal visits
  with the caller's context.
- Built-in registries (`vlie_syntax_check_java::all_checks` and
  `vlie_syntax_check_kotlin::all_checks`) wrap every check with
  `kind_scoped_check` or `kind_scoped_check_with_default_context` so
  each check declares its exact `SyntaxKind` triggers and is lazily
  initialized via `OnceLock`.
- `builtin_syntax_checks` in
  `crates/syntax/vlie-parse-queries/src/analysis.rs` returns the
  built-in registry for `Language::Java`, one registry for
  `Language::Kotlin` and `Language::KotlinScript`, and `&[]` for other
  languages. In a script a statement's parent may be `KT_SOURCE_FILE`,
  where its value isn't required.
- `ParentMap::ancestors(node)` wraps `node.ancestors.skip(1)` so callers
  never treat a node as its own ancestor.
- `codes` lets `run_enabled_checks` skip checks when every diagnostic
  they report is disabled in the file's resolved configuration
  (`REQ-3915`) and drives per-code visit accounting (`REQ-3916`).

## Behaviour

### Single-pass walk and dispatch

`run_enabled_checks` (`analysis/mod.rs`, with `run_checks` delegating
via `&|_| true`):

1. Filters `checks` to those whose `languages` contains `language` and
   whose `codes` includes at least one enabled diagnostic.
2. Builds a `DispatchTable` separating universal checks (empty
   `interested_kinds`) from a flat `by_kind: Vec<Vec<usize>>` indexed by
   `SyntaxKind as usize`.
3. Runs one iterative pre-order traversal (`walk_iterative`, `REQ-1867`)
   using an explicit
   `WalkEvent::{Enter(SyntaxNode), Exit(TraversalFrame)}` stack:

- Calls `context.enter(&node)`.
- Dispatches universal checks and `by_kind[node.kind as usize]` checks
  via `visit_with_context`, tallying per-check visit counts.
- Pushes `Exit(frame)` followed by child nodes in reverse order.

1. Adds total visits to `SYNTAX_CHECK_VISITS` and records per-code
   counts via `vlie_runtime::counters::record_stage`.
2. Sorts diagnostics deterministically by `(range.start, code)`
   (`REQ-1865`, `REQ-1863`).

- **Flat dispatch rationale and invariants**: `by_kind` is a flat
  `Vec<Vec<usize>>` indexed by `SyntaxKind as usize` to avoid per-node
  `HashMap` lookups during the CST walk. It allocates `max_kind + 1`
  slots up to the highest interested `SyntaxKind` discriminant among
  applicable checks (mostly empty across sparse hex-aligned ranges). Any
  check that omits a `SyntaxKind` from `interested_kinds` silently skips
  nodes of that kind, so every check lists every kind it inspects and
  leaves `interested_kinds` empty only when genuinely inspecting many
  unrelated kinds. Revisit the per-file flat table if the `SyntaxKind`
  space grows large or sparse enough that table memory or build cost
  exceeds the avoided hash lookups (for example, caching per language or
  switching to compact or hash dispatch).
- **Completeness and concurrency**: `walk_iterative` collects every
  diagnostic without cap or truncation (`REQ-1273`, `REQ-1864`). Because
  each file's walk runs inside a Salsa query with no shared mutable
  state, distinct files validate in parallel while one file's checks run
  sequentially. Every diagnostic carries file, range, severity, code,
  and message (`REQ-8150`).

### Traversal context (`SyntaxContext`)

`SyntaxContext` (`analysis/context.rs`) maintains per-language stack
summaries updated on `Enter` and restored on `Exit`:

- **Java jump stack (`java_jump_stack`)**:
  per-method/constructor/lambda/type frame storing
  `return_allowed: bool`, a class-boundary marker, and
  `targets: Vec<JumpTarget>` (`Loop`, `SwitchStatement`,
  `SwitchExpression`, `Labeled { label, is_loop }`).
- **Java type stack (`java_type_stack`)**: enclosing `CLASS_DECL`,
  `INTERFACE_DECL`, `ENUM_DECL`, `RECORD_DECL`, `ANNOTATION_DECL`, or
  anonymous or enum constant `CLASS_BODY` (pushed as `CLASS_DECL`).
- **Kotlin jump stack (`kotlin_jump_stack`)**:
  per-function/accessor/constructor/type/parameter frame storing
  `return_allowed`. The loop a `break` or `continue` binds to is not on
  this stack: `LoopJumpTarget` walks the jump's ancestors.
- **Kotlin declaration stack (`kotlin_decl_stack`)**: each
  `KotlinDeclFrame` stores three fields: `const_scope_valid`,
  `abstract_or_interface_scope` (covering `interface`, `abstract`,
  `enum`, and `sealed` classes), and `init_block_allowed`. The root
  frame enables `const_scope_valid` only. Type declarations push member
  frames: `KT_CLASS_DECL` sets `!init_block_allowed` from
  `KT_INTERFACE_KW`, `const_scope_valid` to `false`, and
  `abstract_or_interface_scope` to `Some(...)`; `KT_OBJECT_DECL` sets
  `const_scope_valid` and `init_block_allowed` to `true`;
  `KT_OBJECT_LITERAL` sets `init_block_allowed` to `true` and
  `const_scope_valid` to `false`. Executable and statement scopes
  (`KT_FUN_DECL`, `KT_ANONYMOUS_FUN_EXPR`, `KT_GETTER`, `KT_SETTER`,
  `KT_SECONDARY_CONSTRUCTOR`, `KT_LAMBDA_EXPR`, and `KT_BLOCK`) push a
  non-member default frame (`const_scope_valid` and `init_block_allowed`
  both `false`, with `abstract_or_interface_scope: None`).
  `kotlin_const_scope_valid` and `kotlin_init_block_allowed` read the
  innermost frame.
- **Target versions**: `target_versions: TargetVersions`
  (`java_version`, `java_preview`, `kotlin_version`, `target_versions`).
- **Java rejected features**: `reported_java_features` records each
  rejected feature once in a traversal. Its interior borrow ends within
  `record_java_feature`.

**Stack rationale and usage boundary**: Maintaining ancestor summaries
on stacks during the single pre-order walk avoids repeated
`node.ancestors` traversals in hot checks, providing O(1) lookups for
return scope, enclosing Java type, and Kotlin declaration scope, and
O(frame targets) scans for Java jump targets. Checks needing loop, jump,
or return scope, enclosing type or declaration scope, or target versions
override `visit_with_context`; `ParentMap` serves ad-hoc parent or
ancestor queries not tracked on the stacks.

**Stack invariants and revisit conditions**: `SyntaxContext` is shared
mutable walk state, so every `Enter` push pairs with a matching `Exit`
pop via `TraversalFrame` (a missed `Exit` corrupts every subsequent
check in the file). Each jump stack and the Kotlin declaration stack
store the root frame separately from their vector of nested frames.
Current-frame access always returns a frame, and popping can remove only
nested frames. Java label and Kotlin declaration scans include the root
last. Replace stack summaries if checks move out of the single pre-order
walk (for example, per-node parallel queries) or if stack-maintenance
bugs repeatedly cause wrong corpus diagnostics that ancestor walks
avoid.

### Constraints

| Constraint             | Rule                                                             | Req                     |
| ---------------------- | ---------------------------------------------------------------- | ----------------------- |
| Read-only CST access   | Checks never mutate tree shape                                   | `REQ-1860`              |
| No Salsa tracked calls | Checks run inside a Salsa query without invoking tracked queries | `REQ-1861`              |
| Independent checks     | One check's output does not alter another's                      | `REQ-1862`              |
| Deterministic output   | Identical CSTs yield identical sorted diagnostics                | `REQ-1863`              |
| Panic-free             | Never panics on any recovered or malformed CST                   | `REQ-7605`              |
| Open-file scope        | `syntax_check_diagnostics` runs only for open or requested files | `REQ-1838` (`SPC-0470`) |

### Java `JavacStage` tagging and report offsets

Each Java diagnostic carries a `JavacStage` (`Lexer`, `Syntax`,
`Parser`, or `Attribution`) so composition suppresses post-parse errors
when parsing fails (`SPC-0240`). Lexer findings default to `Lexer`,
parser errors default to `Syntax`, and syntax-analysis findings default
to `Attribution`, with descriptor overrides on parser-stage validator
codes plus `J02016` (`Attribution`) and `J01098` (`Parser`), and
per-emission `Diagnostic::with_javac_stage` overrides on `J01072`
(`void[]` uses `Syntax`) and `J27014` (`shared_code_stage` distinguishes
7 `Attribution` features from `Parser`-stage features in
`crates/syntax/vlie-syntax-check-java/src/version_gates.rs`). Checks
that javac reports after reading a construct attach
`Diagnostic::with_checked_at`, the start of the token after it. Use
`checked_after_construct` for a check javac reports at the diagnostic's
own start (`J01078`, `J01080`, `J01082`, `J02001`, `J14006`), and
`reported_after_construct`, which attaches `with_reported_at` too, for
one it reports at that token.

### Built-in Java checks (`vlie-syntax-check-java/src/lib.rs`)

`vlie_syntax_check_java::all_checks` registers **51** checks
(`REQ-8146`, `REQ-8147`):

- **Declarations, modifiers, and members**: `ModifierListCheck`
  (`J02008` duplicate including `default`, `sealed`, and `non-sealed`,
  `J02012`–`J02014` for `abstract` with `native`, `synchronized` or
  `strictfp` on methods, `J02009` conflicts including
  `native`+`strictfp` at every release,
  `default`+`static`/`private`/`abstract`, and
  `final`+`sealed`/`non-sealed`, `J02010` misplaced including `default`
  outside interface methods), `RedundantStrictfp` (configurable),
  `InterfaceMethodBodyCheck` (`J02016` for implicitly or explicitly
  abstract interface methods with bodies), `ModifierOnLocalVariable`
  (`J02011`), `CatchParameterWithIllegalModifier` (`J02015`),
  `MethodDeclCheck` (`J02006` abstract class method with body, `J02007`
  native with body), `VarCheck` (`J02001`–`J02003` including
  `for (var x[] : xs)`, and `J01001` for the `;` missing after a
  declaration it rejects), `VarargNotLastParameter` (`J02004`) and
  `MultipleVarargParameters` (`J02005`) on methods, constructors, and
  record components, `TypeDeclCheck` (`J14002`, `J14028`, `J14029` in
  blocks and `switch` cases covering full `non-sealed` spans),
  `TypeMemberCheck` (`J14003` on interfaces and annotation interfaces,
  `J14004`–`J14006`, `J01025`), `AnnotationInterfaceExtends` (emitting a
  point range on empty recovered `extends` clauses),
  `AnnotatedRecordPattern`, `DefaultValueOutsideAnnotationInterface`.
- **Statements, switches, lambdas, and control flow**:
  `MixedSwitchStyles` (`J01065`), `SwitchLabelStructure` (rejecting
  `case default, null` with `J22011` and ignoring recovery `ERROR` nodes
  and nested lambda/class/switch scopes in guard binding scans),
  `MixedLambdaParameterTypes` (`J01066`, classifying parameterized
  `var<T>` as explicit), `UnexpectedFunctionalExpression` (covering
  unary, postfix, binary, `instanceof`, member/array/call/
  method-reference/creation qualifiers, switch selectors, and
  enhanced-for iterables), `TryWithoutCatchFinally` (`J01068`),
  `InvalidTryResourceExpression`, `VoidNotAllowedHere` (`J01072`
  including record components, type patterns, and `void[]` brackets),
  `TypeDeclInStatementPosition` (`J01075`, `J01077`), `ControlFlowCheck`
  (`J19001`–`J19006`, `J19008 JReturnOutsideSwitchExpr` for `return`
  inside a switch expression `REQ-8171`, `J19009 JNotLoopLabel`),
  `DuplicateLabel` (`J05004`; sibling same-name labels are legal per JLS
  14.7 `REQ-4353`), `UndefinedLabel` (`J06002`). Labeled
  `break`/`continue` are checked by `ControlFlowCheck` for
  `JNotLoopLabel` and crossing a `SwitchExpression` (rather than being
  skipped wholesale as in `REQ-1912`).
- **Parser-shape structural suite (`structure::StructureCheck` in
  `structure.rs` and `structure/expressions.rs`)**: reports 25 shape
  codes including `J01078` (`ArrayCreationDimensionAndInitializer`),
  `J01079` (`ArrayDimensionMissing`), `J01080`
  (`ArrayCreationWithDiamond`, including qualified element types),
  `J01081` (`DefaultLabelNotAllowed`, enforcing ordered
  `case null, default` independently of any `when` guard), `J01084`
  (`VarargsAndOldArraySyntax`) (`REQ-8172`), `J01087`
  (`RestrictedTypeNotAllowed` across all five type declaration kinds
  including `@interface`), `J01090` (`CreationArgumentsExpected`
  including anonymous classes missing `()`), plus `J01082`,
  `J01085`–`J01086`, `J01088`–`J01089`, `J01091`–`J01094`, `J01101`,
  `J01103`, `J01104`, `J14019`, `J14020`, `J02010`,
  `JCompactSourceFileWithPackage`, `ReferenceTypeRequired`, and
  `UnexpectedType`. The unnamed-local initializer check (`J01094`)
  applies to blocks, switch cases/rules, and `for` headers from the
  release that finalizes unnamed variables, including when forced
  preview is disabled (`SPC-1040`).
- **Literals, text blocks, doc comments, varargs, and lints**:
  `IntegerOverflow` (`J00028`; `-2147483648` does not overflow
  `REQ-4066`), `FloatRangeCheck` (`J00029`, `J00030`),
  `TrailingWhitespaceInTextBlock` and `InconsistentTextBlockIndentation`
  (preserving the raw byte length of Unicode-escaped opening `"""`
  delimiters), `DanglingDocComment`, `DocCommentSyntax`,
  `MissingDeprecatedAnnotation`, `EmptyIfBody`,
  `PossibleHeapPollutionVarargs` and `RedundantSafeVarargs` (treating
  annotated unbounded wildcards as reifiable, collecting type variables
  from enclosing generic types, methods, and constructors, and stopping
  type-variable lookup at `static`, interface, enum, record, and
  annotation boundaries), `SafeVarargsOnInvalidMethod` (reports
  `SafeVarargsOnNonVarargs`, `SafeVarargsOnOverridableMethod`, and
  `SafeVarargsOnRecordComponent`).
- **Restricted identifiers and version gates**: 5 `restricted::*` checks
  (`RESTRICTED_BELOW_RELEASE`, `FUTURE_RESTRICTED`,
  `YieldTypeReference`, `UnderscoreIdentifierBelowRelease9`,
  `FutureYieldStatement`) and 9 `version_gates::*` checks
  (`TextBlockCheck`, `RecordVersionCheck`, `SealedClassVersionCheck`,
  `SwitchExpressionVersionCheck`, `PatternMatchingVersionCheck`,
  `ModuleImportVersionCheck`, `CompactSourceFileVersionCheck`,
  `FeatureGateCheck`, `UnderscoreCheck`).

Note: orphaned `catch`/`finally`/`else`/`case`/`default` and
not-a-statement expressions (`JNotAStatement`, `REQ-5418`) are emitted
directly by the Java parser (`JAVA_PARSER_CODES`, `SPC-0430`) rather
than separate syntax-analysis checks.

### Built-in Kotlin checks (`vlie-syntax-check-kotlin/src/lib.rs`)

`vlie_syntax_check_kotlin::all_checks` registers **59** checks
(`REQ-8149`):

- **Modifiers and declarations**: `ModifierListCheck`
  (`K02009`–`K02011`), `PropertyDeclCheck` (`K02012`–`K02017`,
  `K02019`), `GetterWithExplicitParameters` (`K02018`), `FunDeclCheck`
  (`K02020`–`K02022`), `MultipleVarargParameters` (`K02023`),
  `ReifiedWithoutInline` (`K09001`), `VarianceOnTypeParameter`,
  `LocalVariableWithTypeParameters`, `ValOrVarOnParameter`,
  `InlineParameterModifierWithoutInline`.
- **Classes, objects, enums, data/value/annotation/fun interfaces** (26
  checks in `class_object`): `MultipleCompanionObjects` (`K14001`),
  `ObjectDeclCheck` (`K14002`), `InitBlockContextCheck` (`K24001`),
  `ClassDeclCheck` (`K14003`, `K14004`),
  `ConstructorInObjectOrInterface`, `DataClassInvalidParameter`,
  `DataClassOwnMemberConflict`, `FunInterfaceInvalidMembers`,
  `FunInterfaceAbstractProperty`,
  `FunInterfaceAbstractMethodWithTypeParameters`,
  `FunInterfaceAbstractMethodWithDefaultValue`, `TypeParametersInEnum`,
  `TypeParametersInObject`, `AnnotationClassMember`,
  `AnnotationClassSupertype`, `LocalAnnotationClass`, `LocalValueClass`,
  `InnerValueClass`, `ValueClassInvalidParameters`,
  `ValueClassNotFinal`, `ValueClassInvalidMember`,
  `NonPrivateOrProtectedConstructorInSealed`,
  `NonPrivateConstructorInEnum`, `DelegationSuperCallInEnumConstructor`,
  `SupertypeInitializedWithoutPrimaryConstructor`,
  `EnumEntryConstructorArityMismatch`.
- **Control flow, labels, `when`, literals, and syntax shape**:
  `ControlFlowCheck` (`K19003`; labeled jumps skip it `REQ-1950`),
  `DuplicateLabel` (`K19008`, `Severity::Warning`), `LoopJumpTarget`
  (`K19001`, `K19002`, `K19004`, `K19005`, and `K19010`/`K19011` across
  a function or a class; undefined `return@` falls to resolution
  `K06002`), `ReturnLabelTarget` (`K19006` for a `return@` to a label on
  a loop, a call or another expression that is no function), `when::*`
  (6 checks: `MultipleElseBranches` `K22002`, `ElseBranchNotLast`
  `K22003`, `IllegalDeclarationInWhenSubject`, `EmptyWhenExpression`,
  `NoElseInWhen`, `WhenStructureError`), `IntegerOverflow` (`K00016`;
  signed literals against `Long.MAX_VALUE`, unsigned ones against
  `ULong.MAX_VALUE`, `REQ-5516`), and 7 `syntax_shape::*` checks
  (`SuperIsNotAnExpression`, `AssignmentInExpressionContext`,
  `WrappedLhsInAssignment`, `VariableExpected`, `InvalidIfAsExpression`,
  `MultipleLabelsForbidden`, `ReturnInFunctionWithExpressionBody`).
- **Version gates (4 checks in `version_gates.rs`)**:
  `WhenGuardVersionCheck` (`K27005`), `ContextReceiverVersionCheck`
  (`K27006`), `NestedTypeAliasVersionCheck` (`K27009`), and
  `NameBasedDestructuringVersionCheck` (`K27018`).
- **Feature gates (`feature_gates.rs`)**: `FeatureGateCheck` walks one
  table of language features (`K27011`, `K27014`–`K27017`).

Kotlin literal analysis leaves valid floating-point tokens unchanged,
including literals that round to infinity or zero and representable
subnormals (`REQ-5518`, `REQ-5519`).

### Testing

The Java and Kotlin companion crates under
`tests/crates/vlie-syntax-check-java-tests/` (including per-module
public-API suites under `src/modules/`) and
`tests/crates/vlie-syntax-check-kotlin-tests/` exercise syntax-check
decisions using in-memory CSTs and the public check registry.
Diagnostics fixtures under `tests/diagnostics/` guard pipeline behavior
and compiler verdicts. A fixture's `//! release:` line sets the target
release. `TargetVersions::default` targets the latest Java and Kotlin
releases. The tests in
`tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs` run all
built-in checks on arbitrary Unicode and mutated Java and Kotlin
sources, including Kotlin scripts, in full and diet mode (REQ-7605).
They compare each check's findings in isolation and in the full dispatch
(REQ-1862), compare repeated complete walks on the same CST (REQ-1863),
and verify that walks can collect over 100 diagnostics (REQ-1273,
REQ-1864).

`SealedClassVersionCheck` also visits `PERMITS_LIST`: at a release that
reads no `permits` clause, it reports `J01021` over the `permits`
keyword, with javac's position after the preceding token, beside the
`J27003` of a sealing modifier.

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.
