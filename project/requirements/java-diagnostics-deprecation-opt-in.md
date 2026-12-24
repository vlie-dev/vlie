---
artifact: requirements
topic: java-diagnostics-deprecation-opt-in
revised: 2026-12-19
---

# Java Diagnostics Deprecation Opt In requirements

## REQ-5708

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_import_qualifier.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/ForRemovalApiUse_after_a_noinspection_comment.java]

When a Java lambda parameter written bare or as `var`, or an enhanced
`for` variable written as `var`, has an inferred type that names a
deprecated class, as the type itself, a type argument at any depth, an
array's element type or a class enclosing a member class among them,
type inference MUST report J30002 DeprecatedApiUse for each deprecated
class the type names, or J30001 ForRemovalApiUse for one deprecated for
removal, at the bare parameter's name or at the `var`, under the
exemptions of any other use, because javac 25's `Attr.visitLambda` and
`Attr.visitForeachLoop` give the lambda parameter and the `for` variable
a type tree made from the inferred type at that position and attribute
it, so `Check.checkDeprecated` warns there; `TreeMaker.Type` writes a
member class as a selection from its enclosing class, so vavr's
`run(executor, complete ->..)`, whose `complete` is a `Task.Complete<T>`
of the deprecated `Task`, warns at `complete`. A local `var` with an
initializer is no use, because `Attr.visitVarDef` attributes no tree for
it.
