---
id: SPC-1420
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-5812,
    REQ-5764,
    REQ-5728,
    REQ-5713,
    REQ-5716,
    REQ-5100,
    REQ-5693,
    REQ-5697,
    REQ-5102,
    REQ-5103,
    REQ-5104,
    REQ-5105,
    REQ-5106,
    REQ-5107,
    REQ-5109,
    REQ-5397,
    REQ-5398,
    REQ-5489,
    REQ-5110,
    REQ-5111,
    REQ-5630,
  ]
---

# Java exception diagnostics (theme 23)

## Status

- **Implemented codes**: 10 (`J23001`–`J23010`) — 8 `Error` diagnostics
  (`J23001`–`J23005`, `J23007`–`J23009`) and 2 `Warning` diagnostics
  (`J23006` lint `always`, `J23010` lint `try`).
- **Emitting crates**:
- `vlie-inference-diagnostics` (`checked.rs`): `J23001`, `J23002`,
  `J23003`, `J23005`, `J23006`, `J23007`, `J23008`, and `J23010` (for
  resource variables).
- `vlie-analysis-declarations-java` (`exceptions.rs`): `J23004`
  (`ExceptionOrderCheck`) and `J23010` (`InterruptibleCloseCheck`, for
  type declarations, anonymous classes, and intersections).
- `vlie-syntax-check-java` (`try_catch.rs`): `J23009`
  (`InvalidTryResourceExpression`, `stage = Parser`).

## Scope

Theme `23` covers Java checked-exception flow, `catch` ordering and
reachability, method-reference `throws` compatibility, multi-catch
disjointness, and try-with-resources rules across 10 implemented codes
(`J23001` through `J23010`).

## Boundary

- **Stage split**:
- Syntax analysis (`vlie-parse-queries`, `analysis/java/try_catch.rs`):
  `J23009` (`stage = Parser`).
- Type inference (`vlie-inference-bodies`, `walk/checked.rs`): post-pass
  over each typed body walking the HIR with a stack of active handlers
  and resolved callee `throws` sets—emits `J23001` (`stage = Flow`),
  `J23002`, `J23003` (`stage = Flow`), `J23005` (`stage = Flow`),
  `J23006`, `J23007` (`stage = Flow`), `J23008`, and `J23010` (for
  resource variables). Because `J23001`, `J23003`, `J23005`, and
  `J23007` carry `stage = Flow`, an attribution `Error` in the body
  drops them.
- Semantic analysis (`vlie-analysis-declarations-java`,
  `exceptions.rs`): `J23004` (`ExceptionOrderCheck`) and `J23010`
  (`InterruptibleCloseCheck` on type declarations, anonymous classes,
  and intersection types).
- **Severities and lint categories**:
- `Error`: `J23001`–`J23005`, `J23007`–`J23009`.
- `Warning`: `J23006` (lint `always`, on by default) and `J23010` (lint
  `try`, off by default).
- **Checkedness classification**: Checkedness is classified against
  `java.lang.Throwable`, `RuntimeException`, and `Error` from the JDK
  classpath or source stubs; classpath callee `throws` sets come from
  class files (`REQ-9772`).
- **Conservative unknown handling**: An unknown callee or unresolved
  constructor contributes nothing to escaping sets and marks a `try`
  body's thrown set not fully known so `J23003` and `J23006` do not
  false-positive (REQ-5105).
- **Adjacent themes**: Plain statement reachability (`J20001`, theme
  `20`) excludes `catch` blocks; try-with-resources finality rules
  (`J21009`, `J21010`) belong to theme `21`.

## Behaviour

| Code     | Name                                    | Level     | Stage                              | javac ref                                                              |
| -------- | --------------------------------------- | --------- | ---------------------------------- | ---------------------------------------------------------------------- |
| `J23001` | `UnreportedCheckedException`            | `Error`   | type inference (`stage = Flow`)    | `compiler.err.unreported.exception.need.to.catch.or.throw`             |
| `J23002` | `UnreportedExceptionDefaultConstructor` | `Error`   | type inference                     | `compiler.err.unreported.exception.default.constructor`                |
| `J23003` | `ExceptionNeverThrownInTry`             | `Error`   | type inference (`stage = Flow`)    | `compiler.err.except.never.thrown.in.try`                              |
| `J23004` | `ExceptionAlreadyCaught`                | `Error`   | semantic analysis                  | `compiler.err.except.already.caught`                                   |
| `J23005` | `UnreportedExceptionImplicitClose`      | `Error`   | type inference (`stage = Flow`)    | `compiler.err.unreported.exception.implicit.close`                     |
| `J23006` | `UnreachableCatch`                      | `Warning` | type inference (lint `always`)     | `compiler.warn.unreachable.catch`, `compiler.warn.unreachable.catch.1` |
| `J23007` | `MethodReferenceThrowsIncompatible`     | `Error`   | type inference (`stage = Flow`)    | `compiler.err.incompatible.thrown.types.in.mref`                       |
| `J23008` | `MultiCatchAlternativesRelated`         | `Error`   | type inference                     | `compiler.err.multicatch.types.must.be.disjoint`                       |
| `J23009` | `InvalidTryResourceExpression`          | `Error`   | syntax analysis (`stage = Parser`) | `compiler.err.try.with.resources.expr.needs.var`                       |
| `J23010` | `TryResourceCloseMayBeInterrupted`      | `Warning` | semantic / inference (lint `try`)  | `compiler.warn.try.resource.throws.interrupted.exc`, `…can.throw…`     |

### Class instance creation and initializers

A class instance creation (`new T(...)`)—including an anonymous class
creation (`Expr::NewAnonymous`) and an enum constant with a class body,
whose anonymous constructor throws the checked exceptions declared by
its resolved superclass constructor (JLS 15.9.5.1)—throws the checked
exceptions declared by the constructor selected by overload selection,
falling back to the class's sole constructor or default constructor if
overload selection recorded none and treating the thrown set as unknown
otherwise. Thus `new FileInputStream("x")` outside a handler fires
`J23001` (REQ-5100) and feeds `try` thrown sets for `J23003` and
`J23006`.

Initializers follow JLS 11.2.3:

- A static initializer or static field initializer may throw no checked
  exception.
- An instance initializer or instance field initializer of a named or
  local class may throw a checked exception only if every constructor of
  that class declares or covers it (nothing when the class declares no
  constructor).
- An instance initializer or instance field initializer of an anonymous
  class may throw whatever is permitted at its creation site (the
  creating body's allowed set plus enclosing `catch` clauses, recorded
  in `InferenceResult::anonymous_creation_throws`, JLS 11.2.3,
  15.9.5.1), reporting any escape at the raise site inside the
  initializer.

### J23001 UnreportedCheckedException

A checked exception raised by a `throw` of a checked type, a call
(including override-equivalent abstract methods whose narrowed `throws`
follows JLS 15.12.2.5, REQ-5764), an implicit `super` call, a class
instance creation, an enum constant constructor, or the implicit `close`
of an expression-resource `try (r)` (REQ-5106) fires `J23001` at the
raise site when neither an enclosing handler nor the enclosing
declaration's `throws` covers it (REQ-5100).

A source member's `throws` names resolve in its declaring class scope,
including unqualified nested exception types. A `throws` type variable
of the callee's class is substituted from the receiver's type argument
(enclosing class for unqualified calls, created type for creations),
leaving `? super` wildcards unknown (REQ-5630). A type variable of a
class enclosing the callee's inner class is substituted from that type's
enclosing type, so `step.run()` on a `Task<IOException>.Step` throws
`IOException` (REQ-5889). An unbounded `throws` type variable defaults
to `RuntimeException` (JLS 18.4); one bounded by a lambda body or method
reference propagates the checked type to the call (JLS 18.2.5). Lambda
bodies are checked against their target function type's `throws` clause
(JLS 11.2.3), with `void` lambdas selecting `Runnable` over throwing
`Callable` overloads where applicable (REQ-5812). A `finally` block is
checked against handlers enclosing its `try` statement, never its own
`try`'s `catch` clauses (REQ-5109). Precise rethrow of a `Throwable` or
multi-catch parameter accounts for nested handlers and earlier `catch`
clauses (REQ-5713, JLS 11.2.2). The pass is skipped when
`java.lang.Throwable` cannot be resolved. A `throw`, a call or a
creation whose operand recovery left missing has an Error value and
raises nothing (`REQ-5352`), and every other raise site of a body that
failed to parse is judged as in a complete one.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`,
  `stage = Flow`)
- javac ref: `compiler.err.unreported.exception.need.to.catch.or.throw`
- Message:
  `"Unreported exception '{0}' must be caught or declared. Add it to the method's 'throws' clause, or wrap the call in try/catch."`

### J23002 UnreportedExceptionDefaultConstructor

A class (top-level, member, or local) with no declared constructor has a
synthesized default constructor whose `super` selects a superclass
constructor declaring a checked exception; the checked-exception pass
reports `J23002` at the subclass's `class` keyword (REQ-5693). Silent
when the JDK hierarchy is unavailable.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.unreported.exception.default.constructor`
- Message:
  `"The default constructor of 'B' cannot throw 'IOException' inherited from the superclass constructor. Declare an explicit constructor that handles or declares it."`

### J23003 ExceptionNeverThrownInTry

For each `try` whose body's thrown set is fully known (no unresolved
callee or unresolved `new`), Vlie collects checked exceptions thrown by
the body, subtracting exceptions caught by nested `try` handlers
(REQ-5713). A single-type `catch` of a checked exception unrelated in
either subtype direction to every thrown type fires `J23003` (REQ-5104).
`catch` types broad enough to catch `RuntimeException` (`Exception`,
`Throwable`) are exempt, and multi-catch alternatives are handled by
`J23006` rather than `J23003`.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`,
  `stage = Flow`)
- javac ref: `compiler.err.except.never.thrown.in.try`
- Message:
  `"Exception '{0}' is never thrown in the try body. Remove the catch clause, or throw the exception."`

### J23004 ExceptionAlreadyCaught

Over each `TRY_STMT`, `ExceptionOrderCheck` resolves every `catch`
clause's caught types in order and fires `J23004` when a caught
type—whether a whole single-type clause or an alternative in a
multi-catch (REQ-5103)—is a subtype (`SubtypeChecker`) of a type caught
by an earlier clause (REQ-5103). The resolved class identity includes
classes declared inside bodies. Compares only the caught types, not
checkedness, so it needs no JDK stubs. Single-type clauses report over
`catch (T e)` (keyword through `)`); multi-catch alternatives report at
the covered alternative.

`J23004` stays in `vlie-analysis-declarations-java` (`exceptions.rs`)
rather than `vlie-cfg-queries` or `vlie-inference-bodies`'s
checked-exception walk (`walk/checked.rs`) because it depends only on
`catch`-clause source order and resolved-type subtyping—needing neither
a CFG nor the thrown-type sets tied to inference memoization. In a
multi-catch clause, each alternative is checked independently against
earlier clauses, so a single multi-catch clause may report `J23004` more
than once (once per covered alternative).

- Level: `Error` | Stage: semantic analysis (`vlie-analysis`)
- javac ref: `compiler.err.except.already.caught`
- Message:
  `"Exception 'IOException' is already caught by an earlier clause. Reorder the catches (most specific first), or remove the redundant one."`

### J23005 UnreportedExceptionImplicitClose

Try-with-resources lowering follows JLS 14.20.3.2: an inner `try`
declares resources, runs the body, and closes each resource in its
`finally`, nested inside an outer `try` carrying the statement's `catch`
and `finally` clauses. The body source map records each implicit `close`
with its resource (`resource_closes`). When the resolved `close` of a
declared resource variable (accounting for overriding `close`
declarations with narrower `throws`, REQ-5716) declares a checked
exception not covered by the statement's catches, an enclosing handler,
or the enclosing `throws`, `J23005` fires over that resource's
declaration in place of `J23001` (REQ-5102), once per such resource
(REQ-5102).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`,
  `stage = Flow`)
- javac ref: `compiler.err.unreported.exception.implicit.close`
- Message:
  `"The implicit 'close' on this resource throws an unreported checked exception '{0}'. Catch it, or declare it in 'throws'."`

### J23006 UnreachableCatch

For each `try` with a fully known thrown set (as in `J23003`), each
checked caught type—including multi-catch alternatives—that is neither
`Exception` nor `Throwable` and is not already a subtype of an earlier
`catch` (`J23004`) is narrowed to the thrown types it can actually catch
(each thrown subtype of it, plus the caught type itself when it is a
subtype of a thrown type). When that narrowed set is non-empty and every
type in it is already covered by an earlier `catch`, `J23006` fires at
the `catch` keyword recorded in the body source map (REQ-5107, JLS
11.2.3).

- Level: `Warning` | Lint: `always` (default on) | Stage: type inference
  (`vlie-inference-bodies`)
- javac ref: `compiler.warn.unreachable.catch`,
  `compiler.warn.unreachable.catch.1`
- Message:
  `"This catch clause is unreachable: every exception it could catch here ('{0}') is caught by an earlier clause. Remove it."`

### J23007 MethodReferenceThrowsIncompatible

A method reference whose target method or constructor declares a checked
exception not covered by its functional interface's `throws` clause
fires `J23007` at the reference, naming the uncovered exceptions
(REQ-5397, JLS 15.13.2). Silent when the target function type or
referenced method's `throws` cannot be read.

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`,
  `stage = Flow`)
- javac ref: `compiler.err.incompatible.thrown.types.in.mref`
- Message:
  `"The method this reference names throws '{0}', which the function type's 'throws' doesn't allow. Catch it in a lambda, or target an interface that declares it."`

### J23008 MultiCatchAlternativesRelated

An alternative in a multi-catch that is a subtype or supertype of an
earlier alternative in the same `catch` fires `J23008` at the later
alternative, naming the subclass and superclass (REQ-5398, JLS 14.20).

- Level: `Error` | Stage: type inference (`vlie-inference-bodies`)
- javac ref: `compiler.err.multicatch.types.must.be.disjoint`
- Message:
  `"'{0}' is a subclass of '{1}', so this multi-catch names it twice. Remove the subclass alternative."`

### J23009 InvalidTryResourceExpression

A try-with-resources entry that neither declares a variable nor is a
simple name, `this`, or a field access (of any qualifier, matching
javac's parser)—such as `try (new R)` or `try (open)`—fires `J23009` at
the resource (REQ-5489, JLS 14.20.3). Carries `stage = Parser` because
javac's parser reports it.

- Level: `Error` | Stage: syntax analysis (`vlie-syntax-check-java`,
  `stage = Parser`)
- javac ref: `compiler.err.try.with.resources.expr.needs.var`
- Message:
  `"A try-with-resources resource must declare a variable or name one. Declare it, as in 'try (var r = ...)'."`

### J23010 TryResourceCloseMayBeInterrupted

Fires in javac's `try` lint category (off by default) when an
`AutoCloseable`'s `close` may throw `InterruptedException`, which
try-with-resources would suppress.

For declarations and intersections (`vlie-analysis-declarations-java`,
`InterruptibleCloseCheck`), the effective parameterless instance
`close()` methods are read as members of the actual class, using the
shared inherited method closure and substituted signatures. An
overriding method replaces its inherited contract; unrelated inherited
interface contracts must all permit the interrupt. An unchanged
`AutoCloseable.close` does not warn at declaration sites with javac 27.
The declaration range is its keyword or anonymous body brace; with javac
27 a directly declared method supplies the preferred position at its
name (REQ-5110). Intersection bounds and casts apply the same effective
contracts and concrete bound arguments at the parameter name or cast
`(`, skipping a non-`AutoCloseable` bound declaring `close` (REQ-5728).

For resource variables (`vlie-inference-bodies`, `walk/checked.rs`),
each try-with-resources variable whose resolved implicit `close` throws
`InterruptedException` or a supertype—substituting class type arguments
such as `Generic<InterruptedException>` (REQ-5111)—fires at the resource
variable (REQ-5111).

- Level: `Warning` | Lint: `try` (default off) | Stage: semantic
  analysis (`vlie-analysis`) and type inference
  (`vlie-inference-bodies`)
- javac ref: `compiler.warn.try.resource.throws.interrupted.exc` and
  `compiler.warn.try.resource.can.throw.interrupted.exc`
- Message:
  `"The 'close' of resource type '{0}' may throw 'InterruptedException', which a try-with-resources then suppresses. Declare a 'close' that doesn't throw it."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                  | What the fixture shows                                                                                                                                                                                                                                                          |
| -------- | ---------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J23003` | `unresolved-callee`                                        | near miss: an unresolved call statement leaves the thrown set unknown; Vlie stays silent, while javac reports the catch diagnostic                                                                                                                                              |
| `J23003` | `subtype-rethrow`                                          | near miss: A catch of a checked subtype of a declared exception can rethrow that subtype into an enclosing handler.                                                                                                                                                             |
| `J23001` | `call-to-throwing-method`                                  | a call to a source method whose `throws` lists a checked type, neither caught nor declared                                                                                                                                                                                      |
| `J23001` | `call-to-throwing-jdk-method`                              | a call to a JDK method whose class file lists a checked type, `Reader.close()`, neither caught nor declared                                                                                                                                                                     |
| `J23001` | `throw-of-checked-type`                                    | a `throw` of a checked type, neither caught nor declared                                                                                                                                                                                                                        |
| `J23001` | `throw-of-field-named-as-out-of-scope-pattern`             | a `throw` of a checked field named like an unchecked pattern variable an earlier `if` doesn't introduce, assigned in a loop between (JLS 6.3.2)                                                                                                                                 |
| `J23001` | `catch-of-other-type`                                      | a checked exception escapes a `try` whose catch handles a different checked type                                                                                                                                                                                                |
| `J23001` | `static-initializer`                                       | a static initializer calls a method that throws a checked exception, which no static initializer may throw (JLS 11.2.3)                                                                                                                                                         |
| `J23001` | `instance-initializer-without-constructor`                 | an instance initializer of a class that declares no constructor calls a throwing method                                                                                                                                                                                         |
| `J23001` | `instance-initializer-not-declared-by-every-constructor`   | an instance initializer throws `IOException`, which one of two constructors doesn't declare                                                                                                                                                                                     |
| `J23001` | `instance-initializer-declared-by-every-constructor`       | near miss: an instance initializer throws `InterruptedException`, which every constructor declares or covers                                                                                                                                                                    |
| `J23001` | `static-field-initializer`                                 | a static field's initializer calls a throwing method                                                                                                                                                                                                                            |
| `J23001` | `instance-field-initializer`                               | an instance field's initializer calls a throwing method in a class with no constructor                                                                                                                                                                                          |
| `J23001` | `instance-field-initializer-declared-by-every-constructor` | near miss: an instance field's initializer throws what every constructor declares                                                                                                                                                                                               |
| `J23001` | `anonymous-class-method-in-field-initializer`              | a method of an anonymous class created in a static field's initializer calls a throwing method                                                                                                                                                                                  |
| `J23001` | `anonymous-class-method-in-method`                         | a method of an anonymous class created in a method calls a throwing method                                                                                                                                                                                                      |
| `J23001` | `local-class-method`                                       | a method of a local class calls a throwing method                                                                                                                                                                                                                               |
| `J23001` | `local-class-constructor`                                  | a constructor of a local class calls a throwing method; near miss: a constructor that declares the exception and one that catches it                                                                                                                                            |
| `J23001` | `anonymous-class-instance-initializer`                     | an instance initializer of an anonymous class created in a method that declares nothing calls a throwing method, which javac reports in the initializer                                                                                                                         |
| `J23001` | `anonymous-class-field-initializer`                        | the same call in an instance field's initializer of an anonymous class                                                                                                                                                                                                          |
| `J23001` | `local-class-instance-initializer`                         | an instance initializer of a local class with no constructor calls a throwing method                                                                                                                                                                                            |
| `J23001` | `local-class-field-initializer`                            | the same call in an instance field's initializer of a local class                                                                                                                                                                                                               |
| `J23001` | `anonymous-class-in-an-anonymous-class-method`             | an instance initializer of an anonymous class created in a method of another anonymous class calls a throwing method                                                                                                                                                            |
| `J23001` | `inner-class-initializer-handled-where-created`            | near miss: an anonymous class's initializers throw what a `try` around its creation catches or the creating method declares, and a local class's what its constructor declares                                                                                                  |
| `J23001` | `inner-class-method-declares-the-exception`                | near miss: the anonymous or local class's method declares what it throws                                                                                                                                                                                                        |
| `J23001` | `caught-by-enclosing-try`                                  | near miss: a catch of the thrown type handles the call                                                                                                                                                                                                                          |
| `J23001` | `declared-in-throws`                                       | near miss: the enclosing method declares the thrown type                                                                                                                                                                                                                        |
| `J23001` | `unchecked-throw`                                          | near miss: a `throw` of a `RuntimeException` subclass                                                                                                                                                                                                                           |
| `J23001` | `precise-rethrow`                                          | near miss: rethrowing a `Throwable` or multi-catch parameter throws only what the try block can throw                                                                                                                                                                           |
| `J23001` | `throws-resolved-in-declaring-file`                        | near miss: a callee's `throws` type resolves in its own file's imports to an unchecked type                                                                                                                                                                                     |
| `J23001` | `nested-throws-type`                                       | a non-generic method of a generic class throws an unqualified nested exception type; near miss: a caller declares that type                                                                                                                                                     |
| `J23001` | `throws-variable-defaults-to-runtime-exception`            | near miss: a call leaves a type variable its `throws` clause names unbounded, so it resolves to `RuntimeException` (JLS 18.4)                                                                                                                                                   |
| `J23001` | `diamond-of-a-class-file-thrown-parameter`                 | near miss: `call(new ScopedValue.CallableOp<>() { .. })`, whose class parameter `X` a member of the class file throws, so the diamond infers `RuntimeException` as javac does                                                                                                   |
| `J23001` | `diamond-of-a-source-thrown-parameter`                     | the same diamond of an interface the compilation itself declares, whose `X` takes no `throws` bound (JLS 18.1.3) and resolves to `Exception`; near miss: explicit type arguments                                                                                                |
| `J23001` | `diamond-of-a-source-path-thrown-parameter`                | the same for a class the compilation reads from its source path, which is source and no class file (REQ-5888)                                                                                                                                                                   |
| `J23001` | `inner-class-member-throws-the-outer-variable`             | a member of a source or class-file inner class, with and without type parameters of its own, throws the enclosing class's variable, which the receiver's enclosing type makes checked, inherited members and constructors included; near miss: an unchecked argument (REQ-5889) |
| `J23001` | `throws-variable-from-a-lambda-body`                       | a lambda that throws or calls a method throwing `IOException`, and a method reference to one, bound a `throws E` variable of the callee, so the call throws `IOException` (JLS 18.2.5)                                                                                          |
| `J23001` | `throws-variable-from-a-lambda-body-handled`               | near miss: the same calls with a lambda throwing nothing or only an unchecked exception, and inside a method declaring `IOException`                                                                                                                                            |
| `J23001` | `jdk-throws-variable-from-a-lambda-body`                   | `o.orElseThrow(() -> new IOException())` binds the class file's `throws X` to `IOException` (JLS 18.2.5)                                                                                                                                                                        |
| `J23001` | `jdk-throws-variable-unchecked-or-handled`                 | near miss: `orElseThrow(IllegalStateException::new)`, and `orElseThrow(IOException::new)` in a method declaring `IOException`                                                                                                                                                   |
| `J23001` | `lambda-body-outside-function-type-throws`                 | a `Runnable` lambda that calls or throws an `IOException`, inside a method that declares it, because a lambda body answers to its function type's `throws` (JLS 11.2.3)                                                                                                         |
| `J23001` | `lambda-body-within-function-type-throws`                  | near miss: a `Callable` and an `IOException`-throwing interface's lambda calling a throwing method, and a `Runnable` lambda that catches it                                                                                                                                     |
| `J23001` | `implicit-super-call`                                      | a constructor with no explicit constructor invocation, whose implicit `super()` selects a constructor that throws `Exception`; near miss: the constructor declares it                                                                                                           |
| `J23002` | `superclass-ctor-throws-checked`                           | a class with no constructor extends one whose no-argument constructor throws a checked type                                                                                                                                                                                     |
| `J23002` | `superclass-ctor-throws-unchecked`                         | near miss: the superclass constructor throws only an unchecked type                                                                                                                                                                                                             |
| `J23002` | `superclass-ctor-throws-nothing`                           | near miss: the superclass constructor declares no `throws`                                                                                                                                                                                                                      |
| `J23002` | `local-class-default-constructor`                          | local classes that declare no constructor extend one whose constructor throws `Exception`, at their `class` keywords; near miss: a constructor that declares it, an unchecked type                                                                                              |
| `J23003` | `nothing-thrown`                                           | a catch of a checked type whose try block calls only methods that throw nothing                                                                                                                                                                                                 |
| `J23003` | `unrelated-checked-thrown`                                 | a catch of a checked type unrelated to the checked type the try block throws                                                                                                                                                                                                    |
| `J23003` | `new-with-default-constructor`                             | a catch of a checked type whose try block only creates an object through a default constructor                                                                                                                                                                                  |
| `J23003` | `new-with-non-throwing-constructor`                        | a catch of a checked type whose try block only calls a constructor that throws nothing                                                                                                                                                                                          |
| `J23003` | `jdk-catch-type-never-thrown`                              | a catch of the JDK's `java.io.IOException` around an empty try block                                                                                                                                                                                                            |
| `J23003` | `jdk-constructor-throws-nothing`                           | a catch of a checked type whose try block only calls the one constructor of a JDK class, `new Object()`                                                                                                                                                                         |
| `J23003` | `jdk-method-throws-nothing`                                | a catch of a checked type whose try block calls only a JDK method that throws nothing, `String.length()`                                                                                                                                                                        |
| `J23003` | `catch-of-thrown-type`                                     | near miss: the catch type is what the try block throws                                                                                                                                                                                                                          |
| `J23003` | `catch-of-supertype-of-thrown`                             | near miss: the catch type is a supertype of what the try block throws                                                                                                                                                                                                           |
| `J23003` | `constructor-throws-caught-type`                           | near miss: a constructor in the try block throws the caught type                                                                                                                                                                                                                |
| `J23003` | `jdk-method-throws-caught-type`                            | near miss: a JDK method in the try block throws the caught type, `Reader.close()` and `IOException`                                                                                                                                                                             |
| `J23003` | `type-variable-throws`                                     | near miss: a method in the try block throws a type variable bounded by the caught type                                                                                                                                                                                          |
| `J23003` | `caught-by-nested-try`                                     | a catch of `IOException` around a nested try whose own catch catches it; near miss: a nested catch of a subtype and a nested catch that throws the outer catch's type (REQ-5713)                                                                                                |
| `J23001` | `precise-rethrow-past-nested-catch`                        | near miss: `throw e` of a `Throwable` catch parameter whose try block holds a nested try-with-resources that catches the `IOException` its body throws (REQ-5713)                                                                                                               |
| `J23001` | `precise-rethrow-after-earlier-catch`                      | near miss: `throw t` of a `Throwable` catch parameter whose try block throws only the `IOException` a catch clause to its left catches (JLS 11.2.2)                                                                                                                             |
| `J23001` | `throwing-creation-qualifier`                              | a qualifier of a named or anonymous `outer.new Inner()` that throws `IOException`, uncaught, rethrown from a `catch (Exception e)`, or thrown by a lambda body; near miss: a catch of `IOException` handles it                                                                  |
| `J23003` | `throwing-creation-qualifier`                              | a catch of `SQLException` around an `outer.new Inner()` whose qualifier throws only `IOException`; near miss: the catch of `IOException`                                                                                                                                        |
| `J23003` | `nested-try-thrown-set`                                    | a catch of a checked type nothing throws, around nested try statements whose catches rethrow precisely and whose `finally` throws; near miss: the catches of what they throw                                                                                                    |
| `J23003` | `catch-of-exception`                                       | near miss: a catch of `Exception`, which also catches unchecked exceptions                                                                                                                                                                                                      |
| `J23004` | `subclass-after-superclass`                                | a catch of a type follows a catch of its supertype                                                                                                                                                                                                                              |
| `J23004` | `multi-catch-alternative-already-caught`                   | a multi-catch alternative is a subtype of a type an earlier clause catches                                                                                                                                                                                                      |
| `J23004` | `subclass-before-superclass`                               | near miss: the subtype's catch comes before the supertype's                                                                                                                                                                                                                     |
| `J23004` | `unrelated-types`                                          | near miss: two catches of unrelated types                                                                                                                                                                                                                                       |
| `J23004` | `local-subclass-after-superclass`                          | catching a body-local exception subclass after catching its superclass                                                                                                                                                                                                          |
| `J23005` | `close-throws-checked`                                     | the only resource's `close()` throws a checked type, neither caught nor declared                                                                                                                                                                                                |
| `J23005` | `second-resource-close-throws`                             | the second of two resources has the throwing `close()`                                                                                                                                                                                                                          |
| `J23005` | `close-exception-caught`                                   | near miss: the try's own catch handles the `close()` exception                                                                                                                                                                                                                  |
| `J23005` | `each-resource-at-its-variable`                            | two resources whose `close()` throws `Exception` each report at their own declaration                                                                                                                                                                                           |
| `J23001` | `expression-resource-close-throws`                         | `try (r)` over a variable whose `close()` throws `Exception`, at release 25 and, beside `J27014`, at release 8                                                                                                                                                                  |
| `J23001` | `expression-resource-close-handled`                        | near miss: `try (r)` whose close exception a `catch` handles or the method declares, and one whose `close()` throws nothing                                                                                                                                                     |
| `J23001` | `finally-outside-own-catches`                              | a `finally` throws `Exception`, which only its own statement's `catch` names, with and without resources                                                                                                                                                                        |
| `J23001` | `finally-caught-by-enclosing-try`                          | near miss: an enclosing `try` catches what a nested `finally` throws                                                                                                                                                                                                            |
| `J23005` | `close-exception-declared`                                 | near miss: the enclosing method declares the `close()` exception                                                                                                                                                                                                                |
| `J23005` | `overriding-close`                                         | near miss: resources of interfaces extending `Closeable` and an interface whose default `close()` overrides it and throws nothing, and the same `close()` written (REQ-5716)                                                                                                    |
| `J23006` | `unresolved-callee`                                        | near miss: an unresolved call statement leaves the thrown set unknown; Vlie stays silent, while javac reports the catch diagnostic                                                                                                                                              |
| `J23006` | `every-thrown-subtype-caught-earlier`                      | a catch of `IOException` follows a catch of the only checked type the try block throws, `FileNotFoundException`                                                                                                                                                                 |
| `J23006` | `several-thrown-subtypes-caught-earlier`                   | a multi-catch of both thrown subtypes comes before a catch of `IOException`                                                                                                                                                                                                     |
| `J23006` | `thrown-subtype-still-uncaught`                            | near miss: a thrown subtype still reaches the clause, and later catches of `Exception`, `Throwable` and an unchecked type                                                                                                                                                       |
| `J23006` | `catch-after-subclass-catch`                               | `throw new FileNotFoundException()`, and two branches throwing two subtypes, caught before `IOException`                                                                                                                                                                        |
| `J23001` | `unreported-constructor-exception`                         | `new FileInputStream("x")`, whose selected constructor declares `FileNotFoundException`, outside any handler                                                                                                                                                                    |
| `J23007` | `method-reference-throws-checked`                          | a method reference to a method declaring `IOException` targets a function type declaring nothing                                                                                                                                                                                |
| `J23007` | `function-type-declares-exception`                         | near miss: the function type's `throws` covers what the method declares                                                                                                                                                                                                         |
| `J23008` | `subclass-after-superclass`                                | `IOException \| FileNotFoundException`                                                                                                                                                                                                                                          |
| `J23008` | `superclass-after-subclass`                                | `FileNotFoundException \| IOException`                                                                                                                                                                                                                                          |
| `J23009` | `creation-resource`                                        | `try (new R())`                                                                                                                                                                                                                                                                 |
| `J23009` | `call-resource`                                            | `try (open())`                                                                                                                                                                                                                                                                  |
| `J23009` | `field-access-resource`                                    | near miss: `try (this.f; T.G)`                                                                                                                                                                                                                                                  |
| `J23009` | `field-access-of-any-qualifier`                            | near miss: a field access of a creation, a parenthesized conditional or a call, `try (new R() { }.w.f)`, which javac's parser takes as a selection                                                                                                                              |
| `J23010` | `close-throws-interrupted`                                 | with `-Xlint:try`, a class whose `close()` declares `InterruptedException`                                                                                                                                                                                                      |
| `J23010` | `close-throws-exception`                                   | with `-Xlint:try`, an interface whose `close()` declares `Exception`                                                                                                                                                                                                            |
| `J23010` | `inherited-close-throws-exception`                         | a class that inherits a `close()` declaring `Exception` or `InterruptedException`, and an interface that inherits `AutoCloseable`'s                                                                                                                                             |
| `J23010` | `anonymous-class-close-throws-exception`                   | an anonymous `AutoCloseable` whose `close()` declares `Exception`, at its body's `{`                                                                                                                                                                                            |
| `J23010` | `resource-close-throws-interrupted`                        | resource variables of a type whose own or inherited `close()` declares `InterruptedException`, one declared with `var`                                                                                                                                                          |
| `J23010` | `resource-close-not-interruptible`                         | near miss: resources whose `close()` declares nothing or `IOException`, and one typed `AutoCloseable` itself                                                                                                                                                                    |
| `J23010` | `close-throws-io-exception`                                | near miss: `close()` declaring `IOException` or nothing                                                                                                                                                                                                                         |
| `J23010` | `type-argument-close-throws-interrupted`                   | a `Generic<InterruptedException>` resource whose `close() throws E`                                                                                                                                                                                                             |
| `J23010` | `type-argument-close-throws-other`                         | near miss: `Generic<IOException>` and `Generic<RuntimeException>` resources                                                                                                                                                                                                     |
| `J23010` | `intersection-close-throws-exception`                      | with `-Xlint:try`, a class's and a method's `<T extends Object & AutoCloseable>` and an `(Object & AutoCloseable)` cast (REQ-5728)                                                                                                                                              |
| `J23010` | `intersection-close-not-interruptible`                     | near miss: `Object & Closeable`, `AutoCloseable & Closeable`, a lone `AutoCloseable` bound, `Plain & AutoCloseable` whose `Plain` declares its own `close()`, and `Runner & Closeable`                                                                                          |
| `J23010` | `local-close-throws`                                       | a `try`-with-resources variable typed by a local `AutoCloseable` class whose `close()` throws `InterruptedException`                                                                                                                                                            |
| `J23010` | `anonymous-local-base`                                     | a `try`-with-resources variable initialized to an anonymous subclass of a local interruptible `AutoCloseable`                                                                                                                                                                   |
| `J23010` | `effective-inherited-close`                                | a resource inheriting multiple `close()` declarations whose effective intersection `throws` contract still includes `InterruptedException`                                                                                                                                      |
| `J23010` | `substituted-inherited-close`                              | a generic resource whose substituted type argument instantiates `close() throws E` to `InterruptedException`                                                                                                                                                                    |
| `J23010` | `substituted-intersection-close`                           | a resource typed by a type variable with intersection bounds whose substituted `close()` contract throws `InterruptedException`                                                                                                                                                 |
| `J23001` | `throws-of-a-receiver-type-argument`                       | `close() throws E` called on a `Generic<IOException>`, on a subclass of it, and unqualified in that subclass                                                                                                                                                                    |
| `J23001` | `enum-constant-constructor`                                | enum constants, without arguments, after an annotation and with a class body, whose constructor throws a checked exception, which no enum constant may throw (JLS 8.9.3, 11.2.3)                                                                                                |
| `J23001` | `anonymous-superclass-constructor`                         | anonymous class creations, in a field initializer and in a method, whose superclass constructor throws a checked exception their anonymous constructor throws too (JLS 15.9.5.1)                                                                                                |
| `J23001` | `anonymous-superclass-constructor-handled`                 | near miss: the same creations in a method that declares the exception, in a `try` that catches it, and in a field initializer of a class whose every constructor declares it                                                                                                    |
| `J23001` | `receiver-type-argument-unchecked-or-caught`               | near miss: the call on a `Generic<RuntimeException>`, and on a `Generic<IOException>` inside a `catch (IOException e)`                                                                                                                                                          |
| `J23001` | `override-equivalent-abstract-methods-narrow-throws`       | `test()` on `A & Io`, on `Io & Fnf` and on `A`, throwing `IOException`, `FileNotFoundException` and `Exception` (JLS 15.12.2.5, REQ-5764)                                                                                                                                       |
| `J23001` | `override-equivalent-abstract-methods-near-miss`           | near miss: `test()` on `<T extends A & B>` and on an interface extending both, `A`'s throwing `Exception` and `B`'s nothing (REQ-5764)                                                                                                                                          |
| `J23001` | `void-lambda-selects-runnable`                             | near miss: `withLock(() -> match.set(..))` beside `withLock(Runnable)` and a `withLock(Callable<V>)` that throws `Exception`, the `void` body selecting `Runnable` (REQ-5812)                                                                                                   |
| `J23001` | `lombok-sneaky-throws-exempts-the-body`                    | near miss: a `@SneakyThrows` method and constructor throw an `IOException` they don't declare, and a caller needs no handler (REQ-1472)                                                                                                                                         |
| `J23001` | `lombok-sneaky-throws-names-another-type`                  | `@SneakyThrows(InterruptedException.class)` leaves an `IOException` the body throws unreported (REQ-1472)                                                                                                                                                                       |
| `J23001` | `lombok-sneaky-throws-array-in-anonymous-class`            | near miss: an anonymous class's `@SneakyThrows({InterruptedException.class, IOException.class})` method throws both undeclared (REQ-1472)                                                                                                                                       |
| `J23001` | `lombok-sneaky-throws-array-names-another-type`            | a local class's `@SneakyThrows({InterruptedException.class})` leaves an `IOException` the body throws unreported (REQ-1472)                                                                                                                                                     |
| `J23001` | `lombok-sneaky-throws-fully-qualified-in-anonymous-class`  | near miss: an anonymous class's method annotated `@lombok.SneakyThrows`, with no import, throws an `IOException` undeclared (`REQ-1472`)                                                                                                                                        |
| `J23001` | `sneaky-throws-without-plugin-in-anonymous-class`          | an anonymous class's `@SneakyThrows` method throws an `IOException` undeclared while no plugin registers the annotation, so nothing exempts the body                                                                                                                            |

## Failure paths

| Code     | Recovery                                                                                       |
| -------- | ---------------------------------------------------------------------------------------------- |
| `J23001` | no effect on result types; `quickfix` code action adds to `throws` or surrounds with try/catch |
| `J23002` | flag at the subclass declaration and continue                                                  |
| `J23003` | keep the catch clause and continue                                                             |
| `J23004` | keep both clauses in the CFG and flag the shadowed one                                         |
| `J23005` | flag the resource and continue analyzing the try block                                         |
| `J23006` | keep the catch clause and continue                                                             |
| `J23007` | keep the method reference typed and continue                                                   |
| `J23008` | keep all multi-catch alternatives and continue                                                 |
| `J23009` | keep the malformed resource entry and continue parsing the try statement                       |
| `J23010` | report the warning and keep the declaration or resource                                        |
