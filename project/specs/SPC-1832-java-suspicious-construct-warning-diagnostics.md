---
id: SPC-1832
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-5711,
    REQ-5714,
    REQ-5300,
    REQ-5301,
    REQ-5302,
    REQ-5306,
    REQ-5691,
    REQ-5305,
    REQ-5307,
    REQ-5308,
    REQ-5625,
  ]
---

# Java suspicious construct warning diagnostics (theme 32)

## Status

- **Implemented codes:** 6 (`J32001`–`J32006`) — all `Warning` level
  (`J32001` and `J32006` in `identity`, on by default; `J32002` in
  `divzero`, `J32003` and `J32004` in `try`, and `J32005` in
  `dangling-doc-comments`, off by default).
- **Reserved codes:** 0.
- **Emitting crates:**
- `vlie-syntax-check-java` (`DanglingDocComment` in
  `crates/syntax/vlie-syntax-check-java/src/dangling.rs` for `J32005`).
- `vlie-inference-bodies`
  (`crates/infer/vlie-inference-bodies/src/lib.rs` for `J32001`;
  `crates/infer/vlie-inference-diagnostics/src/identity.rs` for
  `J32006`).
- `vlie-cfg-queries`
  (`crates/analysis/vlie-cfg-queries/src/try_resources.rs` for `J32003`
  and `J32004`).
- `vlie-analysis`
  (`crates/analysis/vlie-analysis-hir-java/src/divzero.rs` for `J32002`;
  `RequiresIdentityTypeCheck` in
  `crates/analysis/vlie-analysis-types-java/src/identity.rs` for
  `J32006`).

## Scope

Theme `32` holds the Java diagnostics (`J32001`–`J32006`) that mirror
javac 25's warnings about constructs that compile but are likely wrong,
such as synchronizing on or requiring identity from a value-based class,
integer division by constant zero, redundant or unused
try-with-resources, and dangling documentation comments. Advisory
bug-pattern checks that javac does not report belong to themes
`40`–`49`. The whole-catalog contract is defined in `SPC-1000`.

## Boundary

- **Suppression:** A warning in this theme is silenced by its code or by
  its javac lint category in `@SuppressWarnings` (`SPC-0240`). Warnings
  in the `identity` category (`J32001`, `J32006`) also accept
  `synchronization`, javac's alias for `identity`, both in
  `@SuppressWarnings` (`vlie-diagnostics`, `SPC-0240`) and in `-Xlint:`
  compiler options (`LINT_ALIASES` in
  `crates/base/vlie-compiler-options/src/javac_options.rs`).
- **Value-based and identity annotations:** Class files mark value-based
  classes with `@jdk.internal.ValueBased` (written in `ct.sym` as
  invisible `jdk/internal/ValueBased+Annotation`, stored on class stubs
  as `value_based`), and mark type parameters or method parameters
  requiring identity with `@jdk.internal.RequiresIdentity` (`ct.sym`'s
  `RequiresIdentity+Annotation`, stored as `requires_identity`). Source
  declarations express both through the same annotations once
  `jdk.internal` is exported; because `ct.sym` omits both annotation
  types, an unresolved annotation name written `jdk.internal.X` or
  imported from `jdk.internal` counts. `vlie_inference_bodies::identity`
  answers both queries across source and bytecode declarations.

## Behaviour

### Kind

Compiler rule. Every diagnostic in this theme mirrors a javac 25 warning
and takes javac 25's default state and lint category (`SPC-1000`).

### Summary

| Code     | Name                              | Level   | Lint category           | Default | Stage                              | javac counterpart                                         |
| -------- | --------------------------------- | ------- | ----------------------- | ------- | ---------------------------------- | --------------------------------------------------------- |
| `J32001` | `SynchronizedOnValueBasedClass`   | Warning | `identity`              | on      | Type inference                     | `attempt.to.synchronize.on.instance.of.value.based.class` |
| `J32002` | `DivisionByConstantZero`          | Warning | `divzero`               | off     | Type inference                     | `div.zero`                                                |
| `J32003` | `ExplicitCloseOfTryResource`      | Warning | `try`                   | off     | Flow analysis                      | `try.explicit.close.call`                                 |
| `J32004` | `UnusedTryResource`               | Warning | `try`                   | off     | Flow analysis                      | `try.resource.not.referenced`                             |
| `J32005` | `DanglingDocComment`              | Warning | `dangling-doc-comments` | off     | CST validator                      | `dangling.doc.comment`                                    |
| `J32006` | `ValueBasedWhereIdentityExpected` | Warning | `identity`              | on      | Semantic validator, Type inference | `attempt.to.use.value.based.where.identity.expected`      |

### J32001 SynchronizedOnValueBasedClass

A `synchronized` statement whose lock expression's inferred type is a
value-based class (such as `Integer`, `LocalDate`, `Optional`, or a
source class annotated `@jdk.internal.ValueBased`) fires at the
`synchronized` keyword recorded by lowering in the body source map
(REQ-5300, REQ-5300, JLS 14.19). Type variables and supertypes such as
`Number` are not reported. Level: Warning. Stage: type inference
(`vlie-inference-bodies`). Lint: `identity` (on by default). javac ref:
`compiler.warn.attempt.to.synchronize.on.instance.of.value.based.class`.
Message:
`"This synchronizes on an instance of value-based class '{0}', which has no identity to lock. Synchronize on a dedicated lock object."`

### J32002 DivisionByConstantZero

A `/` or `%` expression whose result type is integral, or a `/=` or `%=`
compound assignment whose target type is integral (primitive or boxed
integral), with a divisor that the constant evaluator evaluates to zero
fires at the divisor (REQ-5301, JLS 15.17.2, 15.17.3). Floating-point
divisions and non-constant divisors are not reported. The post-pass
records a check only when the code is enabled. Level: Warning. Stage:
type inference post-pass (`vlie-inference-bodies`). Lint: `divzero` (off
by default). javac ref: `compiler.warn.div.zero`. Message:
`"This integer division by a constant zero throws ArithmeticException whenever it runs. Check the divisor."`

### J32003 ExplicitCloseOfTryResource

A zero-argument `close()` call whose receiver resolves to a resource
declared by an enclosing try-with-resources statement — directly, in
parentheses, in a lambda, in a local or anonymous class, or in a later
resource's initializer — and whose resolved method is a non-static,
non-private zero-argument `close()` on a subtype of
`java.lang.AutoCloseable` (overriding `AutoCloseable.close()`) fires at
`.close` (REQ-5302, JLS 14.20.3), matching javac's `Attr.visitSelect`.
Flow analysis evaluates this over resolved local bindings
(`BodyScopes::is_try_resource`), resolved call targets
(`InferenceResult::call_resolutions`), and `AutoCloseable` subtyping,
skipping synthetic closes recorded in `resource_closes`, shadowed locals
or fields, aliases, expression resources (`try (outer)`), overloaded
`close(...)` calls, method references, and calls whose target method or
`AutoCloseable` subtype relationship cannot be established. Level:
Warning. Stage: flow analysis (`vlie-cfg-queries`). Lint: `try` (off by
default). javac ref: `compiler.warn.try.explicit.close.call`. Message:
`"This resource is closed explicitly inside the try-with-resources that already closes it. Remove the call."`

### J32004 UnusedTryResource

A named try-with-resources variable (other than `_`) that no name
resolving to that variable references — in a later resource initializer,
the `try` block, or a lambda or class declared therein — fires at its
name (REQ-5306, JLS 14.20.3), matching javac's `Flow.AssignAnalyzer`
tracking `unrefdResources` by symbol. References to same-named fields or
catch parameters in `catch`/`finally` (outside resource scope),
qualified field selections such as `System.in`, methods, labels, and
plain assignment targets do not count as references. Existing-variable
resources (`try (outer)`) are not checked. Flow analysis evaluates this
over resolved body names; synthetic closes added by lowering carry no
source reference. Level: Warning. Stage: flow analysis
(`vlie-cfg-queries`). Lint: `try` (off by default). javac ref:
`compiler.warn.try.resource.not.referenced`. Message:
`"Resource '{0}' is never referenced in its try-with-resources. Use it, or name it '_'."`

### J32005 DanglingDocComment

A documentation comment that documents no declaration fires at the
comment (REQ-5691). The check replays javac's `JavacParser` over the CST
in token order (REQ-5714). The parser queues each documentation comment
it reads, and each declaration's own comment is the last one before its
first token.

A declaration saves the queue, but for its own comment, once its header
is read, under its own comment (or under none), replacing what was saved
there before; once parsed, it reports what is saved under that comment.
A class, record, interface, enum or annotation type saves at its body's
`{`; a method or constructor at its body's `{`, `;` or `default`; a
field, local variable, `for` variable or resource declarator at the
token after its name and brackets, where only a field has its own
comment; and a local variable declaration in a block or `case L:` group
that has its own comment also saves at its first declarator's name,
under that comment, which none of its declarators reports. An enum
constant saves at the token after its name; a comment between an
unannotated constant's name and that token is never reported (REQ-5711).

The queue is dropped after a block's `{`, after each statement of a
block or `case L:` group and after the `:` of an empty group, at the
start of an `if`, `for`, `while`, `do`, `try`, `switch`, `synchronized`,
`return`, `throw`, `break`, `continue`, `assert` or empty statement, and
at the `{` of an anonymous class body or an initializer block. Nothing
else drops it: a switch expression doesn't, and the first statement of a
`case L:` group follows no drop after its label. So one comment may
survive from before a switch expression to a declaration inside it.

A module declaration saves nothing, so `module-info.java` reports none.

`/**/` and comments starting with more stars count as documentation
comments, matching javac's `JavaTokenizer`. A contiguous run of `///`
lines separated only by single line breaks and spaces, tabs, or form
feeds is one Markdown documentation comment reported at its first line
(so `////` separator lines count too), except a `///` line starting and
ending on the first line of the file, which javac skips like a shebang
(REQ-5625). `DanglingDocComment` walks the CST once to list the parser's
actions and replays them over the comments. Level: Warning. Stage: CST
validator (`vlie-parse-queries`). Lint: `dangling-doc-comments` (off by
default). javac ref: `compiler.warn.dangling.doc.comment`. Message:
`"This documentation comment documents no declaration. Move it before one, or make it a plain comment."`

### J32006 ValueBasedWhereIdentityExpected

A type passing a value-based class as the argument to a type parameter
marked `@jdk.internal.RequiresIdentity`, or an argument whose type is a
value-based class passed to a parameter so marked, fires. Types are
traversed as in javac's `Check.RequiresIdentityVisitor`: class type
arguments and enclosing types, wildcard bounds, array element types,
single type-variable bounds, and captured variable bounds. Only an
argument that is itself a value-based class triggers the warning
(`WeakReference<? extends Integer>`, `WeakReference<T>` with
`T extends Integer`, and intersection types are skipped). Written types
(`RequiresIdentityTypeCheck`) and inferred types and arguments
(`check_requires_identity`) are split across two stages sharing
`vlie_inference_bodies::identity` predicates because no query resolves a
declaration's written types to `Type` with method type variables under
their owners; a query that resolves declaration types with their owning
type variables would allow unifying both checks into one visitor:

- **Semantic validator (`RequiresIdentityTypeCheck` in
  `vlie-analysis-types-java`, REQ-5305):** Inspects every written type —
  class supertypes and type-parameter bounds, method return types and
  type-parameter bounds, declared types of fields, parameters, locals,
  `for` variables, and record components, cast types, binding pattern
  types, class instance creation types (twice for anonymous classes),
  and explicit type arguments. A single-bound type parameter fires at
  its name, each bound of an intersection at its written site, and other
  types at javac's position (last `<` or `.` of a class type, first `[`
  of an array type). A record component fires once, and again when the
  record declares a compact constructor.
- **Type inference post-pass (`vlie-inference-bodies`, REQ-5307,
  REQ-5308):** Inspects inferred types and call arguments — `var`
  locals, `var` `for` variables, and untyped lambda parameters (at the
  declaration's first token); diamond creations (at the class type),
  including diamond anonymous classes (`is_diamond_anonymous` in
  `crates/infer/vlie-inference-diagnostics/src/identity.rs`), which
  check their inferred superclass type twice at the class type
  (`visitNewClass` and `attribClass`) and check their implicit
  `super(...)` constructor call at the class body
  (`anonymous_super_call`); method reference target types (at the
  qualifier); arguments to calls, creations, `this(...)`/`super(...)`,
  and anonymous-class implicit `super(...)` calls (at the body, with
  excess varargs arguments checked against the last parameter); and
  explicit type arguments passed to a method's or constructor's own
  `@RequiresIdentity` type parameter.

javac checks a variable's declared type and a method's return type and
type parameters under the enclosing environment's lint state, so
`@SuppressWarnings` on the declaration itself does not suppress `J32006`
there while `@SuppressWarnings` on an enclosing method or class does.
Level: Warning. Stage: semantic validator (`vlie-analysis`) and type
inference post-pass (`vlie-inference-bodies`). Lint: `identity` (on by
default). javac ref:
`compiler.warn.attempt.to.use.value.based.where.identity.expected`.
Message:
`"Value-based class '{0}' is used where an object with identity is expected, which it doesn't reliably have. Use a class with identity here."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                  | What the fixture shows                                                                                                                                                                                                                                                                                                              |
| -------- | ------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J32001` | `lock-of-value-based-type`                 | locks of type `Integer`, `LocalDate` and `Optional<String>`                                                                                                                                                                                                                                                                         |
| `J32001` | `lock-of-identity-type`                    | near miss: locks of type `Object`, `Number`, `String` and `StringBuilder`                                                                                                                                                                                                                                                           |
| `J32002` | `integral-division-by-constant-zero`       | with `-Xlint:divzero`, `/`, `%`, `/=` and `%=` (including boxed integral compound-assignment targets) by `0`, `ZERO`, `0L` and `(1 - 1)`                                                                                                                                                                                            |
| `J32002` | `floating-or-non-constant-divisor`         | near miss: `d / 0` on a `double`, `0 / x`, `x / zero` and `x / 2`                                                                                                                                                                                                                                                                   |
| `J32002` | `division-in-field-initializer`            | with `-Xlint:divzero`, an instance field's initializer divides by `0` and a static field's takes `%` by `(0)`, reported at its `(`                                                                                                                                                                                                  |
| `J32003` | `resource-closed-inside-its-try`           | with `-Xlint:try`, `reader.close()` inside the try that declares `reader`                                                                                                                                                                                                                                                           |
| `J32003` | `close-of-another-object`                  | near miss: a call of another method on the resource and of `close()` on another reader                                                                                                                                                                                                                                              |
| `J32003` | `shadowed-or-aliased-name`                 | near miss: `this.reader.close()`, an alias local, a local class's parameter and field of the same name, an existing-variable resource `try (outer)`, an overloaded `close(1)`, and a method reference `reader::close`                                                                                                               |
| `J32003` | `closed-in-nested-scope`                   | with `-Xlint:try`, `(reader).close()` and `reader.close()` inside a lambda, a local class, an anonymous class, and an anonymous class in a later resource's initializer                                                                                                                                                             |
| `J32003` | `non-closeable-or-unresolved-method`       | near miss: `close()` on a try resource whose type does not implement `AutoCloseable` and `(r).close()` on an unresolved resource type                                                                                                                                                                                               |
| `J32003` | `after-failed-parse`                       | a resource closed inside its `try`, in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                                                          |
| `J32004` | `resource-never-referenced`                | with `-Xlint:try`, a lone resource and the second of two that is never named                                                                                                                                                                                                                                                        |
| `J32004` | `resource-only-assigned`                   | with `-Xlint:try`, a resource whose only mention is `out = null`, which javac reports as unreferenced                                                                                                                                                                                                                               |
| `J32004` | `resource-referenced-or-unnamed`           | near miss: a used resource, an existing variable as a resource and `_`                                                                                                                                                                                                                                                              |
| `J32004` | `after-failed-parse`                       | a resource never referenced, in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                                                                 |
| `J32004` | `name-repeated-elsewhere`                  | with `-Xlint:try`, resources whose names a field read in a `catch` and a `finally`, `System.in`, a catch parameter, `this.reader`, a method, a label and a type repeat, and one in an anonymous class's method (REQ-5306)                                                                                                           |
| `J32004` | `read-in-lambda-or-class`                  | near miss: resources read in a lambda, an anonymous class, a local class's field initializer, a later resource's initializer and an anonymous class nested in another                                                                                                                                                               |
| `J32004` | `suppressed-by-eclipse`                    | with `-Xlint:try`, `@SuppressWarnings("resource")` silences `J32004` while leaving unrelated enabled warnings (`J32002`) visible                                                                                                                                                                                                    |
| `J32005` | `earlier-doc-or-inside-header`             | with `-Xlint:dangling-doc-comments`, doc comments before `package` and an import, the first of two before a class and of two before an enum constant, after an annotation, among modifiers, in a parameter list, a record header and a field initializer, and in an anonymous class body                                            |
| `J32005` | `before-close-with-later-declaration`      | doc comments before a class body's `}`, a stray `;` and an enum body's `}` after a `,`, with a class declared later in the file                                                                                                                                                                                                     |
| `J32005` | `attached-in-body-or-trailing`             | near miss: doc comments before annotations, line and block comments, type parameters and an initializer, in a method and a lambda body, after the name of the last constant of an enum with no `;`, and at the end of the file                                                                                                      |
| `J32005` | `after-failed-parse`                       | two doc comments before a method in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                                                             |
| `J32005` | `local-variable-declaration`               | doc comments after local variables' names, `/**/` and `/****/` after fields' names, one before a later declarator, one in a lambda body, and `/*** ***/` before a constructor's body; near miss: two doc comments before a local variable, one in its last initializer, one before another statement and a plain comment (REQ-5714) |
| `J32005` | `after-enum-constant-name`                 | doc comments in an enum constant's arguments and after them; near miss: doc comments right after a constant's name, before its `,`, `(` or the enum's `}` (REQ-5711)                                                                                                                                                                |
| `J32005` | `field-initializer`                        | doc comments in a field's array initializer with a field declared after it; near miss: the same comments in the last field of a file, which no declaration follows                                                                                                                                                                  |
| `J32005` | `markdown-comment`                         | `///` comments: a `////` licence-header frame before `package`, a run a blank line separates from the method's, a `/** */` before a two-line run, a run before a block comment, and the first of two `////` separators around a plain comment                                                                                       |
| `J32005` | `markdown-comment-attached`                | near miss: a `///` line that starts the file and ends on its first line, a run of differently indented `///` lines, a `////` separator before a field, a run after a plain comment and runs in a method body                                                                                                                        |
| `J32005` | `local-type-declaration`                   | doc comments inside a local class, record, interface and enum header; near miss: doc comments before such a declaration that follows a statement or a block's `{`                                                                                                                                                                   |
| `J32005` | `local-type-declaration-in-case-group`     | earlier doc comments before a local type that opens a `case L:` group, in a switch statement and expression, and one after a local variable's name there; near miss: comments before a variable or a later group                                                                                                                    |
| `J32005` | `comment-before-unattached-body`           | near miss: doc comments before the `{` of an anonymous class body and of static and instance initializers; an earlier comment before a method in such a body still dangles                                                                                                                                                          |
| `J32005` | `comment-queue-across-declarations`        | doc comments queued from a switch selector and before a switch expression, in `for` and resource declarators, before `default`, after an enum constant's arguments and an annotated constant's name; near miss: comments an anonymous body or an earlier group drops, and one a later save replaces                                 |
| `J32006` | `written-declared-type`                    | `WeakReference<Integer>`, `WeakHashMap<Integer, String>`, `List<WeakReference<Integer>>`, an array and a qualified type as a field's, return, parameter, local, `for` variable, lambda parameter and record component type                                                                                                          |
| `J32006` | `written-class-header`                     | a class and a method type parameter bounded by `WeakReference<Integer>`, a field typed by such a type variable, an intersection bound, and `extends` and `implements` clauses                                                                                                                                                       |
| `J32006` | `written-expression-type`                  | a cast, an intersection cast's component, a binding pattern, a creation and an anonymous class's creation, and explicit type arguments of a call and a method reference                                                                                                                                                             |
| `J32006` | `inferred-type`                            | `var` from a diamond creation and from a captured wildcard, a `for` variable `var`, a lambda parameter with no type, and a constructor reference's target                                                                                                                                                                           |
| `J32006` | `argument-to-identity-parameter`           | a value-based argument to `WeakReference`'s constructor, `WeakHashMap.put` and `Cleaner.register`, parenthesized, conditional, call, field access and cast arguments, `super(i)`, and an anonymous class's implicit `super` call                                                                                                    |
| `J32006` | `suppressed-outside-declaration`           | a field's, method's, parameter's and local's own `@SuppressWarnings("identity")` and a `var`'s `"synchronization"` don't silence it; a class's `"synchronization"` and `"identity"` silence its header and members                                                                                                                  |
| `J32006` | `identity-not-required-or-not-value-based` | near miss: `WeakReference<String>`, a wildcard and a type variable bounded by `Integer`, a value-based class only as `WeakHashMap`'s value, `Optional<Integer>`, an intersection, and primitive, type variable, `Number` and `Object` arguments                                                                                     |
| `J32006` | `shadowed-type-variable`                   | near miss: `WeakReference<T>` where the member type `T` shadows a type variable bounded by `Integer`                                                                                                                                                                                                                                |

### Parameter annotation alignment for `@RequiresIdentity`

Class-file parameter annotations align to parameters as javac's
`ClassReader` maps them: 1-to-1 when counts match; skipping
`MethodParameters`-flagged synthetic/mandated parameters when present;
without `MethodParameters`, shifting only constructor parameters (enum
name/ordinal or local-class enclosing instance) and dropping misaligned
entries otherwise.

## Failure paths

| Code               | Recovery                                   |
| ------------------ | ------------------------------------------ |
| `J32001`           | report and keep the statement              |
| `J32002`           | report and keep the expression             |
| `J32003`, `J32004` | report and keep the statement              |
| `J32005`           | report and keep the comment                |
| `J32006`           | report and keep the type or the expression |
