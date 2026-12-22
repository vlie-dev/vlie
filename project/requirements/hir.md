---
artifact: requirements
topic: hir
revised: 2026-12-19
---

# HIR requirements

## REQ-2600

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-hir/tests/it/main.rs]

A semantic structure produced by or after lowering MUST NOT store a `SyntaxNode`.

## REQ-2601

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

Every ID referenced from a node of a lowered `Body` MUST resolve to an entry of its arena.

## REQ-2602

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

Every HIR node that lowering did not synthesize MUST have a `CstPtr` in the body source map's back-map.

## REQ-2603

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/src/tests.rs, crates/vlie-hir/tests/it/lower_kotlin_tests.rs]

The `call` of an `Expr::SafeCall` MUST be an `Expr::Call` or an `Expr::FieldAccess`.

## REQ-2604

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

Every anonymous class or Kotlin object literal MUST receive a `TypeId` distinct from every other anonymous class's.

## REQ-2605

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

A function that has no body by declaration (abstract, interface, native, `expect` or a primary constructor) MUST lower to a `Body` whose `body_expr` is `None`, not `Expr::Missing`.

## REQ-2606

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs, crates/vlie-corpus/src/corpus/check/hir.rs, tests/layers/cst/java/TypeOperandRecovery.java]

Every `Expr::Missing` that lowering produces for source text MUST map in the source map to a CST `ERROR` node.

## REQ-2607

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs, crates/vlie-hir/tests/it/lower_misc_tests.rs, crates/vlie-hir/src/lower/lower_java/absent_operator_tests.rs, crates/vlie-hir/src/lower/lower_kotlin/absent_operator_tests.rs]

When the operator token of a binary or unary expression is absent, lowering MUST produce `Expr::Missing` rather than a default operator.

## REQ-2608

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

Lowering MUST keep Java's short-circuit `&&` and `||` (`BinaryOp::And`, `BinaryOp::Or`) distinct from `&`, `|`, `&=` and `|=` (`BinaryOp::BitAnd`, `BinaryOp::BitOr`).

## REQ-2609

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

When the switch fall-through predicate meets a construct it cannot model, it MUST answer that the arm may complete normally.

## REQ-2610

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

The switch fall-through predicate MUST treat a block, an `if`/`else` whose both branches cannot complete normally, a `try`/`catch`/`finally` or a `synchronized` statement that cannot complete normally as ending the arm.

## REQ-2612

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

HIR lowering MUST NOT report a diagnostic for Java switch-statement fall-through.

## REQ-2617

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

The desugared Java try-with-resources MUST close its resources in reverse declaration order.

## REQ-2618

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

When a Java try-with-resources statement has its own `finally` clause, the desugared `finally` MUST run that clause after the synthetic `close()` calls.

## REQ-2619

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

Lowering MUST NOT lower a type-use annotation in a Java local variable declaration, as in `var x@A[] = null`, as the declaration's initializer.

## REQ-2620

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

Lowering MUST NOT lower a type-use annotation in a Java array creation, method reference or cast as a dimension or operand expression.

## REQ-2621

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-hir/tests/it/main.rs]

A `DefKind::Local` definition ID MUST NOT be cached across revisions of `inference`.

## REQ-2622

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-hir/tests/it/main.rs]

A lowered `Body` MUST NOT be mutated; an edit reaches the HIR only through a CST change and a fresh lowering.

## REQ-2623

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

Lowering MUST NOT concatenate a following arm's statements onto an arrow-form switch rule (`case P -> body`).

## REQ-2624

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

HIR lowering MUST NOT report a diagnostic, because every check that reads only the tree's structure, such as an undefined label, an empty `when`, a valueless `yield`, or a jump outside its loop or switch, belongs to syntax analysis.

## REQ-2625

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

Lowering MUST lower each colon-form switch case group's statements once, in one scope shared by the whole switch body, so a local declared in a group has one binding that a later group can read, as JLS 6.3 scopes it.

## REQ-7607

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs, crates/vlie-hir/tests/it/lower_misc_tests.rs, crates/vlie-hir/src/lower/lower_java/absent_operator_tests.rs, crates/vlie-hir/src/lower/lower_kotlin/absent_operator_tests.rs]

Every `Expr::Missing` and `Pat::Missing` that HIR lowering allocates SHOULD carry a source pointer to its recovery span.

## REQ-7905

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

A local property's `by` delegate expression MUST be lowered and typed on its own, distinct from the binding's initializer, since a delegate's type is not the binding's type.

## REQ-9307

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/lower_kotlin_tests.rs, tests/diagnostics/kotlin/06-resolution/InBodyCallsResolveToMembers.kt]

A Kotlin call written `g(...)` or `a.b(...)` MUST reach name resolution as a method reference.

## REQ-9313

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [crates/vlie-hir/tests/it/main.rs]

Lowering MUST give each Java enum constant a body of its own whose expression is the class instance creation that initializes it, `new E(args)` with the constant's arguments, and with a class body an anonymous class extending the enum whose members are bodies of their own, mapped to the constant's argument list, or to its name when it has none, so that inference, overload resolution, the `unchecked` lints and the exception check read it as a creation, because javac 25's `JavacParser.enumeratorDeclaration` builds that creation at that position as the constant's initializer and `Attr.visitNewClass` attributes it. `FIRST("one")` against `E(int)` was never checked, because no body held the arguments.
