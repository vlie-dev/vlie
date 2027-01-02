---
artifact: requirements
topic: name-resolution
revised: 2027-01-02
---

# Name Resolution requirements

## REQ-2320

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

When a field or method is not declared on the receiver's own class,
lookup MUST search the receiver's parameterized supertypes, superclass
first and then interfaces, recursively.

## REQ-2321

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/it/projects.rs]

A same-named member of the wrong arity, or a lone arity match whose
parameters the arguments do not fit, on the receiver's own class MUST
NOT shadow an inherited overload that genuinely matches the call.

## REQ-2324

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_anonymous_inner_array.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_anonymous_inner_cursor.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_anonymous_inner_nested_cursor.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_body_class_construction_scope.java,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_local_inner_signatures.java,
  tests/crates/vlie-inference-tests/tests/restored/supertypes.rs]

A simple type name written inside a nested class MUST resolve against
that class's own nested types, then each lexically enclosing class's
nested types working outward, before import and package resolution (JLS
6.5.5).

A simple name of an inner class MUST retain the arguments of the
enclosing instance that declares or inherits it, including in local and
anonymous class signatures, nested type arguments and lambda bodies (JLS
8.1.3, 6.5.5.1).

## REQ-2326

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: REQ-2320
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A Java method call MUST select only among the methods its receiver type
declares or inherits that the call can access, because javac 25 accepts
a call that a supertype's private or inaccessible method, or an
interface's static method, would otherwise capture, and rejects a call
that reaches an interface's static method only through a subtype (JLS
8.4.8, 9.4.1, 15.12.2.1).

## REQ-2327

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- elaborates: REQ-2324
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A simple type name in a Java class MUST resolve to a member type the
class inherits only when the class's own code can access that member
type, because javac 25 reads the import of the name when a supertype's
member type of the name is private or package-private in another package
(JLS 8.5).

## REQ-2500

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-resolution-tests/tests/it/declaration_erasure_and_scope.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/scope_resolution.rs,
  tests/diagnostics/kotlin/03-imports-and-packages/CannotBeImported_java_static_excludes_instance.kt,
  tests/diagnostics/java/03-imports-and-packages/StaticNamedImportExcludesInstance.java]

When a name denotes an overload set, name resolution MUST return every
candidate eligible for the lookup and leave the final selection to type
inference. Java single-static imports and Kotlin named imports from Java
classes MUST exclude instance fields and methods.

## REQ-2501

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When only a function body in a file changes, the file's
`file_import_map` MUST NOT be recomputed.

## REQ-2503

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a Java named import's path matches more than one declaration of the
same qualified name, the resolver MUST NOT report an ambiguity
diagnostic at the import, and binds the import to the first match. When
the path ends in a member type that two supertypes of its owner declare,
the resolver MUST report J06003 at the import (JLS 8.5).

## REQ-2505

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Every Java file MUST import `java.lang.*` implicitly, searched after the
file's explicit star imports.

## REQ-2506

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Every Kotlin and Kotlin script file MUST import, implicitly and after
its explicit star imports, `kotlin.*`, `kotlin.collections.*`,
`kotlin.annotation.*`, `kotlin.comparisons.*`, `kotlin.io.*`,
`kotlin.ranges.*`, `kotlin.sequences.*`, and `kotlin.text.*` in that
order. JVM and Android files MUST then import `java.lang.*` and
`kotlin.jvm.*`. The active compilation's classpath determines which
declarations are available.

## REQ-2507

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When an implicit import or a static-star import names a source that does
not resolve, the resolver MUST NOT report a diagnostic.

## REQ-2508

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-resolution-tests/tests/it/import_agreement.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/import_kotlin_types.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/import_on_demand.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/import_type_lookup.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/kotlin_scopes.rs,
  tests/crates/vlie-name-completion-tests/tests/it/visible_locals.rs,
  tests/crates/vlie-name-completion-tests/tests/it/visible_members.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/constant_java_scopes.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/constant_kotlin_bodies.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/lookup_captures.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/lookup_extensions.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/lookup_java.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/lookup_kotlin.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/lookup_paths.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs,
  tests/crates/vlie-name-resolution-tests/tests/scope_lookup.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Resolution of a simple name in a function body MUST search, from highest
to lowest priority, locals and parameters, Kotlin implicit receivers,
enclosing class members, explicit imports, same-package types, star
imports and implicit imports.

## REQ-2509

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The implicit-receiver step of simple-name resolution MUST run only for a
Kotlin file and only for a lookup outside the type namespace.

## REQ-2510

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

For each requested namespace, simple-name resolution MUST return the
candidates of the first scope step that yields a candidate in that
namespace, never combining candidates of one namespace across steps.

## REQ-2511

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When every candidate a scope step finds lies outside the requested
namespace, simple-name resolution MUST continue to the next scope step.

## REQ-2512

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When several static-import-on-demand declarations each supply methods of
the invoked name, resolution MUST return the methods from all of them as
one candidate set.

## REQ-2514

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A named import of a member, `import a.b.C.member`, MUST bring every
member of `C` named `member` into scope.

## REQ-2515

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/frontend/vlie-declaration-index/src/decl_queries.rs,
  tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  tests/diagnostics/kotlin/03-imports-and-packages/HiddenCallableBinaryImports.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/NamedImportOfIterableExtremaIsClean.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_dependency_module_import.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_extension_of_another_file.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_function_of_a_module_without_an_edge.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_platform_only_function.kt,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_star_extension_of_another_file.kt,
  tests/diagnostics/kotlin/06-resolution/SparkOverloadedBinaryReceivers.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_common_extension_used_from_refining_source_set.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_of_another_file_in_the_package.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_over_private_function_of_another_file.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_package_extension_that_does_not_fit_leaves_default_import.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_default_import_of_another_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_platform_only_function.kt,
  tests/diagnostics/kotlin/12-nullability/NullabilityMismatch_hidden-callable-source-extrema.kt,
  tests/pipeline/kotlin/03-declarations/Lambda.kt,
  tests/crates/vlie-tests/tests/it/kotlin_source_sets.rs]

Kotlin named, star and implicit imports, and a file's own package, MUST
make every visible overload of a compiled or source top-level function
or property available to call resolution under its name, extensions
among them, whichever file of the package declares it. A source
declaration is visible only where the file's compilation sees the
declaring file. Selection MUST consider the extension receiver and value
arguments. A callable declaration MUST be available at the file's Kotlin
API version to participate in lookup. Named-import existence MUST be
independent of API availability. A declaration hidden by a Kotlin
deprecation or an API-version requirement MUST be excluded before
overload selection. For a facade with decoded Kotlin metadata, only
metadata-declared functions and properties MUST enter the package
overload set. Generated JVM overloads and accessors do not declare
additional Kotlin callables.

## REQ-2516

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The package-member lookup for Kotlin top-level declarations MUST NOT
return a static member of a classpath class that is not a Kotlin file
facade.

## REQ-2517

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

A simple type name written inside a class MUST resolve against the
enclosing class scopes, innermost outward, before the compilation unit's
imports and package.

## REQ-2518

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy_scopes.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/sealed_types.rs,
  tests/diagnostics/java/14-class-kind-semantics/IllegalSealedSubtype_qualified_permits_entry_negative.java,
  tests/diagnostics/java/07-context-and-receivers/NonStaticReferenceFromStaticContext_type_variable_before_member.java,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_own_member_in_permits.java,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

In Java, a class's `extends`, `implements`, and `permits` clauses MUST
exclude its own member types from simple-name lookup and search
lexically enclosing classes innermost first before imports and the
package. A qualified `permits` entry MUST be able to name a member type
through its enclosing class's name. The class body MUST include its own
member types (JLS 6.3, 8.1.4).

## REQ-2519

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-inference-tests/tests/restored/supertypes.rs]

In a qualified class instance creation `outer.new Inner()`, the name
`Inner` MUST resolve only as a member type of the compile-time type of
`outer`.

## REQ-2520

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-name-completion-tests/tests/it/visible_agreement.rs,
  tests/crates/vlie-name-completion-tests/tests/it/visible_imports.rs,
  tests/crates/vlie-name-completion-tests/tests/it/visible_members.rs,
  tests/crates/vlie-name-completion-tests/tests/it/visible_types.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

When the same name is visible from several scope layers at a position,
the completion candidate list MUST contain only the occurrence from the
highest-priority layer.

## REQ-2521

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-name-completion-tests/tests/it/visible_agreement.rs,
  tests/crates/vlie-name-completion-tests/tests/it/visible_reuse.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

When a completion request carries a name prefix, the visible-names query
MUST return only candidates whose names start with that prefix.

## REQ-2522

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-resolution-tests/tests/it/member_closure_erasure.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/members_java_closure.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/members_kotlin_closure.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/members_shapes.rs,
  tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-overrides-kotlin-generic-nullability.kt,
  tests/diagnostics/kotlin/13-overriding-and-inheritance/DelegateReplacesOnlyItsOwnSignature.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

A member found at a shallower level of a type's supertype closure MUST
keep every same-shape member at a deeper level out of the candidate set,
unless neither declaring type is a supertype of the other and neither
member overrides the other. Members of such unrelated supertypes MUST
stay beside each other at every depth, so that a call can take the more
specific return type (JLS 8.4.8, 15.12.2.5).

## REQ-2523

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/12-nullability/NullForNonNullType_java-overrides-kotlin-generic-nullability.kt,
  tests/crates/vlie-testsuite/tests/layers.rs]

The source item-tree walk and the bytecode stub walk MUST compute the
same parameter erasure key for the same declared parameter, keying a
type variable by its first declared bound or `Object`, never by its
name.

## REQ-2524

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/17-smart-casts/MutablePropertySmartcastImpossible_enclosing_receiver_only.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_implicit_receiver_extension_order.kt,
  tests/diagnostics/kotlin/06-resolution/NestedExtensionReceiverMembersAreClean.kt,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs]

Kotlin implicit receivers MUST be searched from the innermost outward,
with a member extension function's extension receiver before its
enclosing class's dispatch receiver. Each receiver MUST be asked for its
members and then for the extensions that apply to it, before the next
receiver outward and before a top-level declaration.

## REQ-2525

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/DslMarkerHidesDispatchReceiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_dsl_marker_hides_outer_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_dsl_marker_in_nested_literals.kt,
  crates/frontend/vlie-declaration-resolution/src/receivers.rs]

When an inner implicit receiver's type carries a `@DslMarker`
annotation, resolution MUST hide every outer implicit receiver whose
type carries the same marker, the receivers of function literals
included. A bare name MUST NOT reach a member of a hidden receiver or an
extension through it, and a call on a written receiver MUST NOT take a
member extension from it. `this@label` still names the receiver.

## REQ-2526

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When an annotation class on a receiver type is absent from the workspace
index, the DSL-marker restriction MUST ignore that annotation.

## REQ-2527

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs,
  crates/frontend/vlie-declaration-resolution/src/import_map.rs,
  tests/crates/vlie-ide-tests/tests/core/access_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_members.rs]

Resolution MUST drop a candidate that is not visible from the
referencing file: a private top-level declaration outside its file, a
private member outside its class, and a package-private declaration
outside its package.

## REQ-2528

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Resolution MUST treat a protected candidate as visible from every source
root, leaving the subclass check to type inference.

## REQ-2530

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/04-visibility-and-access/InaccessibleMember.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_002.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleMember_003.java]

When a bare name finds a member or extension only through candidates
filtered out for visibility, the analyzer MUST report `J04001` in a Java
file or `K04002` in a Kotlin file instead of an unresolved-name
diagnostic.

## REQ-2533

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

An inaccessible type at the leading segment of a dotted name MUST NOT be
reported more than once.

## REQ-2534

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a Kotlin file accesses an invisible field or member, the analyzer
MUST report the Kotlin code `KInvisibleReference`, not the Java
`InaccessibleMember` code.

## REQ-2535

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

In a file with no `package` declaration, a simple type name MUST resolve
to another top-level type of the default package.

## REQ-2536

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-name-resolution-tests/tests/it/name_lookup.rs,
  tests/crates/vlie-testsuite/tests/layers.rs]

Name resolution MUST NOT panic; an unresolved name yields an empty
candidate list, `ImportTarget::Unresolved` or `ResolvedName::Error`.

## REQ-2538

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A name-resolution type SHOULD NOT store a `&'db dyn Db` reference in a
struct field.

## REQ-2539

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The `vlie-hir-queries` crate MUST NOT depend on the
`vlie-name-resolution` crate.

## REQ-2540

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The loop variable of a Java for-each loop or a Kotlin `for` loop,
including every destructured component, MUST belong to the loop's `For`
scope and not to the enclosing scope.

## REQ-2541

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A binding declared in the init clause of a classic Java
`for (init; cond; update)` loop MUST remain in scope for the loop's
condition, update and body.

## REQ-2542

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_implicit_it_in_members_of_a_nested_class.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_implicit_it_of_the_innermost_lambda.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_implicit_it_without_a_parameter.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_implicit_it_without_a_target_is_the_outer_one.kt,
  tests/layers/types/kotlin/ImplicitIt.kt,
  tests/crates/vlie-ide-tests/tests/it/view_hover.rs]

The parameters of a Java lambda, a Kotlin lambda literal, a Kotlin
anonymous function and a Kotlin local function MUST belong to that
construct's `Lambda` scope and not to the enclosing scope.

## REQ-2543

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

The name of a Kotlin local function MUST belong to the enclosing scope,
visible to sibling statements.

## REQ-2544

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-name-resolution-tests/tests/it/java_statement_completion.rs,
  crates/ide/vlie-ide-completion/src/completion/unlowered/chain.rs,
  tests/diagnostics/java/06-resolution/UnresolvedName_pattern_after_exhaustive_switch_negative.java,
  tests/diagnostics/java/06-resolution/UnresolvedName_pattern_after_non_exhaustive_switch.java,
  tests/diagnostics/java/20-reachability-and-returns/UnreachableStatement_pattern_shadows_constant_after_exhaustive_switch_negative.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_pattern_after_exhaustive_switch_negative.java]

A Java `instanceof` pattern binding or a Kotlin `is` smart cast MUST be
visible only where its type check is statically known to be true.

## REQ-2545

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a path segment resolves to a local, member or extension value, path
resolution MUST hand the remaining segments to type inference with the
resolved prefix.

## REQ-2546

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  tests/diagnostics/kotlin/04-visibility-and-access/AndroidTestFriendMembersAreVisible.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_internal_from_friends_ancestor.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_internal_through_refined_friend.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_invisible_internal_across_compilations.kt,
  tests/crates/vlie-salsa-tests/tests/it/kotlinc_options.rs]

A Kotlin `internal` declaration MUST be visible in its compilation, in
source sets that refine it, and from a compilation that names it as a
friend. A refining source set inherits the direct friends of its
ancestors. Access includes the source sets each friend refines. It MUST
NOT extend to a friend's other friends. Library access follows the
compilation’s `-Xfriend-paths`. The default test compilation and Android
unit and instrumentation test compilations read main internals. Main
gains no access to test internals. An ordinary dependency alone grants
no internal access. Files without compilation assignments use the module
boundary.

## REQ-2547

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/multiplatform.rs,
  tests/crates/vlie-salsa-tests/tests/it/declaring.rs,
  tests/crates/vlie-salsa-tests/tests/it/refinement.rs,
  crates/frontend/vlie-declaration-index/src/actuals.rs,
  tests/crates/vlie-declaration-tests/tests/it/actual_views.rs,
  tests/diagnostics/kotlin/03-imports-and-packages/UnresolvedImport_actual_class_import.kt,
  tests/crates/vlie-ide-tests/tests/it/multiplatform_contract.rs]

A declaration in a Kotlin multiplatform source set MUST have one
identity in every compilation that refines the source set. A compilation
that sees an `expect` class and its `actual` MUST read one class, the
`actual`. A compilation of another module MUST see the source set its
dependency names and the ones that set refines, and no class of a
sibling target.

kotlinc compiles a common source set once, and a platform compilation
refines it with `actual` declarations without declaring it again. A
second identity makes an import of a common class ambiguous with itself.

## REQ-5868

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

A member that a Java class inherits from a generic local or anonymous
class MUST have its type with the type arguments of the class's
supertype substituted, as for a member of any other generic class, so
`class B extends C<String>` with a local `class C<T> { T get(); }` gives
`new B().get()` the type `String`, as spring's `ExtendedBeanInfoTests`
line 253 needs (JLS 8.4.8, 4.5.2).

## REQ-7341

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/ConcreteCallbackAndHandlerSpecAmbiguityIsFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/ConcreteCallbackAndHandlerSpecBinaryAmbiguityIsFlagged.kt,
  tests/diagnostics/kotlin/06-resolution/ConcreteCallbackAndHandlerSpecBinaryOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ConcreteHandlerSpecOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ConcreteSamCallbackOverloadIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/EnumEntriesStayOffInstanceReceivers.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionOnNestedPlatformResultIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionOnWrongPlatformReceiverFires.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionPropertyOnPlatformSyntheticPropertyFeedsCallIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/ExtensionSiblingsOnPlatformResultAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitItCalledOnAReceiver.kt,
  tests/diagnostics/kotlin/06-resolution/ImplicitItOnAReceiverFires.kt,
  tests/diagnostics/kotlin/06-resolution/KtorEmbeddedServerReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/KtorParametersBuilderReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/KtorRouteHandlerReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/KtorTestApplicationReceiverIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/LibraryExtensionPropertyOnPlatformResultIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/NestedExtensionReceiverMembersAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_priority.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_call_tower_review.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_explicit_generic_callback_tower.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_explicit_java_generic_callback.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_package_qualified_overload_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_vararg_and_fixed_generic_overload_arities.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_vararg_overload_genuine_ambiguity.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_extension_property_dispatch_tower.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_implicit_dispatch_extension_property_call.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_invariant_inner_extension_call_chain.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_invariant_inner_extension_receivers.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_explicit_java_generic_overload_keeps_receiver.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_nullable_java_generic_call_chain_direct.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_nullable_java_generic_call_chain_finally.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_receiver_tower.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-property-bounds.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-property-fallback.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-property-refused.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-property-tower.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-errors.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_implicit-receiver-function-value-tower.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_package-qualified-binary-factory.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_package-qualified-binary-functions-are.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_package-qualified-shadowed-by-implicit-receiver.kt,
  tests/diagnostics/kotlin/11-call-application/InvalidArgumentCount_package-qualified-binary-alias-constructor.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingLaterReceivers.kt,
  tests/diagnostics/kotlin/11-call-application/MuJingLazyReceiver_Source.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_local-receiver-function-values.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_member-receiver-function-property.kt,
  tests/diagnostics/kotlin/11-call-application/InapplicableCandidate_member-receiver-function-property-errors.kt,
  tests/diagnostics/kotlin/11-call-application/RecursionInInline_property-not-invoked.kt,
  tests/diagnostics/kotlin/12-nullability/UnsafeImplicitInvokeCall_nullable_local_falls_back_to_function.kt,
  tests/layers/types/kotlin/ImplicitDispatchExtensionPropertyCall.kt,
  tests/layers/types/kotlin/ExtensionPropertyDispatchTower.kt,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constructors.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_multifile_overload.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs,
  tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs,
  tests/crates/vlie-inference-call-completion-tests/src/receiver_applicability.rs,
  tests/crates/vlie-testsuite/tests/it/ktor_dsl_receivers.rs,
  tests/crates/vlie-testsuite/tests/it/nullable_java_generic_call_chain.rs,
  tests/diagnostics/kotlin/06-resolution/BoundedFunctionTypeParameterOverloadIsClean.kt,
  tests/crates/vlie-inference-tests/tests/it/java_kotlin_overload.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/bindings.rs,
  tests/crates/vlie-inference-expression-disambiguation-tests/src/expression_tests/calls.rs]

When resolving a Kotlin name, the analyzer MUST search the scope tower
in priority order and select candidates only from the first level that
holds an applicable candidate.

## REQ-7342

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Name resolution MUST answer both what is in scope at package or module
level and what is in scope at a code position.

## REQ-7343

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Name resolution for editor requests MUST compute only the results a
request needs, on demand, instead of resolving the whole module up
front.

## REQ-7344

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Name resolution MUST apply the namespace separation rules of the
language of the file being resolved, Java or Kotlin.

## REQ-9106

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/scope_resolution.rs,
  crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/declaration_erasure_and_scope.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

Name resolution MUST list every name visible at a given scope position,
with the highest-priority layer winning for a repeated name.

## REQ-9107

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_unresolved_name_in_member_delegate.kt,
  tests/crates/vlie-hir-tests/tests/it/query_api/bodies_and_sites.rs,
  tests/crates/vlie-hir-tests/tests/it/scope_index_algorithm.rs,
  tests/crates/vlie-analysis-tests/tests/incremental_property.rs]

Name resolution MUST read a scope index against the same function body
that minted it.

## REQ-9300

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

Simple-name resolution MUST NOT depend on an inferred type.

## REQ-9304

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

When a Kotlin field or type name is reachable from several star imports,
resolution MUST return the candidate of the first star import in search
order.

This keeps Kotlin's behavior unchanged while Kotlin conformance is
postponed; Java follows JLS 7.5.2 and reports the clash as ambiguous
instead.

## REQ-9308

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/04-visibility-and-access/InaccessibleType.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleTypeViaQualifiedChain.java]

A Java class MUST NOT inherit a private member type of a supertype, so a
simple name the private type shares resolves on past it, and `Entry` in
the body or a signature of a `Properties` subclass that imports
`java.util.Map.Entry` is `Map.Entry`, not `Hashtable`'s private `Entry`,
and reports no J04006, because JLS 8.5 inherits only non-private member
types, and javac 25's `Resolve.findType` passes over a member type it
can't access (an `AccessError` doesn't `exist()`) and goes on to the
imports.

## REQ-9314

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_cursor_token_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_cursor.rs]

When the cursor is inside a string literal, a text block, a character
literal, a line comment, or a non-doc block comment, completion MUST
return an empty item list.

Text typed inside literals and ordinary comments is prose rather than
code, and showing completion popups obscures what the user is typing.

## REQ-9316

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

When the cursor follows `@` at the start of a line in a doc comment,
completion MUST offer the standard Javadoc block tags.

Doc comments are the one comment context where structured tags are
expected, and without doc-tag context completion would offer unrelated
code identifiers instead.

## REQ-9318

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

When the cursor is at the start of a statement, completion MUST include
every statement keyword matching the typed prefix in the returned list,
regardless of how many other candidates are truncated by result-size
limits.

Keywords such as `if`, `for`, and `return` begin most statements;
capping them behind classpath types omits the most common completions.

## REQ-9320

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

When the cursor follows `@` in a position where an annotation can
appear, completion MUST offer annotation types from the classpath and
the Java Development Kit (JDK) in addition to annotation types declared
in the project.

Frequently used annotations such as `@Override`, `@Test`, and
`@JsonProperty` come from the JDK or external dependencies rather than
project source files.

## REQ-9322

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_types.rs]

When the cursor follows a type name and `.`, or `new` followed by a
qualified type name and `.`, completion MUST offer the member types of
that enclosing type that are accessible at the cursor.

Nested types such as `JsonFormat.Shape` and `new InjectableValues.Std()`
are referenced through their enclosing type, so completion must expose
the owner's accessible member types.

## REQ-9324

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

Completion MUST NOT offer a class's static initializer, `<clinit>`, as a
member.

A static initializer has no callable name in source code, so offering it
as a completion item is always invalid.

## REQ-9326

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

When the receiver of a member access has an array type, completion MUST
offer the array's members, `length`, `clone()`, and the members of
`Object`, and no member of the element type.

JLS §10.7 defines an array's members; offering members of the element
type suggests calls that do not compile.

## REQ-9328

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_unclosed.rs]

Completion of a plain name MUST offer every local variable whose
declaration ends before the cursor and whose scope holds the cursor.
This includes each bound component of a Kotlin destructuring
declaration. A later declaration MUST NOT hide a name visible at the
cursor. An arm's pattern variables MUST stay within that arm. A Java
local declared directly in a colon-form switch group remains in scope in
subsequent groups. Completion MUST omit synthetic bindings that have no
source name.

A variable with an empty initializer MUST stay hidden from completion at
the initializer position.

A local variable declared immediately before the cursor is commonly the
name the user intends to reference next.

## REQ-9330

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  crates/ide/vlie-ide-completion/src/completion/unlowered.rs]

In a member access, safe access, or method reference position,
completion MUST return no item when the receiver expression is missing
or is a value whose type is unknown.

Type names are never valid member completions after a value receiver
such as `p.`, and returning unrelated items presents misleading
suggestions.

## REQ-9332

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

Completion after `@` MUST offer every accessible annotation type whose
name matches the typed prefix, regardless of how many other types the
file imports.

Standard annotations such as `@SuppressWarnings` remain usable in every
file, and a large import list must not crowd out accessible annotation
types.

## REQ-9334

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs]

The import fix and completion MUST offer an accessible member type, such
as `JsonFormat.Feature`, as an import candidate for its simple name.

A member type is imported by its qualified name like any other type;
omitting member types leaves only unrelated top-level types that share
the same simple name.

## REQ-9336

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs]

The import fix MUST offer only types on the classpath of the compilation
the file belongs to.

Importing a test-scoped class into main source code produces code that
does not compile.

## REQ-9338

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

Completion in a type position MUST offer the member types that enclosing
classes declare or inherit.

Under JLS §8.5, an inherited member type is accessible by its simple
name in a subclass, such as a nested helper type inherited from a test
base class.

## REQ-6912

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/UnresolvedReferenceWrongReceiver_invariant_inner_extension_receivers.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_local_class_scope_is_its_block.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_local_declarations_before_members.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_nested_class_constructor_calls.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_receivers_around_local_class.kt]

In a Kotlin body, a bare name MUST resolve to a local declaration of any
body around it before a member of an implicit receiver or of a class
declared in a body. A local class MUST be in scope from its declaration
to the end of its block. A member of a class declared in a body MUST
have the implicit receivers around that class. `Outer.Nested(x)` MUST
create the nested class before it calls a function of the companion of
`Outer`, and `outer.Inner(x)` MUST create the inner class.

Kotlin searches its scopes in this order, so any other order binds the
name to a different declaration than kotlinc does.

## REQ-6953

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/kotlin_typealias_recovery.rs,
  tests/crates/vlie-declaration-resolution-tests/tests/it/hierarchy.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_classifier_lookup.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_declarations.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_enclosing_scopes.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_identity.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/alias_visibility.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_library_metadata.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_source_aliases.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/expansion_type_references.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/jvm_types.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_metadata_alias_lowering.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/kotlin_type_aliases.rs,
  tests/crates/vlie-declarations-kotlin-tests/tests/it/type_aliases.rs,
  tests/crates/vlie-name-completion-tests/tests/it/visible_types.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/lookup_kotlin.rs,
  tests/diagnostics/kotlin/06-resolution/OuterClassifierShadowsFileAliasIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/OversizedTypeAliasRecovery.kt,
  tests/diagnostics/kotlin/06-resolution/TypeAliasLexicalShadowingIsClean.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_alias_of_an_interface.kt,
  tests/diagnostics/kotlin/17-smart-casts/BareGenericAliasCastsAreClean.kt,
  tests/diagnostics/kotlin/17-smart-casts/BareGenericAliasCastsKeepTypeArguments.kt,
  tests/layers/resolve/kotlin/TypeAliasBoundedAndRecursive.kt,
  tests/layers/resolve/kotlin/TypeAliasDeclaringScope.kt,
  tests/layers/resolve/kotlin/TypeAliasEnclosingArgs.kt,
  tests/layers/resolve/kotlin/TypeAliasMalformed.kt]

A Kotlin `typealias` declared in a class, interface or object MUST
resolve by its simple name in that class, in its subclasses and in the
classes inside them, by a qualified name through the class that declares
it, and through an import. An interface MUST NOT pass its aliases on to
its subtypes, and a companion object's aliases MUST resolve by their
simple name only in its own class. A call of an alias of a class MUST
create that class.
