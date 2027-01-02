---
id: SPC-0600
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-5723,
    REQ-2324,
    REQ-2500,
    REQ-2501,
    REQ-4250,
    REQ-2503,
    REQ-2505,
    REQ-2506,
    REQ-2507,
    REQ-2508,
    REQ-2509,
    REQ-2510,
    REQ-2511,
    REQ-2512,
    REQ-9304,
    REQ-2514,
    REQ-2515,
    REQ-2516,
    REQ-2517,
    REQ-2518,
    REQ-2519,
    REQ-2520,
    REQ-2521,
    REQ-2522,
    REQ-2523,
    REQ-2524,
    REQ-2525,
    REQ-2526,
    REQ-2527,
    REQ-2528,
    REQ-2530,
    REQ-4305,
    REQ-2533,
    REQ-2534,
    REQ-2535,
    REQ-2536,
    REQ-2538,
    REQ-2539,
    REQ-2540,
    REQ-2541,
    REQ-2542,
    REQ-2543,
    REQ-2544,
    REQ-2545,
    REQ-2546,
    REQ-2547,
    REQ-7341,
    REQ-7342,
    REQ-7343,
    REQ-7344,
    REQ-7424,
    REQ-7511,
    REQ-8364,
    REQ-8370,
    REQ-8371,
    REQ-8373,
    REQ-8393,
    REQ-8394,
    REQ-8395,
    REQ-8410,
    REQ-8411,
    REQ-8554,
    REQ-9105,
    REQ-9106,
    REQ-9107,
    REQ-9300,
    REQ-9726,
    REQ-9727,
    REQ-9728,
    REQ-9746,
    REQ-9750,
    REQ-9751,
    REQ-9913,
    REQ-6045,
    REQ-6046,
    REQ-9917,
    REQ-6912,
  ]
---

# Name resolution

## Status

| Aspect                                                                       | State                                                                          | Owning crates / modules                                                                                                                                                              |
| ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Overall                                                                      | **Implemented**                                                                | `crates/frontend/vlie-declaration-resolution`, `crates/frontend/vlie-name-resolution`, `crates/frontend/vlie-declaration-index`, `crates/frontend/vlie-hir-queries`                  |
| File-level imports (`FileImportMap`) and import diagnostics                  | Implemented                                                                    | `crates/frontend/vlie-declaration-resolution/src/import_map.rs`                                                                                                                      |
| Workspace and module/compilation-scoped type index                           | Implemented (`ScopedTypeIndex`, `ModuleVisibility`, `FileCompilations`)        | `crates/frontend/vlie-declaration-index/src/decl_queries/{source_index.rs, visibility.rs}`                                                                                           |
| Body scope tower, enclosing/inner classes, member closure                    | Implemented (name-indexed scope lookup, per-scope answers)                     | `crates/frontend/vlie-name-resolution/src/resolve/mod.rs`, `crates/frontend/vlie-hir-model/src/scopes.rs`                                                                            |
| Java simple/nested type resolution and enclosing member types                | Implemented (`resolve_type_ref_to_id_in_class_scope`, `resolve_supertype_ref`) | `crates/frontend/vlie-declaration-resolution/src/receivers.rs`, `crates/analysis/vlie-analysis/src/semantic.rs`                                                                      |
| JLS 14.22 pattern-scope completion; JLS 15.29 and Kotlin constant evaluation | Implemented                                                                    | `crates/frontend/vlie-name-resolution/src/completion.rs`, `crates/frontend/vlie-name-resolution/src/constant/java.rs`, `crates/frontend/vlie-name-resolution/src/constant/kotlin.rs` |
| Scope-level completion enumeration (`visible_names_at`)                      | Implemented (memoized via `visible_names_in_scope`, `lru = 256`)               | `crates/frontend/vlie-name-completion/src/visible_names.rs`                                                                                                                          |

## Scope

`vlie-declaration-resolution` owns declaration-level name lookup,
including per-file imports (`FileImportMap`), written type references,
visibility and inherited members. `vlie-name-resolution` consumes those
queries and resolves identifiers in per-body lexical scopes
(`BodyScopes`). It returns all matching candidates, including overloads,
and delegates applicability filtering, overload selection, and
receiver-type resolution to `vlie-inference-bodies` (`REQ-2500`,
`REQ-9300`). `vlie-name-resolution` does not depend on
`vlie-inference-bodies`; no resolution entry point accepts an
`InferenceContext`.

`vlie-name-resolution` also owns compile-time constant evaluation for
Java (`constant/java.rs`) and Kotlin (`constant/kotlin.rs`), over the
value rules of `vlie-constant-evaluation`, and the JLS 14.22 statement
completion and reachability needed to decide JLS 6.3.2 pattern-variable
scope (`completion.rs`). Source-path header validation lives in
`vlie-source-index`, sealed-hierarchy helpers in
`vlie-declaration-resolution`, and scope-level completion enumeration
(`visible_names_at`) in `vlie-name-completion`. Cross-file declaration
indexing and `DeclProvider` live in `vlie-declaration-index`, scope-tree
construction lives in `vlie-hir-queries`, and project-module graph
diagnostics live in `vlie-analysis`. Typo suggestions and missing-import
`quickfix` code action suggestions live outside `vlie-name-resolution`
in the service layer, code actions, and symbol index (`REQ-1287`,
`REQ-3422`; `AddImport` `quickfix` code actions for Java and Kotlin
types and Kotlin top-level functions, properties, extensions, and
typealiases are implemented in
`crates/ide/vlie-ide-code-actions/src/code_actions.rs` and
`crates/ide/vlie-ide-code-actions/src/code_actions/import.rs`,
`SPC-0370`).

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

Source declaration lookup includes Kotlin’s default packages `kotlin`,
`kotlin.collections`, `kotlin.annotation`, `kotlin.comparisons`,
`kotlin.io`, `kotlin.ranges`, `kotlin.sequences`, and `kotlin.text`. JVM
and Android views also include `java.lang` and `kotlin.jvm`. Visibility
of an internal source type depends on the requesting view, friend access
inherited through refinement and transitive source-set refinement.

### Crate layout

The layer is organized into the following modules, each under
`crates/frontend/<crate>/src/`:

| Crate                         | Module                                                       | Responsibility                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ----------------------------- | ------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie-name-resolution`        | `lib.rs`                                                     | Re-exports the public resolution queries and types of `vlie-declaration-resolution` beside its own, and `BodyScopes`/`ScopeIdx` from `vlie-hir-queries`.                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `vlie-name-resolution`        | `scopes.rs`                                                  | Re-exports `BodyScopes`, `ScopeData`, `ScopeKind`, `ImplicitReceiver`, `ImplicitReceiverKind`, `ScopeIdx`, `PatternIntroduction`, and `IntroductionRule` from `vlie-hir-queries::scopes`.                                                                                                                                                                                                                                                                                                                                                                                              |
| `vlie-name-resolution`        | `resolve/mod.rs`                                             | Layer 2 resolution entry points (`resolve_name_in_body`, `resolve_callee_in_body`, `resolve_extension_in_body`, `resolve_matching_value_in_body`, `resolve_name_in_body_any`, `resolve_kotlin_call_in_body`, `resolve_kotlin_variable_in_body`, `resolve_kotlin_variable_in_body_any`, `resolve_kotlin_variable_in_body_for_use`, `resolve_kotlin_variable_in_body_any_for_use`, `resolve_reference_name_in_body`, `resolve_name_in_class`, `resolve_path`, `has_api_hidden_unqualified_reference`).                                                                                   |
| `vlie-name-resolution`        | `resolve/enclosing.rs`                                       | Lexical scope-tower locals, Kotlin implicit-receiver lookup, local/anonymous class scopes, capture sites (`capture_scope`, `capture_site`, `captured_local`, `class_layers`), enclosing class members/nested types, and Kotlin companion walks.                                                                                                                                                                                                                                                                                                                                        |
| `vlie-name-resolution`        | `resolve/facts.rs`                                           | Inference-supplied `ResolutionFacts` trait (`WrittenFacts`, `SwitchFacts`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `vlie-name-resolution`        | `resolve/lookup.rs`                                          | The shared simple-name lookup (`Lookup`, `Mode`) behind the body entry points and its per-scope Salsa memos `body_uses` and `scope_answers`.                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `vlie-name-resolution`        | `completion.rs`                                              | JLS 14.22 normal completion and reachability from the structural HIR graph (`completion`, `can_complete_normally`, `selector_type_is_enhanced`, `introduction_in_force`, `local_named_in_force`, `scopes_in_force`, `body_reachability`, `body_ends_alive`, `body_walks`) for JLS 6.3.2 pattern-variable scoping.                                                                                                                                                                                                                                                                      |
| `vlie-name-resolution`        | `constant.rs`                                                | Shared constant evaluation entry points and field-constant queries.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `vlie-name-resolution`        | `constant/java.rs`                                           | Java evaluation (JLS 15.29) for body-wide and on-demand queries.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `vlie-name-resolution`        | `constant/kotlin.rs`, `constant/kotlin/resolve.rs`           | Kotlin constant expression, property and callable evaluation.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `vlie-name-completion`        | `visible_names.rs`                                           | `visible_names_at` and its Salsa-memoized backing query `visible_names_in_scope`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `vlie-name-completion`        | `completion_types.rs`                                        | `CompletionCandidate` and `CompletionCandidateKind`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `vlie-declaration-resolution` | `types.rs`                                                   | Core types: `Namespace`, `ResolvedName`, `PathResolution`, `ImportTarget`, `StarImport`, `StarImportSource`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `vlie-declaration-resolution` | `import_map.rs`, `import_map/{java,kotlin}.rs`               | Layer 1 Salsa queries `file_import_map` and `resolution_diagnostics`, Java/Kotlin explicit, star, static, module, and implicit import resolution, plus import diagnostics.                                                                                                                                                                                                                                                                                                                                                                                                             |
| `vlie-declaration-resolution` | `resolve/file_imports.rs`                                    | File-level import-map, same-package, on-demand star, implicit, and module import lookups (`resolve_name_via_import_map`, `resolve_name_on_demand`, `java_file_scope`).                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `vlie-declaration-resolution` | `resolve/enclosing_types.rs`                                 | The classes around a function, innermost first (`enclosing_type_ids`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `vlie-declaration-resolution` | `resolve/kotlin_availability.rs`                             | Whether a Kotlin callable can be named at a use site (`is_kotlin_member_available`, `is_kotlin_callable_available`, `is_kotlin_callable_available_at`).                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `vlie-declaration-resolution` | `resolve/kotlin_scopes.rs`                                   | Kotlin file-level scopes below named imports: own-file top-levels, same-package source/classpath members and types, default named imports, star imports, and the classes of a package (`package_class`, `package_callable_class`).                                                                                                                                                                                                                                                                                                                                                     |
| `vlie-declaration-resolution` | `resolve/member_closure.rs`                                  | Memoized supertype member closure (`member_closure`, `members_over_type_closure`, `members_over_type_closure_any`) and inheritance predicates (`is_inherited`, `is_inherited_by`).                                                                                                                                                                                                                                                                                                                                                                                                     |
| `vlie-declaration-resolution` | `resolve/member_shape.rs`                                    | JLS 8.4.2 / Kotlin method and extension-property signature shapes, supertype argument erasure, and source/bytecode parameter-key extraction (`ParamKeys`).                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `vlie-declaration-resolution` | `resolve/shared.rs`                                          | Visibility predicate `is_visible`, namespace filtering (`filter_ns`), method and variable separation (`filter_callable` and `filter_variables` for Java, `without_functions` for a Kotlin name read with no call), and package helpers.                                                                                                                                                                                                                                                                                                                                                |
| `vlie-declaration-resolution` | `resolve/visibility.rs`                                      | Origin-aware visibility (`visible_by_origin`), static-import eligibility, and import-target conversion.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `vlie-declaration-resolution` | `receivers.rs`, `receivers/{class_scope,type_var_bounds}.rs` | Kotlin implicit receivers in force (`receivers_in_force`, resolving member-extension receiver types in enclosing class scope via `resolve_type_ref_to_id_in_class_scope`), `@DslMarker` discovery (`dsl_markers_of`), `TypeRef` resolution in the scope of a class (`resolve_type_ref_to_id_in_class_scope`, `resolve_type_ref_in_class`, `resolve_type_ref_in_class_in`, `resolve_supertype_ref`, `resolve_supertype_ref_in`, `enclosing_member_type_is_ambiguous`), and type-variable bound member lookup (`type_var_member_type`, `type_var_offers_member`, `bound_offers_member`). |
| `vlie-declaration-resolution` | `hierarchy.rs`, `hierarchy/{supertypes,scopes,nested}.rs`    | Direct superclass, interface and member-type answers in a reader's view for source and bytecode declarations, over one tracked query with Salsa cycle recovery, and the `DeclarationResolver` entry for class names and direct supertypes `vlie-declaration-index` reads them through.                                                                                                                                                                                                                                                                                                 |
| `vlie-declaration-resolution` | `type_imports.rs`                                            | The class a written type names through its file's imports (`resolve_type_ref_to_id`, `on_demand_types`, `aliased_class`), over a `FileImportMap` in a body and over the written imports (`HeaderScope`) in a class header.                                                                                                                                                                                                                                                                                                                                                             |
| `vlie-declaration-resolution` | `convention.rs`                                              | `ConventionName`, `is_component_name`, `operator_functions`, and `operator_tokens` for operator, delegate, and iteration convention names.                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `vlie-declaration-resolution` | `sealed.rs`                                                  | Sealed-class and `permits` hierarchy resolution helpers (`permitted_subtypes`, `permitted_subtypes_with_completeness`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `vlie-declaration-resolution` | `counters.rs`                                                | Per-phase diagnostic and resolution telemetry counters (`IMPORT_MAPS`, `NAMES_RESOLVED`, `NONLOCAL_LOOKUPS`, `PATHS_RESOLVED`, `SCOPES_ENUMERATED`).                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `vlie-statement-flow`         | `reader.rs`                                                  | The walk over the structural statement graph that `completion.rs` and the flow analysis share (`CompletionReader`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `vlie-source-index`           | `declaration_tokens.rs`                                      | `DeclarationPart`, `for_each_declaration_token`, and `walk_declarations` over diet CST declaration tokens outside block bodies.                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `vlie-source-index`           | `source_path.rs`                                             | Source-path lookups (`file_without_class`, `simple_name_without_class`, `module_on_source_path`, `on_source_path`, `package_on_source_path`) and tracked queries (`source_path_files_by_path`, `source_path_dirs`) for javac `bad.source.file.header` diagnostics and source-path checks, normalizing root `"/"` and trailing slashes on entries.                                                                                                                                                                                                                                      |
| `vlie-source-index`           | `subtype_edges.rs`                                           | Stored per-file supertype name edges and declaration link index (`SubtypeEdges`, `SubtypeEdgesIndex`, `DeclarationLinks`, `TypeEdges`, `NameKey`).                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `vlie-source-index`           | `unresolved_type.rs`                                         | Diagnostic classification (`WrittenTypeName`, `unresolved_type_name`) for unresolved Java signature class types (`J06003`, `J06010`, `J06007`, `J06001`).                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `vlie-source-index`           | `word_filter.rs`                                             | Stored per-file identifier Bloom filter (`WordFilter`, `WordFilterIndex`, `file_word_filter`, `may_spell`, `spelled_name`, `called_words`, `filter_word`).                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `vlie-constant-evaluation`    | `java_conversions.rs`                                        | Java casts, promotions, and assignment conversions of constants.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `vlie-constant-evaluation`    | `kotlin_literals.rs`                                         | The type a Kotlin literal takes from its context.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `vlie-constant-evaluation`    | `kotlin_intrinsics.rs`                                       | The standard library functions kotlinc evaluates, on constant values.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |

### Tracked declaration hierarchy

`vlie-declaration-resolution` owns the resolved hierarchy of every
class. A reader asks for it in its own `ClassViewKey`:

| Function                                                             | Answer                                                                                                                                                    |
| -------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `direct_supertypes_in(db, view, owner)`                              | `DirectSupertypes`: the superclass, the interfaces in the order of their clauses, and `complete`, whether every written supertype resolves.               |
| `resolved_superclass_in`, `resolved_interfaces_in`                   | One half of that answer.                                                                                                                                  |
| `resolve_nested_type_in(db, view, owner, name)`                      | The member type `owner` declares or uniquely inherits, as a `NestedLookup` that names the supertype declaring an inherited one.                           |
| `inherited_nested_types_in(db, view, owner, name)`                   | Every distinct member type `owner` inherits under the name. Two or more make the name ambiguous.                                                          |
| `resolved_supertypes_complete(db, owner)`                            | Whether every written supertype of `owner` resolves.                                                                                                      |
| `resolved_nested_types(db, owner, name)`                             | Every distinct member type `owner` declares or inherits under the name, so that a caller can tell an absent name from an ambiguous one (JLS 8.5).         |
| `resolved_superclass`, `resolved_interfaces`, `resolved_nested_type` | The answers in the view of the declaring file, or of the default pool for a class file, as for the two above. The nested lookup takes an interned `Name`. |

One tracked query, `source_supertypes`, resolves the clauses of a source
class and holds the only memo. It is keyed by the class and by whether
the reader sees a Kotlin class as its class file. The functions around
it read a class file's edges from the copy the view selects, and replace
a source class with the one that the view's compilation reads in its
place (`canonical_in_view`). A member-type lookup is a walk over these
memos.

A named class reads its written clauses from its declaration, and a
body-local or anonymous class reads the HIR body of its declaring
function. A clause resolves in this order:

1. A type parameter of the class itself hides the name. A Kotlin type
   parameter, of the class or of a declaration around it, hides no name
   before a dot (`TypeParameterScope::for_qualifier`).
2. The classes around it, innermost first. The class's own member types
   aren't in scope in its header (JLS 6.3, 8.1.4). In Java a header
   reads the local classes of the block that declares its class, then
   the declared and inherited member types of the class directly around
   it, and only then type variables and the blocks further out. In
   Kotlin each class answers with its type parameters, its declared
   classifiers, those of its companion object, and those of its
   superclasses. An interface passes no classifier on, and a private one
   of a superclass isn't in scope. Kotlin class headers see enclosing
   type parameters only when the declaring class is `inner`, and only
   through successive capturing classes; a class that a body declares
   captures those around it. Enclosing classifiers remain visible across
   a non-`inner` boundary.
3. The imports and package of the file, through `HeaderScope`
   (`type_imports.rs`).

The first name of a qualified type resolves this way, and the rest
follow member types. In Java a type in scope obscures a package of its
name (JLS 6.4.2), so a member that the type lacks names nothing. In
Kotlin a class that lacks the rest of the name leaves it to the next
scope. A bound of a type variable is read in the scope it is written in.

`HeaderScope` holds the imports as the file writes them and resolves the
one that binds the name in question. It shares the path walks and the
on-demand tiers with `FileImportMap` through `TypeImports`. A header
never reads `FileImportMap`: the map resolves the members of each static
import, which walks class hierarchies, so two files that import static
members of each other would make a header depend on itself. A header
also reads declared views only, because a JVM projection resolves its
own supertypes through headers.

Kotlin's written supertype list is classified by resolved class and
interface kind, as the compilation of the declaring file reads it. If a
written Kotlin supertype is unresolved and no class supertype resolves,
the superclass is unknown, except for an `enum class`, which cannot
inherit from a class and still receives its implicit enum superclass
(`kotlin.Enum`, or `java.lang.Enum` in a JVM view). A bare Kotlin object
expression (`object {}`) or a class or enum with only resolved interface
clauses receives its implicit root (`kotlin.Any` or `kotlin.Enum`). The
query supplies the implicit roots of the language, and those of Java for
a Kotlin class read as its class file. A Kotlin root that the
compilation of the file doesn't see is the one any archive of the
workspace declares, and the modeled builtin when none does, so a
compilation without the standard library still knows the members its
classes inherit. A qualified Java anonymous creation
(`outer.new Inner() {}`) needs the inferred type of its enclosing
instance and contributes no written edge here; `vlie-inference-bodies`
(`qualified_anonymous`) supplies the inferred supertype and inherited
nested types for both the qualified creation and any local or anonymous
class lexically enclosed by it whose header depends on that enclosing
hierarchy.

Member-type lookup stops a branch at a declaration of the name, even
when that member is inaccessible (JLS 8.5). It deduplicates common
ancestors and member identities, leaves ambiguous inherited names
unresolved in `resolved_nested_type` while exposing all distinct
candidates in `resolved_nested_types`, and uses an iterative worklist
for graph cycles.

Resolving a clause can look up a member type through the class that the
clause belongs to. `source_supertypes` starts such a cycle from no
supertypes and iterates to a fixed point, so classes whose files import
each other's members keep the supertypes they name. A clause whose name
resolves only while it doesn't resolve never settles. After
`MAX_CLAUSE_ITERATIONS` rounds it has no supertypes.

`vlie-declaration-index` reads declaration-scope class names and direct
supertypes through `DeclarationResolver`, the link-time registry entry
submitted by `hierarchy.rs`. Override visibility, typealias expansion,
type parameter bounds, supertype arguments, and JVM projection use its
declared-view answers. The entry also provides
`unaugmented_class_named`, `unaugmented_nested_class_named`, and
`unaugmented_java_scope_head` for Java extension evaluation. The latter
shares the Java body-scope order with ordinary lookup and accepts the
member classifier and parameters of the merge target. Their header and
hierarchy lookup uses `SourceView::Unaugmented`, reading the raw item
tree without invoking extensions. A program that does not link
`vlie-declaration-resolution` resolves no source supertype.

Kotlin typealias identity and expansion use the declaration scope: a
nearer enclosing classifier or visible type parameter hides a file
alias. Body lookup and completion search the enclosing classifier scopes
without consulting file aliases while visiting a class. Member alias
visibility is checked at the full lexical access site. A nested class
that is not `inner`, including an interface or object, retains outer
classifiers without capturing outer type parameters. A nested alias RHS
sees enclosing classifiers and the alias's own type parameters, without
capturing enclosing class parameters. A typealias lookup reads inherited
classifiers (`supertypes` and `nested_type`) through the same entry, so
an alias reached through a default import or a supertype resolves in its
declaring file and compilation view. The tracked
`source_alias_expansion` gives an alias on a cycle
`AliasError::Recursive`.

Body name resolution, member closures, inference, and analysis read the
supertypes and inherited nested types of every class through these
functions, those of local and anonymous classes included.

### Two-layer architecture and invalidation

```mermaid
flowchart LR
 IT["item_tree (vlie-declaration-index)"] --> FIM["file_import_map (Layer 1)"]
 WTI["workspace_type_index + ScopedTypeIndex (vlie-declaration-index)"] --> FIM
 WTI --> RES["resolve_name_in_body / resolve_path"]
 FIM --> RES
 FIM --> RDIAG["resolution_diagnostics"]
 FB["function_body + BodyScopes (vlie-hir-queries)"] --> RES
 COMP["completion + constant (JLS 14.22 / 15.29)"] --> RES
 RES --> INF["vlie-inference-bodies & vlie-analysis"]
```

Name resolution uses Salsa query-level invalidation rather than a coarse
type-level dependency graph, per-file session cache, or batch
recomputation so editor lookups stay on demand (`REQ-7343`) and edits
avoid recomputing unaffected resolution results. Across `SPC-0110` and
`SPC-0120`, every tracked resolution query return (`FileImportMap`,
`CompletionCandidate`, `BodyConstants`, and related values) is owned,
`Send` data with no `rowan` nodes crossing query boundaries, carries
derived structural `PartialEq` (enforced by
`tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs`) so Salsa
backdating is sound, and narrows its inputs as far as practical
(including separating `resolution_diagnostics` from `file_import_map`).
This architecture holds while dependency tracking and memo storage cost
less than recomputing resolution on edit and while Salsa backdates on
unchanged outputs.

| Layer                    | Data structure       | Scope                                                                     | Invalidated by                                                               |
| ------------------------ | -------------------- | ------------------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| File-level (Layer 1)     | `FileImportMap<'db>` | Package, explicit imports, star imports, module imports, implicit imports | `item_tree` changes (imports, package) or referenced workspace index changes |
| Function-level (Layer 2) | `BodyScopes<'db>`    | Locals, parameters, pattern scopes, implicit receivers                    | `function_body` changes (body edit)                                          |

| Change             | Invalidates                                                                      | Does not invalidate                                                      |
| ------------------ | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------ |
| Body edit          | `function_body` (`Body` and `BodyScopes`), affected inference                    | `file_import_map`, `resolution_diagnostics`, other functions             |
| Import edit        | `item_tree`, `file_import_map`, `resolution_diagnostics`, all bodies in the file | Unrelated files                                                          |
| Add workspace file | `workspace_type_index`, every `file_import_map` reading that index               | Files whose `FileImportMap` compares structurally equal after backdating |
| Add member         | `type_decl` / `type_members` for the owner and dependent calls                   | Import maps without matching member imports                              |

### Core data types

Defined in `crates/frontend/vlie-declaration-resolution/src/types.rs`
(`REQ-2501`). Public name-resolution data types (`ResolvedName`,
`PathResolution`, `ImportTarget`, `StarImport`, `FileImportMap`,
`CompletionCandidate`) store no `&'db dyn Db` field; callers pass `db`
per call (`REQ-2538`).

- `Namespace`: `Value`, `Type`, `Both`.
- `ResolvedName<'db>`:
- `Local(BindingId<'db>)` — local variable, parameter, catch binding, or
  pattern variable in the current body.
- `Captured { owner: FunctionLoc<'db>, binding: BindingId<'db> }` —
  local variable or parameter captured from an enclosing creating body
  (for anonymous or local classes).
- `Member { owner: TypeId<'db>, member_index: u32 }` — member of a
  class, interface, object, or Kotlin file facade.
- `Extension { receiver: TypeId<'db>, member_index: u32 }` — member
  reached through a Kotlin extension receiver.
- `TopLevelFn { file: FileId, item_index: u32 }` — Kotlin top-level
  function in source.
- `ScriptProperty { file: FileId, item_index: u32 }` — top-level
  property a Kotlin script declares itself, typed from its item; a
  script has no JVM file facade, so its own properties are no facade
  member. It is visible only from its own file.
- `Type(TypeId<'db>)` — resolved class, interface, enum, annotation,
  object, or typealias.
- `Package(PackageName)` — package prefix.
- `Error` — recovery placeholder.
- `PathResolution<'db>`:
- `Resolved(SmallVec<[ResolvedName<'db>; 1]>)` — full path resolved
  without type inference.
- `NeedsInference { resolved_prefix: ResolvedName<'db>, remaining: Box<[SmolStr]> }`
  — value prefix resolved; remaining segments require
  `vlie-inference-bodies` to resolve against the prefix's type
  (`REQ-2545`).
- `Unresolved` — path could not be resolved.
- `ImportTarget<'db>`: `Type(TypeId<'db>)`,
  `Member { owner: TypeId<'db>, member_index: u32 }`,
  `TypeAlias(TypeAliasLoc<'db>)`, `Unresolved`.
- `StarImport<'db>` wraps `StarImportSource<'db>`:
- `Package(PackageName)` — `import p.*;` or implicit package import.
- `Type(TypeId<'db>)` — type-import-on-demand (`import p.Owner.*;`),
  bringing in `Owner`'s accessible declared member types in Java (and
  nested types plus Java static members in Kotlin).
- `Static(TypeId<'db>)` — static-import-on-demand
  (`import static p.Owner.*;`), bringing in `Owner`'s declared and
  inherited static members, including member types, that every class of
  the importing package can use.

### Layer 1: `FileImportMap` and import resolution

`file_import_map(db, file) -> Arc<FileImportMap<'db>>`
(`crates/frontend/vlie-declaration-resolution/src/import_map.rs`) is a
`#[salsa::tracked(lru = 128, returns(clone))]` query. `FileImportMap`
and its element types (`ImportTarget`, `StarImport`, `StarImportSource`)
use derived structural `PartialEq` rather than a count or length proxy
(`REQ-9105`, `REQ-1037`), enforced statically by
`tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs`, because
Salsa backdates directly on `PartialEq` and a count proxy would suppress
invalidation when an import transitions between `Unresolved` and `Type`
or `Member`. `FileImportMap` and its element types derive `SalsaValue`:
`Diagnostic`, `PackageName`, `Language` and `FileId` are `'static` owned
data, and the interned `TypeId<'db>` handles in import targets and star
imports are compiler-checked. The `SmolStr` keys of `explicit` are a
foreign type that does not implement `SalsaValue`, so that field carries
`#[salsa_value(unsafe(prove(SmallVec<[ImportTarget<'db>; 1]>: salsa::SalsaValue)))]`,
which keeps its values checked; no storage-borrowed reference crosses
revisions. `resolution_diagnostics(db, file) -> Arc<[Diagnostic]>`
(`#[salsa::tracked(lru = 128, returns(clone))]`) exposes
`FileImportMap.diagnostics` as a separate diagnostic stream. An import
diagnostic's span and reported offset come from
`vlie_item_tree::queries::import_spans` (`SPC-0710`), which
`build_file_import_map` reads through `LazyImportSpans` only when it
emits a diagnostic. When all imports resolve without diagnostics, the
map can use a persisted `ItemTree` without parsing the file.

#### Hypothetical import lists

A rewrite of a file's import block asks what names would mean before it
makes the change (`SPC-0370`). Two functions answer this and are not
tracked queries, so each call computes its result from the tracked
queries it reads.

- `import_map_with(db, file, imports) -> FileImportMap<'db>` builds the
  map `file` would have if its import declarations were `imports`, with
  the file's own package, top-level types and implicit imports. It
  resolves targets as `file_import_map` does. Its `diagnostics` are
  empty, it reads no import spans and it counts no import checks.
- `java_file_scope(db, map, name, namespace)` gives what a simple name
  of a Java file denotes where no inner scope declares it, under the
  visibility rules of the map's file: the single imports, else the types
  of the file's package, else every candidate of every on-demand import,
  else every candidate of every module import. Unlike name lookup, which
  stops at the first on-demand import that answers, it returns the
  candidates of all of them in the winning tier, so that an ambiguity
  shows as a different answer. It does not look at enclosing classes or
  bodies.

A lookup at a use passes such a map to `resolve_name_in_body` or
`resolve_name_in_class`. `resolve_name_in_body` memoizes its scope
layers only for the file's own map, so a hypothetical map is resolved
afresh.

```rust
#[derive(PartialEq, salsa::SalsaValue)]
pub struct FileImportMap<'db> {
 #[salsa_value(unsafe(prove(SmallVec<[ImportTarget<'db>; 1]>: salsa::SalsaValue)))]
 pub explicit: FxHashMap<SmolStr, SmallVec<[ImportTarget<'db>; 1]>>,
 pub resolved_java_singles: Vec<usize>,
 pub on_demand: Vec<StarImport<'db>>,
 pub first_implicit: usize,
 pub module_on_demand: Vec<StarImport<'db>>,
 pub package: Option<PackageName>,
 pub language: Language,
 pub file: FileId,
 pub diagnostics: Vec<Diagnostic>,
}
```

Each Java single-type or single-static import that binds at least one
target records its own item-tree import position once in
`resolved_java_singles`. This preserves declaration identity even when
several imports share a name or one import binds several overloads.
`first_implicit` separates written on-demand imports from implicit ones.

- **Single-pass construction and lazy on-demand storage**:
  `build_file_import_map` resolves a file's imports in a single linear
  pass over `item_tree.imports` with no fixed-point loop, because Java
  has neither glob re-exports nor macro-generated imports requiring
  iterative convergence. Star and module imports (`on_demand` and
  `module_on_demand`) are stored as unresolved `StarImportSource`
  entries and queried lazily at use time rather than eagerly expanded
  into `explicit`, guaranteeing JLS 6.4.1 precedence (explicit imports
  ahead of same-package types, on-demand imports, and module imports)
  without multi-pass expansion. Because the single pass does not resolve
  imports that depend on another import in the same file, Java follows
  javac's `ImportsPhase`-before-`HierarchyPhase` boundary via
  `walk_nested_type_path`, and `resolve_static_member` uses
  `ParamKeys::Written` to prevent cross-file `file_import_map` query
  cycles. Such keys name a source parameter's class by its simple name.
  When the imported owner is a class file's class, its closure names
  each parameter's class in full, which needs no import map, so
  overloads that take `a.Arg` and `b.Arg` from different classes of the
  chain both import.
- **Multi-target explicit imports (`REQ-2514`)**: An overload set is a
  single importable name—binding only the first member in classfile or
  declaration order (such as `import org.mockito.Mockito.mock` binding
  vararg `mock(T...)` before `mock(Class<T>)`) would leave overload
  resolution with an inapplicable candidate. `FileImportMap.explicit`
  therefore maps each simple name or alias to
  `SmallVec<[ImportTarget<'db>; 1]>`, which may hold multiple
  `ImportTarget::Member` overloads alongside a same-named
  `ImportTarget::Type` member type (for example, Java
  `import static io.vavr.API.Match;`). Every consumer
  (`resolve_name_via_import_map`, `vlie-inference-bodies`, navigation)
  iterates the full target set, and candidate filtering excludes
  inaccessible or non-importable members per candidate because
  `FileImportMap` defers visibility checks to use sites.

#### Import categories and diagnostics

- **Java named imports (`ImportItem::Named`)**: Looks up the path in
  `ScopedTypeIndex`, then `classpath_type_id_from`, then nested-type
  paths (`imported_class`, walking declared and inherited member types).
  A class header and a body read the path by the same walk. A class of
  the unnamed package can't be imported. When a named import matches
  multiple source types, `resolve_import_path` binds silently to the
  first match in `ScopedTypeIndex` order with no import-site diagnostic
  (`REQ-2503`), because duplicate top-level Java declarations are
  flagged once by `J05001` (`DuplicateClass`, avoiding cascades per
  `REQ-3408`) and ambiguous uses are flagged at use sites (`J06003`).
  Emits `J03001` (`UnresolvedImport`) when unresolved (`REQ-4250`),
  `J03005` (`ImportRequiresCanonical`) when a nested type is reached
  through an inheriting source subtype, `J06003` when two supertypes of
  the owner declare the member type, `J04006` (`InaccessibleType`) when
  the imported type or an enclosing class on its canonical path is
  inaccessible to the importing file, a member type that the named
  subclass can't inherit among them (keeping the binding only when the
  top-level or final class is inaccessible so use sites report on their
  own), `ImportClashesWithTypeInFile` when shadowing a top-level type
  declared in the same file (JLS 7.5.1), `DuplicateSingleTypeImport` on
  conflicting single-type imports of different types, which alone is
  reported where both apply, `J04005` (`CannotAccessClassFile`) on
  corrupt bytecode, and `J06009` (`ClassFileUnreadable`) on unreadable
  class files.
- **Java static named imports (`ImportItem::StaticNamed`)**: Resolves
  the owner (including nested owners) and collects all matching static
  members (methods, fields, and member types) so overloads are
  preserved. Instance fields and methods are excluded even when they
  share the name of a static member. Emits `J03006`
  (`StaticImportNotFromClassOrInterface`) when the owner does not
  resolve to an accessible class or interface (alongside `J04006`
  (`InaccessibleType`) when the owner is inaccessible, or `J04005`
  (`CannotAccessClassFile`) when the owner class file is unloadable),
  `J03005` when the owner path is non-canonical, and `J03001` when a
  resolved accessible owner has no static member or member type of that
  name. Checks for clashes against `single_type_imports` and the file's
  own types for imported member types; a class nested in an interface is
  a static member. Two single-static imports of the same name are both
  retained so ambiguity is decided at the use site.
- **Java star imports (`ImportItem::Star`)**: An unloadable owner emits
  only `J04005` (`CannotAccessClassFile`) without a follow-on `J03001`.
  Otherwise, if `package_exists` succeeds, records
  `StarImportSource::Package`; else resolves the path as a type owner
  and records `StarImportSource::Type` (emitting `J03005` if
  non-canonical, `J04006` (`InaccessibleType`) on an inaccessible
  member-type owner, or `J03002` (`PackageDoesNotExist`) on an
  inaccessible top-level class). If neither succeeds and the path is
  non-empty, emits `J03001` when a prefix names a type or `J03002`
  otherwise. An empty malformed star import (`import .*;`) adds no
  unnamed-package star import.
- **Java static star imports (`ImportItem::StaticStar`)**: An unloadable
  owner emits only `J04005` (`CannotAccessClassFile`). Otherwise
  resolves the owner type (including nested owners) and records
  `StarImportSource::Static`, emitting `J03005` if non-canonical or
  `J04006` (`InaccessibleType`) without recording the import if the
  owner is inaccessible. Emits `J03006`
  (`StaticImportNotFromClassOrInterface`) if the path names an existing
  package; otherwise skips unresolved targets silently (`REQ-2507`).
- **Java module imports (`ImportItem::Module`, JEP 511)**: Calls
  `vlie_declaration_visibility::module_import_packages(db, from, module)`
  (`crates/frontend/vlie-declaration-visibility/src/module_imports.rs`)
  and appends exported packages to `module_on_demand` (`REQ-9751`). That
  lower-layer query reads workspace `module-info.java` descriptors
  (`workspace_module_descriptors`, extracted from `item_tree` with no
  symbol resolution), compilation-visible classpath archives (explicit
  `module-info.class` and automatic-module JARs), and JDK module
  descriptors, walking `requires transitive` edges breadth-first with
  cycle protection and honoring qualified `exports ... to` clauses and
  `--add-exports` options. Another module is read through its main
  descriptors, omitting test descriptors unless only tests declare the
  module. `vlie_salsa::is_test_source` classifies descriptor files by
  their compilation marking (SPC-0160). The importing file's own module
  is read through the descriptor the file is compiled against
  (`REQ-2856`): its compilation's, of the module its `ModulePlacements`
  entry names when it has one. A placed file whose compilation holds no
  descriptor of that module reads it as another module does. Compact
  compilation units (containing a class with `Modifiers::IMPLICIT`)
  automatically append `java.base`'s exported packages to
  `module_on_demand` (JLS 7.3, `REQ-9750`). `module_on_demand` is
  searched strictly after `on_demand` (JLS 6.4.1), filters Java
  candidates through `is_importable_from_in`, skips ambiguous on-demand
  names, and contributes completion candidates in `visible_names_at`
  after `on_demand`.
- **Kotlin named imports (`resolve_kotlin_named_import`)**: Resolves in
  order: (1) top-level type in `ScopedTypeIndex` or classpath (emitting
  `K03007` once per ambiguous named import on duplicate source types and
  binding the first `ScopedTypeIndex` match for recovery alongside
  declaration-site `K05002`, `KConflictingImport` on a second class or
  typealias of one name (`bind_kotlin_import`, for nested ones too),
  `K06013`/`K06014` on corrupt/missing-dependency bytecode;
  source-vs-classpath collisions and star-import ambiguity follow
  separate rules); (2) source top-level functions/properties, extensions
  among them, that the importing file's compilation sees via
  `source_package_members`, and classpath top-level members via
  `classpath_package_members` (from single-file facades and multi-file
  parts, skipping `@Metadata(k = 4)` multi-file facade dispatchers) when
  no source match is visible. Visibility checks run through
  `visible_by_origin` for both source and compiled classes (with
  `BytecodeTypeDecl::visibility` reading Kotlin metadata visibility for
  Kotlin callers) and `is_visible` for source top-level callables,
  covering `private` declarations outside their declaring file,
  `internal` declarations of a non-friend module or archive, and
  cross-package Java `PackagePrivate` classes. `K04002` is emitted only
  when every matching declaration is hidden and no classpath package
  callable answers (binding the declarations for recovery). A path of
  one segment names a declaration of the root package by the same steps.
  A decoded facade contributes its metadata-declared functions and
  properties. Generated JVM overloads, property accessors and bridges
  are not separate Kotlin declarations. Structural candidates remain
  available for recovery when metadata cannot be decoded. Named-import
  existence is independent of Kotlin API availability; a name that has
  only hidden or future callable declarations imports without an
  unresolved-import diagnostic, and its use sites leave the unavailable
  declarations out. A common source set therefore can't import a
  declaration only a source set refining it declares; (3) nested types,
  members of an `object`/`companion object`, enum entries, or static
  members of a Java class (all eligible overloads). An object and a Java
  class, from source or a class file, also give the members they
  inherit, through the member closure a Java static import reads: a
  superclass's static methods and fields and an interface's constants,
  but no interface's static method. A typealias of a class stands for it
  in the path. A Kotlin class gives only the static members it declares,
  so a Java static doesn't import through a Kotlin subclass. It emits
  `K03003` when only instance members of a non-object match, inherited
  ones included, and `K04002` when the file can access no member it
  binds, or a class on the path, keeping the binding for recovery; (4)
  existing bare package (emitting `KPackageCannotBeImported`); (5)
  otherwise `K03001` (`KUnresolvedImport`). An empty recovered import
  path contributes no bindings or import diagnostics.
- **Kotlin star imports (`ImportItem::Star`)**: Rejects `object`
  targets, nested ones, typealiases of an object and enum entries with
  `K03004` (`KCannotAllUnderImportFromSingleton`) and reports `K04002`
  on a class the file can't access; records `StarImportSource::Package`
  if `package_exists` succeeds, else `StarImportSource::Type` if the
  path resolves to a class/interface (bringing nested types and Java
  static members into scope), else `StarImportSource::Package`.
- **Implicit imports (`append_implicit_imports`)** appended to the end
  of `on_demand`:
- Java (`REQ-2505`): `java.lang.*`.
- Kotlin and Kotlin scripts search `kotlin.*`, `kotlin.collections.*`,
  `kotlin.annotation.*`, `kotlin.comparisons.*`, `kotlin.io.*`,
  `kotlin.ranges.*`, `kotlin.sequences.*`, `kotlin.text.*`, then
  `java.lang.*` and `kotlin.jvm.*` on JVM and Android (`REQ-2506`).
  Library facade members come from the requesting file's compilation
  view. Named and star imports retain the overload set for inference to
  check receiver and argument types. A bare call can supply its
  enclosing extension or class receiver to a library extension. Receiver
  matching includes mapped supertypes on JVM and Android.

### Declaration index, module scoping, and cross-language interop (`vlie-declaration-index`)

`crates/frontend/vlie-declaration-index/src/decl_queries/source_index.rs`
provides the cross-file lookup backbone, with module and compilation
ranking in `decl_queries/visibility.rs`:

- **`workspace_type_index(db) -> Arc<TypeIndex<'_>>`**: Reads the single
  workspace-wide `Workspace { files: Arc<[FileId]> }` Salsa singleton
  input (exposed via `Db::workspace`/`Db::set_workspace`, populated by
  `bootstrap_workspace`/`apply_workspace_scan` in production and
  `TestDb::seal_workspace` in tests). Module and compilation isolation
  is layered on top via `ScopedTypeIndex`. `Workspace::files` preserves
  deterministic discovery order (earlier declarations win within the
  same visibility rank). `workspace_type_index` uses `ModuleAssignments`
  from disk scans to distinguish module files from unassigned catch-all
  files. It keeps every top-level class from module files under
  `(package, simple_name)`, including collisions within or across
  modules, and lets the catch-all fill vacant slots in discovery order.
  This also applies to convention modules with incomplete classpaths.
  Workspaces without scanned roots index their declarations in discovery
  order. Kotlin source facade classes (`source_facade_classes`) fill
  slots where no class is indexed. Both indexes read
  `indexed_file_types`, a per-file projection of the package, class
  names, and Kotlin facade name. The projection takes names from the
  matching persisted index or the live declarations and backdates on
  body-only edits. Adding or removing a workspace file updates the
  singleton and re-runs `workspace_type_index`, relying on derived
  structural `PartialEq` backdating on `TypeIndex` (`REQ-2508`) and
  `FileImportMap` to contain downstream invalidation. Classpath (JDK and
  dependency JAR) types are never eagerly inserted into
  `workspace_type_index`; they are resolved lazily via
  `classpath_type_id_from` and `resolve_type_id_from`.
- **Kotlin source top-level index**. Each module's `unit_top_levels`
  table (`SPC-0270`) holds its functions, properties and typealiases by
  name, each function and property once under its declaring file,
  recording its visibility and whether it declares an extension
  receiver. `package_type_alias` reads its typealiases.
  `source_package_members(db, from, package, name)` returns every
  function and property of a name in a package, extensions among them,
  each as a member of its declaring file’s facade, that the compilation
  of the requesting file `from` sees (`compilation_sees`). Within a
  module, a file sees the files of its own compilation and of the
  compilations it reaches through dependency, refinement and friend
  edges, so a common source set sees nothing a source set refining it
  declares. Across modules, a file sees another module's declarations
  only through a classpath edge of its compilation when the model states
  both modules' edges, and sees every module when it doesn't; a file
  outside every compilation sees as its module's `main`, the compilation
  its class view reads through, and without one sees the whole
  workspace. The package scope and named imports read this lookup, and
  signature help reads the same tables under the same rule through
  `kotlin_callables`.
- **Kotlin API-version callable availability
  (`is_kotlin_member_available`, `is_kotlin_callable_available_at`,
  `resolve_reference_name_in_body`,
  `has_api_hidden_unqualified_reference`, `package_callable_class`,
  `resolve_callable_type_name`)**: When the requesting file is Kotlin or
  KotlinScript, callable candidates (functions, properties,
  constructors, source enum entries, and typealiases in constructor-call
  or callable-reference position) whose `KotlinApiAvailability` requires
  an API version newer than
  `vlie_salsa::kotlin_api_version(db, from_file)` for the active
  `KotlinApiUseSite` (`Read`, `Write`, or `Reference`), or which that
  version hides as deprecated, are excluded at use-site lookups
  unconditionally, including visibility-recovery (`*_any`) lookups, so
  unavailable callables yield to available competing overloads and are
  never reported as inaccessible. Override shadowing (`member_closure`
  and `members_over_type_closure_keyed`) runs before API filtering so an
  unavailable override shadows its base declaration rather than falling
  back to it, and member imports (`class_import`) resolve without API
  filtering so importing an unavailable member does not emit `K03001`.
  Java readers ignore `@SinceKotlin`, and classifier type-position
  lookups remain unfiltered by API version.
- **Module and compilation scoping (`ScopedTypeIndex`, `visible_types`,
  `module_visibility`)**: Filters and ranks source `TypeId` candidates
  for the requesting `FileId` (`REQ-9726`, `REQ-9746`):
- Excludes Kotlin source facade classes when the requesting file is
  Kotlin or KotlinScript (only Java sees `*Kt` facades; `REQ-9913`,
  `REQ-6045, REQ-6046`).
- Within one module, keeps only declarations in the requesting file's
  compilation or its transitive `depends_on` compilations or the source
  sets it refines (`compilation_id_distance`). A common source set's
  declarations belong to that source set alone, as kotlinc compiles it
  once, so every compilation that refines it resolves one declaration
  (`REQ-2547`). Where a compilation sees an `expect` class and its
  `actual`, the `actual` alone is a candidate. Of the declaring views of
  a physical source file a reader can see, a nearer view shadows a
  farther one. Distance follows dependency, friend, and refinement edges
  within its module and the nearest classpath edge to another module,
  with module order breaking ties across modules. Distinct physical
  source files retain their separate identities. Source callable and
  typealias visibility uses the same rule through `compilation_sees`.
- A source path file belongs to no compilation, and a compilation sees
  it only through a source path (`vlie-declaration-index`'s
  `source_path`, REQ-9509). On the compilation's own source path, its
  own or else its module's, it ranks after every declaration of a
  compilation the reader depends on, in the order of the entries. On the
  source path of a compilation the reader depends on, it comes from that
  compilation's output and ranks last. A compilation given no source
  path, or an empty one, sees neither its siblings' source path files
  nor its module's. A source path file itself reads as a compilation
  whose source path holds it, the module's `main` first.
- Across modules, a compilation edge to a Kotlin multiplatform source
  set reads that set and the sets it refines, and no sibling target's.
  An edge to a shared source set stands for the module's metadata and
  reads each shared set compiled for every target of the reading source
  set (`Refinement::covers`). It matches targets by name, then by
  platform, then as any two JVM targets. An edge to a compilation
  outside a refinement graph reads every compilation of its kind, test
  or not, because they share an output (`REQ-2547`).
- Across modules, ranks the requesting file's own module first, then its
  declared dependency modules in edge order, omitting unrelated modules
  whose edges are known.
- Single-type imports, same-package lookup, on-demand imports, and
  completion enumerate visible source names through `ScopedTypeIndex`.
  After visibility ranking, `canonical_in_view` selects the reader's
  platform class alone when a source declaration comes from another
  compilation's output and the reader's platform supplies the binary
  name (`SPC-0720`). `resolve_type_id_from` and
  `resolve_type_id_in_view` use the same rule. A file with a module
  assignment and no explicit compilation, such as a source-path file,
  reads as its module's `main` compilation when the workspace records no
  compilations or the recorded table holds that `main`. Its lookups and
  its class view then filter by that compilation, so neither sees a
  class only the module's `test` compilation compiles.
- `resolve_type_ref_in_class_in` and `resolve_supertype_ref_in` resolve
  names in the declaring source's body or header scope and apply the
  reading compilation's platform identity. This keeps inherited
  signatures, fields, supertypes and thrown types consistent with the
  reader's imports. Source patches and modules declaring
  `java.lang.Object` retain source identity.
- **`type_decl(db, type_id)` and
  `type_decl_from(db, from_file, type_id)`**: Return `Arc<TypeDecl>`.
  `type_decl_from` selects the classpath copy visible to `from_file`'s
  compilation. Bytecode, anonymous, and error origins without a provider
  fall back to `TypeDecl::error(0)`.
- **Java/Kotlin interoperability**:
- Kotlin top-level functions and properties in a file are exposed to
  Java as a synthetic file facade class (`source_facade` /
  `source_facade_classes`, honoring `@file:JvmName` and
  `@file:JvmMultifileClass`; `REQ-9913`, `REQ-6045, REQ-6046`,
  `REQ-9917`).
- Kotlin member lookup on a compiled Kotlin class
  (`TypeDecl::members_named_in`) resolves functions and properties by
  their metadata names and excludes JVM-only property getters, setters,
  and backing fields (`PropertyPart`), `$default` bridges
  (`DefaultBridge`), JVM-only names of renamed functions (`@JvmName`,
  value-class mangling, internal `$module` suffixes), and instance
  methods absent from decoded Kotlin class metadata. Legacy
  interface-default forwarding methods leave the inherited Kotlin
  declaration visible with its receiver-lambda signature. Because those
  JVM-only artifacts are absent from the Kotlin-visible member set, they
  neither answer calls, `super` accesses, callable references, or
  imports nor shadow Kotlin extensions of the same name. Java callers
  continue to read the class file's JVM members via `members_by_name`.
- A Java getter and the setter paired with it (`getX`/`isX` and `setX`)
  are synthesized into a Kotlin property during member lookup, through a
  receiver and by a bare name (`walk/java_property.rs`, `REQ-9917`,
  `REQ-9971`). A Java class in the receiver's supertype closure exposes
  both its own getters and accessible JVM-visible `fun getX()` methods
  inherited from Kotlin superclasses (skipping Kotlin JVM property
  parts, compiler-synthesized methods, and inaccessible declarations).
  An accessible instance field or property comes before it, and an
  extension property and a field the code can't access come after it. A
  method of the same name does not shadow a synthetic property or
  extension property read through an implicit receiver. Record component
  accessors, Java annotation element methods, and methods exposed as
  properties by a mapped Kotlin class, including overrides of the
  corresponding Java accessors, count as value declarations for a read
  (`SPC-0530`). Ordinary member, local, and captured functions leave
  value lookup open (`REQ-9716`). Only a value or type of the name hides
  a package qualifier. A Java `static` field is not a member of an
  instance receiver, so it does not shadow a synthetic property or
  extension property read, written, or invoked through an instance; it
  remains reachable through a static type qualifier or, by bare name
  inside a Kotlin subclass of the Java class, after synthetic and
  extension properties. A getter the code can access comes before a
  hidden one that gives the same name. Across nested implicit receivers,
  bare-name lookup searches accessible members, accessible Java getters,
  and extensions at each tower level. A receiver before the first
  lexical value, including the owning receiver of a direct JVM accessor,
  checks for a declared property before a synthetic Java getter. This
  preserves the mapped Kotlin property's type and nullability. The
  lookup falls back to an inaccessible member or hidden getter, so an
  inaccessible inner-receiver member or getter never shadows an
  accessible property, getter, or extension on an outer receiver or in
  lexical scope; the nearest inaccessible candidate stays bound when
  nothing accessible answers, so its read reports `K04002` for source
  members. A read calls the getter and an assignment calls the setter,
  and in a bare call the property's value competes with the functions of
  the name (`SPC-0550`).
- JVM projection annotations (`@JvmName`, `@JvmStatic`, `@JvmField`,
  `@JvmOverloads`, `@JvmSynthetic`) are modeled in
  `vlie-declaration-index`.

### Layer 2: `BodyScopes`, pattern scoping, and constants

`BodyScopes<'db>`, `ScopeData`, `ScopeKind`, `ImplicitReceiver`,
`ImplicitReceiverKind`, `ScopeIdx`, `PatternIntroduction`, and
`IntroductionRule` are defined in
`crates/frontend/vlie-hir-model/src/scopes.rs` and re-exported by
`crates/frontend/vlie-name-resolution/src/scopes.rs` (`REQ-2539`).
Keeping these types in `vlie-hir-queries` avoids a `vlie-hir-queries`
<-> `vlie-name-resolution` crate cycle because HIR lowering builds
`BodyScopes` using `ExprId`, `StmtId`, and `BindingId` from
`vlie-hir-queries`, keeping the dependency strictly one-way
(`vlie-name-resolution -> vlie-hir-queries`). Because `vlie-hir-queries`
has no access to name resolution or resolved types, `ScopeData` stores
unresolved `PatternIntroduction` rules evaluated by
`vlie-name-resolution`. `BodyScopes<'db>` is built during HIR lowering
inside `function_body` and maps every `ExprId` and `StmtId` to its
innermost `ScopeIdx<'db>` (`REQ-2510`, `REQ-2511`).

`ScopeKind` has nine variants:

| Variant       | Created by                                                                                                                                                                                 |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Function`    | Root function, method, constructor, or initializer scope (parameters live here).                                                                                                           |
| `Block`       | `{ }` block statement, Kotlin block body, initializer block, or Kotlin local declaration continuation.                                                                                     |
| `Declaration` | Remainder of a Java block or switch block after a local variable declaration (JLS 6.3).                                                                                                    |
| `For`         | Java `for`-loop init bindings outliving the loop body (`REQ-2541`) and Kotlin `for` iteration and destructuring component bindings (`REQ-2540`).                                           |
| `Lambda`      | Lambda literal parameters (`REQ-2542`) and Kotlin local function parameters and body (`lower_kt_local_fun`, which binds the local function's own name in the enclosing scope, `REQ-2543`). |
| `When`        | Kotlin `when` expression subject binding.                                                                                                                                                  |
| `Catch`       | `catch` clause exception parameter.                                                                                                                                                        |
| `TryResource` | Java `try`-with-resources header bindings (JLS 14.20.3).                                                                                                                                   |
| `Pattern`     | Java pattern-variable scope (JLS 6.3.1, 6.3.2), optionally carrying `introduced_by: Option<PatternIntroduction<'db>>` (`REQ-2544`).                                                        |

- **Kotlin implicit lambda parameter**: The `Lambda` scope of a lambda
  written without a parameter list holds no binding for `it`, because
  the lambda takes one only where its expected type is a function type
  or a functional interface of one parameter, which lowering doesn't
  know. Lowering links each name `it` to the lambdas around it
  (`KotlinSites`, `SPC-0610`), and inference picks the innermost one
  whose target gives it the parameter (`SPC-0560`). Lexically, the
  parameter behaves as a binding of that lambda's scope: it hides an
  `it` declared around the lambda, a local or parameter `it` declared
  inside the lambda hides it, and lambdas nested in it and the members
  of a local or anonymous class see it unless they have an `it` of their
  own. A lambda that takes no implicit parameter is transparent to the
  name. A call through a written receiver can select the implicit
  parameter as a local value of an extension-function type. Unlike a
  name read, the call can select an enclosing parameter when a closer
  declaration or parameter is inapplicable, including through a class
  boundary (`SPC-0550`).
- **Pattern-scope completion (`completion.rs`)**: For a Java `Pattern`
  scope opened after an `if` or loop, lowering records a
  `PatternIntroduction` (`IntroductionRule::If { abrupt, normal }` or
  `IntroductionRule::Loop(loop_expr)` plus enclosing `labeled`
  statements). `completion::can_complete_normally` and
  `completion::introduction_in_force` live in `vlie-name-resolution` as
  plain (non-Salsa) functions reading the cached structural HIR graph
  (`FlowSkeleton::control`, `children`, and `controls`) in
  `completion/reader.rs`. The reader uses `constant::OnDemandConstants`
  because `vlie-cfg-queries` sits above `vlie-name-resolution` and
  `vlie-inference-bodies` (`SPC-0100`) and `body_constants` resolves
  every name in a body, so calling `body_constants` from a Salsa query
  inside name resolution would cycle. Every consumer walking
  `BodyScopes` directly (flow analysis, inference walks, and
  `J05005`/`J05011` redeclaration checks) reads
  `completion::scopes_in_force`, `completion::local_named_in_force`, or
  `completion::introduction_in_force` so pattern variables whose
  introducing statement does not keep them in scope are never observed.
  `introduction_in_force`, `local_named_in_force`, and `scopes_in_force`
  take an on-demand `is_enhanced` predicate answering whether a Java
  `switch` statement is enhanced by its selector's inferred type
  (`completion::selector_type_is_enhanced`, JLS 14.11.2), which cannot
  complete normally by matching no label. Break and continue ownership
  comes from the structural HIR `JumpTargets` relation (`SPC-0610`). The
  completion reader uses a heap worklist over the graph’s regions for
  blocks, loop bodies, switch arms, and cleanup, without re-lowering
  HIR. Separate read states isolate recovery-only regions and switch
  expression arm roots. It reads switch expressions in `if` conditions,
  monitor locks, switch selectors and label operands at their graph
  regions, preserving abrupt recovery targets across those evaluations.
  It consults `is_enhanced` only for a switch statement with no
  `default`, no pattern or `null` label, no completing arm, and no
  reachable `break`. Inside an active inference walk
  (`vlie-inference-bodies`), `WalkFacts` answers `switch_is_enhanced`
  for the current body from the selector types already recorded in
  lexical order in `in_progress.expr_tys` (and for enclosing creating
  bodies via `inference_cyclic`), avoiding any Salsa query cycle.
  Callers above inference (`vlie-cfg-queries`, `vlie-analysis`, and the
  IDE owner crates) supply either `vlie_inference_bodies::InferredFacts`
  or `SwitchFacts` over `InferenceResult::java_exhaustive_switches`
  (read by `vlie_cfg_queries::SwitchCoverage`), so resolution, constant
  folding, inference, flow analysis, and IDE services agree on every
  introduction. Callers below inference (such as the memoized
  `body_constants` query) pass `WrittenFacts` (returning `false` for
  `switch_is_enhanced`) and read case labels alone.
- **Compile-time constant evaluation (`constant.rs`)**: The JLS 15.29
  constant evaluator (`body_constants`, `body_constants_with`,
  `constants_of_body`, `constants_of_body_with`, `constant_value_with`,
  `is_restricting_guard_with`, `OnDemandConstants`) lives in
  `vlie-name-resolution` below both `vlie-cfg-queries` and
  `vlie-inference-bodies` because a constant expression's type follows
  from literals and declared types of constant variables alone,
  requiring no `InferenceResult` (`REQ-2700`) and keeping flow folding
  (`REQ-9729`) and typing narrowing/switch-label folding (`REQ-9780`) in
  exact agreement. Because a JLS 6.3.2 pattern variable introduced after
  an enhanced `switch` over a sealed type can shadow a `static final`
  constant field of the same name, callers inside or above inference
  (`InferenceContext`, `completion::reader::CompletionReader`,
  `vlie-cfg-queries` flow and field-initialization analysis) evaluate
  through the `*_with` entry points or
  `OnDemandConstants::with_switches` / `with_facts`, which fast-path to
  the memoized `body_constants` query whenever a body has neither
  conditional pattern introductions nor an enclosing local or anonymous
  class. It folds literals, operators, casts to primitive or `String`,
  conditionals, and constant variables (`final` locals, source fields,
  and bytecode `ConstantValue`), and recovers cyclic field-initializer
  dependencies as non-constant (`None`). A qualified constant field name
  resolves its type qualifier at the expression's position through local
  declarations, enclosing and inherited member types, then the file's
  imports. Body-local lookup shares the hierarchy type-name lookup with
  class headers; the source-class scope also resolves the member types
  of a Java type parameter through its bounds. A local is a constant
  variable when `Body::local_declarations` names a `let` with an
  initializer for it and its binding is immutable; the evaluator reads
  that initializer directly, with no table of the body's locals built
  per evaluation (`REQ-8530`).

  The Java evaluator (`constant/java.rs`) walks expression IDs in
  post-order on a heap worklist. Both body-wide and on-demand evaluation
  use the same memoized traversal, including dependencies on local
  initializers. An expression in progress is provisionally non-constant,
  so cycles within the body terminate. Expression nesting adds worklist
  entries without consuming native stack frames or imposing an evaluator
  depth limit. For a qualified name `TypeName.Identifier`, the evaluator
  first checks JLS 6.5.2 leading-segment variable shadowing (locals,
  parameters, and fields in scope make it an `ExpressionName`, not a
  constant expression) and requires the resolved member to be a `static`
  field (including implicitly `static` interface fields). An enum
  constant is no constant variable (JLS 4.12.4). `String` as the type of
  a field, local or cast is the class its scope gives.

- **Kotlin constant evaluation (`constant/kotlin.rs`,
  `constant/kotlin/resolve.rs`, `constant/kotlin/applicability.rs`, and
  `kotlin_literals.rs` and `kotlin_intrinsics.rs` of
  `vlie-constant-evaluation`)**: The evaluator runs iteratively on an
  explicit heap worklist (imposing no native stack depth limit) and
  reads HIR, name resolution, and the file's resolved `TargetVersions`
  (`vlie_salsa::resolve_target_versions`) to fold literals, string
  templates (`null` in one included), built-in operators and members,
  ordering of `String` and `Boolean`, casts to the type a value has,
  companion constants of numbers and `Char` (including floating-point
  limits, NaN, infinities, surrogate bounds, and qualified references
  such as `kotlin.Int.MAX_VALUE` and `Int.Companion.MAX_VALUE` while
  respecting shadowing declarations), `String.get` / indexing, signed
  and unsigned `compareTo` (including `Unsigned.compareTo` and JVM
  `Float.compare` / `Double.compare` ordering where all NaNs compare
  equal and greater than `+Infinity` and `-0.0 < +0.0`), and simple,
  qualified, and `.kts` script top-level `const val` references
  (`script_property_constant`, with Salsa cycle recovery), named with
  their package among them. The declared type of a property and the type
  of a cast resolve in the class around them. An operator call on
  integer literals takes the expected type, as `1 shl 3` for a `Long`.
  Matching kotlinc 2.5.0, negated `-2147483648` folds to `Int.MIN_VALUE`
  and `-9223372036854775807L - 1L` folds to `Long.MIN_VALUE`, whereas
  overflowing signed (`> Long.MAX_VALUE`, including
  `9223372036854775808`, `-9223372036854775808`, and
  `-9223372036854775808L`) and unsigned (`> ULong.MAX_VALUE`) literals
  are recorded in `Body::overflowing_literals` (`K00016`) and do not
  fold to a constant value (`None`). Floating-point comparison operators
  of a computed value use IEEE 754 semantics (where `NaN != NaN` and
  `-0.0 == +0.0`), while the stored value of a `const val` is the one
  `equals` and `compareTo` give, as is that of `.equals()`. Extension
  intrinsics verify declaration identity against written scopes
  (`resolve_extension_in_written_scopes`) and file imports: a non-stdlib
  declaration in a nearer scope prevents folding when its signature can
  take the call. Type aliases in a candidate signature expand in its
  declaring scope, including function-valued properties and parameter
  types. Named and spread vararg arguments supply arrays; positional
  arguments supply elements. Local and captured functions retain their
  operator modifier in HIR. Invoke extensions can accept nullable
  property values through their type parameter bounds. Context
  candidates retain their written types and declaration scopes,
  including nullability and parameterized receivers. The
  `WrittenTypeRelations` port uses the declared-type subtype checker
  from `vlie-type-relations` without reading body inference. Import
  aliases resolve to their canonical stdlib target and take the original
  name away, and `kotlin.experimental` extensions require
  `kotlin.experimental` to be imported or the current package. Signed
  `floorDiv` and `mod` (and floating-point `mod`) fold, and the unsigned
  ones with the functions below. When `IntrinsicConstEvaluation` is
  enabled for the file (by default from Kotlin 2.5, or earlier via
  `-XXLanguage:+IntrinsicConstEvaluation`), the evaluator also folds
  `kotlin.text` `String.uppercase()`, `String.lowercase()`,
  `String.trim()`, `String.trimStart()`, `String.trimEnd()`,
  `String.trimIndent()`, and `String.trimMargin()` (with default `"|"`
  or a non-blank prefix) directly over UTF-16 `JvmString` code units so
  unpaired surrogates are preserved and whitespace matches Kotlin's
  `Char.isWhitespace` (the JVM's `Character.isWhitespace` or
  `Character.isSpaceChar`, so no-break spaces count), and the text on
  each side of an unpaired surrogate maps its case on its own;
  `Enum.name` (when no visible Java instance field `name` hides it);
  `KCallable.name` (resolving type-qualified, constant-bound, and
  unbound targets via `members_over_type_closure`,
  `resolve_extension_in_body`, and written scopes, returning `"<init>"`
  for constructor references, and rejecting unresolved, ambiguous, or
  non-constant-receiver references); `kotlin.Char(Int)` (unqualified,
  package-qualified, or aliased, rejecting shadowed callables) for
  `0..=65535`. The nearer written callable must accept the argument
  mapping (including names, defaults and varargs), receiver, context
  arguments and operand type. A function-valued property or a property's
  accessible `operator invoke` competes only when its value is callable
  with those arguments; a Java method follows Kotlin's operator
  convention. Other intrinsic calls include `inc()` / `dec()`;
  `equals(Any?)` (non-constant on `null` arguments); and
  `kotlin.experimental` `Byte` / `Short` bitwise `and`, `or`, `xor`, and
  `inv`. Properties with declared types retain those types, and an
  unsigned literal with a `u` suffix takes the expected unsigned width
  in a typed initializer or a bitwise call when it fits. For a bitwise
  call on `ULong`, an unsigned literal operator tree computes in `UInt`
  before widening. The evaluator folds unsigned arithmetic, comparisons,
  bitwise functions, and explicit numeric conversions for editor
  features independently of compiler checks on `const val` initializer
  eligibility. Projected JVM fields resolve back to their Kotlin
  declarations for evaluation. A source-field memo preserves the Kotlin
  value. The `kotlin_default_value` entry point evaluates a detached HIR
  default in its declaration scope, using the parameter's expected type
  and the same constant evaluator and coercion rules as property
  initializers. Change-signature refactorings use this value for Java
  arguments. For compiled properties, Kotlin readers use property
  metadata to recover the unsigned type and reinterpret the bits of the
  linked JVM field, including fields stored on a companion’s enclosing
  class or on the `@Metadata(k = 4)` multi-file facade named by a
  `k = 5` part’s `multifile_facade` in the same archive and reading
  view. Java readers receive the signed `byte`, `short`, `int`, or
  `long` JVM field value for an unsigned constant, matching the class
  file's `ConstantValue` attribute.
- **Kotlin package classifiers (`package_class`)**: A qualified name
  such as `lib.Name` reaches the class the package declares, or the
  class a `typealias` of the package stands for. Package-qualified
  constructor calls (`lib.Name(1)`) use the same lookup after checking
  whether the package's first segment is shadowed by a value or type.

### Resolution entry points and the seven-step tower

Primary entry points in
`crates/frontend/vlie-name-resolution/src/resolve/mod.rs`:

- `resolve_name_in_body(db, file_import_map, func, body, scope, name, ns, facts) -> SmallVec<[ResolvedName<'db>; 1]>`
  — resolves a simple identifier in a function body, filtering by
  visibility and (for Java value lookups) excluding methods via
  `filter_variables` (JLS 6.5.2, 6.5.6.1).
- `resolve_kotlin_variable_in_body(db, file_import_map, func, body, scope, name, facts)`
  resolves a Kotlin name read with no call. A function of the name,
  whether local, member, inherited, companion or top-level, is no
  candidate and ends no level of the tower, so `name.member` beside
  `fun name()` reads the property further out. A local function is no
  variable for any read or write: `BodyScopes::local_named` and
  `BodyScopes::variables_named` pass over it.
  `resolve_kotlin_variable_in_body_any` is the same lookup whatever the
  visibility. Classifiers are looked up apart, and `resolve_path` and
  constant evaluation read the head of a path and a name alone through
  this lookup. (REQ-9716)
- `resolve_callee_in_body(db, file_import_map, func, body, scope, name, facts) -> SmallVec<[ResolvedName<'db>; 1]>`
  — resolves a call target using `filter_callable` (JLS 6.5.7.1 method
  namespace), so fields and locals do not shadow callable methods in
  Java.
- `resolve_kotlin_call_in_body` uses both namespaces and the
  applicability predicate for an unqualified call, and the value
  namespace for explicit-receiver extension lookup. The resolver groups
  local functions of a name by their written lexical block ranges
  (`BodySites`) and offers classifiers (including local classes in scope
  at the call's position) and functions of the same name at one scope
  level, with constructor applicability supplied by inference
  (`SPC-0550`). For a call inside a local or anonymous class, the same
  lexical-block lookup walks the captured bodies, using the class
  declaration position and retaining each binding's declaring body.
  Enclosing class levels include declared and inherited nested
  classifiers alongside callable members. For resolved JVM member
  closure shapes, mapped class names share their JVM erasure key. An
  override written with a Kotlin mapped parameter type therefore shadows
  the inherited Java signature. The superclass constructor arguments of
  a Kotlin object literal add an inherited classifier scope, after
  applicable lexical bindings and before enclosing class and import
  levels. The scope exposes accessible superclass classifiers but
  supplies no implicit instance receiver.
- `resolve_matching_value_in_body` walks the value namespace with a
  caller-supplied predicate, applying it at each scope level before
  deciding whether that level has a candidate. Kotlin `when` shorthand
  uses it to find actual competing values while skipping callable
  declarations (SPC-1570). Predicate-based lookups bypass the per-scope
  memo.
- `resolve_matching_kotlin_variable_in_body` applies a use-site
  predicate to Kotlin variable lookup at each scope level. Inference
  uses it to select readable members, including Java record and mapped
  property accessors, and enforce class-private and protected access
  (SPC-0540).
- `resolve_extension_in_body(db, use_site, name, facts, accepts) -> SmallVec<[ResolvedName<'db>; 1]>`
  — resolves Kotlin extension names for receiver and signature lookup:
  the declarations of the nearest scope that has one the caller's
  predicate `accepts`, and only those. A refused declaration neither
  answers nor ends the walk. Inference refuses a value that can't be
  invoked, a function that doesn't take the arguments, and one that
  can't take the call's explicit receiver (`SPC-1570`, `K06007`). A
  lookup with a predicate is answered directly, not from the per-scope
  memo.
- `extension_properties_of_dispatch` reads the named extension
  properties of a dispatch class and its inherited members. Local and
  anonymous declarations come from the declaring body, with inferred
  supertypes supplied by inference. The inference walk retains the typed
  dispatch receiver, substitutes its class arguments, and searches the
  implicit receiver tower in order, filtering by receiver and invocation
  applicability. Ordinary member-property lookup excludes declarations
  with an extension receiver.
  `resolve_extension_property_in_body_for_use` supplies lexical and
  imported declarations. Nullable dispatch receivers are used for
  recovery when no safe declaration answers. Kotlin DataFrame schema
  properties are resolved by inference from the typed receiver's schema
  argument at the extension-property stage. The synthetic member's owner
  and index identify the selected column (`SPC-0540`, `SPC-0700`).
- `resolve_extension_property_in_written_scopes(db, site, name, facts, accepts)`
  — the extension properties of the name in the scopes the file writes
  or declares, without the default imports, as
  `resolve_extension_in_written_scopes` gives the functions; the two
  name the candidates of a property access that takes none.
- `resolve_name_in_body_any(db, file_import_map, func, body, scope, name, ns, facts) -> SmallVec<[ResolvedName<'db>; 1]>`
  — same tower without visibility filtering, used by
  `vlie-inference-bodies` to report access diagnostics
  (`J04001`/`K04002`) when the filtered lookup returns empty
  (`REQ-2530`).
- `resolve_name_in_class(db, file_import_map, from_file, enclosing, name, ns) -> SmallVec<[ResolvedName<'db>; 1]>`
  — resolves a simple name outside a body (for example, in annotation
  element values on a class or member), sharing the exact same
  enclosing-class (`members_of_enclosing`) and `FileImportMap`
  resolution steps as `resolve_name_in_body` (omitting only body-local
  steps) so annotation element-value resolution never drifts from body
  resolution.
- `resolve_path(db, file_import_map, func, body, scope, path, facts) -> PathResolution<'db>`
  — resolves multi-segment paths (`a.b.c`) left to right (`REQ-2545`).

Key entry-point invariants:

- **No `InferenceContext` dependency (`REQ-2500`, `REQ-9300`)**:
  `resolve_name_in_body`, `resolve_callee_in_body`,
  `resolve_extension_in_body`, `resolve_name_in_body_any`, and
  `resolve_path` are plain functions over cached Salsa queries
  (`function_body`, `file_import_map`, `workspace_type_index`, and the
  per-scope `scope_answers`), with no `InferenceContext` parameter.
  Simple-name and structural path resolution depend only on the scope
  tower, imports, and class members; expression-receiver member access
  (`foo.bar`) and extension lookup through inferred receivers stay in
  `vlie-inference-bodies` via `PathResolution::NeedsInference`.
- **Local and anonymous class supertypes**: Body resolution entry points
  (`resolve_name_in_body`, `resolve_callee_in_body`,
  `resolve_extension_in_body`, `resolve_name_in_body_any`,
  `resolve_path`) and `members_over_type_closure` read non-qualified
  local and anonymous class direct supertypes through the tracked
  hierarchy queries (`resolved_superclass` and `resolved_interfaces`),
  which include implicit roots (`java.lang.Object`, `java.lang.Enum`,
  `java.lang.Record`, `kotlin.Any`, `kotlin.Enum`) and enum constant
  bodies (JLS 8.9.1). In `member_closure`, method override-hiding tracks
  receiver-aware erased signatures (including Kotlin extension
  receivers) and partitions extension properties from ordinary
  fields/properties so an own ordinary member does not hide an inherited
  member extension of the same name before a caller's predicate filters
  candidates. For a qualified Java anonymous creation
  (`outer.new Inner() {}`), whose supertype depends on the inferred type
  of `outer`, `resolved_superclass` returns `None`, never falling back
  to resolving `Inner` in the creating class's lexical scope; inference
  and analysis callers read the creating body's inferred supertype
  through `vlie_inference_bodies`'s `qualified_anonymous` wrappers
  (`vlie_inference_bodies::{resolve_name_in_body, resolve_name_in_body_any, resolve_callee_in_body}`).
- **Explicit `ResolutionFacts` parameter**: Because
  `vlie-name-resolution` sits below `vlie-inference-bodies`, passing
  `ResolutionFacts` explicitly to `resolve_name_in_body`,
  `resolve_callee_in_body`, `resolve_extension_in_body`,
  `resolve_matching_value_in_body`, `resolve_kotlin_call_in_body`,
  `resolve_name_in_body_any`, `resolve_path`, and `visible_names_at`
  keeps every inference dependency explicit and compile-checked at each
  call site rather than using a database hook or duplicate partial
  typer. `ResolutionFacts` supplies whether a Java `switch` statement is
  enhanced by its selector's inferred type (`switch_is_enhanced`).
  `WrittenFacts` returns `false` for `switch_is_enhanced`. `SwitchFacts`
  delegates `switch_is_enhanced` to a caller-supplied predicate for
  constant folding and flow checks that already computed exhaustiveness.
  `vlie_inference_bodies::InferredFacts` answers `switch_is_enhanced`
  from finished body inference outside a walk, while
  `InferenceContext::resolution_facts` (`WalkFacts`) answers it for the
  body under inference from its in-progress selector types without
  cycling.
- **Capture site (`capture_site`)**: A member of a class declared in a
  body reads the locals in scope at the declaration of the outermost
  class around it in that body. Name resolution and inference share this
  scope, so a local declared after the class is not captured.
- **Captured local (`captured_local`)**:
  `captured_local(db, func, name) -> Option<CapturedLocal<'db>>` walks
  the capture sites outward from `func`, innermost body first, and
  returns the first local value `name` in scope at a site, with the body
  that declares it (`CapturedLocal { owner, binding }`). It reads only
  lowered bodies and scope trees, never inference. A local function is
  skipped by `BodyScopes::variables_named`. A local value of `func`'s
  own body hides every result, and the caller checks that first. Kotlin
  flow analysis uses it to tell whether a member body's write names a
  local of an enclosing body (`K21001`, and the `K17005` capture scan in
  `SPC-1680`).
- **Explicit `body: &BodyWithSourceMap<'db>` parameter (`REQ-9107`)**:
  Every body-resolution entry point taking a `ScopeIdx<'db>` receives
  the `&BodyWithSourceMap<'db>` whose scope arena minted `scope` rather
  than re-deriving the body via
  `vlie_hir_queries::function_body(db, func)`. Every `FunctionLoc` names
  one body (a Kotlin class's initialization body has
  `BodyOwner::ClassInit`, so it never shares an address with a member's
  body), but a caller may also resolve in a body no address lowers, such
  as the Java field-initializer body constant evaluation builds, whose
  scopes `function_body(db, func)` would not mint. A scope index is
  meaningful only in the arena that minted it: the same raw index can
  name a different scope of another body, so a lookup reads every scope
  from the passed body alone. The per-scope memo answers a lookup only
  when the passed body and import map are, by pointer identity, the ones
  `function_body(db, func)` and `file_import_map(db, file)` return; any
  other body is answered directly from its own scopes. Kotlin call
  lookup reads the indexed lexical-block ranges only for the tracked
  body whose binding and class IDs index them.
- **Per-scope lookup cost (`REQ-8554`, `REQ-7424`)**: A simple-name
  lookup in a body never walks the scopes between `scope` and the root.
  `BodyScopes` carries an index built with the tree at lowering: one
  depth-first walk numbers each scope as an interval holding exactly the
  intervals of the scopes it encloses, and per binding name the
  declaring scopes are kept in walk order, each linked to the nearest
  declaring scope around it. A name declared in more than one scope also
  records each walk position where its innermost declaring scope
  changes, so one binary search over those positions finds the nearest
  declaring scope around `scope`, whatever the number of sibling
  declarations closed before it; a name declared once is answered from
  its single interval. `walk_scope_tower_locals` reads the declaring
  scopes from there outward, nearest first, and the scopes holding
  implicit receivers are read the same way. A Java body of `n`
  sequential locals, whose tree nests `n` declaration scopes, therefore
  resolves its names in time linear in `n`; the `scope_probes` counter
  (`vlie-hir-queries`) counts the index positions these searches
  inspect. JLS 6.3.2 introductions are judged lazily on the passed body
  (`introduction_in_force`), only for a declaring scope the lookup
  reaches.
- **Per-scope answers (`REQ-8554`)**: `resolve_name_in_body`,
  `resolve_callee_in_body`, and `resolve_name_in_body_any` share one
  lookup (`resolve/lookup.rs`), parameterized by a `Mode`: `Visible(ns)`
  filters by visibility, `Any(ns)` does not, and `JavaCallee` keeps only
  callables (JLS 6.5.7.1). `body_uses(db, func)` (`lru = 128`) lists,
  per scope, the simple names the body's HIR uses there: each path's
  first segment and each receiverless call's name.
  `scope_answers(db, func, scope, mode)` (`lru = 1024`) answers each of
  those names once for the scope: a local declared in an unconditional
  scope, or the result of the layers after the anonymous-class chain
  (implicit receivers, enclosing class members, and the import map),
  together with whether a conditional `Pattern` scope declares the name.
  A lookup reads its name's answer and then, at the use, judges a
  conditional local with `introduction_in_force` (via the caller's
  `ResolutionFacts::switch_is_enhanced`) and consults the anonymous and
  local class chain with the caller's `ResolutionFacts`, which outranks
  the memoized layers; a name the HIR does not use there, such as a
  synthesized one, is answered directly. Memo entries are bounded by the
  uses per scope, not by the occurrences of a name, and repeated
  occurrences of a name in a scope cost one lookup of the layers after
  the locals, which the `nonlocal_lookups` counter counts. Both queries
  carry `unsafe(non_salsa_values)`, because their keys and values hold
  `la_arena` scope and binding indices; they compare structurally so
  Salsa backdates an unchanged answer. Neither reaches inference, so
  they never sit on a query cycle.

#### Resolution priority order

For a simple name in a body (`REQ-2512`, `REQ-2514`–`REQ-2517`,
`REQ-2519`, `REQ-7342`–`REQ-7344`, `REQ-7511`, `REQ-8364`, `REQ-8371`):

1. **Local bindings and parameters** (`walk_scope_tower_locals`): Reads
   the scopes that are `scope` or enclose it and declare the name,
   nearest first, through `completion::local_named_in_force_matching`; a
   later binding in a scope shadows an earlier one, a conditional
   `Pattern` scope counts only where `introduction_in_force` holds, and
   a binding rejected by the caller's acceptance predicate falls through
   to enclosing declarations.
2. **Anonymous and local class chain** (`anonymous_class_scope`): If
   `func` belongs to a local or anonymous class declared inside a
   creating method, walks each nested body-local class layer (own and
   inherited members via `members_over_type_closure`, backed by
   `resolved_superclass` and `resolved_interfaces`), then captured
   locals (`ResolvedName::Captured`, using
   `completion::local_named_in_force_matching` with `ResolutionFacts`
   and the caller's acceptance predicate for conditional pattern
   bindings in creating bodies) from the creating body outward. In
   Kotlin the captured locals of every body around come before the
   members of these classes, of implicit receivers and of enclosing
   classes (`captured`), as kotlinc orders them (`REQ-6912`), and
   completion lists them in that order (`resolve/visible_names.rs`). The
   resolver and Java inference share `class_layers` (which breaks
   malformed parent cycles in linear time with a visited set) so both
   visit member classes of local and anonymous classes in the same
   order. Inference checks the selected member against the nearest class
   that declares or inherits it and reports a missing instance across a
   static boundary (`SPC-1160`).
3. **Kotlin extension receivers** (`walk_extension_receivers`, guarded
   by Kotlin language and `ns != Namespace::Type`, `REQ-2509`): Searches
   the extension receiver the function's declaration supplies, with the
   instance members its type declares or inherits and the file can
   access (excluding Java static members and Kotlin class-level static
   properties, as well as enum constants, `values()` and `entries`,
   which are reached through enclosing enum scopes or qualification).
   The dispatch receiver is the innermost enclosing class, which the
   next step reads. Each receiver layer is filtered by the caller's
   acceptance predicate before lookup decides whether to continue
   outward. Tracks accumulated `@DslMarker` annotations
   (`dsl_markers_of`) and skips outer receivers sharing a marker
   (`REQ-2524`–`REQ-2526`). The bounds of one receiver don't hide each
   other by a marker they share. The receivers of function literals are
   known only to inference, which applies the same markers to them and
   to the receivers around them (`SPC-0560`).
4. **Enclosing class members**: Walks enclosing classes innermost-first
   through `members_over_type_closure` (own and inherited members,
   visibility-filtered). In a Kotlin file each class gives the members
   of its instance where the use holds one, then, for the class and each
   superclass in turn, its static scope (enum entries, `values()`,
   nested classes, typealiases, Java static members) and the own and
   inherited members of its companion object. An interface gives no
   companion, static member or nested class to a class that implements
   it, and what is private in a superclass isn't in scope. An instance
   member that the use can't reach answers only when no scope of the
   file has the name, so that its use is reported (`K07004`). Because
   `TypeDecl::members_named_in` omits JVM `Field` entries on compiled
   Kotlin classes with decoded `@Metadata` for Kotlin readers, a bare
   read of an inherited companion property in a Kotlin subclass (or body
   class) falls through to the companion object's metadata-typed
   property rather than the outer class's erased static backing field
   (`REQ-9716`).
5. **Explicit imports** (`file_import_map.explicit`): Matches
   single-type, aliased, static-member, and Kotlin top-level imports. In
   Kotlin, explicit imports outrank the caller's own file's top-level
   declarations per kotlinc's priority order (`REQ-6045, REQ-6046`).
6. **Same-package declarations**: In Kotlin and Kotlin script files,
   checks own-file top-level declarations (`own_file_top_level_names`,
   which reads a Kotlin script's property as
   `ResolvedName::ScriptProperty`, since a script has no file facade)
   and package-wide Kotlin source top-level members, extensions among
   them, via `source_package_members` (`resolve/kotlin_scopes.rs`,
   returning `ResolvedName::TopLevelFn` for source top-level functions
   to avoid a facade branch in call paths, and
   `ResolvedName::Member { owner: facade, member_index }` for source
   top-level properties so inference types them through the facade's
   item), plus same-package types via `ScopedTypeIndex` and
   `classpath_type_id_from`. A declaration private to another file or
   internal to a module the file is no friend of drops out of the scope
   while a visible one of the name remains, so a call binds an extension
   of another file rather than another file's private function; when
   every candidate is hidden, the unfiltered lookup binds them and
   inference reports `K04002`. A call through a receiver does the same
   with the extensions that take the receiver, when the receiver has no
   member of the name (`resolve_extension_in_body_any`), so another
   file's private extension or one internal to a module the file is no
   friend of reports `K04002`. Every function of the name in one scope
   is a candidate of the same rank, and inference keeps the extensions
   whose receiver and arguments fit (`SPC-0550`); a scope none of whose
   candidates the call can take leaves it to the next scope, so a
   package extension that doesn't fit hides no default import. In Java,
   checks same-package types.

   In Kotlin the next scope is the default named imports
   (`KOTLIN_DEFAULT_NAMED_IMPORTS` in `vlie-core`): kotlinc imports each
   built-in classifier of `kotlin`, `kotlin.annotation`,
   `kotlin.collections` and `kotlin.ranges` by name. The scope holds
   everything the package declares under the name, functions such as
   `kotlin.collections.List(size, init)` among them, and ranks above
   every star import, so `List` is `kotlin.collections.List` under
   `import java.awt.*`. Where nothing declares one of these classifiers,
   the scope holds its modeled builtin, in name resolution, type
   lowering and completion alike. A builtin outside the list, such as
   `UInt`, comes in with the default star imports.

7. **On-demand, implicit, and module imports**: Searches
   `file_import_map.on_demand` (user star imports, static star imports,
   and language implicit imports), followed by
   `file_import_map.module_on_demand`:

- Across `file_import_map.on_demand` and `module_on_demand`, Java lookup
  (`resolve/file_imports.rs`) finds values and types apart, so a type of
  one import hides no field or method of another, and where a name can
  be either, the values of the first step with one come before the types
  of the first step with one (JLS 6.5.2). Two fields that two static
  star imports give are both candidates (`J06003`). A type the file
  can't use answers only when no import gives a usable one. The lookup
  accumulates methods from all `StarImportSource::Static` entries into
  one overload candidate set (`REQ-2512`), matching JLS 7.5.4 / 15.12.1,
  and applies the caller's acceptance filter per star import so rejected
  candidates (such as static fields during `JavaCallee` lookup) fall
  through to later star imports. On-demand and module type imports share
  `type_imports::is_java_importable_type` (enforcing JLS 7.5.2, 7.5.4,
  and 6.6.2 by rejecting cross-package `protected` member types while
  accepting JVM-public Kotlin `internal` source classes).
  `StarImportSource::Static` resolves declared or inherited static
  member types; the lookup of a name returns only unique matches
  (rejecting clashing Java types as ambiguous, `J06003`), whereas
  `java_file_scope` returns every distinct conflicting candidate across
  `on_demand` or `module_on_demand` for ambiguity diagnostics.
- For Kotlin and KotlinScript files, `KotlinScopes`
  (`resolve/kotlin_scopes.rs`) handles package, default named, and star
  imports in priority order (`REQ-9304`). The star imports the file
  writes give a name the classifier that the shared lookup finds in them
  (`star_imported_classifier`), or none when ambiguous. Kotlin's default
  stars return on the first accessible match. With visibility enforced,
  inaccessible types and member aliases are passed over. The package and
  star scopes use `KotlinScopes::add_package`, which queries
  `vlie_declaration_index::classpath_package_members`
  (`crates/frontend/vlie-declaration-index/src/decl_queries/facades.rs`)
  to resolve compiled top-level functions and properties (such as
  `kotlin.StandardKt`'s `-Xmultifile-parts-inherit` `k = 5` parts
  declaring `apply`, `let`, and `run`, `REQ-2515`). Lookup accepts
  single-file facades (`k = 2`), multi-file parts (`k = 5`), and
  built-in or klib fragments while skipping multi-file facade
  dispatchers (`k = 4`) through `is_kotlin_multifile_facade` —
  `is_kotlin_file_facade` itself remains true for `{2, 4, 5}` — and
  never returns `public static` members of ordinary Java classes
  (`REQ-2516`), preventing unrelated Java utility methods in
  star-imported or implicitly imported packages (such as `java.lang.*`)
  from answering unqualified Kotlin calls. The lookup offers source and
  binary callable declarations only at the reading file's Kotlin API
  version, excluding hidden deprecations and future non-experimental
  APIs before the overload tower sees them (`SPC-0720`, REQ-2515).

A Kotlin package-qualified call uses `source_package_members` and
`classpath_package_members` in the reading file's compilation view to
collect top-level functions by Kotlin name. The binary members must
carry non-extension function metadata. A value or type that binds the
first name of the qualifier takes precedence over the package, including
members and applicable extension properties supplied by implicit class,
extension, or lambda receivers. The package's type aliases participate
in classifier lookup. A package that Kotlin source gives only functions,
properties or type aliases, itself or in a subpackage, exists for Kotlin
code, so a call through it constructs an alias's class and reports
`K06004` for a callee it doesn't declare. Java code doesn't see it.
Kotlin package scope lookup also includes binary classifiers alongside
same-named functions for bare calls, including package star imports.
Call selection and construction follow `SPC-0550`.

#### Multi-segment path resolution (`resolve_path`)

1. Resolves segment 0 with
   `resolve_name_in_body(..., Namespace::Both, facts)` and follows the
   **first** candidate. When segment 0 yields no value or type and
   further segments follow, `resolve_path` starts from
   `ResolvedName::Package` of segment 0 so package-qualified paths (such
   as `java.util.Map.Entry` or `com.example.Foo`) resolve through
   package prefixes.
2. For each remaining segment, `resolve_path` classifies directly by
   matching on the previous segment's `ResolvedName` rather than
   maintaining a separate `PathClassification` enum, because
   `ResolvedName`'s variants already distinguish packages, types,
   values, and `Error` (`REQ-2545`):

- `Package(pkg)`: checks `resolve_type_id_from(&pkg, seg)` filtered by
  `type_is_visible` (covering both workspace source types and classpath
  types); otherwise extends the package prefix. If the final segment
  still sits in `Package(_)`, `resolve_path` returns
  `PathResolution::Unresolved`.
- `Type(type_id)`: queries `names_through_type`, which checks visible
  members via `members_over_type_closure`, visible nested types via
  `resolve_nested_type_in`, and (in Kotlin) visible companion members.
- `Local` / `Captured` / `Member` / `Extension` / `ScriptProperty` /
  `TopLevelFn`: returns `PathResolution::NeedsInference` with the
  resolved prefix and remaining segments.
- `Error`: returns `PathResolution::Unresolved`.

Adding a `ResolvedName` variant requires updating `resolve_path`'s match
arms.

#### Type reference resolution (`receivers.rs`)

- **Java simple-type-name shadowing order (JLS 6.4.1, 6.5.5.1)**: Local
  classes and type parameters -> declared and inherited member types of
  enclosing classes innermost-first -> single-type imports and the
  compilation unit's own top-level types -> other same-package top-level
  types -> type-import-on-demand (including implicit
  `import java.lang.*;`) -> module-import-on-demand. Per JLS 7.3,
  implicit `java.lang.*` shares the on-demand tier with user star
  imports, so `import q.*;` with public `q.String` clashes with
  `java.lang.String` at use sites (while a single-type import,
  own-package type, or enclosing member type shadows both) and never
  errors at the import declaration (JLS 7.5.2).
- **Names in a class header (JLS 6.3)**: The members a class declares or
  inherits aren't in scope in its modifiers, type parameters and
  `extends`, `implements`, and `permits` clauses, nor are those of a
  Kotlin class in its annotations. A qualified `permits` entry can name
  a member type through the declaring class's own name
  (`written_in_header` in
  `crates/analysis/vlie-analysis/src/semantic.rs`). Checks, navigation
  and suppression share this rule. Whether a simple name denotes a type
  variable is decided by `type_name_at` there, in the order of javac's
  `Resolve.findType`: in a class body a declared member type, the
  class's type parameter, then an inherited member type; in a class
  header the class's type parameter, the member types of the class
  around it, then the type parameters of the methods and classes around
  it, each before the members of its class.
- **Type parameters before a dot**: Java's `T.Member` selects from the
  bounds of `T` (JLS 6.5.5.2). A Kotlin type parameter is a candidate
  only for a whole type name. In `p.Name`, and for a name in an
  expression, the lookup passes the type parameter `p` and finds the
  classifier or the package of its name.
  `TypeParameterScope::for_qualifier` in `vlie-declaration-index` states
  the rule for signatures, class headers and bodies, for the typealiases
  reached through a class, and for navigation.
- **`resolve_type_ref_to_id(db, file_import_map, type_ref)`**: Handles
  `TypeRef::Named` (simple or qualified) and lives in `type_imports.rs`.
  A qualified name resolves its first segment as a type and walks
  `resolve_nested_type_in`. When that segment names no type, the
  qualifier is a package (`resolve_type_id_from`) or a package and its
  classes (`resolve_nested_type_path`). A simple name checks the single
  imports, same-package types and `on_demand_types`. In Kotlin the
  default named imports come between same-package types and the star
  imports, and their classes are modeled (`kotlin_builtin_type_id_from`)
  where no standard library declares them. A builtin that no star or
  default import supplies is modeled too. Kotlin `type_imports` honors
  hypothetical `FileImportMap`s directly (rather than bypassing to live
  file imports) and resolves generic typealias parameter arguments in
  the caller's enclosing class scope.
- **`resolve_type_ref_to_id_in_class_scope(db, file_import_map, type_ref, enclosing_class_path)`**
  and **`resolve_type_ref_in_class(db, owner, type_ref)`**: Check
  declared and inherited member types along `enclosing_class_path`
  innermost-first (`REQ-9727`; in Kotlin through the shared classifier
  lookup below), supporting qualified starts (`Ingredient.Item`) before
  falling back to `resolve_type_ref_to_id`. An ambiguous inherited
  member type (JLS 8.5) shadows file imports and returns `None` without
  falling back to `resolve_type_ref_to_id`. Kotlin class-scope lookup
  retains outer member types but stops considering outer type parameters
  across a non-`inner` member classifier. An unnamed companion
  contributes the `Companion` segment of its declaration path.
  `enclosing_member_type_is_ambiguous` detects a simple member-type name
  inherited from two distinct supertypes (JLS 8.5, `J06003`). The
  classifier identity is the input to type attribution. For an
  unqualified inner class, attribution uses the lexical class to retain
  the enclosing instance's type arguments (REQ-2324, SPC-0550).
- **Body declaration lookup (`SemanticContext::resolve_type_ref_at`)**:
  Before indexed class and import lookup, semantic checks walk local
  classes and the members of local and anonymous classes in lexical
  order. The body-scope index retains syntax declaration identity for
  declarations without an item-tree entry and follows qualified member
  names within those declarations. Inherited indexed members retain
  their `TypeId`. Receiver checks compare the selected declaration with
  the required enclosing declaration.
- **`resolve_supertype_ref(db, owner, type_ref)`** and
  **`SemanticContext::resolve_type_ref_at`**
  (`crates/analysis/vlie-analysis/src/semantic.rs`): a class's own
  member types are not in scope in its header, so
  `class X extends D { class D {} }` and the Kotlin
  `class X : D { class D }` both name the `D` outside `X`.
  `enclosing_class_path` leaves the class out for a name written in its
  header. In Java that is the `extends`, `implements`, and `permits`
  clauses and the type parameter section (JLS 6.3, 8.1.4). A qualified
  permitted subtype can name a member type through the declaring class's
  own name (`REQ-2518`). In Kotlin it is the type parameters, their
  `where` constraints and the types of the supertype list with their
  type arguments, while constructor arguments and `by` expressions there
  keep the class's scope. A type parameter of the class hides every
  class of its name in the header (JLS 6.3), in Kotlin only where it is
  the whole name. `resolve_supertype_ref` asks `TypeScope::shadows_head`
  and returns `None` for a hidden name. Go to definition and the
  reference index read the same rule. Semantic scope paths and
  declaration identities share the source declaration name, including
  the implicit `Companion` segment of an unnamed Kotlin companion
  object. Kotlin class scopes also see classifiers declared by their
  companion before inherited classifiers and default imports. A
  companion header retains the identity of the declaration whose header
  is read, and excludes that companion from its containing class's
  classifier scope. Semantic diagnostics, hierarchy lookup, alias
  lookup, and navigation share the companion scope rule.
- **Sealed hierarchies (`sealed.rs`)**: `permitted_subtypes` and
  `permitted_subtypes_with_completeness` resolve Java `permits` clauses
  through `resolve_supertype_ref_in` (excluding the sealed class's own
  member types per JLS 6.3, excluding self-permits, and deduplicating
  repeated entries) and return `None` for Kotlin source sealed classes.
- **Per-file word filter (`word_filter.rs`)**: `WordFilter::may_contain`
  (and `ArchivedWordFilter::may_contain`) treats corrupted
  non-power-of-two bitsets conservatively by returning `true`.
  `spelled_name` strips backticks, accepts any non-empty Kotlin
  backticked identifier or `IDENT` token, and classifies remaining
  tokens with `vlie_diagnostics::is_java_identifier` so Unicode
  currency, connector, letter-number, and combining-mark Java
  identifiers are never omitted.
- **Kotlin typealias classifier lookup, identity, and expansion
  (`type_aliases/` of `vlie-declarations-kotlin`, `REQ-5854`,
  `REQ-6953`)**: Alias identity (`type_alias_named`,
  `enclosing_type_alias_named`, `type_alias_in_scope`), alias
  right-hand-side expansion, ordinary Kotlin type-reference lookup
  (`vlie-name-resolution`, for both live and hypothetical
  `import_map_with` maps via `resolve_kotlin_classifier_with_imports`),
  and declaration-level alias expansion (`expand_alias_in`) all resolve
  written classifier names through one shared lookup
  (`lookup_kotlin_classifier`) in a `ClassifierScope` (file, enclosing
  classes innermost first, lexical type parameters, and the class whose
  header holds the name). Inherited class hierarchy edges come through
  `DeclarationResolver`, keeping the lookup strictly below
  `vlie-declaration-resolution`. Member and top-level lookups enforce
  Kotlin and Java visibility (`private`, `protected`, `internal` via
  compilation/friend access, and Java `package-private`) across explicit
  imports, star imports, qualified member walks, and superclass chains
  so accessible classifiers always outrank inaccessible ones without
  causing spurious ambiguity. A class sees the private and protected
  classifiers of its own companion object. Ordinary Kotlin type
  resolution (`resolve_kotlin_classifier`) and the alias lookups search
  every scope for an accessible classifier, then every scope for an
  inaccessible one, and last for one that the file's Kotlin API version
  hides. An inaccessible match, a private or internal alias of another
  file or a library included, lets visibility checks (`K04002`,
  `K04004`, `hidden_type_alias_visibility`) diagnose inaccessible types
  and honor `@Suppress("INVISIBLE_REFERENCE")` instead of reporting
  unresolved references (`K06001`, `K06004`). `lookup_kotlin_classifier`
  returns accessible classifiers alone. For a simple name, the shared
  lookup searches in Kotlin's precedence order:
  1. Lexical type parameters of the current declaration (such as the
     alias's own type parameters).
  2. Each enclosing class, innermost first: its own type parameters
     (while still in the innermost class or an `inner` class chain; a
     non-inner nested class hides outer class type parameters), its own
     declared nested classes and member aliases, its own companion
     object's visible declared classifiers (not for a name in the header
     of that companion), and its superclass chain's accessible declared
     classifiers (nearest superclass first; interfaces pass no
     classifiers on to subtypes).
  3. File scopes in the scope's file (`file_classifier`): explicit named
     imports (including renamed `import a.B as C` targeting classes,
     package aliases, visible nested classes, or visible declared member
     aliases), same-package declarations visible to that file
     (preferring the file's own declarations and filtering inaccessible
     declarations from other files), default named imports
     (`KOTLIN_DEFAULT_NAMED_IMPORTS`), user star imports (`import a.*`
     and `import a.Outer.*`), default star imports in platform priority
     order, and modeled Kotlin builtins when no standard library jar
     provides them. Within any one package or class, a class is taken
     before an alias.

     The explicit imports are one scope and the star imports a file
     writes are another. Several distinct visible matches in one of them
     are `ClassifierLookup::Ambiguous`, which halts the fallback to the
     scopes after it. Two rules narrow the matches first, as in kotlinc.
     An import that renames a declaration (`import a.B as C`) takes
     `a.B` out of every other scope of the file, the default imports and
     the file's own package among them. A declaration that the file's
     Kotlin API version hides (`@Deprecated` at the hidden level, or a
     later `@SinceKotlin`) gives way to one of any scope. Of several
     matches in one scope the standard library's typealias of its own
     annotation class gives way to the class, as `kotlin.Throws` does to
     `kotlin.jvm.Throws`.

     For a qualified name (`Q.Name`), each scope answers for the whole
     name, and no type parameter answers for its leading segment. A
     class of the leading segment is followed through the visible member
     classes that each segment declares to a visible member class or a
     visible member alias declared on the last owner. A typealias
     qualifies no nested classifier, and neither a class nor an alias
     that a class inherits is reachable through its name (`Sub.Nested`,
     `Sub.Alias`). A scope where no class has the whole path leaves it
     to the next one. Where one of several classes has it, the name
     means that one, and where several have it, the name is ambiguous.
     When no scope has the path, it is resolved from the packages, the
     longest package first, across package-level classes, package
     aliases, modeled builtins, and nested-class splits.

     An ambiguous name has no class. As a type or an annotation it is
     `K06008` at its first segment (`KotlinAmbiguousClassifierCheck` in
     `vlie-analysis`), and as a value or before a dot it is `K06008` at
     the name, where inference would otherwise report `K06004`. As a
     value, though, it reads the only one of the classifiers that is an
     object or has a companion object (`value_of_ambiguous_classifier`).
     It supplies no constructor to a call
     (`KotlinScopes::written_stars`), which leaves the functions of its
     name. Explicit imports that conflict are reported at the import
     (`K03005`) and not again at a use.
     `FileImportMap::ambiguous_classifier` decides that by the rule
     `K03005` follows, `names_another_classifier`: the imports bind the
     name to two different classes or typealiases, nested ones included.

     Lookup also returns the resolved class chain along the winning
     qualifier path so alias expansion attaches `qualifier_args`
     directly to those exact classes without re-resolving qualifier
     names. A source alias is `TypeAliasLoc::Source`, a class member
     alias is `TypeAliasLoc::Member`, and an alias in the metadata of a
     classpath file facade or class (such as
     `kotlin.collections.ArrayList`) is `TypeAliasLoc::Library`. Source,
     member, and library aliases all expand into one shared resolved
     representation, `ExpandedAliasType` (paired with declared parameter
     names in `ExpandedAlias`, queried via `expanded_alias_decl`). Each
     `ExpandedAliasType::Class` retains the resolved `TypeId`, its own
     `ExpandedTypeArg` slice, three-state `Nullability`, and, for an
     `inner` class, its resolved enclosing class type `outer`
     (`Option<Arc<ExpandedAliasType>>`) derived either from the winning
     qualifier path (including renamed imports and qualified paths) or
     from the declaring enclosing class's superclass chain via
     `DeclProvider::supertype_type_args` and
     `DeclProvider::supertype_enclosing_type_args` (supporting explicit
     enclosing arguments on inner supertypes in both source declarations
     and compiled bytecode signatures). Remaining lexical type
     parameters are retained as `AliasParam` (alias's own) and
     `EnclosingTypeParam` (enclosing class's); function types preserve
     `context`, `receiver`, `params`, `ret`, `suspend`, and `nullable`.
     Library aliases lower directly from decoded Kotlin metadata
     (`KotlinType`, including `KotlinType::outer`,
     `kotlin.ContextFunctionTypeParams`, and parameter metadata IDs
     across enclosing classes respecting `is_inner_class`) across all
     metadata versions, with cycle detection (`AliasError::Recursive`),
     unresolved recovery for absent targets (`AliasError::Unresolved`),
     and shared budget enforcement. A source or member alias always
     expands its right-hand side in its declaring file, compilation
     view, and enclosing classes, wherever it is referenced;
     `vlie-name-resolution` reads the resolved `TypeId` from
     `expanded_alias_decl` directly without re-resolving projected
     `TypeRef` text in the use site's view. `expand_type_alias`,
     `expand_enclosing_type_alias`, `expand_type_alias_loc`,
     `aliased_type`, and `aliased_with_params` project
     `ExpandedAliasType` to `TypeRef` (populating `qualifier_args` from
     the resolved `outer` chain), substitute a use's type arguments
     within `MAX_TYPE_REF_NODES`, and preserve use-site nullability.
     When a generic alias of a class is written without type arguments,
     they keep the bare class type for operand-driven completion in a
     Kotlin type test or cast (SPC-0560). Body type resolution
     (`walk/resolve.rs`) resolves lexical classifiers before it resolves
     a file-scope type reference with its complete expansion, which
     retains the type arguments, function signature, and nullability an
     alias supplies in a local declaration or extension receiver. Nested
     aliases are static: their RHS sees enclosing classifiers but only
     their own type parameters. Ordinary code in an inner class can also
     capture enclosing type parameters. Constructors and class literals
     of a member alias use the class it denotes.
  - **DAG sharing, bounds, and recovery contract**: Every child of
    `ExpandedAliasType` is held in `Arc`, substitution memoizes by
    `(Arc::as_ptr, Nullability)` with identity-substitution
    short-circuiting, and identical generic alias applications within
    one expansion share one `Arc` subgraph, so repeated occurrences of a
    type parameter or nested alias share subgraphs in `O(n)` unique
    nodes and `O(n)` time (including non-generic doubling chains such as
    `A1 = Pair<A0, A0>; ...; A30 = Pair<A29, A29>` and linear-height
    generic chains `G0<T> = T; G_n<T> = Pair<G_{n-1}<T>, G_{n-1}<T>>`
    whose naive trees have `2^30` leaves). `PartialEq`, `Eq`, `Hash`,
    and depth queries on `ExpandedAliasType` are DAG-memoized with
    explicit worklists. Expansion enforces explicit budgets:
    `MAX_ALIAS_EXPANSION_DEPTH` (`64`, bounding nested alias-chain hops
    and DAG height), `MAX_ALIAS_EXPANSION_NODES` (`4_096` unique DAG
    nodes allocated in one expansion, enclosing lift, or substitution),
    and `MAX_TYPE_REF_NODES` (`4_096` materialized tree nodes when
    projecting to `TypeRef` or substituting use-site `TypeRef`
    arguments, charging full replacement sizes before cloning). Use-site
    type-reference resolution in `vlie-inference-bodies` shares a
    per-resolution alias expansion guard bounded by
    `MAX_ALIAS_EXPANSION_DEPTH` and `MAX_ALIAS_EXPANSION_NODES` so
    nested use-site alias applications recover to `Type::Error` without
    exponential work. Recovery follows three explicit `AliasError`
    outcomes:
    - `AliasError::Unresolved`: missing classifier, ambiguous import, or
      malformed syntax; projects to `TypeRef::Error`.
    - `AliasError::Recursive`: any cycle in alias expansion (direct,
      mutual, in a type argument, or through a supertype, import,
      library metadata, or nested alias), caught by Salsa's
      `cycle_result` on `source_alias_expansion` or the library visited
      guard; matching kotlinc, the alias stands for no type and projects
      to `TypeRef::Error`.
    - `AliasError::LimitExceeded`: expansion exceeded
      `MAX_ALIAS_EXPANSION_DEPTH` or `MAX_ALIAS_EXPANSION_NODES`;
      expansion halts immediately at the root without panicking and
      projects to `TypeRef::Error` (projection or substitution exceeding
      `MAX_TYPE_REF_NODES` also returns `TypeRef::Error`).
      `TypeRef::Error` lowers to the poison `Type::Error` in inference,
      absorbing operations without cascading diagnostics, and the use of
      a declared alias has no `K06001` whatever its outcome is: as in
      kotlinc, the missing name or the cycle is reported where the alias
      is written. A name that is a part of a cycle, in the type of an
      alias that `alias_on_cycle` finds on one or in a class header, is
      reported there. An alias that only names one on a cycle is
      `Recursive` but not on it. Navigation reads the declaration
      through `type_alias_in_scope`, retaining alias identity while
      honoring the same shadowing rules. The class an alias expands to
      is what a constructor call (`P(1)`, `C.P(1)`) and a class literal
      of the alias name, which `vlie-inference-bodies` reads with
      `qualified_nested_class` and `member_alias_in_body`
      (`walk/resolve.rs`).
- **Kotlin package type aliases**. The module tables read each Kotlin
  source's `file_top_levels` result. When the file has a matching
  archive, the per-file query reads the archived item tree in place and
  loads no tree; otherwise it reads the live declarations. The
  projection holds the package and each alias's name, visibility and
  declaration index, so body edits leave the module tables memoized.
  Name resolution reads the selected alias declaration from its file and
  declaration index.
- **On-demand ambiguity (`on_demand_types`)**. Java collects every
  distinct accessible match for `name` across `on_demand`. Only when
  that tier yields no match does it search `module_on_demand`. For
  multiple distinct matches in the winning tier,
  `resolve_type_ref_to_id` returns `None` and the use site reports
  `J06003` (`REQ-9728`). Kotlin's user star imports reject multiple
  distinct visible matches as `ClassifierLookup::Ambiguous`, and the use
  site reports `K06008`, while its default star imports take the first
  match in platform priority order (`REQ-9304`).

#### Member closure and shadowing (`members_over_type_closure`)

`members_over_type_closure_keyed` performs a breadth-first walk over
`owner` and its transitive supertypes:

- Tracks methods and fields/properties in separate `MemberNamespace`
  buckets so a subclass method never shadows an inherited field of the
  same name (JLS 6.5.6.1).
- Deduplicates methods by their shape, the number and the erased keys of
  their parameters (`REQ-2522`, `REQ-2523`), falling back to name-only
  shadowing when signatures are unavailable and keeping distinct
  overloads from both `owner` and supertypes. Java and bytecode varargs
  already store `TypeRef::Array`, and Kotlin `vararg` parameters wrap
  their erased parameter key with `[` so vararg and array overrides
  share one key. Source members and class-file members share one erasure
  (`resolve/member_shape.rs`) so override pairs straddling the
  source/bytecode boundary produce identical shapes and avoid spurious
  `J11006` ambiguity. In Kotlin a method also hides a Java method whose
  parameters it can override, such as `Int` for `int` or `Integer`. The
  erasure expands a Kotlin typealias, unwraps `Array` and Kotlin
  `DefinitelyNonNull` (`T & Any`), normalizes `kotlin.FunctionN`,
  `kotlin.jvm.functions.FunctionN`, and
  `kotlin.coroutines.SuspendFunctionN` to match `TypeRef::Function`,
  keeps qualified type references distinct from bare type-parameter
  names (`Outer.T` never erases as `T`), and erases transitive
  type-variable bounds with cycle detection (falling back to
  `java.lang.Object` when unbounded), those of enclosing classes
  included. A variable with several bounds erases to the leftmost one
  (JLS 4.6); for Kotlin type variables a class bound takes precedence
  over interface bounds regardless of their written order. Method shape
  keys include Kotlin context-parameter types along with the extension
  receiver and value-parameter types. Mixed-language equivalent method
  shapes participate in both suppression and replacement during closure
  traversal. Exact shapes are indexed by namespace and language, and
  mixed-language matches use a normalized JVM parameter bucket with a
  directional equivalence check. Class type parameters substitute
  through `extends`/`implements` type arguments along the walk
  (`supertype_edges_of`), falling back to their first declared bound or
  `java.lang.Object` when free. Kotlin's definitely non-null type
  variable (`T & Any`) uses the same erasure key as `T`, including the
  inherited class substitution. Class parameters key by canonical
  qualified name (`ParamKeys::Resolved`) in normal lookup to prevent
  collapsing same-simple-name nested types, and by written simple name
  (`ParamKeys::Written`) during `file_import_map` static-import
  resolution to avoid Salsa cycles between mutually importing files.
  This erasure key governs lookup shadowing (JLS 8.4.2), not full
  override-equivalence diagnostics.
- Applies Java field hiding (JLS 8.3) per path: in Java, a supertype
  declaring a field of `name` hides fields of that name on its own
  supertype paths whatever its access (including `private`), while
  non-hiding supertype paths (such as a sibling interface) yield
  accessible fields and, when none do, simple-name resolution falls
  through to enclosing classes (`REQ-6842`); Java deduplicates value
  candidates by identity so diamond interface fields remain visible for
  ambiguity checks.
- Applies Kotlin field hiding and instance/static scope filtering: for
  Kotlin instance receivers (`FieldScope::InstanceOnly`), Java static
  fields and Kotlin class-level static properties are excluded before
  shadowing. Object and companion properties remain eligible even with
  static JVM backing fields. `FieldScope::Any` retains static values for
  lexical class scopes and subclass fallback, and class-name selection
  uses `FieldScope::StaticOnly`. The member and field-hiding facts come
  from the same `visible_members_of` walk over
  `TypeDecl::members_named_in`, so JVM `Field` entries on compiled
  Kotlin classes with decoded `@Metadata` neither shadow nor hide
  companion properties or inherited fields in Kotlin; a declared Java
  instance field still hides inherited Java fields of the same name on
  its supertype paths regardless of visibility, whereas inherited Kotlin
  properties survive beside it; a Kotlin property hides the supertype
  properties it overrides, so they are not retained in the candidate set
  (`REQ-9716`).
- Excludes interface `static` methods from inheritance (`is_inherited`,
  JLS 8.4.8, 9.4.1) and excludes supertype `private` members when
  `enforce_visibility` is enabled (JLS 8.2). In Java a package-private
  member passes only through classes of its own package.
- Lets a method override those of its shape that its own supertypes
  declare, a class's method those of the classes above, and a `public`
  concrete class method those of every interface, wherever it is in the
  walk (JLS 8.4.8). In Kotlin an interface member implemented through
  delegation claims its shape at the delegating class, replacing an
  inherited superclass member of that shape. The member retains the
  interface declaration's identity. Java default methods do not gain a
  delegated implementation. Members of one shape that unrelated
  supertypes declare stay beside each other at every depth.

#### Visibility and resolve-then-flag

`is_visible(db, visibility, decl_file, decl_package, from_file, from_package)`
(`crates/frontend/vlie-declaration-resolution/src/resolve/shared.rs`,
`REQ-2527`) filters candidates at steps 2–7 and in `resolve_path`:

| Visibility       | `is_visible` result            | Enforcement                                                                                                                                                                                                                                                                       |
| ---------------- | ------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Public`         | `true`                         | Visible everywhere                                                                                                                                                                                                                                                                |
| `Protected`      | `true` (over-approximated)     | Java cross-package `protected` subclass checks (JLS 6.6.2) enforced in `vlie-inference-bodies/src/walk/resolve.rs` (`access_denied`) and `vlie-analysis`                                                                                                                          |
| `Internal`       | `can_read_internal`            | Same compilation, transitively refined source sets and direct friends of each, including the source sets the friends refine. Library visibility and override checks follow `-Xfriend-paths`. With no compilation data, module membership decides access (`REQ-2546`, `REQ-8370`). |
| `PackagePrivate` | `decl_package == from_package` | Same package                                                                                                                                                                                                                                                                      |
| `Private`        | `decl_file == from_file`       | Same file; Java same-file cross-class `private` checks (JLS 6.6.1) enforced in `vlie-inference-bodies/src/walk/resolve.rs` (`java_private_denied`) and `vlie-analysis`                                                                                                            |

- **Two-walk resolve-then-flag design**: `FileImportMap` does not filter
  visibility when building imports (except reporting `K04002` on Kotlin
  imports of another file's `private` or a non-friend module's
  `internal` top-level declaration, and of Java static members that are
  all private, or package-private in another package).
  `resolve_name_in_body` and `resolve_name_in_body_any` share one lookup
  (`Lookup` with `Mode::Visible` or `Mode::Any`), memoized per mode.
  Returning `SmallVec<[ResolvedName<'db>; 1]>` plus retrying unfiltered
  via `resolve_name_in_body_any` when the filtered lookup returns empty
  emits `J04001`/`K04002` in the accessing file's language (`REQ-2530`,
  `REQ-2534`) without forcing every happy-path caller to unpack a
  wrapper enum or causing `Option::None` propagation cascades. Running
  the filtered tower first is required so invisible candidates at
  earlier steps fall through to visible candidates at later steps; every
  genuinely unresolved bare name pays a second full tower walk, and any
  single-walk optimization must return both the visible hit and the
  first filtered-out candidate without altering fall-through order.
- **Inaccessible type references (`J04006`/`K04004`,
  `REQ-4305`–`REQ-2533`)**: In dotted qualifier chains,
  `classify_qualifier` and `kotlin_classify_qualifier`
  (`crates/infer/vlie-inference-receiver-lookup/src/lib.rs`) call
  `report_inaccessible_type` (`J04006`/`K04004`) only for non-leading
  segments and stop at the first segment resolving to a type (and
  `infer_field_access`'s `qualifier_prefix_package` recovery does not
  re-check visibility). The leading segment is left unreported by the
  qualifier walk because `infer_path`'s bare-type fallback
  (`resolve_name_as_type_id` -> `report_inaccessible_type`) classifies
  that single-segment base; changes to either path must preserve this
  split so leading segments are neither dropped nor double-reported
  (`REQ-2533`). The shared origin-aware access rule reads a class-file
  type's visibility from the referencing compilation's class view.
  Kotlin's semantic check uses the same rule for written declaration
  types, preserving the declaring-class scope of nested source types
  (`REQ-5754`).

#### Scope-level completion enumeration (`visible_names_at`)

`visible_names_at(db, func, scope, ns, prefix, facts)`
(`crates/frontend/vlie-name-completion/src/visible_names.rs`) delegates
to the Salsa-tracked query
`visible_names_in_scope(db, func, scope, ns) -> Arc<[CompletionCandidate<'db>]>`
(`#[salsa::tracked(lru = 256, returns(clone), unsafe(non_salsa_values))]`,
its capacity set by `set_memo_capacity` from the `MemoBudget`) whenever
`ns == Namespace::Type` or `func` is outside any local/anonymous class
and no enclosing scope of `scope` carries `introduced_by`, memoizing
candidates per `(func, scope, ns)` over the body
`function_body(db, func)` lowers and filtering by `prefix` outside the
query (`REQ-2520`, `REQ-2521`, `REQ-9106`). When `ns != Namespace::Type`
and `scope` sits inside a local/anonymous class or under a conditional
Java `Pattern` introduction, `visible_names_at` evaluates directly with
`facts` so `visible_names_in_scope` never calls inference or sits on a
query cycle while completion still sees bindings introduced after
enhanced switches and inherited fields of qualified anonymous classes.
For memoized scopes, keying on `(func, scope, ns)` bounds memo entries
by structural scope count `O(scopes)` rather than name occurrences, the
`lru` cap bounds them across a workspace, and keystroke refinement of a
prefix re-walks neither the scope tower nor the import map; uncached
inference-dependent scopes evaluate directly against `facts` on each
call without entering the memo.

Candidates are collected in priority order and deduplicated by name, a
candidate outside `ns` never claiming its name ahead of a later one
inside it:

1. Locals in scope at `scope`, nearest declaring scope first (a later
   binding of a scope shadowing an earlier one, a conditional `Pattern`
   scope counting only where `introduction_in_force` holds under
   `facts`), then, in a member of a local or anonymous class, the
   members of the class, own and inherited, and the locals of the
   creating body in scope at the class's declaration, inner body first.
   In Java the members of a class come before the locals it captures, in
   Kotlin after them. A captured local is
   `CompletionCandidateKind::Captured`.
2. In a Kotlin or Kotlin script file and outside `Namespace::Type`, the
   members of the extension receivers in force that the file can access,
   so resolution and completion share one receiver visibility model and
   one `@DslMarker` hiding rule.
3. Enclosing class members the file can access, own and inherited,
   across all enclosing classes innermost first, with companion objects
   and member types, as resolution reads them. An instance member of an
   outer class that the scope holds no instance of isn't offered. A
   DSL-hidden dispatch receiver contributes no instance members. Java
   inherited members and static-import enumeration use the
   member-closure inheritance decision, including the package-private
   path requirement. Kotlin classifier enumeration includes available
   nested aliases resolved in the same scope as individual names.
4. Explicit imports in deterministic name-sorted order, each name
   offering its first target inside `ns` the file can access (a Kotlin
   source top-level declaration as the name, not as its facade's
   member). An extension property and a declaration that the file's
   Kotlin API version lacks are left out.
5. In a Kotlin or Kotlin script file and outside `Namespace::Type`, the
   file's own top-level functions and properties
   (`CompletionCandidateKind::TopLevel`).
6. Same-package types from the file's `ScopedTypeIndex` (workspace types
   its build module sees, then the package's classpath types, each name
   with the declaration a single type lookup selects), keeping only
   types the file can access and leaving out Kotlin file facades in a
   Kotlin or Kotlin script file (`REQ-9913`).
7. In a Kotlin or Kotlin script file and outside `Namespace::Value`, the
   classes of the default named imports
   (`KOTLIN_DEFAULT_NAMED_IMPORTS`), so `String` is `kotlin.String`,
   never `java.lang.String`, whether or not the builtin is a class file.
8. `on_demand` imports (star, static star, and implicit imports), then
   `module_on_demand` imports. `StarImportSource::Type` offers
   accessible declared member types (`declared_nested_type_names_in`,
   filtered via `is_java_importable_type` in Java and `type_is_visible`
   in Kotlin). `StarImportSource::Static` offers accessible static
   members via `members_over_type_closure` (preserving JLS 8.3 field
   hiding) and accessible static member types across the supertype
   closure.
9. In a Kotlin or Kotlin script file and outside `Namespace::Value`, the
   other modeled builtins
   (`vlie_declaration_index::decl_provider::kotlin_builtin_names`).

the IDE owner crates completion enumerates the locals and Kotlin
extension-receiver members at the cursor through `visible_names_at` at
the scope in force there. `visible_names_in_scope` and the per-scope
lookups are exercised by the incremental property tests
(`tests/crates/vlie-analysis-tests/tests/incremental_property.rs`): for
every scope of every function and Kotlin class initialization body,
`observe` records each visible name with its declaration site and, for
every name used or visible there in each namespace, the answers of
`resolve_name_in_body`, `resolve_name_in_body_any`, and, for
receiverless calls, `resolve_callee_in_body`, including empty answers.
An edit then must leave the incremental database agreeing with a fresh
one on the edited source.

## Failure paths

- Resolution never panics on malformed or incomplete code; unresolved
  lookups return an empty `SmallVec`, `ImportTarget::Unresolved`,
  `PathResolution::Unresolved`, or `ResolvedName::Error` (`REQ-2536`).
  Downstream inference reports unresolved names at the identifier span
  (`REQ-8393`).
- Failures stay local: an unresolved member access (`foo.bar`) does not
  block sibling member accesses (`foo.baz`, `REQ-8394`), and failed
  imports do not block local, implicit-receiver, or enclosing-class
  resolution (`REQ-8395`).
- Unresolved named imports emit `J03001`/`K03001` (`REQ-4250`);
  unresolved static-star and implicit imports are skipped without
  diagnostics (`REQ-2507`).
- Ambiguous Java on-demand or multiply-inherited member types emit
  `J06003` at the use site, and an ambiguous Kotlin classifier name
  emits `K06008`. Multi-static-star field clashes pick the first match
  silently.
- Multi-candidate first segments in `resolve_path` follow only the first
  candidate.
- Callers below inference (such as the memoized `body_constants` query
  in `crates/frontend/vlie-name-resolution/src/constant.rs`) read only
  the tracked hierarchy queries and pass `WrittenFacts`, and therefore
  see no inherited constants inside a qualified Java anonymous class
  (`outer.new Inner() {}`) and judge `switch` exhaustiveness from case
  labels alone; callers inside or above inference use
  `body_constants_with`, `constants_of_body_with`,
  `constant_value_with`, or `OnDemandConstants::with_switches` /
  `with_facts` with `WalkFacts`, `InferredFacts`, or `SwitchFacts`.
- A `@DslMarker` annotation class absent from the workspace or classpath
  index is skipped, failing toward false negatives (`REQ-2526`).
- `type_decl` on a missing, anonymous, or error origin returns
  `TypeDecl::error(0)`.
