---
id: SPC-1060
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-4203,
    REQ-4204,
    REQ-4205,
    REQ-4206,
    REQ-4207,
    REQ-4208,
    REQ-4209,
    REQ-4210,
    REQ-4211,
    REQ-4212,
    REQ-4214,
    REQ-4215,
    REQ-4217,
    REQ-4218,
    REQ-4219,
    REQ-4220,
    REQ-9738,
    REQ-4222,
  ]
---

# Java modifier and declaration-shape diagnostics (theme 02)

## Status

| Field                         | Value                                                                                                                                                                                                                                                                 |
| ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **17** descriptors (**16** `Error`, **1** `Warning`): `J02001`–`J02017`                                                                                                                                                                                               |
| Emitting crates               | `vlie-syntax-check-java` (`var.rs`, `params.rs`, `method.rs`, `modifier.rs`, `structure.rs`, `version_gates.rs`), `vlie-parser-java` (`declarations/04_class_body_and_members.rs`, `module_info.rs`), `vlie-analysis` (`semantic/java/lambda_params.rs` for `J02002`) |

All 17 descriptors in theme `02` have `Counterpart::Javac` mappings in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`, requirements in
force, and gold fixtures under
`tests/diagnostics/java/02-modifiers-and-declaration/`.

## Scope

Theme `02` covers Java modifier and declaration-shape diagnostics:
illegal modifier combinations and placements, method bodies that
disagree with a method's modifiers or enclosing interface, `var` misuse,
varargs parameter placement, and redundant `strictfp`. It defines 17
implemented codes (`J02001`–`J02017`). The whole-catalog contract lives
in `SPC-1000`.

## Boundary

- **CST validator and parser checks**: Most codes in theme `02` are CST
  validator checks over the finished, error-recovered tree in
  `crates/syntax/vlie-syntax-check-java/src/`. The Java parser stays
  permissive for well-bracketed illegal declaration forms (such as
  `abstract void f {}` or `var x[] = y;`) and leaves rejection to CST
  validator checks under `crates/syntax/vlie-syntax-check-java/src/` so
  the intact CST remains usable for navigation, hover, and later checks
  without parser-recovery damage, while keeping CST-decidable rules out
  of `vlie-analysis` so they require neither name resolution nor type
  inference. In addition, the parser emits `J02016` for body-less
  concrete methods (`04_class_body_and_members.rs`) and `J02008` for
  duplicate modifiers on module directives (`module_info.rs`),
  `InterfaceMethodBodyCheck` (`modifier.rs`) emits `J02016` for bodies
  on implicitly abstract interface methods, and
  `MixedLambdaAttributionCheck`
  (`crates/analysis/vlie-analysis-types-java/src/lambda_params.rs`)
  emits `J02002` for a `var` parameter inside a mixed-style lambda
  parameter list.
- **`var` release gate (JLS §3.9)**: `J02001`, `J02002`, and `J02003`
  apply from Java 10 on, so `VarCheck` reads the target `java_version`
  from `SyntaxContext`. Below release 10, `var` is an ordinary type name
  (`REQ-5260`), so `var a = x, b = y;` with a class `var` in scope is
  accepted. The parser reads every declarator of a local-variable
  declaration as a `DECLARATOR` regardless of release so the green tree
  stays release-independent. A try resource declares one variable, so a
  comma after a try resource reports `J01002`.
- **`var` precedence**: One `var` declaration emits at most one of
  `J02003`, for array brackets on the type or first declarator, and
  `J02001`, for multiple declarators, in that order. `javac`'s parser
  reports both at the type (`stage = Syntax`). `J02002` comes from
  attribution (`stage = Attribution`), which reads each declarator on
  its own and runs after a failed parse too, so every declarator without
  an initializer reports it at its name beside the other two and beside
  any earlier syntax error. `J02001` is checked once the second
  declarator is read, so a syntax error in that declarator hides it. The
  check moves javac's error mark back to `var` even then, as `J02003`'s
  does, so `VarCheck` reports `J01001` where no `;` follows a rejected
  declaration. A declarator whose name is missing reports it at the
  token that stands there, or at the recovered declarator's own range if
  no token follows it. An empty recovered range uses a missing-token
  point diagnostic. The first declarator with brackets after its name
  has an array type and reports no `J02002`.
- **Method bodies** follow the immediate declaration context.
  `MethodDeclCheck` reports `J02006` for an abstract class method with a
  body. An interface method with a body lacking `default`, `static`, and
  `private` receives only `J02016`, even with explicit `abstract` (JLS
  9.4.3). Annotation elements with bodies receive `J14004` (JLS 9.6.1).
  The parser reports `J02016` for concrete class methods and concrete
  interface methods missing bodies, including a method recovery left
  without one. Statements after a header without its `{` are the
  method's body, so it has one.
- **Severities and lint activation**: Every code in theme `02` has
  default severity `Error` except `J02017`, which has default severity
  `Warning` in `javac`'s `strictfp` lint category. `J02017` is enabled
  by default from Java 17 on via `vlie_salsa::check_enabled`, or at any
  release when the compilation passes `-Xlint:strictfp` / `-Xlint:all`
  or `[lint.rules]` enables `J02017`.

## Behaviour

| Code     | Name                              | Check and scope                                                                                                                            | Fires when                                                                                                                                                                                                                                                                                                                                                                                                                                                    | javac ref                                                                                  | Req                |
| -------- | --------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ | ------------------ |
| `J02001` | VarWithMultipleDeclarators        | `VarCheck` (`var.rs`), `LOCAL_VAR_DECL`                                                                                                    | from release 10, a `LOCAL_VAR_DECL` with a `VAR_TYPE` child and more than one `DECLARATOR`, unless its first `DECLARATOR` has trailing `DIMENSIONS` (`J02003`); emitted once on `VAR_TYPE`                                                                                                                                                                                                                                                                    | `compiler.err.restricted.type.not.allowed.compound`                                        | REQ-4218           |
| `J02002` | VarWithoutInitializer             | `VarCheck` (`var.rs`), `LOCAL_VAR_DECL`; `MixedLambdaAttributionCheck` (`vlie-analysis/src/semantic/java/lambda_params.rs`), `LAMBDA_EXPR` | from release 10, each `DECLARATOR` without `EQ` of a `LOCAL_VAR_DECL` with a `VAR_TYPE` child, on its name, except a first one with trailing `DIMENSIONS`; or a `var` parameter in a mixed-style lambda whose first parameter is not `var`                                                                                                                                                                                                                    | `compiler.err.cant.infer.local.var.type`                                                   | REQ-4219           |
| `J02003` | VarWithArrayNotation              | `VarCheck` (`var.rs`), `VAR_TYPE` / `LOCAL_VAR_DECL` / `FOR_EACH_STMT`                                                                     | from release 10, a `VAR_TYPE` inside an `ARRAY_TYPE` (on `ARRAY_TYPE`), a `LOCAL_VAR_DECL` whose first `DECLARATOR` has trailing `DIMENSIONS` (on the declaration), an enhanced `for` `var` variable with trailing `DIMENSIONS` (on the statement), or a lambda's `var` parameter with trailing `DIMENSIONS` (on the parameter)                                                                                                                               | `compiler.err.restricted.type.not.allowed.array`                                           | REQ-4220           |
| `J02004` | VarargNotLastParameter            | `VarargNotLastParameter` (`params.rs`), `PARAM_LIST` / `RECORD_HEADER`                                                                     | in a `PARAM_LIST` under `METHOD_DECL` or `CONSTRUCTOR_DECL`, or a `RECORD_HEADER` under `RECORD_DECL`, a `PARAM` or `RECORD_COMPONENT` holding `ELLIPSIS` followed by a non-vararg parameter or component; reported once over that varargs parameter or component                                                                                                                                                                                             | `compiler.err.varargs.must.be.last`                                                        | REQ-4203           |
| `J02005` | MultipleVarargParameters          | `MultipleVarargParameters` (`params.rs`), `PARAM_LIST` / `RECORD_HEADER`                                                                   | a second `PARAM` or `RECORD_COMPONENT` holding `ELLIPSIS` in a `PARAM_LIST` or `RECORD_HEADER`; emitted on the list or header and the scan stops                                                                                                                                                                                                                                                                                                              | `compiler.err.varargs.must.be.last`                                                        | REQ-4204           |
| `J02006` | AbstractMethodWithBody            | `MethodDeclCheck` (`method.rs`), `METHOD_DECL`                                                                                             | a class `MethodDecl` is `abstract` and `body` returns a block                                                                                                                                                                                                                                                                                                                                                                                                 | `compiler.err.abstract.meth.cant.have.body`                                                | REQ-4205           |
| `J02007` | NativeMethodWithBody              | `MethodDeclCheck` (`method.rs`), `METHOD_DECL`                                                                                             | a `MethodDecl` is `native` and `body` returns a block                                                                                                                                                                                                                                                                                                                                                                                                         | `compiler.err.native.meth.cant.have.body`                                                  | REQ-4206           |
| `J02008` | DuplicateModifier                 | `ModifierListCheck` (`modifier.rs`), `MODIFIER_LIST`; parser (`module_info.rs`)                                                            | a modifier keyword (including `default`) repeats in one `MODIFIER_LIST` (tracked in a `u16` bitset), `sealed` or `non-sealed` repeats there, or on a module directive                                                                                                                                                                                                                                                                                         | `compiler.err.repeated.modifier`                                                           | REQ-4207           |
| `J02009` | ConflictingModifiers              | `ModifierListCheck` (`modifier.rs`), `MODIFIER_LIST`                                                                                       | `conflict_kind` detects conflicting access modifiers, `abstract`+`final`, `final`+`volatile`, `sealed`/`non-sealed`/`final` conflicts, implicit `final` on an interface or `private`/`protected` on an interface member type, or method-only `abstract`+`static`, `abstract`+`private`, `default`+`static`/`private`/`abstract`, or `native`+`strictfp` at every release; the first conflict emits once                                                       | `compiler.err.illegal.combination.of.modifiers`                                            | REQ-4208           |
| `J02010` | ModifierNotAllowed                | `ModifierListCheck` (`modifier.rs`), `structure.rs`, `FeatureGateCheck` (`version_gates/features.rs`)                                      | a modifier forbidden by the JLS §8/§9 modifier table for the declaration's kind and context (including `default` outside interface methods), or below release 16, `static` on a member class of an inner class (`FeatureGateCheck`, `SPC-1480`)                                                                                                                                                                                                               | `compiler.err.mod.not.allowed.here`                                                        | REQ-4209           |
| `J02011` | ModifierOnLocalVariable           | `ModifierOnLocalVariable` (`modifier.rs`), `LOCAL_VAR_DECL`                                                                                | any direct modifier-keyword token or keyword in a child `MODIFIER_LIST` on a `LOCAL_VAR_DECL` other than `final`                                                                                                                                                                                                                                                                                                                                              | `compiler.err.class.method.or.field.expected`, `compiler.err.illegal.start.of.expr`        | REQ-4210           |
| `J02012` | AbstractNative                    | `ModifierListCheck` (`modifier.rs`), `MODIFIER_LIST`                                                                                       | `conflict_kind` maps `abstract`+`native` on a `METHOD_DECL` here instead of `J02009`                                                                                                                                                                                                                                                                                                                                                                          | `compiler.err.illegal.combination.of.modifiers`                                            | REQ-4211           |
| `J02013` | AbstractSynchronized              | `ModifierListCheck` (`modifier.rs`), `MODIFIER_LIST`                                                                                       | `conflict_kind` maps `abstract`+`synchronized` on a `METHOD_DECL` here                                                                                                                                                                                                                                                                                                                                                                                        | `compiler.err.illegal.combination.of.modifiers`                                            | REQ-4212           |
| `J02014` | AbstractStrictfp                  | `ModifierListCheck` (`modifier.rs`), `MODIFIER_LIST`                                                                                       | `abstract`+`strictfp` on a `METHOD_DECL` at every release                                                                                                                                                                                                                                                                                                                                                                                                     | `compiler.err.illegal.combination.of.modifiers`                                            | REQ-1994           |
| `J02015` | CatchParameterWithIllegalModifier | `CatchParameterWithIllegalModifier` (`modifier.rs`), `CATCH_CLAUSE`                                                                        | a keyword other than `final` in a catch clause's `MODIFIER_LIST`; annotations are unaffected                                                                                                                                                                                                                                                                                                                                                                  | `compiler.err.mod.not.allowed.here`                                                        | REQ-4214           |
| `J02017` | JRedundantStrictfp                | `RedundantStrictfp` (`modifier.rs`), `MODIFIER_LIST` (`Warning`, `lint = "strictfp"`)                                                      | a declaration that may carry `strictfp` carries it when target `java_version >= 17`, or when `-Xlint:strictfp`/`-Xlint:all` or `[lint.rules]` enables `J02017`; reported at a method's name or a type declaration's introducing keyword                                                                                                                                                                                                                       | `compiler.warn.strictfp`                                                                   | REQ-4217, REQ-4217 |
| `J02016` | IllegalMethodBody                 | parser (`04_class_body_and_members.rs`) and `InterfaceMethodBodyCheck` (`modifier.rs`)                                                     | a class method that is neither `abstract` nor `native`, or an interface method that is `default`, `static`, or `private`, lacks a body; or an interface method that is neither `default`, `static`, nor `private` has a body (JLS §9.4.3); a header that recovery ends early, at a parameter followed by neither `,` nor `)`, or a token between the header and the missing body, leaves the method without one, reported at its name beside the syntax error | `compiler.err.missing.meth.body.or.decl.abstract`, `compiler.err.intf.meth.cant.have.body` | REQ-4215           |

### The modifier table

Every Java modifier and modifier combination the JLS forbids for a
declaration kind and context is reported (`REQ-9738`). One static table
in `crates/syntax/vlie-syntax-check-java/src/modifier.rs`
(`allowed_modifiers`) is keyed by declaration kind (class, interface,
enum, record, annotation interface, constructor, method, field,
parameter, record component, type pattern, unnamed pattern, record
pattern) and context (`TopLevel`, `ClassMember`, `EnumMember`,
`InterfaceMember`, `AnnotationMember`, `Local`). Each row lists the
allowed modifiers under JLS §8 and §9, and `ModifierListCheck` reads it
inside the per-file `syntax_diagnostics` query. Disallowed modifiers
report `J02010`, and forbidden combinations report `J02009` (or
`J02012`–`J02014`).

A type pattern declares a local variable (JLS §14.30.1) and takes only
`final`, and an unnamed pattern uses the same row; a record pattern
takes no modifier (`final` reports `J02010`). Because a member type of
an interface is implicitly `public` (JLS §9.5) and an interface is
implicitly `abstract` (JLS §9.1.1.1), `private`/`protected` on an
interface member type and `final` on an interface report `J02009`.
Modifiers on an enum constant are syntax errors; modifiers on a record
component report `J14020`; a block statement starting with `static`
reports `J01028` (a local class cannot be `static`, JLS §14.3), whereas
a later `static` among a local class's modifiers reports `J02010`.

`J02009` and `J02010` span the offending modifier token and record
`javac`'s anchor position in `Diagnostic::reported_at`: the method,
constructor, field, or catch-parameter name, the keyword introducing a
type declaration (`class` for a `static` member class of an inner class
below Java 16), a type pattern's type (`var` in `Box(@A static var v)`),
an unnamed pattern's `_`, or a record pattern's first modifier. `J02015`
records the catch parameter's name, and parser-emitted `J02016` records
the method's name.

`VarargNotLastParameter` locates the last fixed-arity parameter once,
then examines the preceding parameters in source order. The pass is
linear in the parameter list and reports each offending varargs
parameter once.

### Messages

- `J02001`:
  `"'var' can declare only one variable. Split this into separate declarations, e.g. 'var x = 1; var y = 2;'."`
- `J02002`:
  `"'var' needs an initializer to infer the type from. Add '= <expression>', or replace 'var' with an explicit type."`
- `J02003`:
  `"'var' cannot be combined with array brackets. Use an explicit array type such as 'int[]', or let 'var' infer the type from the right-hand side."`
- `J02004`:
  `"A varargs ('...') parameter must come last. Move the parameter before the varargs parameter, or make the varargs parameter the final one."`
- `J02005`:
  `"A method or constructor can have at most one varargs parameter. Remove the extra '...', changing that parameter to an array type if needed."`
- `J02006`:
  `"An abstract method cannot have a body. Remove the body, or drop 'abstract' and keep the implementation."`
- `J02007`:
  `"A native method cannot have a body — its implementation comes from JNI. Remove the body, or drop 'native'."`
- `J02008`:
  `"This modifier appears more than once. Remove the redundant occurrence."`
- `J02009`:
  `"These modifiers conflict (e.g. 'public' with 'private'). Keep only one of them."`
- `J02010`:
  `"This modifier is not allowed on this kind of declaration. Remove it, or change the declaration."`
- `J02011`:
  `"Local variables take only 'final' and annotations — visibility modifiers like 'public' are not allowed here. Remove the modifier."`
- `J02012`:
  `"A method cannot be both 'abstract' (no body) and 'native' (body supplied by JNI). Remove one of the modifiers."`
- `J02013`:
  `"A method cannot be both 'abstract' (no body) and 'synchronized' (acquires a monitor). Remove one of the modifiers."`
- `J02014`:
  `"A method cannot be both 'abstract' and 'strictfp'. Remove one of the modifiers ('strictfp' has been deprecated since Java 17)."`
- `J02015`:
  `"A catch parameter takes only 'final' and annotations. Remove the unsupported modifier."`
- `J02016`:
  `"This method's body is missing or its presence contradicts its modifiers. Abstract and interface methods must not have a body; non-abstract methods must have one."`
- `J02017`:
  `"'strictfp' has no effect: from Java 17 on, every floating-point expression is evaluated strictly. Remove it."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                          | What the fixture shows                                                                                                                                                     |
| -------- | -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J02001` | `two-declarators`                                  | `var` declares two variables in one statement                                                                                                                              |
| `J02001` | `three-or-more-declarators`                        | `var` declares three or more variables, reported once at `var`                                                                                                             |
| `J02001` | `for-init-declarators`                             | a basic `for` statement's `var` initializer declares two variables                                                                                                         |
| `J02001` | `reported-at-var`                                  | a `var` declaration of two variables spans three lines, and the code is reported on the line of `var`, not of the comma                                                    |
| `J02001` | `beside-missing-initializers`                      | `var j, k;` reports `J02001`, and `J02002` at each of the two names                                                                                                        |
| `J02001` | `beside-later-stage-errors`                        | `var` declarations of two variables beside a type mismatch and an unresolved name, which are reported too                                                                  |
| `J02001` | `var-type-name-below-release-10`                   | near miss: a local and a `for` initializer each declare two variables of type `var` at release 9 with a class `var` declared                                               |
| `J02001` | `syntax-error-in-declarators`                      | near miss: `var a = 1, ;`, where javac's missing name after the comma comes first and hides the check                                                                      |
| `J02001` | `syntax-error-in-later-initializer`                | near miss: `var a = 1, b = 1 + ;`, where javac's syntax error in the second initializer hides the check                                                                    |
| `J02001` | `after-earlier-syntax-error`                       | `var a = 1, b;` on the line after a syntax error, starting at a smaller column, reported because its offset is later                                                       |
| `J02001` | `after-syntax-error-on-its-line`                   | `int x = 1 + ; var a = 1, b;` on one line, reported after the syntax error before it                                                                                       |
| `J02001` | `validator-syntax-error-in-initializer`            | near miss: `new int[][2]` and `case 1, default` in the second initializer, syntax errors of javac's parser that hide the check                                             |
| `J02001` | `ordinary-parser-error-in-initializer`             | a repeated modifier in the second initializer, an ordinary error of javac's parser, which hides nothing                                                                    |
| `J02001` | `annotated-type-brackets`                          | `var @TA [] a = null, b = null;`                                                                                                                                           |
| `J02001` | `brackets-after-a-later-name`                      | `var h = 1, i[] = {2};`                                                                                                                                                    |
| `J02001` | `before-a-missing-semicolon`                       | `var a = 1, b = 2` with no `;`, in a statement and in a `for` header, which reports `J01001` too                                                                           |
| `J02001` | `check-in-later-initializer`                       | near miss: `var a = 1, b = new int[];`, where `J01079` comes first and hides the check                                                                                     |
| `J02002` | `local-without-initializer`                        | a `var` local has no initializer                                                                                                                                           |
| `J02002` | `var-type-name-below-release-10`                   | near miss: `var x;` at release 9 with a class `var` declared                                                                                                               |
| `J02002` | `after-failed-parse`                               | `var c;` after `var a = 1, b;`, whose `J02001` fails the parse, and javac still reports `var c` past it                                                                    |
| `J02002` | `var-lambda-parameter-after-a-typed-one`           | `(int x, var y) -> x + y`, whose `var` has no target to infer from                                                                                                         |
| `J02003` | `brackets-after-name`                              | brackets follow the name a `var` local declares                                                                                                                            |
| `J02003` | `multi-dimension-brackets-after-name`              | two bracket pairs follow the name a `var` local declares                                                                                                                   |
| `J02003` | `var-array-element-type`                           | `var[]` is the declared type                                                                                                                                               |
| `J02003` | `hides-several-declarators`                        | `var h[] = {1}, i = 2;` and `var j[], k;` report `J02003` and no `J02001`                                                                                                  |
| `J02003` | `beside-later-stage-errors`                        | `var a[] = {1};` beside a type mismatch and an unresolved name, which are reported too                                                                                     |
| `J02003` | `var-type-name-below-release-10`                   | near miss: `var[] all` and `var each[]` at release 9 with a class `var` declared                                                                                           |
| `J02003` | `lambda-parameter-brackets-after-name`             | `(var first[], var second) -> second`, reported over the parameter                                                                                                         |
| `J02003` | `reported-before-later-syntax-error`               | `var a[] = {1}, ;`, reported beside the missing name, because javac reports the brackets before it reads the next declarator                                               |
| `J02003` | `annotated-pair-after-brackets`                    | `var b [] @TA [] = null;`                                                                                                                                                  |
| `J02003` | `brackets-after-an-annotated-pair`                 | `var @TA [] a [] = null;`                                                                                                                                                  |
| `J02003` | `brackets-hide-missing-initializer`                | `var a[];`                                                                                                                                                                 |
| `J02003` | `for-each-brackets-after-name`                     | `for (var x[] : xs)` with brackets after the enhanced `for` variable name                                                                                                  |
| `J02004` | `fixed-after-vararg-in-method`                     | a method parameter follows a varargs parameter                                                                                                                             |
| `J02004` | `fixed-after-vararg-in-constructor`                | a constructor parameter follows a varargs parameter                                                                                                                        |
| `J02004` | `fixed-after-vararg-in-record`                     | a record component follows a varargs record component                                                                                                                      |
| `J02005` | `two-varargs`                                      | a method declares two varargs parameters                                                                                                                                   |
| `J02005` | `two-varargs-in-record`                            | a record header declares two varargs components                                                                                                                            |
| `J02006` | `abstract-method-with-body`                        | an `abstract` method has a block body                                                                                                                                      |
| `J02006` | `after-failed-parse`                               | an `abstract` method with a body in a file whose parse failed, which javac reports past the parse error                                                                    |
| `J02007` | `native-method-with-body`                          | a `native` method has a block body                                                                                                                                         |
| `J02007` | `after-failed-parse`                               | a `native` method with a body in a file whose parse failed, which javac reports past the parse error                                                                       |
| `J02008` | `repeated-on-method`                               | a method repeats a modifier                                                                                                                                                |
| `J02008` | `repeated-on-field`                                | a field repeats a modifier                                                                                                                                                 |
| `J02008` | `repeated-on-class`                                | a class repeats a modifier                                                                                                                                                 |
| `J02008` | `repeated-on-pattern`                              | a type pattern, explicitly typed and `var`, and an unnamed pattern repeat `final`                                                                                          |
| `J02008` | `repeated-on-lambda-parameter`                     | typed and `var` lambda parameters repeat `final`                                                                                                                           |
| `J02008` | `single-final-on-lambda-parameter`                 | near miss: typed and `var` lambda parameters carry a single `final`                                                                                                        |
| `J02008` | `beside-later-stage-errors`                        | `final final int y` beside a type mismatch, which is reported too                                                                                                          |
| `J02008` | `repeated-contextual-modifier`                     | `sealed sealed` and `non-sealed non-sealed`, which the lexer reads as identifiers; near miss: one of each, and `non-sealed` as a subtraction                               |
| `J02008` | `repeated-default-on-interface-method`             | an interface method repeats `default`                                                                                                                                      |
| `J02009` | `two-access-modifiers`                             | a method is both `public` and `private`                                                                                                                                    |
| `J02009` | `abstract-final-method`                            | a method is both `abstract` and `final`                                                                                                                                    |
| `J02009` | `abstract-static-method`                           | a method is both `abstract` and `static`                                                                                                                                   |
| `J02009` | `abstract-private-method`                          | a method is both `abstract` and `private`                                                                                                                                  |
| `J02009` | `final-volatile-field`                             | a field is both `final` and `volatile`                                                                                                                                     |
| `J02009` | `final-interface`                                  | an interface, implicitly `abstract`, is `final`                                                                                                                            |
| `J02010` | `field-modifier-on-method`                         | a method is `transient` or `volatile`                                                                                                                                      |
| `J02010` | `method-modifier-on-field`                         | a field is `native`                                                                                                                                                        |
| `J02010` | `public-enum-constructor`                          | an enum's constructor is `public`                                                                                                                                          |
| `J02010` | `modifier-on-module`                               | a module declaration is `public`, reported at its `module` word                                                                                                            |
| `J02010` | `modifier-on-open-module`                          | an `open` module declaration is `final` after an annotation                                                                                                                |
| `J02010` | `modifier-on-misplaced-module`                     | a module declaration in a file not named `module-info.java` is `public`; javac reports only the modifier there                                                             |
| `J02010` | `protected-interface-method`                       | an interface method is `protected`                                                                                                                                         |
| `J02010` | `class-only-modifier-on-interface-method`          | an interface method is `native` or `synchronized`                                                                                                                          |
| `J02010` | `type-and-constructor-declarations`                | a top-level `private` class, a `transient` member class, a `synchronized` member interface, a `final` enum, an `abstract` record, and a `static` and a `final` constructor |
| `J02010` | `type-pattern-keyword`                             | a type pattern is `static`, `private` or `transient`, top level and in a record pattern                                                                                    |
| `J02010` | `final-record-pattern`                             | a record pattern is `final`, top level, nested and in a case label                                                                                                         |
| `J02010` | `unnamed-pattern-keyword`                          | an unnamed pattern is `static`                                                                                                                                             |
| `J02010` | `final-pattern-variable`                           | near miss: type patterns and unnamed patterns are `final`, in `instanceof` and in case labels                                                                              |
| `J02010` | `static-class-in-inner-class-below-release-16`     | a `static` member class of an inner class at release 15, which only release 16 allows (JEP 395)                                                                            |
| `J02010` | `after-failed-parse`                               | a `volatile` method in a file whose parse failed, which javac reports past the parse error                                                                                 |
| `J02010` | `abstract-enum`                                    | `abstract enum F { A }`                                                                                                                                                    |
| `J02010` | `private-interface-field`                          | a `private` field in an interface                                                                                                                                          |
| `J02010` | `default-on-class-method`                          | a class method carries `default`                                                                                                                                           |
| `J02009` | `type-declaration-combinations`                    | an `abstract final` top-level and local class, and a `private public` member class                                                                                         |
| `J02009` | `interface-member-type-access`                     | a member class or interface of an interface is `private` or `protected`, against its implicit `public` (JLS 9.5)                                                           |
| `J02009` | `after-failed-parse`                               | `public private` on a field in a file whose parse failed, which javac reports past the parse error                                                                         |
| `J02011` | `access-modifier-on-local`                         | a local variable has an access modifier                                                                                                                                    |
| `J02011` | `final-local`                                      | near miss: a local variable is `final`                                                                                                                                     |
| `J02012` | `abstract-native-method`                           | a class method is both `abstract` and `native`                                                                                                                             |
| `J02013` | `abstract-synchronized-method`                     | a class method is both `abstract` and `synchronized`                                                                                                                       |
| `J02014` | `abstract-strictfp-method`                         | a class method is both `abstract` and `strictfp`                                                                                                                           |
| `J02009` | `native-strictfp-method`                           | a native method is `strictfp` at releases 8 and 17                                                                                                                         |
| `J02015` | `access-modifier-on-catch-parameter`               | a catch parameter has an access modifier                                                                                                                                   |
| `J02015` | `transient-on-catch-parameter`                     | a catch parameter is `transient`                                                                                                                                           |
| `J02015` | `final-catch-parameter`                            | near miss: a catch parameter is `final`                                                                                                                                    |
| `J02016` | `concrete-method-without-body`                     | a method of a concrete class has no body and is neither `abstract` nor `native`                                                                                            |
| `J02016` | `concrete-method-in-abstract-class`                | a method of an abstract class has no body and is not `abstract`                                                                                                            |
| `J02016` | `interface-abstract-method-with-body`              | an interface method that is neither `default`, `static` nor `private` has a body                                                                                           |
| `J02016` | `default-static-and-private-interface-bodies`      | near miss: `default`, `static` and `private` interface methods have bodies                                                                                                 |
| `J02016` | `abstract-native-or-interface-method-without-body` | near miss: an `abstract`, a `native` and an interface method have no body                                                                                                  |
| `J02016` | `after-failed-parse`                               | a method with no body in a class, in a file whose parse failed, which javac reports past the parse error                                                                   |
| `J02016` | `concrete-interface-method-without-body`           | a `default`, `static` or `private` interface method has no body                                                                                                            |
| `J02016` | `nested-type-decides-the-body`                     | a method with no body in a class nested in an interface or an annotation interface                                                                                         |
| `J02017` | `strictfp-on-type-declaration`                     | a class, an interface, an enum, a record and an annotation interface are `strictfp`                                                                                        |
| `J02017` | `strictfp-on-method`                               | a class method and an interface `default` method are `strictfp`                                                                                                            |
| `J02017` | `below-release-17`                                 | near miss: the same declarations with release 16                                                                                                                           |
| `J02017` | `below-release-17-lint-on`                         | a `strictfp` class, method and member interface at release 11 with `-Xlint:strictfp`                                                                                       |
| `J02017` | `after-failed-parse`                               | a `strictfp` method with `-Xlint:strictfp` in a file whose parse failed, which javac reports past the parse error                                                          |

## Failure paths

- **Stage gating (`SPC-0480`)**: `J02001`, `J02003`, `J02004`, `J02005`,
  `J02008`, `J02011`, and `J02015` belong to `javac`'s `Syntax` or
  `Parser` stage, so a Java file with any of them keeps only lexer and
  parser findings. All other theme `02` codes belong to `javac`'s
  `Attribution` stage and are hidden on a failed parse. `J02001` is
  reported after reading the declaration's declarators, so a syntax
  error inside them at a later offset than `var` hides it (`SPC-0240`).
- **Non-mutating CST walk (`REQ-1273`)**: CST validator checks
  (`J02001`–`J02015`, `J02016` interface bodies, and `J02017`) append
  diagnostics without mutating the tree, and the single pre-order walk
  continues over the whole tree.
- **Method recovery (`J02016`)**: The member is entered with its
  declared signature; a body-less concrete method acts as an abstract
  stub and an illegal interface-method body is ignored for signature
  resolution so references continue to resolve.
