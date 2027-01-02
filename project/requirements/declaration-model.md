---
artifact: requirements
topic: declaration-model
revised: 2026-12-24
---

# Declaration Model requirements

## REQ-3000

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_adoption.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/archive.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/queries.rs]

The `ItemTree` MUST NOT store function bodies, expression bodies, or
statement-level details, because it is the per-file declaration summary
that cross-file queries depend on.

## REQ-3001

- class: functional
- status: approved
- revised: 2026-12-20
- verification: static
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_adoption.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/queries.rs,
  tests/crates/vlie-declaration-tests/tests/it/kotlin_declaration_body_ranges.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/syntax.rs]

`ItemTree` extraction MUST record declaration locations as file-local
`FileAstId` indices, never as `SyntaxNode` handles or source offsets. A
source range a consumer needs MUST come from a query outside `ItemTree`,
such as the per-file import spans or a declaration node found again by
its `FileAstId`, because an offset moves with every edit above it.

## REQ-3002

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/diet_parity/java.rs,
  tests/crates/vlie-declaration-tests/tests/it/diet_parity/kotlin.rs,
  tests/crates/vlie-declaration-tests/tests/it/diet_parity/regressions.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/collector.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_adoption.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/queries.rs]

For every source file, including a file with parse errors,
`extract_item_tree` over the diet CST MUST equal `extract_item_tree`
over the full CST.

## REQ-3003

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_adoption.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/queries.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/queries.rs,
  tests/crates/vlie-lsp-tests/tests/it/invalidation.rs]

When an edit changes only a function body, the file's `ItemTree` MUST
NOT change, whether or not the edit changes the body's length, so that
cross-file queries stay memoized.

## REQ-3004

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/java_type_annotation_paths.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/ast_ids.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_model_api/ast_ids.rs,
  tests/crates/vlie-declaration-tests/tests/it/java_collector_api/malformed.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

The `FileAstId` allocation order of `ItemTreeCollector` over the diet
CST MUST match the order of `declaration_nodes` over the full CST for
every declaration kind. Both `DeclarationNodeTable` and
`declaration_node` MUST resolve each ID to the node at that index in the
declaration sequence.

## REQ-3005

- class: functional
- status: approved
- revised: 2026-12-27
- verification: judgement
- verifier: person

The declaration layer MUST present each declaration in the calling
language's view at the `DeclProvider` boundary: a Kotlin property as a
Java getter and setter, a Java field as a Kotlin property, a
`@JvmStatic` companion member as a static member, a Kotlin top-level
function as a member of its `FileKt` class, an internal Kotlin member
function or accessor under its JVM name using the owning compilation's
known Kotlin module name, and a Java platform type as a flexible type.

## REQ-3006

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Semantic phases after the declaration boundary MUST NOT special-case
whether a member came from source or from bytecode.

## REQ-3007

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Declaration lookup MUST key on `TypeId`.

## REQ-3008

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

User-facing features (navigation, references, and rename) MUST identify
definitions by `DefId`.

## REQ-3009

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a call or property read follows a bare Kotlin class name, member
lookup MUST search the class's companion object first, for source and
bytecode classes alike, so that `Result.success(x)` resolves to
`Result.Companion.success(x)`.

## REQ-3010

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a source `companion object` has no name, the declaration layer MUST
record it under the name `Companion`, the name Kotlin gives it and the
JVM nested class `Outer$Companion` it compiles to.

## REQ-3011

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_provider_api/kotlin_types.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/kotlin_types.rs,
  tests/diagnostics/kotlin/11-call-application/JupyterErasedSupertype_Use.kt,
  tests/diagnostics/java/08-type-compatibility/JupyterErasedSupertype_JavaUse.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

For every type in a supertype closure, whether top-level, nested, or
local, resolving that type's `extends` and `implements` clauses MUST
bind the clauses' type-variable references to the arguments the subtype
supplied. The Kotlin declaration view MUST recover arguments erased from
the JVM signature at any depth using the decoded Kotlin metadata. The
Java declaration view MUST retain the JVM signature.

## REQ-3012

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Every type that a resolvable declaration can name, including a member
type of a local class, MUST have a `TypeId`, because a declared type
that resolves to `Error` is indistinguishable from an unknown one and
cascades silently.

## REQ-3013

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Name resolution MUST NOT resolve a member type of a local class by its
simple name from the enclosing method body outside that class, because
JLS 8.1.3 scopes it to the class's own body.

## REQ-3014

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When code calls a compiler-synthesized member of a local record or local
enum, such as a record component accessor or `values()`, the analyzer
MUST resolve the call to that member and its return type.

## REQ-3015

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

HIR lowering MUST NOT store a resolved `Type` across a Salsa query
boundary in a tracked struct; it stores `TypeRef`s and leaves resolution
to the consuming query.

## REQ-3016

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a local class is walked with no argument for one of its type
parameters, supertype substitution MUST leave that type parameter in
place rather than report an error, because a raw local type is a valid
state.

## REQ-3017

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Type-parameter substitution over a resolved `Type` MUST exist as one
`db`-level walk parameterized by miss policy, shared by
`substitute_type_params`, `substitute_class_type_params`, and
local-class supertype resolution, rather than as separate copies.

## REQ-8282

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/java_collector_api/attr.rs,
  tests/crates/vlie-declaration-tests/tests/it/java_collector_api/members.rs,
  tests/crates/vlie-declaration-tests/tests/it/java_collector_api/types.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/layers/items/java/collector_headers/Declarations.java,
  tests/layers/items/kotlin/decl_where_clause.kt,
  tests/layers/items/kotlin/declaration_views/DeclarationModifiers.kt]

The ItemTree MUST represent every Java and Kotlin modifier combination
and every type parameter's variance, bounds, and Kotlin `reified` flag.

## REQ-8284

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a declaration changes, such as a field being added, the `item_tree`
MUST change and the queries downstream of it re-run.

## REQ-9890

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/binary_kotlin_model.rs,
  tests/crates/vlie-binary-library-tests/tests/it/fragment_name_budget.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_builtins_public.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_public.rs,
  tests/crates/vlie-binary-library-tests/tests/it/kotlin_metadata_reconcile_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_reconciliation.rs,
  tests/crates/vlie-binary-library-tests/tests/it/metadata_wire.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_types_api/bytecode_mapping.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs]

A Kotlin property read from a library class file MUST reach the
declaration model as a property, related to its getter, its setter and
its backing field.

Completion, references, rename and smart casts all read members, so a
library property seen as a field or as two methods is wrong in each of
them.
