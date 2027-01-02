---
id: SPC-1829
artifact: spec
status: live
revised: 2026-12-19
states:
  [
    REQ-5290,
    REQ-5291,
    REQ-5486,
    REQ-5487,
    REQ-5488,
    REQ-6756,
    REQ-6809,
    REQ-6845,
    REQ-5797,
  ]
---

# Java unused and redundant code warning diagnostics (theme 29)

## Status

- **Implemented codes:** 6 (`J29001`–`J29006`) — all `Warning` level and
  off by default (`empty`, `cast`, `-XDfind=diamond`, `-XDfind=local`,
  `-XDfind=lambda`, and `-XDfind=method`).
- **Reserved codes:** 0.
- **Emitting crates:**
- `vlie-parse-queries` (`EmptyIfBody` in
  `crates/syntax/vlie-syntax-check-java/src/lint.rs` for `J29001`).
- `vlie-inference-bodies` (`check_lints` post-pass in
  `crates/infer/vlie-inference-diagnostics/src/lint.rs` for `J29002`,
  `J29003`, `J29004`, and `J29006`).
- `vlie-analysis` (`PotentialLambdaCheck` in
  `crates/analysis/vlie-analysis-types-java/src/redundant.rs` for
  `J29005`).

## Scope

Theme `29` holds the Java diagnostics (`J29001`–`J29006`) that mirror
javac 25's warnings about unused or redundant code, such as empty `if`
bodies, redundant casts, and `-XDfind` simplification opportunities.
Advisory checks for unused or redundant code that javac does not report
belong to themes `50`–`52` (unused code, redundant declarations, and
redundant syntax and qualifiers). The whole-catalog contract is defined
in `SPC-1000`.

## Boundary

- **Suppression:** A warning in this theme is silenced by its code or by
  its javac lint category in `@SuppressWarnings` (`SPC-0240`).
- **Default state and `-Xlint` activation:** `J29001` (`empty`) and
  `J29002` (`cast`) are off by default and enabled when the
  compilation's `-Xlint` options enable their category or when
  configuration names the code (`SPC-1000`).
- **Hidden `-XDfind` options:** `J29003`–`J29006` mirror javac's four
  analyzer findings reported only under `-XDfind`, each carrying its
  `-XDfind=<mode>` category and off by default (`SPC-1000`). A
  compilation passing `-XDfind=mode(,mode)*` in its compiler arguments
  enables the corresponding codes (`all` enables every mode; `-mode`
  removes one, matching javac's
  `Analyzer.AnalyzerMode.getAnalyzerModes`), unless configuration turns
  a code off (REQ-6809).
- **Conservative `-XDfind` reporting:** For `J29003`–`J29006`, Vlie
  reports only the shapes where it can prove that rewriting to the
  shorter form preserves types.

## Behaviour

### Kind

Compiler rule. Every diagnostic in this theme mirrors a javac 25 warning
and takes javac 25's default state and lint category (SPC-1000).

### Summary

| Code     | Name                           | Level   | Tag         | Lint category     | Stage              | javac counterpart           |
| -------- | ------------------------------ | ------- | ----------- | ----------------- | ------------------ | --------------------------- |
| `J29001` | `EmptyIfBody`                  | Warning | —           | `empty`           | CST validator      | `empty.if`                  |
| `J29002` | `RedundantCast`                | Warning | Unnecessary | `cast`            | Type inference     | `redundant.cast`            |
| `J29003` | `RedundantDiamondArguments`    | Warning | Unnecessary | `-XDfind=diamond` | Type inference     | `diamond.redundant.args`    |
| `J29004` | `RedundantLocalType`           | Warning | Unnecessary | `-XDfind=local`   | Type inference     | `local.redundant.type`      |
| `J29005` | `AnonymousClassCouldBeLambda`  | Warning | —           | `-XDfind=lambda`  | Semantic validator | `potential.lambda.found`    |
| `J29006` | `RedundantMethodTypeArguments` | Warning | Unnecessary | `-XDfind=method`  | Type inference     | `method.redundant.typeargs` |

### J29001 EmptyIfBody

An `IF_STMT` whose `then` statement is an `EMPTY_STMT` and that has no
`else` branch fires at the semicolon (REQ-5290, JLS 14.9). An `if` with
an `else` branch or a block `{}` never fires, matching javac. The CST
validator check `EmptyIfBody` runs only when the code is enabled. Level:
Warning. Stage: CST validator (`vlie-parse-queries`). Lint: `empty` (off
by default). javac ref: `compiler.warn.empty.if`. Message:
`"This 'if' controls only an empty statement, so the condition does nothing. Remove the ';' or the 'if'."`

### J29002 RedundantCast

A cast directly on a signature-polymorphic invocation never fires, even
when the method has a fixed result type (`REQ-5291`).

A cast whose operand's inferred type equals the cast's target type (with
a literal counting as its own primitive type) fires at the cast, tagged
`Unnecessary` (REQ-5291, JLS 15.16). The operand's type is its captured
type (REQ-6845), matching javac's `Check.checkRedundantCast`, so casting
a wildcard-typed value or a member read through a wildcard receiver
never fires. An unchecked invocation whose result type is erased
converts when cast back to a type variable, so it never fires
(REQ-5797). Type comparison ignores nullness annotations (which Java's
type system does not model, so a type argument annotated `@Nullable`
matches `Types.isSameType`), while a cast whose own target type carries
a type annotation — such as `(Iterable<@NonNull E>)` — never fires,
matching `Check.checkRedundantCast`'s `ignoreAnnotatedCasts` (REQ-5291).
Widening casts, narrowing casts, and casts on lambdas or method
references (which supply a target type) never fire. Level: Warning. Tag:
`Unnecessary`. Stage: type inference post-pass
(`vlie-inference-bodies`). Lint: `cast` (off by default). javac ref:
`compiler.warn.redundant.cast`. Message:
`"This cast to '{0}' is redundant: the expression already has that type. Remove it."`

### J29003 RedundantDiamondArguments

A class instance creation without a class body whose explicit type
arguments (none a wildcard) produce the exact assignment target type
fires at the creation (REQ-5486, JLS 15.9.1). Level: Warning. Tag:
`Unnecessary`. Stage: type inference post-pass
(`vlie-inference-bodies`). Lint: `-XDfind=diamond` (off by default).
javac ref: `compiler.warn.diamond.redundant.args`. Message:
`"These type arguments are the ones a diamond '<>' infers from the target. Write '<>' instead."`

### J29004 RedundantLocalType

A single-variable local declaration whose declared type equals its
initializer's type — where the initializer is a non-`null` literal,
name, field access, binary operation, cast, or class instance creation
with explicit type arguments — fires at the variable's name (REQ-5487,
JLS 14.4.1). Level: Warning. Tag: `Unnecessary`. Stage: type inference
post-pass (`vlie-inference-bodies`). Lint: `-XDfind=local` (off by
default). javac ref: `compiler.warn.local.redundant.type`. Message:
`"This variable's type is its initializer's own. Declare it with 'var' instead."`

### J29005 AnonymousClassCouldBeLambda

An anonymous class without explicit creation type arguments, constructor
arguments, or enclosing-instance qualifiers, implementing a functional
interface whose selected functional descriptor (`FunctionalShape`) is
non-generic, and whose body declares a single non-generic concrete
method matching that descriptor and nothing else without referencing the
anonymous instance through `this`, `super`, or direct-superinterface
`I.super`, or making an unqualified method call or field reference
(including from nested lexical scopes) whose target class is the
anonymous class (including inherited interface defaults, inherited
interface constants, and `public` or `protected` `Object` members;
excluding enclosing-class `Outer.this`/`Outer.super`, nested-class
`Sub.super`/`I.super`, shadowed local variables, and nested-class
`private` methods), fires at the class body (REQ-5488, JLS 9.9, 15.27).
A local interface uses its HIR identity and the shared
functional-interface shape and override closure. Level: Warning. Stage:
semantic validator (`vlie-analysis-types-java`). Lint: `-XDfind=lambda`
(off by default). javac ref: `compiler.warn.potential.lambda.found`.
Message:
`"This anonymous class only implements the one method of functional interface '{0}'. Write a lambda instead."`

### J29006 RedundantMethodTypeArguments

A fixed-arity invocation of a generic method whose explicit type
arguments are inferred identically from non-poly arguments matching each
type parameter's parameter types fires at the invocation (REQ-6756, JLS
18.5.1). Level: Warning. Tag: `Unnecessary`. Stage: type inference
post-pass (`vlie-inference-bodies`). Lint: `-XDfind=method` (off by
default). javac ref: `compiler.warn.method.redundant.typeargs`. Message:
`"These type arguments are the ones inference infers from the call's arguments. Remove them."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                              | What the fixture shows                                                                                                                                                                                                                                 |
| -------- | -------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `J29001` | `if-controls-an-empty-statement`       | with `-Xlint:empty`, `if (x > 1) ;`                                                                                                                                                                                                                    |
| `J29001` | `empty-branch-with-else-or-block`      | near miss: `if (x > 0); else x++;` and `if (x > 0) {}`                                                                                                                                                                                                 |
| `J29001` | `off-by-default`                       | near miss: `if (x > 1) ;` with no lint category on                                                                                                                                                                                                     |
| `J29001` | `after-failed-parse`                   | `if (x > 1) ;` with `-Xlint:empty` in a file whose parse failed, which javac reports past the parse error                                                                                                                                              |
| `J29002` | `cast-to-its-own-type`                 | with `-Xlint:cast`, `(String) text` on a `String` and `(int) 3`                                                                                                                                                                                        |
| `J29002` | `cast-changes-the-type`                | near miss: casts up to `Object` and `CharSequence`, `(long) 3`, a downcast and a cast of a lambda                                                                                                                                                      |
| `J29002` | `captured-operand`                     | near miss: casts of a wildcard-typed variable, field and invocation, and of members read through a wildcard receiver, to their own types; an array element, which javac doesn't capture, still fires                                                   |
| `J29002` | `erased-unchecked-invocation`          | near miss: `(T) Enum.valueOf(enumType, s)` with `T extends Enum` raw: the invocation is unchecked, so its type is the erased `Enum` and the cast converts it (REQ-5797)                                                                                |
| `J29002` | `nullness-annotated-type-argument`     | with `-Xlint:cast`, `(Supplier<Object>)` on `Suppliers.<@Nullable Object>ofInstance(null)`; near miss: a cast to `Supplier<? extends Object>`, and casts to `Supplier<@Nullable Object>` and `@Nullable Supplier<Object>`, whose own type is annotated |
| `J29003` | `arguments-of-the-target`              | with `-XDfind=diamond`, `new Lists<String>` for a `Lists<String>` field and `new ArrayList<Integer>` for an `ArrayList<Integer>` local                                                                                                                 |
| `J29003` | `needed-arguments`                     | near miss: the creation for a wildcard and an `Object` target, and a diamond                                                                                                                                                                           |
| `J29003` | `off-by-default`                       | near miss: the creation with no option on                                                                                                                                                                                                              |
| `J29004` | `initializer-of-the-declared-type`     | with `-XDfind=local`, `String name = "";` and `int next = count + 1;`                                                                                                                                                                                  |
| `J29004` | `types-var-would-change`               | near miss: a widened, a `long` from an `int` literal, a `var`, a `null` and a lambda initializer                                                                                                                                                       |
| `J29005` | `one-method-body`                      | with `-XDfind=lambda`, an anonymous `Task` implementing `run` alone                                                                                                                                                                                    |
| `J29005` | `more-than-a-method`                   | near miss: a body with a field, and an anonymous class of an abstract class                                                                                                                                                                            |
| `J29005` | `generic-sam-and-self-calls`           | near miss: an erased override of a generic SAM method, an unqualified recursive call, and an unqualified inherited default method call                                                                                                                 |
| `J29005` | `qualified-super-and-shadowing`        | with `-XDfind=lambda`, `Outer.super.m()`, `Outer.this.m()`, nested `SubAction` `Action.super.helper()`, local variable shadowing an interface constant, and nested `private` method shadowing a default; near miss: direct `Action.super.helper()`     |
| `J29006` | `arguments-infer-alike`                | with `-XDfind=method`, `this.<String>same("")`                                                                                                                                                                                                         |
| `J29006` | `needed-arguments`                     | near miss: explicit arguments that a member selected on the result needs, and a call with no type arguments                                                                                                                                            |
| `J29003` | `compiler-argument`                    | the compilation passes `-XDfind=diamond` as a compiler argument, with no configuration (REQ-6809)                                                                                                                                                      |
| `J29004` | `compiler-argument`                    | `-XDfind=all,-diamond` in the compiler arguments, which turns every mode on but `diamond`                                                                                                                                                              |
| `J29005` | `compiler-argument`                    | `-XDfind=all,-diamond` in the compiler arguments                                                                                                                                                                                                       |
| `J29005` | `local-functional-interface`           | an anonymous class implementing a body-local functional interface that can be replaced with a lambda                                                                                                                                                   |
| `J29005` | `inherited-local-functional-interface` | an anonymous class implementing a body-local subinterface that inherits its single abstract method                                                                                                                                                     |
| `J29006` | `compiler-argument`                    | `-XDfind=all,-diamond` in the compiler arguments                                                                                                                                                                                                       |

## Failure paths

| Code     | Recovery                      |
| -------- | ----------------------------- |
| `J29001` | report and keep the statement |
| `J29002` | report and keep the cast      |
| `J29003` | report and keep the arguments |
| `J29004` | report and keep the type      |
| `J29005` | report and keep the class     |
| `J29006` | report and keep the arguments |
