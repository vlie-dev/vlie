---
id: SPC-1580
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-5901, REQ-5902, REQ-5903, REQ-5904, REQ-5905]
---

# Kotlin context and receiver diagnostics (K07)

## Status

- **Descriptors in `kind.rs`:** 5 (`K07001`–`K07005`), all `Error`, all
  emitted, all with `Counterpart::Kotlinc`, with gold fixtures under
  `tests/diagnostics/kotlin/07-context-and-receivers/`.
- **Reserved cards:** 0.
- **Emitting crates:**
- `vlie-analysis-declarations-kotlin` (`semantic/receivers.rs`):
  `K07001`–`K07003`.
- `vlie-analysis-hir-kotlin` (`hir/outer_receivers.rs`): `K07004`.
- `vlie-inference-member-attribution` (`call.rs`),
  `vlie-inference-bodies` (`expr.rs`): `K07005`. The abstract selected
  member can also have omitted default arguments, which `K13012` reports
  independently.

## Scope

Theme `07` covers receiver availability in Kotlin: `this` and `super`
where no receiver or supertype scope exists, an ambiguous `super` across
multiple supertypes, an outer-class receiver reached from a non-`inner`
nested class, and a `super` access targeting an abstract member. It
defines five implemented codes, `K07001` through `K07005`, and no
reserved cards.

## Boundary

- `K07001` through `K07003` run as semantic-analysis checks in
  `vlie-analysis-declarations-kotlin` (`semantic/receivers.rs`).
  `K07001` and `K07002` inspect receiver-scope ancestry over the CST;
  `K07003` resolves types via `SemanticContext::resolve_type_ref_at` and
  inspects `vlie_inference_bodies::kotlin_super_candidates`, the rule
  inference also types an unqualified `super` by.
- `K07004` runs as a file-level HIR check (`HirFileCheck`) in
  `vlie-analysis-hir-kotlin` (`hir/outer_receivers.rs`). It resolves the
  names of each lowered body and reads inference results for the
  receivers of the lambdas around them, which a semantic-analysis check
  doesn't read (`SPC-0640`).
- `K07005` is a model by-product of `vlie-inference-bodies`'s selected
  member access walk (`walk/call.rs`, `walk/expr.rs`), which selects
  `K07005` for Kotlin or `J07005` for Java based on the source file's
  language. The compiler reports both `K07005` and `K13012` when an
  abstract member is called with an omitted default argument.
- Following `SPC-1500`'s sound-subset policy, each check prefers
  under-reporting over false positives on compiling Kotlin code and
  skips on uncertainty: a labeled `this@`, an enclosing lambda whose
  callee may supply a receiver, an unresolved supertype, an opaque
  bytecode supertype, or a name that binds nearer.

## Behaviour

Every descriptor in this theme has severity `Error` and carries
`Counterpart::Kotlinc` in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`.

| Code     | Descriptor                        | Level | Counterpart                                    | Stage             | Status  |
| -------- | --------------------------------- | ----- | ---------------------------------------------- | ----------------- | ------- |
| `K07001` | `KNoThis`                         | Error | `kotlinc["NO_THIS"]`                           | Semantic analysis | Emitted |
| `K07002` | `KSuperNotAvailable`              | Error | `kotlinc["SUPER_NOT_AVAILABLE"]`               | Semantic analysis | Emitted |
| `K07003` | `KAmbiguousSuper`                 | Error | `kotlinc["AMBIGUOUS_SUPER"]`                   | Semantic analysis | Emitted |
| `K07004` | `KInaccessibleOuterClassReceiver` | Error | `kotlinc["INACCESSIBLE_OUTER_CLASS_RECEIVER"]` | HIR analysis      | Emitted |
| `K07005` | `KAbstractMemberAccessedDirectly` | Error | `kotlinc["ABSTRACT_SUPER_CALL"]`               | Inference         | Emitted |

### K07001 NoThis

- Trigger: `KotlinNoThisCheck` flags an unlabeled `this` (`KT_THIS_EXPR`
  with no `KT_NAME_REF` child) whose ancestor chain contains no
  enclosing class, object, or anonymous object literal (`KT_CLASS_DECL`,
  `KT_OBJECT_DECL`, `KT_OBJECT_LITERAL`) and no extension function or
  property with a receiver type (`KT_RECEIVER_TYPE`). A labeled
  `this@Foo` and any `this` inside an enclosing lambda
  (`KT_LAMBDA_EXPR`) are skipped. (REQ-5901)
- Message:
  `"'this' is not defined in this context. Use 'this' inside a class, an object, or a function with a receiver."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/receivers.rs`);
  FIR `NO_THIS`.

### K07002 SuperNotAvailable

- Trigger: `KotlinSuperNotAvailableCheck` flags a `super.member`
  expression (`KT_SUPER_EXPR` acting as the receiver of a `KT_DOT_EXPR`)
  whose ancestor chain enters no class, object, or anonymous object
  literal through its body. A supertype-list expression runs in the
  enclosing receiver scope. Inside a class or object body, `super` is
  available through the implicit `Any` supertype; a bare `super` value
  is owned by `K01064`, as is a `super.` with no member after it, so the
  two never double-report. (REQ-5902)
- Message:
  `"No supertypes are accessible in this context. 'super' is only valid inside a class member that has a supertype."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/receivers.rs`);
  FIR `SUPER_NOT_AVAILABLE`.

### K07003 AmbiguousSuper

- Trigger: `KotlinAmbiguousSuperCheck` flags an unqualified `super.m`
  (no `<Type>` qualifier child on `KT_SUPER_EXPR`) inside a
  `KT_CLASS_DECL`, `KT_OBJECT_DECL`, or `KT_OBJECT_LITERAL` when two or
  more resolved direct supertypes of the selected classifier are
  candidates for it. The classifier is the innermost one entered through
  its body, or the named enclosing classifier selected by `super@Label`.
  Type annotations on direct supertypes preserve their candidacy.
  Qualified `super<Type>.m` and unresolved supertypes are skipped.
  (REQ-5903)
- Candidates: `vlie_inference_bodies::kotlin_super_candidates`, which
  follows FIR's `findTypesForSuperCandidates` and selects by name, not
  by argument types:
  - A lone supertype is the candidate, except for a call of `equals`,
    `hashCode` or `toString` with `Any`'s arity.
  - Of several supertypes holding the name, one that another of them
    extends is dropped.
  - A supertype's scope holds the functions and properties of the name
    (a property access reads properties alone, such an `Any` call
    functions alone) that it declares or inherits, private ones among
    them, without the static ones and those a subtype of their owner
    overrides. A function overrides one with the same parameter
    erasures, a property one of the same name, and a private declaration
    overrides none.
  - `java.lang.Object` stands for `Any`: of its members a class's scope
    holds `equals`, `hashCode` and `toString`, and an interface's none.
  - A class that delegates an interface (`: I by value`) implements each
    of its members.
  - A supertype whose scope holds an implementation is a candidate. An
    interface function without a body, an interface property without an
    accessor body, and an `abstract` member are not implementations.
  - With no implementing candidate, the declaring supertypes are the
    candidates. Such an `Any` call takes no interface this way, and with
    no candidate left it means `Any`.
  - A supertype whose hierarchy can't be read in full is no abstract
    candidate.
- Message:
  `"Multiple supertypes define '{0}'. Specify the intended supertype in angle brackets, e.g. 'super<Type>.{0}'."`
- Emission: semantic analysis
  (`crates/analysis/vlie-analysis-declarations-kotlin/src/semantic/receivers.rs`);
  FIR `AMBIGUOUS_SUPER`.

### K07004 InaccessibleOuterClassReceiver

- Trigger: `InaccessibleOuterClassReceiver` resolves each bare name a
  body reads, writes or calls (`Expr::Path` with one segment, and
  `Expr::Call` with no receiver): a call with
  `vlie_resolve::resolve_name_in_body`, and a name read or written with
  `vlie_resolve::resolve_kotlin_variable_in_body`, which takes no
  function (`SPC-0600`). It flags a name that resolves to instance
  methods or properties alone (neither `static`, `const`, nor
  `companion`), own or inherited, of a class around the innermost
  enclosing class that isn't `inner`. That class can be a class, an
  interface, an enum class or an object, and `inner` classes can stand
  inside it. The range is the name. (REQ-5904)
- For a name read or written, functions count nowhere in this check:
  neither as what the body can reach nor as what makes a class its
  holder. A call counts members of any kind.
- A name is skipped when anything the body can reach has it: a local or
  a parameter, a member of the class or its supertypes, a member of an
  implicit receiver as in `with(outer) { name }`, a companion object's
  member of any enclosing class, a declaration of the file's package or
  imports, or a classifier in scope. An object or a class answers a name
  read or written, and a class with a constructor, or an object or
  companion object with an `invoke`, answers a call. A name is also
  skipped when the outer class is an object, inside a companion object,
  when a nearer supertype cannot resolve in an incomplete workspace,
  when an implicit receiver isn't a class type, and in a lambda passed
  to a call or anonymous-object constructor that resolves to nothing. An
  extension or lambda receiver whose type nothing declares can have the
  name in an incomplete workspace, which skips it, and adds no binding
  in a complete one. The check shares the inference result and the
  unresolved lambda scopes across uses in one body. The
  `receivers_around_body` query holds the receivers outside the body's
  lambdas (`SPC-0120`), and `ImplicitReceivers::at` adds those of the
  lambdas around each use.
- Message:
  `"The outer class '{0}' of a non-inner class cannot be used as a receiver. Mark '{1}' as 'inner', or pass the outer instance explicitly."`
- Emission: HIR analysis
  (`crates/analysis/vlie-analysis-hir-kotlin/src/hir/outer_receivers.rs`);
  FIR `INACCESSIBLE_OUTER_CLASS_RECEIVER`.

### K07005 AbstractMemberAccessedDirectly

- Trigger: a selected method or property read or write through `super`
  has an abstract declaration and no implementation in the effective
  supertype scope. The scope reads inherited and binary declarations,
  matches method signatures, and accounts for delegated implementations.
  An incomplete hierarchy or unreadable signature produces no report.
  (REQ-5905)
- Message:
  `"Abstract member '{0}' cannot be accessed directly through 'super' — there is no implementation. Use a concrete implementation instead."`
- Emission: inference
  (`crates/infer/vlie-inference-invocation-checks/src/receiver_and_constructor_selection.rs`
  and `walk/expr.rs`); FIR `ABSTRACT_SUPER_CALL`.

### Conditions

The receiver rules have the following fixture coverage (`REQ-9433`).

| Code     | Condition                                     | Kind      | What the fixture shows                                                                                                |
| -------- | --------------------------------------------- | --------- | --------------------------------------------------------------------------------------------------------------------- |
| `K07001` | -                                             | binary    | The rule reads only the lexical receiver scope.                                                                       |
| `K07001` | -                                             | gate      | The receiver rule does not depend on a language level.                                                                |
| `K07001` | -                                             | unknown   | No symbol or type resolution is needed by the lexical scope check.                                                    |
| `K07001` | `anonymous-extension`                         | near-miss | An anonymous extension function supplies its own receiver.                                                            |
| `K07001` | `anonymous-object-receiver`                   | near-miss | An anonymous object supplies its own receiver.                                                                        |
| `K07001` | `class-receiver`                              | near-miss | A member has its enclosing class as dispatch receiver.                                                                |
| `K07001` | `extension-property-receiver`                 | near-miss | An extension property getter has its extension receiver.                                                              |
| `K07001` | `extension-receiver`                          | near-miss | A named extension function has an extension receiver.                                                                 |
| `K07001` | `labeled-extension`                           | near-miss | A labeled receiver identifies a local or top-level extension.                                                         |
| `K07001` | `lambda-receiver`                             | near-miss | A call supplies the expected receiver of a lambda.                                                                    |
| `K07001` | `object-receiver`                             | near-miss | A named object supplies its own receiver.                                                                             |
| `K07001` | `plain-function-block`                        | fires     | A plain function block reads this without a receiver.                                                                 |
| `K07001` | `plain-function-expression`                   | fires     | A plain expression-bodied function reads this without a receiver.                                                     |
| `K07001` | `receiver-scopes`                             | near-miss | Extension properties, objects, object expressions and receiver lambdas supply a receiver.                             |
| `K07001` | `syntax-recovery`                             | recovery  | Receiver checks still report after incomplete syntax elsewhere in the file.                                           |
| `K07001` | `top-level-property`                          | fires     | A top-level property initializer reads this without a receiver.                                                       |
| `K07002` | -                                             | binary    | The rule reads only the lexical receiver scope.                                                                       |
| `K07002` | -                                             | gate      | The receiver rule does not depend on a language level.                                                                |
| `K07002` | -                                             | unknown   | No symbol or type resolution is needed by the lexical scope check.                                                    |
| `K07002` | `implicit-any`                                | near-miss | An enclosing class makes super available through implicit Any.                                                        |
| `K07002` | `super-without-selector`                      | near-miss | A bare or incomplete super access belongs to the syntax diagnostic.                                                   |
| `K07002` | `syntax-recovery`                             | recovery  | Receiver checks still report after incomplete syntax elsewhere in the file.                                           |
| `K07002` | `top-level-function`                          | fires     | A top-level function selects a member through super.                                                                  |
| `K07002` | `top-level-property`                          | fires     | A top-level property initializer selects a member through super.                                                      |
| `K07002` | `anonymous-object-header`                     | fires     | the super reference in an anonymous object header                                                                     |
| `K07003` | -                                             | gate      | The receiver rule does not depend on a language level.                                                                |
| `K07003` | `abstract-base-concrete-interface`            | near-miss | A concrete default method wins over an abstract superclass declaration.                                               |
| `K07003` | `abstract-candidates`                         | fires     | Two supertypes declare the name without an implementation.                                                            |
| `K07003` | `any-member-arity`                            | near-miss | Any methods remain available through classes and interfaces.                                                          |
| `K07003` | `any-members-beside-binary-interface`         | binary    | An Any member is selected beside interfaces including a JDK interface.                                                |
| `K07003` | `any-over-abstract-interfaces`                | near-miss | Any methods ignore abstract interface redeclarations.                                                                 |
| `K07003` | `binary-concrete-candidate`                   | binary    | A concrete JDK superclass method competes with a source interface implementation.                                     |
| `K07003` | `class-and-interface`                         | fires     | Both a class and an interface implement the selected name.                                                            |
| `K07003` | `concrete-over-binary-interface`              | binary    | A source method wins over an abstract class-file interface member.                                                    |
| `K07003` | `concrete-superclass`                         | near-miss | A concrete superclass method takes precedence over an inherited abstract method.                                      |
| `K07003` | `default-past-inherited-abstract`             | near-miss | A single concrete implementation is selected even though a default argument is forbidden.                             |
| `K07003` | `delegation-and-override`                     | fires     | A delegated implementation competes with an overriding interface member.                                              |
| `K07003` | `diamond-reabstracted-other-concrete`         | near-miss | An abstract diamond branch loses to another concrete supertype.                                                       |
| `K07003` | `inherited-abstract-candidate`                | near-miss | An inherited abstract declaration loses to a concrete implementation.                                                 |
| `K07003` | `inherited-implementation`                    | near-miss | The selected implementation is inherited through an interface chain.                                                  |
| `K07003` | `inherited-private-members`                   | fires     | Inherited private declarations participate in the supertype scopes.                                                   |
| `K07003` | `jvm-object-only-member`                      | near-miss | A JVM Object method outside Any does not compete with an interface method.                                            |
| `K07003` | `member-specific-supertype`                   | near-miss | Different member names select the corresponding declaring supertype.                                                  |
| `K07003` | `more-specific-interface`                     | near-miss | A more specific interface provides the implementation of inherited members.                                           |
| `K07003` | `property-candidates`                         | fires     | Two interfaces implement the selected property.                                                                       |
| `K07003` | `property-ignores-function`                   | near-miss | Property access considers only properties of the same name.                                                           |
| `K07003` | `qualified-super`                             | near-miss | An explicit supertype qualifier disambiguates the call.                                                               |
| `K07003` | `redeclared-abstract-candidate`               | near-miss | An abstract override loses to the concrete interface implementation.                                                  |
| `K07003` | `single-concrete-over-abstract`               | near-miss | The only concrete implementation wins over abstract declarations.                                                     |
| `K07003` | `shared-generic-declaration`                  | near-miss | A concrete generic implementation satisfies the shared abstract signature through both direct supertypes.             |
| `K07003` | `single-declaring-supertype`                  | near-miss | Only one of the direct supertypes defines the selected member.                                                        |
| `K07003` | `sole-delegated-implementation`               | near-miss | Delegation supplies the sole concrete implementation.                                                                 |
| `K07003` | `subsumed-concrete-remaining-type`            | near-miss | An abstract subtype drops its supertype and the other concrete member supplies the type.                              |
| `K07003` | `syntax-recovery`                             | recovery  | Receiver checks still report after incomplete syntax elsewhere in the file.                                           |
| `K07003` | `two-interfaces`                              | fires     | Two interfaces implement the selected function.                                                                       |
| `K07003` | `unreadable-parameters`                       | fires     | The supertype candidates share a name despite unresolved parameter types.                                             |
| `K07003` | `unresolved-supertype`                        | unknown   | An unresolved direct supertype cannot establish another candidate.                                                    |
| `K07003` | `anonymous-object-body`                       | fires     | the super reference in an anonymous object body                                                                       |
| `K07003` | `concrete-superclass-over-abstract-interface` | near-miss | A concrete superclass property remains the unique implementation when an inherited interface declaration is abstract. |
| `K07004` | -                                             | gate      | The receiver rule does not depend on a language level.                                                                |
| `K07004` | `available-binding`                           | near-miss | A local, parameter, receiver, package member, companion or object binds the name.                                     |
| `K07004` | `binary-inherited-member`                     | binary    | The enclosing type inherits an instance method from a JDK class.                                                      |
| `K07004` | `classifier-binding`                          | near-miss | A nested, inherited, outer or file-level class or object in scope has the name.                                       |
| `K07004` | `companion-binding`                           | near-miss | An outer companion member supplies an accessible declaration.                                                         |
| `K07004` | `companion-constant`                          | near-miss | A nested class can read an outer companion constant.                                                                  |
| `K07004` | `constructor-parameter-scope`                 | fires     | An outer property is inaccessible outside the nested constructor parameter scope.                                     |
| `K07004` | `extension-receiver-binding`                  | near-miss | An extension receiver supplies the accessible member.                                                                 |
| `K07004` | `file-binding`                                | near-miss | A file declaration binds the name outside the enclosing class.                                                        |
| `K07004` | `implicit-receiver-binding`                   | near-miss | An explicit receiver passed to a receiver lambda supplies the name.                                                   |
| `K07004` | `incomplete-classpath`                        | unknown   | An incomplete workspace may acquire a nearer supertype binding.                                                       |
| `K07004` | `inner-class`                                 | near-miss | An inner class has access to an enclosing instance.                                                                   |
| `K07004` | `local-shadow`                                | near-miss | A local declaration binds the name before the outer member.                                                           |
| `K07004` | `local-statement-order`                       | fires     | The outer member is inaccessible before the nearer local binding enters scope.                                        |
| `K07004` | `nested-local-bindings`                       | near-miss | Loop, catch, when, destructuring, lambda and context parameters bind nearer.                                          |
| `K07004` | `object-singleton-binding`                    | near-miss | An enclosing object supplies its own instance.                                                                        |
| `K07004` | `outer-member-from-nested`                    | fires     | An instance member of an enclosing type is read, written or called across a non-inner boundary.                       |
| `K07004` | `outer-property-from-nested`                  | fires     | A nested initializer reads an enclosing instance property.                                                            |
| `K07004` | `property-beside-functions`                   | fires     | Functions of the same name cannot satisfy a bare property read.                                                       |
| `K07004` | `syntax-recovery`                             | recovery  | Receiver checks still report after incomplete syntax elsewhere in the file.                                           |
| `K07004` | `unresolved-name`                             | unknown   | A bare name that resolves to no declaration cannot establish an inaccessible outer member.                            |
| `K07004` | `unresolved-nearer-supertype`                 | fires     | An unresolved written supertype in a complete workspace contributes no binding.                                       |
| `K07004` | `unresolved-receiver`                         | fires     | An extension receiver of an unresolved type in a complete workspace contributes no binding.                           |
| `K07005` | -                                             | gate      | The receiver rule does not depend on a language level.                                                                |
| `K07005` | `abstract-property-read`                      | fires     | A super property read reaches an abstract inherited or interface property.                                            |
| `K07005` | `abstract-property-write`                     | fires     | A super property assignment reaches an abstract setter.                                                               |
| `K07005` | `abstract-redeclaration`                      | fires     | An abstract override redeclares a previously concrete member.                                                         |
| `K07005` | `binary-abstract-member`                      | binary    | A super call selects an abstract method in a JDK class.                                                               |
| `K07005` | `binary-concrete-member`                      | binary    | A concrete super call reaches a method in a JDK class.                                                                |
| `K07005` | `concrete-member-default-argument`            | near-miss | A concrete method is selected even when the omitted default is forbidden.                                             |
| `K07005` | `concrete-member-trailing-lambda`             | near-miss | A concrete member takes the trailing lambda in its final parameter.                                                   |
| `K07005` | `concrete-member`                             | near-miss | A direct supertype provides a concrete method implementation.                                                         |
| `K07005` | `concrete-property`                           | near-miss | A super property read and write reaches a concrete accessor.                                                          |
| `K07005` | `delegated-implementation`                    | near-miss | The selected interface declaration has a concrete implementation through class delegation.                            |
| `K07005` | `delegated-overload`                          | fires     | A concrete delegated overload does not implement a different selected abstract overload.                              |
| `K07005` | `direct-abstract-member`                      | fires     | A direct supertype declares an abstract method called through super.                                                  |
| `K07005` | `inapplicable-argument`                       | fires     | A selected abstract method still has no implementation when an argument has the wrong type.                           |
| `K07005` | `inherited-abstract-member`                   | fires     | The selected abstract method is inherited by a direct supertype.                                                      |
| `K07005` | `qualified-abstract-member`                   | fires     | A qualified super call explicitly selects an abstract member.                                                         |
| `K07005` | `reabstracted-direct-supertype`               | fires     | A direct subtype re-abstracts a concrete declaration, leaving no implementation.                                      |
| `K07005` | `recovery`                                    | recovery  | A direct abstract call leaves the declared signature usable by later expressions.                                     |
| `K07005` | `selected-overload`                           | fires     | The selected abstract method competes with a concrete overload of the same arity.                                     |
| `K07005` | `unresolved-supertype`                        | unknown   | An unresolved direct supertype cannot establish an abstract member.                                                   |

The receiver diagnostics have no evident automatic repair. `K07001` and
`K07002` require choosing the intended receiver or changing the scope.
`K07003` requires choosing a specific supertype. `K07004` requires
choosing whether the nested class holds an outer instance, and `K07005`
requires choosing a concrete implementation.

## Failure paths

- `K07001`, `K07002`, `K07004`: bind an error receiver and continue;
  sibling references keep resolving.
- `K07003`: the ambiguous `super` has the error type, so nothing else is
  reported on that access.
- `K07005`: resolves through the declared signature without poisoning
  the expression type.
- Under `SPC-1500`'s sound-subset policy, widening coverage to skipped
  cases (such as labeled receivers or bytecode supertypes) requires
  decidable backing models—classpath member tables, workspace module
  identity, constant evaluation, and HIR-level receiver and call
  inference—that introduce zero false positives against `kotlinc`.
