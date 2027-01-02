---
id: SPC-1200
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-5824,
    REQ-4568,
    REQ-4561,
    REQ-5727,
    REQ-5792,
    REQ-5794,
    REQ-4571,
    REQ-5697,
    REQ-5409,
    REQ-5410,
    REQ-5411,
    REQ-4569,
    REQ-5790,
    REQ-5696,
    REQ-4565,
    REQ-4566,
    REQ-4550,
    REQ-4551,
    REQ-4552,
    REQ-4553,
    REQ-4554,
    REQ-4555,
    REQ-4556,
    REQ-4557,
    REQ-4558,
    REQ-5485,
    REQ-5733,
    REQ-5734,
    REQ-5761,
    REQ-5762,
    REQ-5796,
  ]
---

# Java generics and type-argument diagnostics (theme 09)

## Status

Theme `09` defines **21 implemented codes** (`J09001`–`J09021`) and **0
reserved codes**: 12 `Error`-level codes (`J09001`–`J09009`,
`J09018`–`J09020`) and 9 `Warning`-level codes (`J09010` in `rawtypes`,
`J09014` in `varargs`, and `J09011`–`J09013`, `J09015`–`J09017`,
`J09021` in `unchecked`, all off by default), matching
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Variant                               | Level   | Lint        | Fixtures | Emitting crates                                                                             |
| -------- | ------------------------------------- | ------- | ----------- | -------- | ------------------------------------------------------------------------------------------- |
| `J09001` | `CannotSelectFromTypeVariable`        | Error   | —           | 4        | `vlie-analysis`                                                                             |
| `J09002` | `StaticClassFromParameterizedType`    | Error   | —           | 3        | `vlie-analysis`                                                                             |
| `J09003` | `TypeArgumentNotWithinBounds`         | Error   | —           | 5        | `vlie-analysis`                                                                             |
| `J09004` | `WrongNumberOfTypeArguments`          | Error   | —           | 4        | `vlie-analysis`                                                                             |
| `J09005` | `TypeDoesNotTakeParameters`           | Error   | —           | 5        | `vlie-analysis`                                                                             |
| `J09006` | `GenericArrayCreation`                | Error   | —           | 4        | `vlie-analysis`                                                                             |
| `J09007` | `GenericThrowable`                    | Error   | —           | 3        | `vlie-analysis`                                                                             |
| `J09008` | `ImproperlyFormedType`                | Error   | —           | 3        | `vlie-analysis`                                                                             |
| `J09009` | `MalformedTypeParameterBounds`        | Error   | —           | 4        | `vlie-analysis`                                                                             |
| `J09010` | `RawTypeUse`                          | Warning | `rawtypes`  | 20       | `vlie-analysis-types-java`, `vlie-inference-type-attribution`, `vlie-inference-diagnostics` |
| `J09011` | `UncheckedAssignment`                 | Warning | `unchecked` | 28       | `vlie-inference-diagnostics`                                                                |
| `J09012` | `UncheckedCast`                       | Warning | `unchecked` | 16       | `vlie-inference-diagnostics`                                                                |
| `J09013` | `UncheckedCallOnRawType`              | Warning | `unchecked` | 13       | `vlie-inference-diagnostics`                                                                |
| `J09014` | `UnsafeVarargsParameterUse`           | Warning | `varargs`   | 6        | `vlie-inference-diagnostics`                                                                |
| `J09015` | `PossibleHeapPollutionVarargs`        | Warning | `unchecked` | 10       | `vlie-syntax-check-java`, `vlie-analysis-hir-java`                                          |
| `J09016` | `UncheckedGenericArrayCreation`       | Warning | `unchecked` | 23       | `vlie-inference-diagnostics`                                                                |
| `J09017` | `UncheckedMethodInvocation`           | Warning | `unchecked` | 20       | `vlie-inference-diagnostics`                                                                |
| `J09018` | `AnonymousInterfaceWithTypeArguments` | Error   | —           | 2        | `vlie-analysis`                                                                             |
| `J09019` | `CannotCreateArrayWithTypeArguments`  | Error   | —           | 1        | `vlie-analysis`                                                                             |
| `J09020` | `InstanceofReifiableNotSafe`          | Error   | —           | 3        | `vlie-inference-bodies`                                                                     |
| `J09021` | `UncheckedAssignToField`              | Warning | `unchecked` | 3        | `vlie-inference-diagnostics`                                                                |

- **Emitting stages**: `vlie-syntax-check-java` (`varargs.rs`),
  `vlie-analysis-declarations-java` (`generics.rs`),
  `vlie-analysis-annotations-java` (`raw_types.rs`),
  `vlie-analysis-hir-java` (`java/varargs.rs`), and
  `vlie-inference-bodies` (`expr/post.rs`),
  `vlie-inference-type-attribution` (`operand_attribution.rs`),
  `vlie-inference-diagnostics` (`lint.rs`).

## Scope

Theme `09` covers how Java generic types are formed, applied, and
checked across 21 codes (`J09001`–`J09021`): type-argument arity and
bounds, selecting through type variables or parameterized outer types,
reifiability rules (generic arrays, generic `Throwable`, unsafe
`instanceof`), malformed type-parameter declarations, constructor type
arguments on anonymous interfaces or arrays, and javac's `rawtypes`,
`unchecked`, and `varargs` warnings.

## Boundary

- Emission spans three stages:
- `vlie-syntax-check-java` (`varargs.rs`) emits `J09015` for declared
  methods and constructors by inspecting syntax-level reifiability.
- `vlie-analysis` emits `J09001`–`J09009`, `J09018`, and `J09019`
  (`semantic/java/generics.rs`), `J09010` (`semantic/java/raw_types.rs`,
  querying `vlie_inference_bodies::java_class_type_rawness` for
  inner-class enclosing rawness), and `J09015` (`hir/java/varargs.rs`,
  `AnonymousConstructorVarargsCheck`).
- `vlie-inference-type-attribution` (`operand_attribution.rs`) emits
  `J09010` for uninferable record patterns.
- `vlie-inference-diagnostics` (`lint.rs`) emits `J09010` for raw
  method-reference qualifiers and inferred variable types,
  `J09011`–`J09014`, `J09016`, `J09017`, and `J09021`.
- `vlie-inference-bodies` (`expr/post.rs`) emits `J09020`.
- `J09001`–`J09009` run as `vlie-analysis` semantic visitors
  (`crates/analysis/vlie-analysis-declarations-java/src/generics.rs`)
  rather than syntax checks (they require resolved declaration type
  parameters and bounds), type-ref lowering (lowering stays
  diagnostic-free), or the inference walk (which covers method bodies
  only, whereas generic type rules apply to signatures, fields,
  supertypes, and bounds).
- Every resolution-backed visitor in `semantic/java/generics.rs` returns
  early when a referenced type does not resolve, so an unresolved type
  reports only its theme-06 diagnostic without cascading into theme-09
  errors.
- Each failure falls back to a usable type so sibling analysis
  continues.
- `J09001`–`J09009` and `J09018`–`J09020` have `Error` severity;
  `J09010` (`rawtypes`), `J09014` (`varargs`), and `J09011`–`J09013`,
  `J09015`–`J09017`, `J09021` (`unchecked`) have `Warning` severity and
  are off by default.

## Behaviour

### Shared raw-type and unchecked-conversion model

- **Raw types and erasure (JLS 4.8, 6.5.5.1)**: A member reached through
  a raw type — or through a type that names a supertype raw on the way
  to the member's declaring class — takes the erasure of its declared
  type, and a generic method reached through a raw type loses its own
  type parameters. An inner class of a generic class is raw when named
  without the enclosing class's type arguments (`Out.Inn`) or inherited
  from a raw superclass, whereas `Inn` or `Mid.In` inside `Out<T>`'s
  body inherits `Out<T>`'s type parameters from scope.
- **Unchecked conversion predicate (`unchecked_conversion`)**: Shared by
  `J09011` and `J09017`, backed by `raw_unchecked_conversion` and
  `reaches_through_raw_type` in `infer/java.rs` (also used by
  `JavaPolicy::reduce_with` for JLS §18.2.2 and incorporation
  `IS_SUBTYPE`). Fires when the target type (or an enclosing type of it)
  is non-reifiable (has a type argument other than `?` or
  `? extends Object`) and the source type reaches the target's class
  only through a raw type, a raw supertype clause (including anonymous
  and local classes), a type-variable, capture, or intersection bound,
  or an array element type. An invocation applicable only via an
  unchecked conversion — including through constraint reduction,
  declared-bound incorporation, or a lambda or method-reference argument
  — omits return-target incorporation when unchecked in B2 (unbounded
  variables take their declared bounds per JLS 18.4, 18.5.2.1), erases
  its return type (JLS 15.12.2.6), and reports `J09017` at the
  invocation site. `finish_lambda` maps each lambda argument result
  expression to its enclosing invocation (`invocation_lambda_results`),
  and `vlie-inference-diagnostics/src/lint.rs` suppresses `J09011` on
  that result only when the mapped invocation actually recorded an
  unchecked invocation (`J09017`).
- **Reifiability and `@SafeVarargs`**: `Type::is_reifiable` (JLS 4.7,
  treating `? extends Object` as `?`) governs `J09014` and `J09016`.
  `@SafeVarargs` trust is read from `RuntimeVisibleAnnotations` for
  class-file members and from annotations resolving to
  `java.lang.SafeVarargs` for source members, restricted to constructors
  and `static`, `final`, or (from Java 9) `private` methods
  (`Check.isTrustMeAllowedOnMethod`).
- **Invocation and constructor solving**: Invocation-based `unchecked`
  checks (`J09016`, `J09017`, and argument-position `J09011`) read
  overload selection and inference results across method calls, explicit
  constructor invocations (`this(...)`, `super(...)`), and class
  instance creations (`new`, including diamonds and anonymous classes).
  `diagnose_constructor_call` solves generic constructors via
  `java_call::infer_generic_invocation` and completes deferred poly
  arguments of non-generic constructors via `check_selected_arguments`
  and `java_call::check_arguments`, while `java_call.rs` solves nested
  generic invocations jointly.

### J09001 CannotSelectFromTypeVariable

- **Severity**: Error
- **javac ref:** `compiler.err.type.var.cant.be.deref`,
  `compiler.err.cant.resolve.location`,
  `compiler.err.cant.resolve.location[variable]`,
  `compiler.err.cant.resolve.location.args`,
  `compiler.err.report.access`
- **Message**:
  `"Cannot select from the type variable '{0}'. Type variables are erased at runtime — pass a 'Class<T>' instead."`,
  where `{0}` is the type variable name.

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
a class literal (`T.class`), a nested type in an `extends` or
`implements` clause (`Base<T.Member>`), or a field, method or member
type `T.name` is selected from an in-scope type variable `T` and no
bound of `T` has a member called `name` (REQ-4550). A bound has the
member when it, or a type it extends, declares a member of the name that
is not private: a method for `T.name(..)`, a field or a member type
otherwise; the bounds are each bound of an intersection and, for a bound
that is itself a type variable, that variable's bounds. The static
methods of an interface are not selected when `T` has more than one
bound. `vlie-declaration-resolution` (`receivers/type_var_bounds.rs`,
`bound_offers_member`) decides this for both `vlie-analysis` and
`vlie-inference-bodies`.

When a bound has the member, `vlie-inference-bodies` resolves the
qualifier `T` of `T.name` and `T.name(..)` to the first such bound as a
type qualifier, so the selection is checked as `Bound.name` is: static
context (`J07001`), arguments, types, access and exceptions, and a
member type continues the qualified name (`T.Member.d`).

`T` names the type variable unless a nearer declaration declares a type
of the name: a member class of the class that declares the type
parameter, or a local class, shadows it, and it shadows a member class
that the class inherits. `J09006` and `J08031` read `T` the same way.

### J09002 StaticClassFromParameterizedType

- **Severity**: Error
- **javac ref:** `compiler.err.cant.select.static.class.from.param.type`
- **Message**:
  `"Cannot select the static nested type '{0}' from a parameterized type. Drop the type arguments on the outer type and use the raw form."`,
  where `{0}` is the static nested type name.

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
a `static` or implicitly static member type (member interface or member
enum) is selected through a parameterized outer type, such as
`Outer<String>.S` (REQ-4551).

### J09003 TypeArgumentNotWithinBounds

- **Severity**: Error
- **javac ref:** `compiler.err.not.within.bounds`
- **Message**:
  `"Type argument '{0}' is not within the bounds of type variable '{1}' (extends '{2}'). Use a subtype of '{2}'."`,
  where `{0}` is the argument, `{1}` is the type variable, and `{2}` is
  the violated bound.

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
an explicit type argument fails to satisfy its corresponding type
parameter's declared class or interface bound (REQ-4552).

### J09004 WrongNumberOfTypeArguments

- **Severity**: Error
- **javac ref:** `compiler.err.wrong.number.type.args`
- **Message**:
  `"Wrong number of type arguments: '{0}' requires {1}. Provide the correct number of arguments."`,
  where `{0}` is the generic type and `{1}` is its declared
  type-parameter count.

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
a parameterized type reference supplies a different number of type
arguments than the generic type declares and is neither a legal raw use
nor a diamond `<>` (REQ-4553).

### J09005 TypeDoesNotTakeParameters

- **Severity**: Error
- **javac ref:** `compiler.err.type.doesnt.take.params`
- **Message**:
  `"Type '{0}' does not take type parameters. Remove the type arguments."`,
  where `{0}` is the non-generic type.

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
type arguments are supplied to a source or classpath type that declares
zero type parameters (REQ-4554).

### J09006 GenericArrayCreation

- **Severity**: Error
- **javac ref:** `compiler.err.generic.array.creation`
- **Message**:
  `"Generic array creation is not allowed. Use a raw array and cast, or use a collection."`

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
an array creation expression (`new T[n]`) has a parameterized,
bounded-wildcard, or type-variable element type (REQ-4555), or a diamond
(`new Box<>[n]`), because javac gives a diamond's class its own type
parameters; the diamond itself reports `J01080` beside it. The element
type alone decides, so a creation whose dimension failed to parse
(`new Box<String>[1 + ]`) reports it as well.

### J09007 GenericThrowable

- **Severity**: Error
- **javac ref:** `compiler.err.generic.throwable`
- **Message**:
  `"A generic class may not extend 'java.lang.Throwable'. Remove the type parameter."`

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
a class declaring type parameters has `java.lang.Throwable` in its
resolved supertype chain (REQ-4556).

### J09008 ImproperlyFormedType

- **Severity**: Error
- **javac ref:** `compiler.err.improperly.formed.type.inner.raw.param`,
  `compiler.err.improperly.formed.type.param.missing`
- **Message**:
  `"Improperly formed type: type arguments cannot be given on a member of a raw type, and inner parameters cannot be omitted. Parameterize the outer type, or drop the inner arguments."`

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
type arguments are written on a member of a raw outer type
(`improperly.formed.type.inner.raw.param`) or when an inner generic
member class omits its type arguments after a parameterized outer type
such as `Outer<?>.Inner` (`improperly.formed.type.param.missing`)
(REQ-4557).

### J09009 MalformedTypeParameterBounds

- **Severity**: Error
- **javac ref:**
  `compiler.err.type.var.may.not.be.followed.by.other.bounds`
- **Message**:
  `"Type variable '{0}' may not be followed by other bounds. Put the class or interface bound first."`,
  where `{0}` is the first-bound type variable.

Emitted by `vlie-analysis-declarations-java` (`generics.rs`). Fires when
a type-parameter declaration's first bound resolves to a type variable
and additional bounds follow it (REQ-4558).

### J09010 RawTypeUse

- **Severity**: Warning (`lint = "rawtypes"`, off by default)
- **javac ref:** `compiler.warn.raw.class.use`
- **Message**:
  `"Generic type '{0}' is used raw, without type arguments. Give its type arguments, or '<?>' when any will do."`,
  where `{0}` is the raw type name.

Emitted across `vlie-analysis-annotations-java` (`raw_types.rs`) and
`vlie-inference-type-attribution` (`operand_attribution.rs`),
`vlie-inference-diagnostics` (`lint.rs`) (REQ-4568, REQ-5727, REQ-4568):

- `RawTypeUseCheck` (`raw_types.rs`): reports a `CLASS_TYPE` with no
  type arguments naming a generic class or an inner class with a raw
  enclosing type, excluding class literals, non-pattern `instanceof`,
  casts, array constructor references, imports, `permits` clauses,
  outermost `Class<Raw>` arguments, qualifiers of other class types, and
  record patterns (reported at the last `.` of a qualified name or at
  the name).
- `vlie-inference-type-attribution` (`operand_attribution.rs`): reports
  a raw generic record pattern alongside `J10008` when its type
  arguments fail to infer (JLS 18.5.5).
- `vlie-inference-diagnostics` (`lint.rs`): reports an unbound method
  reference searching a raw type and any raw type nested inside the
  inferred type of a bare or `var` lambda parameter or `var` enhanced
  `for` variable (excluding outermost `Class` arguments and array
  element types), reported at the parameter name or `var`.

### J09011 UncheckedAssignment

- **Severity**: Warning (`lint = "unchecked"`, off by default)
- **javac ref:** `compiler.warn.unchecked.assign`,
  `compiler.warn.prob.found.req`
- **Message**:
  `"This assigns a raw value to a parameterized type, an unchecked conversion. Give the value its type arguments."`

Emitted by `vlie-inference-diagnostics` (`lint.rs` post-pass). Fires
when a value in an assignment context (local or field initializer,
assignment, `return`, lambda result, array-initializer element,
reference conditional operand, or switch-expression result) or an
invocation argument against its substituted formal parameter converts
only via `unchecked_conversion` (REQ-4569). Reported at javac's value
position (`.` of field access, `[` of array access, `(` of call, or
first token).

### J09012 UncheckedCast

- **Severity**: Warning (`lint = "unchecked"`, off by default)
- **javac ref:** `compiler.warn.prob.found.req`,
  `compiler.warn.unchecked.cast.to.type`
- **Message**:
  `"This cast to a parameterized type can't be checked at run time. Check the elements, or cast to a wildcard type."`

Emitted by `vlie-inference-diagnostics` (`lint.rs` post-pass). Fires
when `vlie_inference_bodies::castability` finds an allowed cast
unchecked: either a cast to a parameterized type with a non-`?` argument
where the operand is not a subtype and the implied type arguments
(treating unreached parameters as `?`) are not contained in the target's
(including raw operands and signature-polymorphic invocations returning
`Object`, whose erased cast result is checked against the parameterized
target), or a cast to a type variable (REQ-4561). Type variables with
intersection bounds are checked against each component bound; reported
at javac's operand value position.

### J09013 UncheckedCallOnRawType

- **Severity**: Warning (`lint = "unchecked"`, off by default)
- **javac ref:** `compiler.warn.unchecked.call.mbr.of.raw.type`
- **Message**:
  `"This calls a generic method through a raw type, so its arguments aren't checked. Give the receiver its type arguments."`

Emitted by `vlie-inference-diagnostics` (`lint.rs` post-pass). Fires at
`(` when a call through a receiver whose view of the declaring generic
class is raw (directly or via a raw supertype, `super` included) invokes
a method whose parameters differ from their erasure — naming a class or
method type variable or carrying type arguments including `<?>`
(`Attr.checkMethod`) (REQ-4571, REQ-5792). An array differs from its
erasure when its element type differs at any legal array depth (JLS 4.8,
10.1). Java permits up to 255 dimensions. Also fires for constructors
with such parameters invoked via `super(...)` through a raw superclass
(at `(`), via a raw `new` (at `new`), or via a raw anonymous class
creation (at `{`). A diamond's constructor belongs to the parameterized
class and reports nothing, but an anonymous class whose diamond applies
only by an unchecked conversion extends the raw class and reports at
`{`.

### J09014 UnsafeVarargsParameterUse

- **Severity**: Warning (`lint = "varargs"`, off by default)
- **javac ref:** `compiler.warn.varargs.unsafe.use.varargs.param`
- **Message**:
  `"This '@SafeVarargs' method hands on its varargs array '{0}' as another type, which can pollute the heap. Pass a copy of the elements instead."`,
  where `{0}` is the varargs parameter name.

Emitted by `vlie-inference-diagnostics` (`lint.rs` post-pass). In a
validly `@SafeVarargs` method or constructor whose varargs element type
is non-reifiable, fires at each simple-name use of the varargs parameter
converted to another type — in a typed local initializer, assignment,
`return`, cast, `instanceof`, array-initializer element, or invocation
argument whose declared formal is neither a bare type variable nor a
same-compilation varargs parameter independent of the callee's type
parameters (`Types.checkUnsafeVarargsConversion`, REQ-5790).

- Conversion weighing walks recursively through conditional (`?:`)
  branches and switch-expression results (`conversion_results`), and
  skips `var` local initializers and assignments to `var` locals or
  implicitly typed lambda parameters (which keep the value's type).
- Because class-file varargs parameters do not retain the varargs-array
  type and javac reads members of other compilations from class files
  (`vlie_salsa::javac_reads_class_file`), passing the varargs array
  whole to a bytecode or cross-compilation varargs parameter is
  reported, whereas passing it whole to a same-compilation source
  varargs parameter that does not mention the callee's own type
  parameters is kept.
- `J09014` runs in `vlie-inference-diagnostics` rather than the CST
  validator — and therefore only where inference runs — because deciding
  whether an invocation argument converts requires overload selection
  and inspection of the selected member's formal parameter type (for
  example, bare type-variable formals such as
  `Objects.requireNonNull(elems)` keep the varargs type while
  `Arrays.asList(elems)` or `sink(T[])` converts it).

### J09015 PossibleHeapPollutionVarargs

- **Severity**: Warning (`lint = "unchecked"`, off by default)
- **javac ref:** `compiler.warn.unchecked.varargs.non.reifiable.type`
- **Message**:
  `"This varargs parameter has a non-reifiable element type, so callers may pollute the heap. Add '@SafeVarargs' if the method is safe."`

Emitted by two stages (REQ-5794, REQ-5696):

- `vlie-syntax-check-java` (`varargs.rs`): fires on declared methods and
  constructors without `@SafeVarargs` whose varargs parameter has a
  non-reifiable element type (in-scope type variable or parameterized
  type with non-`?` arguments), reported at the name of the first formal
  parameter (`Check.checkVarargsMethodDecl`).
- `vlie-analysis` (`hir/java/varargs.rs`,
  `AnonymousConstructorVarargsCheck`, a HIR-analysis file check): fires
  on anonymous classes (at `{`) and enum constants (at the constant
  name) whose implicit constructor delegates to a superclass constructor
  with a non-reifiable varargs element type, regardless of
  `@SafeVarargs` on the superclass constructor (JLS 15.9.5.1).

### J09016 UncheckedGenericArrayCreation

- **Severity**: Warning (`lint = "unchecked"`, off by default)
- **javac ref:** `compiler.warn.unchecked.generic.array.creation`
- **Message**:
  `"This varargs call creates an array of the non-reifiable type '{0}', which can pollute the heap. Pass the elements as an array, or mark the method '@SafeVarargs' if it's safe."`,
  where `{0}` is the non-reifiable array type.

Emitted by `vlie-inference-diagnostics` (`lint.rs` post-pass). Fires at
`(` or `new` when a call, creation, or explicit constructor invocation
applies only by variable arity to a member not validly annotated
`@SafeVarargs` (anonymous class creations and enum constants never
inherit superclass `@SafeVarargs`) and the substituted (or raw-erased)
varargs array element type is non-reifiable (REQ-4565).

### J09017 UncheckedMethodInvocation

- **Severity**: Warning (`lint = "unchecked"`, off by default)
- **javac ref:** `compiler.warn.unchecked.meth.invocation.applied`
- **Message**:
  `"This call to '{0}' applies only by an unchecked conversion of an argument, so its result type is erased. Give the argument its type arguments."`,
  where `{0}` is the method or constructor name.

Emitted by `vlie-inference-diagnostics` (`lint.rs` post-pass). Fires at
`(` or `new` when a call, creation, or explicit constructor invocation
(not reached through a raw receiver) applies only because a raw argument
— or one reaching the formal's class through a raw supertype — meets a
parameterized formal (with an argument other than `?` or
`? extends Object`), meets an argument-inferred type-variable solution
via an unchecked conversion (JLS 18.5.1), or satisfies a declared
type-parameter bound only via an unchecked conversion (REQ-4566,
REQ-5796).

### J09018 AnonymousInterfaceWithTypeArguments

- **Severity**: Error
- **javac ref:** `compiler.err.anon.class.impl.intf.no.typeargs`
- **Message**:
  `"An anonymous class of an interface takes no constructor type arguments. Remove them."`

Emitted by `CreationFormCheck`
(`vlie-analysis-declarations-java/src/generics.rs`). Fires when an
anonymous class creation naming an interface writes explicit constructor
type arguments after `new`, such as `new <Integer> Runnable {}`
(REQ-5409, JLS 15.9.5.1).

### J09019 CannotCreateArrayWithTypeArguments

- **Severity**: Error
- **javac ref:** `compiler.err.cannot.create.array.with.type.arguments`
- **Message**:
  `"An array creation takes no type arguments after 'new'. Remove them."`

Emitted by `CreationFormCheck`
(`vlie-analysis-declarations-java/src/generics.rs`). Fires when an array
creation writes explicit type arguments after `new`, such as
`new <Integer> Object[3]` (REQ-5410, JLS 15.10.1).

### J09020 InstanceofReifiableNotSafe

- **Severity**: Error
- **javac ref:** `compiler.err.instanceof.reifiable.not.safe`
- **Message**:
  `"A '{0}' can't be safely tested against '{1}', whose type arguments aren't checked at run time. Test against '{1}' with wildcards, or narrow the operand first."`,
  where `{0}` is the operand type and `{1}` is the tested type.

Emitted by `vlie-inference-bodies` (`expr/post.rs`). Fires when an
`instanceof` expression (with a type pattern or none, excluding record
patterns) tests a parameterized type containing a non-wildcard argument
and narrowing the operand type to that type is unchecked according to
`vlie_inference_bodies::castability` (REQ-5411, REQ-5411, JLS 15.20.2).

### J09021 UncheckedAssignToField

- **Severity**: Warning (`lint = "unchecked"`, off by default)
- **javac ref:** `compiler.warn.unchecked.assign.to.var`
- **Message**:
  `"This assigns field '{0}' of raw '{1}', whose type names its class's type variable, so the value isn't checked. Give the receiver its type arguments."`,
  where `{0}` is the field name and `{1}` is the raw receiver class.

Emitted by `vlie-inference-diagnostics` (`lint.rs` post-pass). Fires at
`.` and the field name when an assignment targets an instance field
accessed through a raw receiver whose declared field type mentions a
type variable of the field's declaring class (REQ-5485, JLS 4.8).

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                               | What the fixture shows                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| -------- | ------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J09001` | `class-literal`                                         | `T.class` selects a class literal from a type variable                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J09002` | `static-member-class`                                   | `Outer<String>.S` selects a static member class through a parameterized outer                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09002` | `member-interface`                                      | `Box<String>.I` selects a member interface, which is implicitly static                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J09002` | `member-enum`                                           | `Cont<Integer>.E` selects a member enum, which is implicitly static                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J09003` | `class-bound`                                           | a type argument isn't a subclass of its type variable's class bound                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J09003` | `interface-bound`                                       | a type argument doesn't implement its type variable's interface bound                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J09003` | `nested-class-bound`                                    | a type argument of a nested class is checked against the nested class's own type variable, not its enclosing class's                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09003` | `inner-class-of-a-bounded-outer`                        | near miss: arguments to an unbounded inner class of a class whose type variable is bounded                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09003` | `class-after-the-first-bound`                           | near miss: `Box<A>` and `Box<String>` for `Box<Z extends A & B>` with two classes, whose bound javac drops after J14009                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J09004` | `too-few`                                               | a source generic type gets fewer type arguments than it declares                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09004` | `too-many`                                              | a source generic type gets more type arguments than it declares                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09004` | `jdk-generic-type`                                      | `Map<String>` gives a JDK generic type one argument of two                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09004` | `raw-use`                                               | near miss: a generic type used raw takes no arguments                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J09004` | `diamond`                                               | near miss: `new ArrayList<>()` infers its arguments                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J09005` | `source-non-generic-type`                               | a source class with no type parameters gets type arguments                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09005` | `jdk-non-generic-type`                                  | `String<Integer>` gives a JDK class with no type parameters an argument                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J09005` | `local-class-shadows-outer-non-generic`                 | near miss: `SomeClass<?>` names a generic local class that shadows a non-generic member class of the same name                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09006` | `parameterized-element`                                 | `new Box<Integer>[10]` creates an array of a parameterized type                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09006` | `type-variable-element`                                 | `new E[3]` creates an array of a type variable                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09006` | `bounded-wildcard-element`                              | `new Box<? extends Number>[5]` creates an array of a bounded wildcard type                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09006` | `unbounded-wildcard-element`                            | near miss: `new Box<?>[10]` creates an array of a reifiable type                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09006` | `declared-member-type`                                  | near miss: `new T[3]` in `C<T>`, whose own member class `T` shadows the type variable                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J09007` | `direct-throwable`                                      | a generic class extends a source `java.lang.Throwable`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J09007` | `throwable-subclass`                                    | a generic class extends a source subclass of `java.lang.Throwable`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J09007` | `jdk-throwable-subclass`                                | a generic class extends the JDK's `Exception`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09008` | `generic-inner-of-raw-outer`                            | `Outer.Inner<String>` gives type arguments to an inner class of a raw outer                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J09009` | `class-type-parameter`                                  | a class type parameter's first bound is a type variable and more bounds follow                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09009` | `method-type-parameter`                                 | a method type parameter's first bound is a type variable and more bounds follow                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09009` | `type-variable-before-member`                           | the first bound is a type variable that comes before a member type of its name: one a class inherits, one of a class further out than the one around the header that names it, and one of the class whose header names it                                                                                                                                                                                                                                                                                                                                                                           |
| `J09009` | `shadowed-type-variable`                                | near miss: the first bound is a member type that shadows the type variable, in the body of its class and in the header of a class directly in it, where an inherited member type and one that shadows a method's type variable do too                                                                                                                                                                                                                                                                                                                                                               |
| `J09010` | `generic-type-named-without-arguments`                  | with `-Xlint:rawtypes`, raw `ArrayList` as a superclass, `List` as a field, array element and type argument, `Map.Entry`, a raw creation and a raw local                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J09010` | `raw-spelling-javac-accepts`                            | near miss: a class literal, an `instanceof`, a cast, `List<?>` and a diamond                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09011` | `raw-value-to-parameterized-type`                       | with `-Xlint:unchecked`, a raw `List` initializing a `List<String>` and a raw `ArrayList` assigned to one                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J09011` | `checked-or-wildcard-target`                            | near miss: a raw value to `List<?>`, to a raw `List` and to `Object`, and a typed value to its own type                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J09011` | `diamond-creation`                                      | near miss: a diamond with no constructor arguments initializing a `List<String>` local, assigned to a field through `this.` and assigned to a local and a field, its type arguments inferred from the target (JLS 15.9.3)                                                                                                                                                                                                                                                                                                                                                                           |
| `J09011` | `field-of-raw-supertype`                                | a `List<T>` field read through a class that `extends Settings` raw, so the field has its erased type, initializing a `List<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J09011` | `field-of-raw-outer`                                    | an inner class's `List<T>` field read through `Out.Inn`, through `Inn` named in a class that `extends Out` raw and through `out.new Inn()` on a raw `Out`, initializing a `List<String>`                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J09011` | `value-position`                                        | raw values read as a field access, a static field through its class, an array access, an unqualified and a qualified method call, and both operands of a conditional, initializing or assigned to a `List<String>`, each reported at javac's position for it                                                                                                                                                                                                                                                                                                                                        |
| `J09011` | `raw-qualified-member-class`                            | an inner class's `List<T>` field read through `Out.Mid.In` in `Out<T>`'s own body, which names `Out` raw, initializing a `List<T>`, reported at the `.`                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J09011` | `qualified-member-class`                                | near miss: a `List<T>` field of `Mid.In` read through a local, a parameter and a field of `Mid.In` in `Out<T>`'s body and in a sibling inner class, and through `Out<String>` from another class, which names `Out<T>.Mid.In` and `Out<String>.Mid.In`                                                                                                                                                                                                                                                                                                                                              |
| `J09011` | `subclass-qualified-member-class`                       | near miss: `Mid.In`'s `List<T>` field read through `Sub.Mid.In`, with `Sub extends Out<String>`, in `Sub`'s body and from another class, through `Wrap<String>.Mid.In`, with `Wrap<A> extends Out<List<A>>`, and through `Swap<Integer, String>.Mid.In`, with `Swap<A, B> extends Out<B>`, because a qualifier that inherits the member class gives it the supertype it reaches the declaring class through                                                                                                                                                                                         |
| `J09011` | `raw-subclass-qualified-member-class`                   | `Mid.In`'s `List<T>` field read through `RawSub.Mid.In`, with `RawSub extends Out` raw, initializing a `List<String>`, reported at the `.`                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09011` | `switch-result`                                         | a raw `List` as a switch expression's arrow result, a `yield` in an arrow block and in a colon group, a nested switch expression's result and a conditional result, each reported at the result; near miss: a raw value returned by a lambda in an arm block                                                                                                                                                                                                                                                                                                                                        |
| `J09012` | `cast-to-uncheckable-parameterized-type`                | `(List<String>)` of an `Object` and `(List<Integer>)` of a raw `List`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J09012` | `erased-polymorphic-result`                             | `(List<String>) mh.invokeExact()` gives the signature-polymorphic call the erased `List` result and reports an unchecked cast                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09012` | `super-call-in-generic-class`                           | `(SwitchExpr<T, S>) super.copy()` in `SwitchImpl<T, S> extends ExprImpl<T>`, where `super` is `ExprImpl<T>` with the subclass's own `T` and `copy()` returns `Expr<T>`; near miss: `(Expr<T>) super.copy()`                                                                                                                                                                                                                                                                                                                                                                                         |
| `J09012` | `lambda-input-inferred-operand`                         | `(T)` of `root.getElements(type::isInstance).get(0)` and of `root.getElements(x -> true).get(0)` for `<E extends Element> List<E> getElements(Filter<E>)`: `E` appears only in the inputs of the lambda or method reference, which bound nothing (JLS 18.2.1), so it resolves to its bound `Element`; near miss: the same call returned as an `Element`                                                                                                                                                                                                                                             |
| `J09012` | `checkable-cast`                                        | near miss: casts to `List<?>`, from `Collection<String>`, to `String` and up to `Object`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J09013` | `generic-method-through-raw-receiver`                   | `raw.add("x")` on a raw `List`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09013` | `parameterized-parameter-through-raw-receiver`          | with `-Xlint:unchecked`, a class-path method taking `List<String>`, `List<?>` and `List<String>[]` called through a raw receiver; near miss: one taking a `String` and one taking a raw `List`                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09013` | `inherited-from-non-generic-class`                      | near miss: a method a non-generic superclass declares with a `List<String>` parameter, and `AccessibleObject.isAnnotationPresent`, called through a raw subclass (REQ-6863)                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J09013` | `non-generic-method-or-typed-receiver`                  | near miss: `size()` and `clear()` on a raw `List`, and `add` on a `List<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09013` | `static-call-through-class-name`                        | near miss: `Optional.of(...)` named through its class, and a static method whose own `T` shadows the class's, called through a raw receiver                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J09013` | `member-through-raw-supertype`                          | with `-Xlint:unchecked`, `super.visit(node, data)` and `base.visit(node, null)` where the receiver's class implements `Visitor` raw through its superclass, `this.put(raw)` and calls through a subclass of a raw `Box` and a raw `ArrayList`, and an inner class's methods reached through a raw enclosing type (`Out.Inn`, `new Inn()` in a subclass of a raw `Out`); near miss: a subclass's own override called through it                                                                                                                                                                      |
| `J09013` | `member-through-parameterized-supertype`                | near miss: `super.visit(node, data)` through a superclass implementing `Visitor<Object, Object>`, and a method with no generic parameter through a raw supertype                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09013` | `source-class-through-raw-receiver`                     | with `-Xlint:unchecked`, source methods taking `Ref<?>`, `List<M>`, the class's `T` and the method's own `M` called through raw receivers, one inherited; near miss: methods taking a `String` and nothing, and a generic method a non-generic superinterface declares, whose view from the raw receiver is no raw type (`Types.asOuterSuper`) (REQ-5718)                                                                                                                                                                                                                                           |
| `J09013` | `deep-array-parameter-through-raw-receiver`             | A raw receiver calls methods taking arrays of a type variable and of a parameterized type, each with 65 dimensions; near miss: an array of `Object` with the same depth (REQ-4571).                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J09014` | `safe-varargs-array-stored`                             | with `-Xlint:varargs`, a `T...` array as a local's initializer, an assigned value and a returned value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J09014` | `element-reads-only`                                    | near miss: `xs.length`, a for-each over `xs` and `xs[0]`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J09014` | `safe-varargs-array-passed`                             | the array passed to an `Object` and an `Object[]` parameter, whole to a generic source method's `X...`, to `Collections.addAll`, `Arrays.asList` and `String.format` from class files, to a constructor's `Object[]`, and inside a lambda's body                                                                                                                                                                                                                                                                                                                                                    |
| `J09014` | `safe-varargs-array-converted`                          | the array cast, tested with `instanceof` and an `instanceof` pattern, as an array initializer's element, as a conditional's operand and a switch expression's result, and in a private method and a constructor                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09014` | `safe-varargs-array-keeps-its-type`                     | near miss: the array passed whole to a source method's `Object...` and a generic class's constructor's `Object...`, to bare type-variable formals (`same`, `both`, `one`, `Optional.of`, `Objects.requireNonNull`), a `var` copy assigned it, a comparison, a string concatenation, `synchronized`, a for-each, and its uses in an anonymous class's method                                                                                                                                                                                                                                         |
| `J09015` | `non-reifiable-varargs-without-safe-varargs`            | with `-Xlint:unchecked`, `T...`, `List<String>...` and a class type variable's `X...`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J09015` | `reifiable-or-annotated`                                | near miss: `int...`, `List<?>...` and a `@SafeVarargs` `T...`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09016` | `inferred-non-reifiable-element`                        | with `-Xlint:unchecked`, `<T> take(T...)` given a `List<String>`, a `Class<String>` and a type variable's value, so `T` is inferred non-reifiable                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J09016` | `captures-of-one-type-variable`                         | with `-Xlint:unchecked`, `<I extends Iterator<?>> consumingForArray(I...)` given two `Iterator<? extends T>`, or an `Iterator<T>` and an `Iterator<? extends T>`, so `I` is `Iterator<? extends T>`; near miss: two `Iterator<?>`, and an `Iterator<? extends T>` with an `Iterator<? extends U>`, whose lub argument is `?` (REQ-5761)                                                                                                                                                                                                                                                             |
| `J09016` | `declared-non-reifiable-element`                        | `List<String>...` and `Class<? extends Exception>...` with one argument and with none, and `E...` through a `Box<List<String>>` receiver                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J09016` | `constructor-invocation`                                | `new Node(a)`, a qualified `n.new Inner(a)`, `this(...)` and `super(a)` into a `List<String>...` constructor, reported at `new` or `(`                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J09016` | `call-in-constructor-argument`                          | `<E> setOf(E...)` given a type variable's value and a `List<String>`, as the argument of a creation whose constructor takes a `Collection<?>`, an `Object` or `Collection<?>...`, and of a `super(...)` call                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09016` | `call-joined-under-overloaded-call`                     | `<E> newHashSet(E...)` given a type variable's value, as the argument of an overloaded `assertEquals` and of a `singletonMap` that is one; near miss: the same calls given `"a", "b"` and a `List<String>` (REQ-5762)                                                                                                                                                                                                                                                                                                                                                                               |
| `J09016` | `reifiable-call-in-constructor-argument`                | near miss: the same creation given `setOf("a", "b")`, `setOf(1)` and a `@SafeVarargs` method's call                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J09016` | `reifiable-element`                                     | near miss: `take("x", "y")`, `take()`, and `List<?>...` and `List<? extends Object>...` given a `List<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09016` | `safe-varargs-callee`                                   | near miss: `@SafeVarargs` on a static, a final and a private method and a constructor, on a final method implementing an interface's, and the JDK's `Arrays.asList` and `Collections.addAll`                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09016` | `fixed-arity-invocation`                                | near miss: a `List<String>[]` or an `Object[]` passed whole, and a fixed-arity overload that applies first                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09016` | `local-class-member`                                    | a local class's `List<String>...` method called unqualified from the class's own method, with two arguments and with none                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J09016` | `other-safe-varargs-annotation`                         | a static method and a local class's final method annotated with a same-package `SafeVarargs`, beside ones annotated `@java.lang.SafeVarargs`                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09016` | `member-of-raw-supertype`                               | near miss: an `E...` method and the generic `<U> gen(U...)` and `<U> one(U, U...)` of `Box<E>`, called through and from a class that `extends Box` raw and through a raw `Box`, with and without explicit type arguments, so the whole member is erased and not generic                                                                                                                                                                                                                                                                                                                             |
| `J09016` | `inner-class-member`                                    | an inner class's `List<String>...` method of `Out<T>.Inn`, called unqualified and through `this` in it, through `Inn` and `new Inn()` in `Out` and in a class that `extends Out<String>`, through `Out<String>.Inn` and through `out.new Inn()`                                                                                                                                                                                                                                                                                                                                                     |
| `J09016` | `member-of-raw-outer`                                   | near miss: an inner class's `List<String>...` and `T...` methods called through `Out.Inn`, `Out.Mid.Deep`, a raw `Out.Gen`, `out.new Inn()` on a raw `Out`, and `Inn` named in a static nested, an inner and a top-level class that `extends Out` raw                                                                                                                                                                                                                                                                                                                                               |
| `J09016` | `qualified-member-class`                                | a `T...` method of `Mid.In` called through a local, a parameter and a field of `Mid.In` in `Out<T>`'s body and in a sibling inner class, where `Mid.In` is `Out<T>.Mid.In`, so the element type is `T`                                                                                                                                                                                                                                                                                                                                                                                              |
| `J09016` | `element-resolved-after-its-dependencies`               | with `-Xlint:unchecked`, `Queue.of(Pair.of(1, "a"), Pair.of(2, "b"))` for `<T extends Comparable<? super T>> of(T...)`: each `Pair.of`'s variables, which `T` depends on, are fixed first, so `T` is `Pair<Integer, String>`                                                                                                                                                                                                                                                                                                                                                                        |
| `J09016` | `subclass-qualified-member-class`                       | `Mid.In`'s `T...` method called through `Wrap<String>.Mid.In`, with `Wrap<A> extends Out<List<A>>`, so the element type is `List<String>`; near miss: through `Sub.Mid.In`, with `Sub extends Out<String>`, and `Swap<List<String>, String>.Mid.In`, with `Swap<A, B> extends Out<B>`, whose element type is `String`                                                                                                                                                                                                                                                                               |
| `J09017` | `raw-argument`                                          | with `-Xlint:unchecked`, a raw `List` to `List<String>`, to a generic `List<E>`, to a constructor through `new` and `this(...)`, and to `ArrayList<String>`'s `Collection<? extends E>`                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J09017` | `diamond-raw-argument`                                  | a raw `Set` or `List` passed to a diamond's `Collection<? extends E>` whose target is `Object`, `Collection<?>` or none: the constructor is selected with the class's own `E` open, as javac's diamond method is, so `E` inferred as `Object` doesn't make the formal reifiable; near miss: a `Set<String>` argument                                                                                                                                                                                                                                                                                |
| `J09017` | `anonymous-diamond`                                     | an anonymous class's diamond passed a raw `List`, alone, with a target, as an argument and qualified, extends the raw class: also `J09011`, `J09013` at `{` and `J08001` for its erased members; near miss: a `List<String>` (REQ-4566, REQ-5792)                                                                                                                                                                                                                                                                                                                                                   |
| `J09017` | `anonymous-diamond-lambda-result`                       | a lambda argument whose raw result makes an anonymous class's diamond unchecked; near miss: a `List<String>` result (REQ-4566)                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09017` | `explicit-type-argument-meets-bound-unchecked`          | the raw `Op` written as the type argument of `<C extends Op<T>> C setKind(int)`, which meets the bound only unchecked (REQ-5818); near miss: `Op<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J09017` | `anonymous-class-generic-member`                        | a raw `Inv` passed to an anonymous class's own `<T> Loc<T> make(Ref<T>, Inv<T>)`, called unqualified from its other method, also reporting `J09011` at the argument; near miss: an `Inv<String>`                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09017` | `raw-supertype-argument`                                | a class that `extends ArrayList` raw, passed to `List<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09017` | `raw-array-argument`                                    | a raw `Class[]` passed whole to `Class<N>...`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09017` | `inferred-formal`                                       | a raw `X` passed for `T` that another argument solves as `X<Integer>`, also reporting `J09011` at the argument                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09017` | `inferred-formal-takes-raw`                             | near miss: raw arguments for `T` that the arguments solve as raw, `Object` or the raw argument's own class                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09012` | `parameterized-operand`                                 | `(List<U>)` of a `List<T>`, `(List<T>)` of a `List<? extends T>` and `(T)` of an `Object`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J09012` | `parameterized-operand-implies-arguments`               | near miss: `(ArrayList<T>)` of a `List<T>`, `(TreeMap<K, V>)` of a `Map<K, V>`, upcasts and casts to `List<?>`, `? extends T` and `String`                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09012` | `nested-arguments-imply-target`                         | near miss: `(EntryComparator<K, V>)` of a `Comparator<Pair<K, V>>`, `(Listing<K>)` of a `List<List<K>>` and `(Table<K, V>)` of a `Map<K, Map<V, K>>`, whose supertypes name the target's type parameters inside their arguments                                                                                                                                                                                                                                                                                                                                                                     |
| `J09012` | `functional-operand`                                    | near miss: a lambda cast to `Answer<String>` as an `Answer<?>` argument, with an expression and a block body, a method reference cast to `Function<String, Integer>` as an `Object` argument, and a lambda cast in an initializer                                                                                                                                                                                                                                                                                                                                                                   |
| `J09012` | `array-of-type-variable`                                | `(E[])` of an `Object`, micronaut's `(E[]) Array.newInstance(type, 0)`: a downcast from an array's supertype to an array whose element type isn't reifiable (REQ-5733); `(String[])` of an `Object` and `(int[])` of a `Cloneable` stay checked                                                                                                                                                                                                                                                                                                                                                     |
| `J09012` | `side-cast-through-shared-interface`                    | `(UnsafeExec<String, R>)` of a `MethodExec<T, R>` and `(Other<T>)` of a `MethodExec<T, R>` sharing no interface; near miss: `(UnsafeExec<T, R>)` of a `MethodExec<T, R>` and casts between an interface and a non-final class, whose arguments meet at a shared `Exec<T, R>` (REQ-5734)                                                                                                                                                                                                                                                                                                             |
| `J09012` | `wildcard-at-declared-bound`                            | near miss: an `Object` cast to `NodeList<? extends Node>` of a `NodeList<N extends Node>`, to `NodeList<? extends Object>`, and to `Numbers<? extends Number>` of a `Numbers<T extends Number & Comparable<T>>`: each argument contains its parameter's unbounded wildcard, as javac's `Types.isUnbounded` reads it                                                                                                                                                                                                                                                                                 |
| `J09017` | `checked-or-unbounded-formal`                           | near miss: a raw `List` to `List<?>`, `List<? extends Object>`, a raw `List`, `Object` and a bare `T`, and a `List<String>` and `null` to `List<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J09017` | `local-class-member`                                    | a raw `List` passed to a local class's `List<String>` method, called unqualified from the class's own method                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09017` | `member-of-raw-supertype`                               | near miss: a raw `List` passed to `Box<E>`'s `List<E>` members and to `ArrayList`'s `addAll`, reached through, from and through `super(...)` of classes that name `Box` or `ArrayList` raw                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09017` | `member-of-raw-outer`                                   | near miss: a raw `List` passed to an inner class's `List<T>` method through `Out.Inn` and through `Inn` named in a static nested, an inner and a top-level class that `extends Out` raw                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J09017` | `qualified-member-class`                                | near miss: a `Mid.In` that extends `ArrayList<T>` passed to `Out<T>`'s `take(List<T>)` as a local, a parameter and a field in `Out<T>`'s body and in a sibling inner class, and through `Out<String>` from another class                                                                                                                                                                                                                                                                                                                                                                            |
| `J09017` | `subclass-qualified-member-class`                       | near miss: a `Mid.In` that extends `ArrayList<T>`, named `Sub.Mid.In`, `Wrap<String>.Mid.In` and `Swap<Integer, String>.Mid.In`, passed to `List<String>` and `List<List<String>>` parameters that its supertype matches                                                                                                                                                                                                                                                                                                                                                                            |
| `J09015` | `annotated-after-type-parameters`                       | near miss: a `T...` whose method has `@SafeVarargs` or `@SuppressWarnings("unchecked")` between its type parameters and its result                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J09010` | `member-class-of-raw-type`                              | `raw.Out.Mid.In`, `Out.Mid.In`, `Out.Mid` and `Out.Nest.Leaf` naming the generic `Out` or `Nest` raw, and `Mid` and `Mid.In` in a class that `extends Out` raw and in a class that imports `Mid`, each reported at its last `.` or at its name                                                                                                                                                                                                                                                                                                                                                      |
| `J09010` | `member-class-of-parameterized-type`                    | near miss: `Mid.In` in `Out<T>`'s body and in a sibling inner class, `Out<String>.Mid`, `Out<T>.Mid.In`, `Mid` in a class that `extends Out<String>`, and a member class of a static nested class that takes no arguments                                                                                                                                                                                                                                                                                                                                                                           |
| `J09010` | `argument-of-cast-or-pattern-type`                      | a raw `List` as a type argument of a cast's type and of `Map.Entry<String, List>`, and as the type of a type pattern in an `instanceof` and in a `case` label                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09010` | `raw-array-spelling-javac-accepts`                      | near miss: `List[]` in a cast, an `instanceof`, a class literal and an array constructor reference, and an intersection cast's raw `Comparable`                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09010` | `method-reference-searches-raw-type`                    | `List::size` meeting a `Function<List, Integer>` and `Base::isEmpty` filtering an `Optional` of a class that extends `Base<T>`, named raw, reported at the qualifier                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09010` | `method-reference-searches-parameterized-type`          | near miss: `List::size` and `java.util.List::size` meeting a `Function<List<String>, Integer>`, `Map.Entry::getKey`, `ArrayList::new` and the static `List::of`                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09011` | `raw-array-raw-supertype-or-bound`                      | `List[]` to `List<String>[]` and `Collection<String>[]`, a raw array field and its element, an array of a class that `extends ArrayList` raw, that class to `List<String>` and `Iterable<String>`, and type variables bounded by a raw `List` and a raw `ArrayList`                                                                                                                                                                                                                                                                                                                                 |
| `J09011` | `assignment-context`                                    | a raw value as an instance and a static field's initializer, an array initializer's element, a `return` value, and a lambda's expression and `return` result                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09011` | `invocation-argument`                                   | each raw argument of a call, a generic call, a `Map<K, V>` formal, a variable-arity element, a constructor and `this(...)`, reported at the argument; near miss: `<T> wide(List<? extends T>)`, whose `T` an unchecked invocation infers as `Object` from its arguments alone                                                                                                                                                                                                                                                                                                                       |
| `J09011` | `erased-invocation-result`                              | `Collections.unmodifiableList(raw)`, a generic `same(raw)` and `new HashSet<>(raw)` initializing a parameterized local, instance methods read through a raw receiver and through a class that `extends` its class raw, and `make(Inner.class)` whose `T` is the raw inner class, each at the `(` or `new`                                                                                                                                                                                                                                                                                           |
| `J09011` | `unbounded-formal-or-target`                            | near miss: a raw value to `List<? extends Object>` as a local's target and a formal, and `List::size` meeting a `Function<List<String>, Integer>`                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J09011` | `constructor-reference-result`                          | near miss: a collector built with `TreeMap::new` returned as a `NavigableMap<Integer, String>`, directly and through a generic call's lambda, because a constructor reference infers its class's arguments as a diamond does (JLS 15.13.1) and is never raw                                                                                                                                                                                                                                                                                                                                         |
| `J09011` | `anonymous-or-local-raw-supertype`                      | an anonymous class whose base type `Adapter` or `Predicate` is named raw passed as an argument and initializing a `Visitor<String>`, and a local class that `extends ArrayList` raw initializing a `List<String>`                                                                                                                                                                                                                                                                                                                                                                                   |
| `J09016` | `enum-constant`                                         | enum constants with one, two and no arguments for a constructor whose varargs element is `List<String>`, at the `(` of the arguments or the name                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09016` | `enum-constant-safe-varargs`                            | near miss: the same constants for a `@SafeVarargs` constructor, and a constant whose varargs element is `String`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09016` | `bound-receiver-or-lambda-argument`                     | `findAncestor(Unit.class)` called through a type variable bounded by `Node` and by `Node & Annotated<?>`, and `findAncestor(n -> n == ancestor, Node.class)`, whose lambda argument leaves one applicable member                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09017` | `raw-bound-or-poly-argument`                            | a class that `extends ArrayList` raw, type variables bounded by a raw `List` and a raw `ArrayList`, and a raw `List[]` passed to `List<String>` and `List<String>[]`, and `put(key, get(key))` whose inner unchecked `get` is erased, each also reporting `J09011` at the argument                                                                                                                                                                                                                                                                                                                  |
| `J09017` | `raw-callback-reduction`                                | raw types, raw supertypes, raw arrays, lambdas, and exact method references returning raw types trigger JLS §18.2.2 unchecked conversion during constraint reduction, reporting `J09017` and erasing the return type without duplicate `J09011` on lambda body results                                                                                                                                                                                                                                                                                                                              |
| `J09017` | `nested-raw-callback-ownership`                         | unchecked conversion inside a joined nested call's callback attributes `J09017` only to the nested call (not an enclosing bare-`T` `id`), passes its erased `List` to an enclosing `idList(List<U>)`, handles block, conditional, and poly-call lambda results, and keeps `J09011` on target-only `id(raw)` and assignment-context lambdas                                                                                                                                                                                                                                                          |
| `J09017` | `b2-unchecked-suppresses-target`                        | a ground-input callback reduces in B2 before return-target incorporation (B3), suppressing the return target and leaving `T` / `A` as `Object` (`J09017` plus `J08001` / `J06005`), while an open-input callback waits until after B3 so `B` takes the target `String` and only `J09017` fires                                                                                                                                                                                                                                                                                                      |
| `J09017` | `nested-propagation-and-erasure`                        | enclosing queued bounds drain under the enclosing owner (`second(raw, id("x"))`, `two(raw, id("x"))`), unchecked nested calls complete on their own and erase their instantiated return type (`id(pick(x -> raw, "a"))`, `idList(pickList(x -> raw, "a"))`, `id(pickTwo(x -> raw, y -> "a"))`), propagated nested calls stay clean on late-released callbacks (`id(late(x -> raw))`, `idList(late(x -> raw))`, `late2`, `sup`), and released callback incorporation charges enclosing bounds to the enclosing call (`bounded(lateT(x -> raw))`, `id(lateBounded(x -> raw))`, `id(lateT(x -> raw))`) |
| `J09011` | `local-class-member-class`                              | near miss: `Out<T>.In`'s `List<T>` field read through `Loc.In`, with a local `Loc extends Out<String>`, through an unqualified `In` in that class's body and in anonymous `Out<String>` and `Out<>` bodies, through `g.new In()` with `g` a diamond `Loc<>` of a local `Loc<X> extends Out<X>`, and `Out<T>.Node<U>`'s `List<U>` field read through `p.new Node<Integer>()`, as none is raw                                                                                                                                                                                                         |
| `J09011` | `local-class-member-class-raw`                          | `Out<T>.In`'s `List<T>` field, initializing a `List<String>`, read through `Loc.In`, `raw.new In()` and a `var` holding one, with a local `Loc<X> extends Out<X>` named raw, and through an unqualified `In` in a raw anonymous `new Out() {..}` body, reported at the `.`                                                                                                                                                                                                                                                                                                                          |
| `J09014` | `after-failed-parse`                                    | a `@SafeVarargs` parameter stored in a field, in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09015` | `after-failed-parse`                                    | an unannotated `T...` in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09015` | `anonymous-constructor-inherits-varargs`                | `new Box<String>() {}` and `new Plain<List<String>>() {}` over `@SafeVarargs` constructors taking `List<T>...` and `T...`, at the body's `{`; near miss: `new Plain<String>() {}`, whose element is reifiable                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09015` | `enum-constant-body-inherits-varargs`                   | an enum constant with a class body whose constructor takes `List<String>...`, at the constant's name                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09015` | `reported-at-first-parameter`                           | a constructor and a method with a receiver parameter whose `List<...>...` follows another parameter on an earlier line, at the first formal parameter's name (REQ-5794)                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J09010` | `raw-argument-of-inferred-variable-type`                | with `-Xlint:rawtypes`, a bare lambda parameter inferred `Spec<List>`, `List<List<List>>` and `List<? extends List>`, and a `var` enhanced `for` variable inferred `List<List>`, at the name or the `var` (REQ-5727)                                                                                                                                                                                                                                                                                                                                                                                |
| `J09010` | `inferred-variable-type-unchecked`                      | near miss: lambda parameters inferred `Class<List>`, `List[]`, raw `List` and `List<List<String>>`, a local `var` and a `var` enhanced `for` variable inferred `List<String>`                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09017` | `inferred-type-argument-meets-bound-unchecked`          | with `-Xlint:unchecked`, `Enum.valueOf(c, s)` with `c` a `Class<U>`, `U extends Enum` raw: `U` meets `T extends Enum<T>` only unchecked (REQ-5796); near miss: `E extends Enum<E>`                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J09012` | `erased-invocation-to-type-variable`                    | with `-Xlint:unchecked`, `(U) Enum.valueOf(c, s)`, the erased `Enum` cast to `U` (REQ-5796)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J09012` | `intersection-bounded-variable`                         | with `-Xlint:unchecked`, casts to `N extends Node & GenericNode<N>` from a variable, from `Node` and from `Object`, and to `N extends Node & Other` from `Node` (REQ-5729)                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09012` | `intersection-bounded-variable-checked`                 | near miss: an intersection-bounded `N` cast to itself and to each type of its bound                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J09012` | `inner-class-of-a-parameterized-outer`                  | `(U<Integer>.Sub) any` for a `Base<?>` and `(U<Integer>.Other<Integer>) b`, and as a near miss `(U<Integer>.Sub) wip` for a `Base<Integer>`, whose `Sub extends Base<T>` settles the enclosing class's `T` (REQ-5808)                                                                                                                                                                                                                                                                                                                                                                               |
| `J09013` | `constructor-of-raw-type`                               | with `-Xlint:unchecked`, `super(String.class)` and `super(i, "x")` through `extends Box` raw, `super(null, null)` through a raw `AbstractMap.SimpleEntry`, `new Box(String.class)` and `new Box(1, "x") {}` (REQ-5792)                                                                                                                                                                                                                                                                                                                                                                              |
| `J09013` | `constructor-of-parameterized-type`                     | near miss: `super(...)` through `extends Box<String>`, `this()`, a diamond, a typed creation, and a constructor taking a `String` through a raw type                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09016` | `anonymous-creation-ignores-superclass-safevarargs`     | the same anonymous class creations and enum constant, whose superclass constructor's `@SafeVarargs` doesn't reach the constructor the class declares                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09018` | `anonymous-interface-with-type-arguments`               | `new <Integer> Runnable() { ... }`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J09018` | `constructor-type-arguments-of-a-class`                 | near miss: constructor type arguments to a class with a generic constructor, with and without a class body, and an array creation without them                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09019` | `array-creation-with-type-arguments`                    | `new <Integer> Object[3]`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J09020` | `unchecked-instanceof-test`                             | an `Object` tested against `List<String>` with a pattern and against `Map<String, Integer>` without one                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `J09020` | `parameterized-operand`                                 | a `List<T>` tested against `ArrayList<String>`, beside a safe test against `ArrayList<T>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J09020` | `safe-instanceof-tests`                                 | near miss: an `Object` tested against `List<?>`, raw `ArrayList` and `String`, and a `Collection<String>` against `List<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09020` | `unadapted-enclosing-type-param-instanceof`             | near miss: a `Subscriber<T>` tested against `Inner<?>`, an inner class of the generic class that declares `T`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09001` | `type-selected-from-type-variable`                      | `class Holder<T> extends Base<T.Member>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J09001` | `static-member-type-selected-from-bounded-type-var`     | near miss: `F.Listener` in an `instanceof` and a cast, with `F extends BaseFilter` and `Listener` a member interface of `BaseFilter`                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09001` | `type-selected-in-local-class-supertype-clause`         | `T.Q` in a local class's `extends` clause, with `T extends Bound`; near miss: `T.Q` as a field type and in a member class's `extends`                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J09001` | `type-selected-in-own-supertype-clause`                 | `T.Q` in the `extends` clause of a class and an interface and the `implements` clause of a class that declare `T extends Bound`, where `Bound` declares `Q`                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J09001` | `type-selected-through-bound`                           | near miss: `T.Q` with `T extends Bound` and `Bound` declaring `Q`, in another type parameter's bound, a method's parameter and type parameter bound, a nested class's `extends` clause and a field                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J09001` | `method-type-var-shadows-same-named-type`               | near miss: `T.Z` in a method `<T extends Base>`, where `Base` declares `Z` and a top-level class `T` doesn't                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09001` | `type-var-shadows-inherited-member-type`                | near miss: `T.Z` in `C<T extends Base> extends S`, where `S`'s member class `T` declares no `Z` and `Base` declares `Z`, as a class's type variable shadows a member type the class only inherits                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J09001` | `declared-member-type`                                  | near miss: `T.class`, `T.run()` and `T.count` in `C<T>`, whose own member class `T` shadows the type variable                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `J09001` | `method-type-var-selected-in-local-and-anonymous-class` | near miss: `T.Z` in an anonymous class and in a local class inside a method `<T extends Base>`, where `Base` declares `Z`                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J09001` | `type-var-bounded-by-type-var`                          | near miss: `U.Z` in `C<T extends Base, U extends T>`, where `Base` declares `Z`, as `U` selects through its bound's bounds                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J09001` | `static-call-through-raw-enum-bound`                    | near miss: `T.valueOf(..)` with `T extends Enum`, which selects the static method `Enum.valueOf` through the bound                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J09001` | `static-member-through-bound`                           | near miss: a field, method, inherited member and member type (`T.Member.d`) of a bound, through a class's, a method's and a bounded variable, and an interface bound's static method                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09001` | `selection-through-bound-checked`                       | an instance member, a wrong argument, a mismatched type and an unreported exception through a bound report their own codes; a member no bound has, a member of the other namespace, a private member, and an interface static method of one of several bounds, report `J09001`                                                                                                                                                                                                                                                                                                                      |
| `J09001` | `member-absent-from-bound`                              | `T.absent()`, where no bound has a member of the name                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J09001` | `field-invoked`                                         | `T.fi()`, where the bound has only a field `fi`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09001` | `method-read-as-field`                                  | `T.im`, where the bound has only a method `im`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09001` | `private-method`                                        | `T.hidden()`, a private method of the bound                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J09001` | `private-field`                                         | `T.secret`, a private field of the bound                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J09001` | `interface-static-not-inherited`                        | `V.id()` with `V extends Bound & Named`, where `id` is a static method of the interface `Named`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09008` | `generic-inner-named-raw`                               | a cast to `Outer<?>.Inner` with `Inner<T>` an inner class                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J09008` | `parameterized-or-plain-inner`                          | near miss: casts to `Outer<?>.Inner<?>` and to `Outer<String>.Plain`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `J09008` | `member-class-of-generic-interface`                     | near miss: `Outer.Inner<String>` names a class the generic interface `Outer` declares, which is static                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J09010` | `record-pattern-that-infers-nothing`                    | with `-Xlint:rawtypes`, a raw `Measure<T extends Number>` pattern matching a `Shape<String>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J09010` | `record-pattern`                                        | near miss: with `-Xlint:rawtypes`, a raw generic record pattern in an `instanceof` and a `case`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `J09010` | `argument-of-class`                                     | a raw `Job` in `extends Factory<Job>`, in `List<Class<Job>>` and in `Class<? extends Job>`; near miss: `Class<Job>` and `Class<Job[]>` as a return, field, parameter and local type, whose outermost `Class` javac's `Check.Validator.visitTypeApply` validates without its raw check                                                                                                                                                                                                                                                                                                               |
| `J09010` | `annotated-constructor-reference`                       | near miss: `@CJ WeakReference::new` and `WeakReference::new` passed to a generic `func`: a constructor reference's qualifier infers its type arguments, annotated or not (JLS 15.13.1)                                                                                                                                                                                                                                                                                                                                                                                                              |
| `J09010` | `permits-clause`                                        | a raw `implements Comparable`, and as a near miss the generic `Shape.Open` named in `permits`, a clause that names classes (JLS 8.1.6, REQ-5816)                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J09010` | `beside-suppression-annotation`                         | a raw type beside or under an annotation that suppresses nothing there: another `SuppressWarnings` type, a neighbor's annotation; near miss: names given as constants, and annotations on a class that declares such a type, a record component and after type parameters                                                                                                                                                                                                                                                                                                                           |
| `J09021` | `raw-receiver-field`                                    | with `-Xlint:unchecked`, `box.value = "x"` on a raw `Box<T>` whose `value` is a `T`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `J09021` | `checked-assignments`                                   | near miss: the same field of a `Box<String>` and an `int` field of a raw `Box`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J09021` | `generic-local-class-this`                              | near miss: fields of generic local classes assigned and a method called through `this`, which has the class applied to its own type parameters (REQ-5697)                                                                                                                                                                                                                                                                                                                                                                                                                                           |

## Failure paths

| Code                        | Recovery                                                                                      |
| --------------------------- | --------------------------------------------------------------------------------------------- |
| `J09001`                    | type the selection `TypeKind::Error`; `quickfix` code action passes a `Class<T>` parameter    |
| `J09002`                    | resolve to the raw `Outer.StaticInner`                                                        |
| `J09003`                    | clamp the argument to its bound for downstream typing                                         |
| `J09004`                    | truncate or pad the argument list with `TypeKind::Error`, or fall back to the raw type        |
| `J09005`                    | drop the arguments and resolve the raw type                                                   |
| `J09006`                    | type the result as the raw element array                                                      |
| `J09007`                    | enter the class erased (non-generic)                                                          |
| `J09008`                    | treat the type as raw                                                                         |
| `J09009`                    | keep the first bound only                                                                     |
| `J09010`–`J09017`, `J09021` | emit the warning without altering resolution or expression typing                             |
| `J09018`, `J09019`          | drop the illegal constructor/array type arguments and continue typing the creation expression |
| `J09020`                    | type the `instanceof` expression as `boolean` and continue body typing                        |
