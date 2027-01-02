---
artifact: requirements
topic: java-diagnostics-exceptions
revised: 2027-01-02
---

# Java Diagnostics Exceptions requirements

## REQ-5100

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_nested_throws_type.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

When a checked exception raised by a `throw` or by a call to a resolved
source callee's declared `throws` set or by a class instance creation
whose constructor overload selection picked, outside any lambda body, is
neither covered by an enclosing handler nor listed in the enclosing
method's `throws`, the inference MUST report J23001
UnreportedCheckedException at the raise site.

## REQ-5102

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedExceptionImplicitClose.java,
  tests/diagnostics/java/23-exceptions/UnreportedExceptionImplicitClose_002.java]

When a try-with-resources resource's `close()` declares a checked
exception that is not covered by the `try` statement's own `catch`
clauses, an enclosing handler, or the enclosing method's or
constructor's `throws` clause, the type inference analysis MUST report
J23005 UnreportedExceptionImplicitClose at that resource (over the
resource's variable declaration when it declares a variable), once for
each such resource, matching javac 25's
`Flow.FlowAnalyzer.errorUncaught`
(`unreported.exception.implicit.close`).

## REQ-5103

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/exceptions.rs,
  tests/diagnostics/java/23-exceptions/ExceptionAlreadyCaught_local_classes.java,
  tests/diagnostics/java/23-exceptions/ExceptionAlreadyCaught.java]

When a single-type `catch` clause's resolved type, or a multi-catch
alternative's resolved type, is a subtype of a type caught by an earlier
`catch` clause of the same `try` statement, the semantic analysis MUST
report J23004 ExceptionAlreadyCaught at that clause or alternative,
matching javac's "has already been caught" diagnostic.

## REQ-5104

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/23-exceptions/ExceptionNeverThrownInTry.java,
  tests/diagnostics/java/23-exceptions/ExceptionNeverThrownInTryBroadCatch_negative.java,
  tests/diagnostics/java/23-exceptions/ExceptionNeverThrownInTryJdkThrows_negative.java,
  tests/diagnostics/java/23-exceptions/SubtypeRethrow.java]

When a single-type `catch` of a checked type narrower than `Exception`
is unrelated to every checked type a fully known try body can throw, the
inference MUST report J23003 ExceptionNeverThrownInTry.

## REQ-5105

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/23-exceptions/ExceptionNeverThrownInTry_unresolved_callee_negative.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

The checked-exception analysis MUST treat an unresolved or unknown
callee as able to throw any caught type and as adding nothing to the
escaping exception set, so an unresolved callee never causes J23001
UnreportedCheckedException or J23003 ExceptionNeverThrownInTry for the
try statement's catch clauses.

## REQ-5106

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

When a try-with-resources resource names an existing variable,
`try (r)`, and the `close()` of its type throws a checked exception that
neither the statement's catches, an enclosing handler nor the method's
`throws` handles, the analysis MUST report J23001
UnreportedCheckedException at the resource's expression, because javac
25's `Flow.FlowAnalyzer.visitTry` marks each type the resource's
`close()` throws as thrown at the resource, and `errorUncaught` reports
one at an expression resource as
`unreported.exception.need.to.catch.or.throw`.

## REQ-5107

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- elaborates: [REQ-9720]

When every exception type a `try` block can throw is known, a catch
clause names a checked exception type other than `Exception` or
`Throwable` that the block can throw, and every type the block can throw
that the clause would catch is a subtype of a type an earlier clause of
the same `try` names, type inference MUST report the warning J23006
UnreachableCatch at the clause's `catch` keyword, always on, naming
those thrown types, because javac 25 reports
`compiler.warn.unreachable.catch` or `compiler.warn.unreachable.catch.1`
there (JLS 11.2.3, 14.21).

## REQ-5109

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

When a `finally` block throws a checked exception that only a `catch` of
its own `try` statement names, the analysis MUST report J23001
UnreportedCheckedException at the throwing expression, because javac
25's `Flow.FlowAnalyzer.visitTry` scans the `finally` after it restores
the handlers around the statement, so the statement's own catches don't
handle what its `finally` throws.

## REQ-5110

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/exceptions.rs,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted_effective_contract.java,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted_local_receiver.java,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted_enum.java]

When javac's `try` lint category is on, a Java class, interface, enum,
record or anonymous class that is a subtype of `AutoCloseable` other
than `AutoCloseable` itself and whose effective parameterless instance
`close()` as a member of that type permits `InterruptedException` or a
supertype MUST report J23010 TryResourceCloseMayBeInterrupted.
Substitute class arguments and respect overriding and the intersection
of unrelated inherited contracts. The warning marks the declaration
keyword or anonymous body; javac 27 reports a directly declared method
at its name and omits the declaration-site warning for
`AutoCloseable.close` itself, including an unchanged inherited method.
It is off by default.

## REQ-5111

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted.java,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted_inherited_close.java,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted_intersection.java]

When javac's `try` lint category is on and a try-with-resources resource
declares a variable whose type, other than `AutoCloseable` itself, has a
`close()` whose thrown types—evaluated as a member of the resource's
instantiated type with type arguments substituted (for example,
`Generic<InterruptedException>` for `close() throws E`)—include
`InterruptedException` or a supertype of it, the analysis MUST report
the warning J23010 TryResourceCloseMayBeInterrupted over the resource at
its variable, off by default, matching javac 25's `Attr.visitTry` and
`Attr.checkAutoCloseable` (`Types.memberType`).

## REQ-5397

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural

When a method reference names a method or constructor whose `throws`
clause declares a checked exception that no type in its function type's
`throws` clause covers, type inference MUST report J23007
MethodReferenceThrowsIncompatible at the method reference, naming the
uncovered exceptions, because javac 25 reports
`compiler.err.incompatible.thrown.types.in.mref` there (Java Language
Specification 15.13.2).

## REQ-5398

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural

When an alternative of a multi-catch clause is a subclass or a
superclass of an earlier alternative of the same clause, type inference
MUST report J23008 MultiCatchAlternativesRelated at the later
alternative, naming the subclass and the superclass, because javac 25
reports `compiler.err.multicatch.types.must.be.disjoint` there (Java
Language Specification 14.20).

## REQ-5489

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs]

When a try-with-resources resource neither declares a variable nor is a
name, `this`, or a field access of any qualifier, the syntax analysis
MUST report J23009 InvalidTryResourceExpression at the resource as a
parser error that fails the parse, because javac 25's parser reports
`compiler.err.try.with.resources.expr.needs.var` there (Java Language
Specification 14.20.3).

## REQ-5630

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

When a Java invocation's callee declares in its `throws` a type variable
of its class, the checked-exception analysis MUST read that type as the
argument the invocation's receiver gives the variable, the enclosing
class's for an unqualified call and the created type's for a class
instance creation, so `g.close()` on a `Generic<IOException>` whose
`close() throws E` reports J23001 UnreportedCheckedException when
nothing catches or declares `IOException`, because javac 25's
`Attr.checkMethod` takes the thrown types of the member as
`Types.memberType` gives it for the receiver's type, and `Flow` reports
what escapes.

## REQ-5693

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/DefaultCtorThrows_ok.java,
  tests/diagnostics/java/23-exceptions/UnreportedExceptionDefaultConstructor.java]

When the implicit `super()` call of a Java class's default constructor —
generated for a non-enum, non-record, non-interface class that declares
no constructor (JLS 8.8.9) — selects a superclass constructor whose
`throws` clause holds a checked exception, type inference MUST report
J23002 UnreportedExceptionDefaultConstructor with the class and the
exception at the class's `class` keyword, because javac 25's
`Flow.FlowAnalyzer` reports
`compiler.err.unreported.exception.default.constructor` for an exception
that escapes a generated constructor at the position `TypeEnter` gives
it, the class's.

## REQ-5713

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

When type inference computes what a Java try block can throw, for J23003
ExceptionNeverThrownInTry and for the types a rethrown catch parameter
throws under J23001 UnreportedCheckedException, a nested try statement
in that block MUST contribute what its own block throws that none of its
catch parameters' types covers, and what its catches and finally throw,
because JLS 11.2.2 says so and javac 25's `Flow.FlowAnalyzer.visitTry`
records a nested try's thrown types after its own catches remove theirs,
so javac accepts `throw e` of a `Throwable` past a nested
`catch (IOException)` and rejects an outer catch of only what a nested
one catches.

## REQ-5716

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

When type inference looks up a Java method through a receiver's
supertypes, and one supertype that declares the method extends another
that declares it too, it MUST select the subtype's method, so the
checked exceptions of a call or of a resource's implicit `close()`,
J23001 UnreportedCheckedException and J23005
UnreportedExceptionImplicitClose, are the overriding method's, because
JLS 8.4.8 and 9.4.1 inherit no method another inherited method
overrides, and javac 25's `Resolve.findMethod` reaches the overrider
first.

## REQ-5728

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-declarations-java-tests/tests/it/exceptions.rs,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted.java,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted_effective_contract.java,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted_inherited_close.java,
  tests/diagnostics/java/23-exceptions/TryResourceCloseMayBeInterrupted_intersection.java]

When an intersection of type parameter bounds or a cast has an
`AutoCloseable` bound and its effective parameterless `close()`
contracts permit `InterruptedException`, after substitution of concrete
bound arguments, semantic analysis MUST report J23010 at the parameter
name or cast's `(`. A non-`AutoCloseable` bound declaring `close()`
leaves the intersection unreported. The declaration-site javac 27
exemption for an unchanged inherited `AutoCloseable.close` also applies
here.

## REQ-5764

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

J23001 MUST read a call whose maximally specific methods are abstract
with override-equivalent signatures as throwing only each type one of
them throws that every one's `throws` clause allows, so spoon's
`elt.test()` for `<T extends A & B>`, with `A`'s
`test() throws Exception` and `B`'s `test()`, reports nothing while
`A & Io` with `Io`'s `test() throws IOException` reports `IOException`,
because JLS 15.12.2.5 gives the chosen method the throws clause every
maximally specific method allows, as javac 25 does.

## REQ-5812

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/23-exceptions/UnreportedCheckedException.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_002.java,
  tests/diagnostics/java/23-exceptions/UnreportedCheckedException_003.java]

Java overload resolution MUST take an explicitly typed lambda whose
expression body has type `void` as incompatible with every function type
with a value result, so jenkins's `Queue.withLock(() -> match.set(..))`
selects `withLock(Runnable)` and reports no J23001 for the `Exception`
that `withLock(Callable<V>)` throws, because JLS 15.12.2.2 checks an
explicitly typed lambda's compatibility during applicability, and JLS
15.27.3 makes a value result need a body compatible with it.
