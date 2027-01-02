---
id: SPC-0650
artifact: spec
status: live
revised: 2026-12-31
states:
  [REQ-2850, REQ-2851, REQ-2903, REQ-5105, REQ-7560, REQ-9417, REQ-9889]
---

# Java checked-exception analysis

## Status

| Aspect                                                                                                                                                         | State       | Owning crates / modules                                                                                                    |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------- | -------------------------------------------------------------------------------------------------------------------------- |
| Checkedness classification (`is_checked_exception` / `Anchors::is_checked`)                                                                                    | Implemented | `crates/analysis/vlie-analysis-declarations-java/src/checked.rs`, `crates/infer/vlie-inference-diagnostics/src/checked.rs` |
| Checked-exception HIR post-pass (`J23001`, `J23002`, `J23003`, `J23005`, `J23007`, `J23010`, multi-catch, precise rethrow, lambdas, anonymous creation throws) | Implemented | `crates/infer/vlie-inference-diagnostics/src/checked.rs`                                                                   |
| Declaration & catch-clause semantic checks (`J08001`, `J13006`, `UncheckedOverrideThrows`, `J23004`, `J23010`)                                                 | Implemented | `crates/analysis/vlie-analysis-declarations-java/src/{checked,exceptions}.rs`                                              |

## Scope

Java checked-exception analysis classifies exception types as checked or
unchecked (JLS 11.1.1), tracks thrown checked exceptions across bodies,
try/catch/finally blocks, try-with-resources, lambdas, method
references, constructors, and anonymous class initializers (JLS 11.2,
14.20.3, 15.13.2), and validates catch-clause types, catch ordering, and
`throws` compatibility on overriding methods (JLS 8.4.6, 8.4.8.3,
14.20).

Production runs and gold fixtures compute checkedness via
`SubtypeChecker` against `java.lang.Throwable`, `RuntimeException`,
`Error`, `AutoCloseable`, and `InterruptedException` from the real JDK
classpath wired into the workspace (`REQ-9417`), with no built-in JDK
stubs inside the analyzer, so production runs and gold fixtures exercise
the exact same bytecode-backed hierarchy without maintaining a shadow
JDK. Unit tests using an isolated `TestDb` without a JDK classpath may
supply minimal source stubs.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Checkedness predicate

A type is checked if and only if it is a subtype of
`java.lang.Throwable` and a subtype of neither
`java.lang.RuntimeException` nor `java.lang.Error` (`REQ-2850`).

Both
`vlie_analysis::semantic::java::checked::is_checked_exception(cx, checker, tid) -> Option<bool>`
and `vlie_inference_bodies::walk::checked::Anchors::is_checked`
implement the same rule:

1. Resolve `java.lang.Throwable`; if it cannot be resolved, return
   `None` (skip the entire checked-exception family, `REQ-2851`).
2. If `tid` is not a subtype of `Throwable`, return `Some(false)`.
3. If `tid` is a subtype of `RuntimeException` or `Error`, return
   `Some(false)`; otherwise `Some(true)`.

### Checked-exception HIR post-pass (`crates/infer/vlie-inference-diagnostics/src/checked.rs`)

Checked-exception flow runs as a structural HIR post-pass inside
`vlie-inference-bodies::inference_inner` (`check_exceptions` /
`Walker::walk`) before `fixup`, rather than over `vlie-cfg-queries` or
as a Layer 2 `HirCheck`. Although finalized `InferenceResult` preserves
real `TypeId<'db>`s via `DefId`/`MemberId` in `call_resolutions`,
`constructor_resolutions`, and `method_ref_resolutions`
(`crates/frontend/vlie-hir-queries/src/inference.rs`),
`check_exceptions` runs pre-`fixup` because:

- it reads ephemeral `InferenceContext` tables discarded by `fixup` —
  `in_progress.method_type_args` (JLS 15.12.2.6 `throws` substitution)
  and `in_progress.assignment_targets` (lambda and method-reference
  assignment targets);
- it produces `InferenceExtras::anonymous_creation_throws` stored on
  `InferenceResult` for anonymous-class initializer bodies; and
- `checked::callback_thrown` reuses `Walker` in collect mode during the
  main inference walk (JLS 18.2.5).

**Memoization cost**: Running `check_exceptions` inside
`inference_inner` couples checked-exception diagnostics to inference's
Salsa memoization boundary and adds a second HIR walk to every Java
inference run, so any inference invalidation reruns exception checking.

`Walker::walk` uses an explicit last-in, first-out task stack for the
diagnostic traversal and for collecting exceptions that escape a
callback body (`REQ-2903`, `REQ-9889`). It schedules ordinary HIR
children from `vlie_hir_queries::each_child` in visitation order.
Invocation and constructor tasks check declared throws at their
traversal positions. Scope tasks control which handlers, rethrow
bindings, and declared exceptions are active when each expression is
checked.

The walker tracks:

- **Active handlers and `try`/`catch`/`finally` scoping**: Maintains
  active enclosing `catch` handler sets (`handlers`), checking subtype
  coverage against each handler and the enclosing body's declared
  `throws` (`REQ-7560`). A `finally` block is walked outside its own
  `try` statement's `catch` handlers (against enclosing handlers and
  declared `throws` only, `REQ-5109`) and is never included in its own
  `try`'s never-thrown (`J23003`) or precise-rethrow sets. A try-body
  completion task removes the current handlers and schedules each catch
  with its narrowed binding, followed by the `finally` block.
  `Walker::collect_thrown` computes the try body's thrown set on its own
  task stack (`REQ-2202`): an exit task for each nested `try` block
  subtracts the types its handlers catch, then schedules its catch
  bodies, inside enter and leave tasks for precise rethrow, and its
  `finally` block. When the diagnostic walk visits a `try`, `J23003` and
  precise rethrow reuse one collection of its body. An enclosing `try`'s
  collection and the diagnostic visit of a nested `try` each traverse
  the nested body again. The test
  `walk::tests::checked_exception_thrown_set_reaches_deep_call_on_default_stack`
  collects it from a `try` body deeper than the recursion budget on a
  default-size stack.
- **Invocation-type `throws` (`method_throws`)**: Reads source and
  bytecode `throws` clauses, substitutes method type variables and
  receiver class type arguments (JLS 15.12.2.6), and for abstract-method
  calls on intersection/type-parameter receivers intersects the `throws`
  clauses of all override-equivalent abstract methods
  (`override_equivalent_throws`, JLS 15.12.2.5).
- **Precise rethrow (`precise_rethrow`, JLS 11.2.2–11.2.3)**: Narrows a
  caught parameter's effective thrown types to the try body's actual
  thrown types intersected with the catch's declared types, excluding
  types already caught by preceding catch clauses on the same `try`. If
  the body declares a broader exception, the narrower checked catch
  alternative is the type that escapes a rethrow. Each alternative
  contributes at most once.
- **Lambdas and method references**: `check_lambda` schedules each
  lambda body on the same task stack with a fresh scope seeded with its
  functional interface's `throws` (JLS 11.2.3). The exit task restores
  the enclosing scope. In callback collection mode, nested lambda bodies
  contribute no escaping types. `check_method_ref` checks
  `Expr::MethodRef` targets against their functional interface's
  `throws` (JLS 15.13.2).
- **Constructors and anonymous classes**: Checks `Expr::New` and
  `Expr::NewAnonymous` against `constructor_resolutions`, after the
  qualifier of an `outer.new Inner()` and before the arguments, and
  records allowed exceptions at each anonymous creation site
  (`InferenceExtras::anonymous_creation_throws`) so anonymous class
  initializers check against their creation site.
- **Try-with-resources**: Distinguishes `ResourceClose::Declared`
  (reporting `J23005` and checking `J23010` for interruptible `close`)
  from `ResourceClose::Expression` (reporting `J23001`), includes nested
  implicit `close` calls in the `try` body's thrown set for `J23003`,
  and closes an intersection-typed resource through a single resolved
  `close` method.

| Code                                           | Rule                                                                                                                                                                       | Location                                    |
| ---------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- |
| `J23001 UnreportedCheckedException`            | Checked exception from `throw`, method call, constructor call, or expression-resource `close` escaping both enclosing `catch` clauses and the method/lambda's `throws`.    | `vlie-inference-bodies/src/walk/checked.rs` |
| `J23002 UnreportedExceptionDefaultConstructor` | Implicit default constructor (`DEFAULT_CONSTRUCTOR_SLOT` or local default constructor) whose `super` invokes a superclass constructor declaring a checked exception.       | `vlie-inference-bodies/src/walk/checked.rs` |
| `J23003 ExceptionNeverThrownInTry`             | `catch` of a checked type absent from the `try` body's thrown set (including TWR implicit `close`), emitted only when that thrown set is fully known (`REQ-5105`).         | `vlie-inference-bodies/src/walk/checked.rs` |
| `J23005 UnreportedExceptionImplicitClose`      | Declared try-with-resources variable whose implicit `close` throws an unhandled checked exception.                                                                         | `vlie-inference-bodies/src/walk/checked.rs` |
| `J23007 MethodReferenceThrowsIncompatible`     | Method reference whose target method throws a checked exception not covered by its functional interface's `throws` (JLS 15.13.2).                                          | `vlie-inference-bodies/src/walk/checked.rs` |
| `J23010 TryResourceCloseMayBeInterrupted`      | Configurable `try` lint (off by default) for a try-with-resources variable (other than `AutoCloseable` itself) whose `close` throws `InterruptedException` or a supertype. | `vlie-inference-bodies/src/walk/checked.rs` |
| `MultiCatchAlternativesRelated`                | Multi-catch clause (`catch (A \| B e)`) where one alternative is a subtype of another.                                                                                     | `vlie-inference-bodies/src/walk/checked.rs` |

### Semantic checks (`crates/analysis/vlie-analysis-hir-java/src/java/`)

| Check / Code                                                                             | Rule                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | Module                                              |
| ---------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------- |
| `CatchParameterTypeCheck` (`J08001 TypeMismatch`)                                        | `catch` parameter type (or multi-catch alternative) is not a subtype of `java.lang.Throwable` (JLS 14.20).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | `vlie-analysis-declarations-java/src/checked.rs`    |
| `OverrideThrowsCheck` (`J13006 OverrideThrowsBroaderChecked`, `UncheckedOverrideThrows`) | Overriding method declares a checked exception not covered by every overridden method's `throws` (`vlie_inference_bodies::overridden_methods`, JLS 8.4.6, 8.4.8.3), using `member_throws` for classes, interfaces, records, enums, local classes, anonymous classes and enum constant bodies. It substitutes direct and indirect supertype arguments from source and class files, erases raw members, and adapts method variables by position. Each target independently reports the last uncovered type. Failure even after erasure gives `J13006`. Coverage only after erasure gives `J13015`. The member ID selects the indexed declaration. HIR's declared member order selects the syntax of local and anonymous methods. | `vlie-analysis-declarations-java/src/checked.rs`    |
| `ExceptionOrderCheck` (`J23004 ExceptionAlreadyCaught`)                                  | Later `catch` clause whose exception type is already covered by a preceding `catch` clause.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | `vlie-analysis-declarations-java/src/exceptions.rs` |
| `InterruptibleCloseCheck` (`J23010 TryResourceCloseMayBeInterrupted`)                    | Configurable `try` lint (off by default) on `AutoCloseable` declarations, anonymous classes, and intersection bounds/casts whose effective substituted `close` contract permits `InterruptedException` or a supertype.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | `vlie-analysis-declarations-java/src/exceptions.rs` |

## Failure paths

- **Unresolvable `java.lang.Throwable`**: `is_checked_exception` /
  `Anchors::resolve` returns `None` and suppresses all checked-exception
  diagnostics (`REQ-2851`).
- **Incomplete `try` thrown set (`REQ-5105`)**: Any unresolved callee,
  unresolved type-variable `throws`, or unresolvable constructor inside
  a `try` body marks the thrown set not fully known, contributing
  nothing to `J23001` and suppressing `J23003` for that `try`'s `catch`
  clauses.
- **Unreadable lambda target**: A lambda whose functional interface or
  `throws` clause cannot be read skips escape reporting
  (`declared: None`).
- **Base CFG separation**: `vlie-cfg-queries`'s conservative exception
  edges (treating every block in `try` as able to reach every `catch`)
  remain unchanged for definite assignment; this pass refines only
  checked-exception propagation.
