---
artifact: requirements
topic: hir
revised: 2026-12-27
---

# HIR requirements

## REQ-2600

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-hir-model-tests/tests/it/model_api.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/bodies_and_sites.rs]

A semantic structure produced by or after lowering MUST NOT store a
`SyntaxNode`.

## REQ-2601

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-model-tests/tests/it/arena_edge_cases.rs,
  tests/crates/vlie-hir-model-tests/tests/it/body_model_validation.rs,
  tests/crates/vlie-hir-model-tests/tests/it/model_api.rs,
  tests/crates/vlie-hir-model-tests/tests/it/walk.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/flow_recovery.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/flow_skeleton_internals.rs,
  tests/crates/vlie-statement-flow-tests/tests/it/reader.rs]

Every ID referenced from a node of a lowered `Body` MUST resolve to an
entry of its arena.

## REQ-2602

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-java-tests/tests/it/lower_java_misc_tests.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/syntax_sites.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/sites.rs,
  tests/crates/vlie-hir-model-tests/tests/it/lowering.rs,
  tests/crates/vlie-hir-model-tests/tests/it/model_api.rs,
  tests/crates/vlie-hir-model-tests/tests/it/sites.rs,
  tests/crates/vlie-hir-model-tests/tests/it/source_ranges.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/incremental.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/lower_misc_tests.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/bodies_and_sites.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/body_sites.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/source_locations.rs,
  tests/crates/vlie-lsp-tests/tests/it/invalidation.rs]

Every HIR node that lowering did not synthesize MUST have a `CstPtr` in
the body source map's back-map. File-coordinate source lookups MUST use
the owning declaration's current base offset. Body-local sites MUST
remain relative to that declaration, including primary diagnostic
positions and replacement ranges. Related locations MUST retain their
own file anchors.

## REQ-2603

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-kotlin-tests/tests/it/call.rs,
  tests/crates/vlie-hir-model-tests/tests/it/model.rs,
  tests/crates/vlie-hir-model-tests/tests/it/walk.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/flow_recovery.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/lower_kotlin_tests.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/body_sites.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/flow.rs]

The `call` of an `Expr::SafeCall` MUST be an `Expr::Call` or an
`Expr::FieldAccess` that uses the value of the `Expr::SafeCall`'s
receiver. It MUST either have that receiver as its own, or, for the
value invocation `x?.(f)()`, be an `Expr::Call` named `invoke` on the
invoked function whose first argument is an `Expr::NotNullAssert` of
that receiver. A walk of the body MUST visit that receiver once.

## REQ-2604

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-java-tests/tests/it/expressions.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/call.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/lower_misc_tests.rs]

Every anonymous class or Kotlin object literal MUST receive a `TypeId`
distinct from every other anonymous class's.

## REQ-2605

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/declarations.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/lower_misc_tests.rs]

A function that has no body by declaration (abstract, interface, native,
`expect` or a primary constructor) MUST lower to a `Body` whose
`body_expr` is `None`, not `Expr::Missing`.

## REQ-2606

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/expressions.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/annotation_value_recovery.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/lower_misc_tests.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/source_locations.rs,
  tests/layers/cst/java/TypeOperandRecovery.java]

Every `Expr::Missing` that lowering produces for source text MUST map in
the source map to a CST `ERROR` node.

## REQ-2607

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-java-tests/tests/it/java_absent_operator.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/kotlin_absent_operator.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/lower_misc_tests.rs]

When the operator token of a binary or unary expression is absent,
lowering MUST produce `Expr::Missing` rather than a default operator.

## REQ-2608

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-java-tests/tests/it/expressions.rs]

Lowering MUST keep Java's short-circuit `&&` and `||` (`BinaryOp::And`,
`BinaryOp::Or`) distinct from `&`, `|`, `&=` and `|=`
(`BinaryOp::BitAnd`, `BinaryOp::BitOr`).

## REQ-2609

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-statement-flow-tests/tests/it/reader.rs]

When the switch fall-through predicate meets a construct it cannot
model, it MUST answer that the arm may complete normally.

## REQ-2610

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-statement-flow-tests/tests/it/reader.rs]

The switch fall-through predicate MUST treat a block, an `if`/`else`
whose both branches cannot complete normally, a `try`/`catch`/`finally`
or a `synchronized` statement that cannot complete normally as ending
the arm.

## REQ-2612

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/crates/vlie-statement-flow-tests/tests/it/reader.rs]

HIR lowering MUST NOT report a diagnostic for Java switch-statement
fall-through.

## REQ-2617

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/layers/items/java/NestedLoopResourceLowering.java]

The desugared Java try-with-resources MUST close its resources in
reverse declaration order.

## REQ-2618

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/layers/items/java/NestedLoopResourceLowering.java]

When a Java try-with-resources statement has its own `finally` clause,
the desugared `finally` MUST run that clause after the synthetic
`close()` calls.

## REQ-2619

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-java-tests/tests/it/java_synthetic_lowering.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/lower_java_misc_tests.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/recovery.rs]

Lowering MUST NOT lower a type-use annotation in a Java local variable
declaration, as in `var x@A[] = null`, as the declaration's initializer.

## REQ-2620

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-java-tests/tests/it/expressions.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/lower_java_misc_tests.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/recovery.rs]

Lowering MUST NOT lower a type-use annotation in a Java array creation,
method reference or cast as a dimension or operand expression.

## REQ-2621

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-hir-model-tests/tests/it/model_api.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/body_invariants.rs]

A `DefKind::Local` definition ID MUST NOT be cached across revisions of
`inference`.

## REQ-2622

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-hir-queries-tests/tests/it/body_invariants.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/incremental.rs]

A lowered `Body` MUST NOT be mutated; an edit reaches the HIR only
through a CST change and a fresh lowering.

## REQ-2623

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/remaining.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs]

Lowering MUST NOT concatenate a following arm's statements onto an
arrow-form switch rule (`case P -> body`).

## REQ-2624

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-kotlin-tests/tests/it/statements.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/lower_misc_tests.rs]

HIR lowering MUST NOT report a diagnostic, because every check that
reads only the tree's structure, such as an undefined label, an empty
`when`, a valueless `yield`, or a jump outside its loop or switch,
belongs to syntax analysis.

## REQ-2625

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/remaining.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs]

Lowering MUST lower each colon-form switch case group's statements once,
in one scope shared by the whole switch body, so a local declared in a
group has one binding that a later group can read, as JLS 6.3 scopes it.

## REQ-7607

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-java-tests/tests/it/java_absent_operator.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/java_synthetic_lowering.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/recovery.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/kotlin_absent_operator.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/kotlin_synthetic_lowering.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/kotlin_synthetic_regions.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/recovery.rs,
  tests/crates/vlie-hir-model-tests/tests/it/lowering.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/lower_misc_tests.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/source_locations.rs]

Every `Expr::Missing` and `Pat::Missing` that HIR lowering allocates
SHOULD carry a source pointer to its recovery span.

## REQ-7905

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-kotlin-tests/tests/it/declarations.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/statements.rs,
  tests/layers/items/kotlin/NestedControlBodyLowering.kt]

A local property's `by` delegate expression MUST be lowered and typed on
its own, distinct from the binding's initializer, since a delegate's
type is not the binding's type.

## REQ-9307

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-queries-tests/tests/it/lower_kotlin_tests.rs,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_in_body_calls_resolve_to_members.kt]

A Kotlin call written `g(...)` or `a.b(...)` MUST reach name resolution
as a method reference.

## REQ-9313

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/bodies_and_sites.rs]

Lowering MUST give each Java enum constant a body of its own whose
expression is the class instance creation that initializes it,
`new E(args)` with the constant's arguments, and with a class body an
anonymous class extending the enum whose members are bodies of their
own, mapped to the constant's argument list, or to its name when it has
none, so that inference, overload resolution, the `unchecked` lints and
the exception check read it as a creation, because javac 25's
`JavacParser.enumeratorDeclaration` builds that creation at that
position as the constant's initializer and `Attr.visitNewClass`
attributes it. `FIRST("one")` against `E(int)` was never checked,
because no body held the arguments.

## REQ-6885

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-kotlin-tests/tests/it/call.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/declarations.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/expressions.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/statements.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/bodies_and_sites.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/body_members.rs,
  tests/layers/items/kotlin/LosslessLowering.kt,
  tests/layers/items/kotlin/NestedControlBodyLowering.kt]

Lowering a Kotlin body MUST keep what its source distinguishes: a call's
type arguments, `===` from `==`, `!is` from `is`, `in` and `!in`
conditions from equality ones, `..<` from `..`, unary `+`, a loop
variable's written type, the label of a loop or function literal,
`super<I>@Outer`, a class reference, whether a `when`'s value is used,
and a local or anonymous function's receiver, type parameters and
result. Lowering MUST evaluate a destructured value once, and no
expression may be the operand of two components.

## REQ-6891

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-lower-kotlin-tests/tests/it/declarations.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/kotlin_class_initialization.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/kotlin_synthetic_lowering.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/kotlin_synthetic_regions.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/body_members.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/body_sites.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

Every Kotlin body MUST be lowered, inferred and checked: a function's,
an accessor's, an enum entry's creation, a top-level property's value,
and, as one body in the order they run, the primary constructor's
default values, the superclass constructor's arguments, the supertypes'
delegates, the property values and the `init` blocks of each class or
object, at every nesting depth and inside other bodies.

## REQ-6893

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/statements.rs,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_assert_and_for_update.java]

A `continue` in a basic `for` MUST run the loop's update list before its
condition (JLS 14.14.1.3), and one in a `do`-`while` MUST run the
condition test.

## REQ-6895

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_assert_statement.java,
  tests/diagnostics/java/21-definite-assignment-and-finality/VariableMightNotBeInitialized_assert_and_for_update.java]

A Java `assert` MUST be analyzed as a statement that may evaluate
neither its condition nor its message (JLS 14.10 and 16.2.10), whose
condition is `boolean` or `Boolean` and whose message has a value.

## REQ-6897

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-cfg-tests/tests/it/cfg.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/recovery.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/pipeline/java/02-statements/TryWithResources.java]

Each resource of a Java try-with-resources MUST be closed on its own,
whatever the close of another one throws, and an exception a close
throws while another exception is on its way MUST be treated as
suppressed by that one (JLS 14.20.3.1).

## REQ-6899

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

An enhanced `for` over an array MUST be analyzed as accesses to the
array, and one over an `Iterable` as calls of its `iterator()` and of
that iterator's `hasNext()` and `next()` (JLS 14.14.2).

## REQ-5631

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-hir-lower-java-tests/tests/it/remaining.rs,
  tests/crates/vlie-hir-lower-java-tests/tests/it/statements.rs,
  tests/crates/vlie-hir-lower-kotlin-tests/tests/it/declarations.rs,
  tests/crates/vlie-hir-queries-tests/tests/it/query_api/bodies_and_sites.rs,
  tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs]

Every value an annotation gives its elements MUST belong to a lowered
body, in Java and in Kotlin, whatever the annotation is on: a file, a
package, a declaration, a parameter, a local or an expression. A name in
such a value MUST resolve in the scope of the annotated declaration, and
the value MUST take no part in control flow.
