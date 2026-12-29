---
id: SPC-1580
artifact: spec
status: live
revised: 2026-12-29
states: [REQ-5901, REQ-5902, REQ-5903, REQ-5904, REQ-5905]
---

# Kotlin context and receiver diagnostics (K07)

## Status

- **Descriptors in `kind.rs`:** 5 (`K07001`–`K07005`), all `Error`, all
  emitted, all with `Counterpart::Kotlinc`, with 63 gold fixtures under
  `tests/diagnostics/kotlin/07-context-and-receivers/`, 24 of which fire
  a `K07*` code.
- **Reserved cards:** 0.
- **Emitting crates:**
- `vlie-analysis` (`semantic/kotlin/receivers.rs`): `K07001`–`K07003`.
- `vlie-analysis` (`hir/kotlin/outer_receivers.rs`): `K07004`.
- `vlie-infer` (`walk/call.rs`, using `method_is_abstract` in
  `walk/resolve.rs`): `K07005`.
  (`vlie-analysis/src/semantic/kotlin/inheritance.rs` references
  `K07005` only in comments to document that `K13012` defers abstract
  `super` calls to it.)

## Scope

Theme `07` covers receiver availability in Kotlin: `this` and `super`
where no receiver or supertype scope exists, an ambiguous `super` across
multiple supertypes, an outer-class receiver reached from a non-`inner`
nested class, and a `super` call targeting an abstract member. It
defines five implemented codes, `K07001` through `K07005`, and no
reserved cards.

## Boundary

- `K07001` through `K07003` run as semantic-analysis checks in
  `vlie-analysis` (`semantic/kotlin/receivers.rs`). `K07001` and
  `K07002` inspect receiver-scope ancestry over the CST; `K07003`
  resolves types via `SemanticContext::resolve_type_ref_at` and inspects
  `vlie_infer::kotlin_super_candidates`, the rule inference also types
  an unqualified `super` by.
- `K07004` runs as a file-level HIR check (`HirFileCheck`) in
  `vlie-analysis` (`hir/kotlin/outer_receivers.rs`). It resolves the
  names of each lowered body and reads inference results for the
  receivers of the lambdas around them, which a semantic-analysis check
  doesn't read (`SPC-0640`).
- `K07005` is a model by-product of `vlie-infer`'s shared call walk
  (`walk/call.rs`), which selects `K07005` for Kotlin or `J07005` for
  Java based on the source file's language. `K13012` defers abstract
  `super` calls entirely to `K07005`.
- Following `SPC-1500`'s sound-subset policy, each check prefers
  under-reporting over false positives on compiling Kotlin code and
  skips on uncertainty: a labeled `this@`, an enclosing lambda whose
  callee may supply a receiver, an unresolved supertype, an opaque
  bytecode supertype, or a name that binds nearer.

## Behaviour

Every descriptor in this theme has severity `Error` and carries
`Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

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
  (`crates/vlie-analysis/src/semantic/kotlin/receivers.rs`); FIR
  `NO_THIS`.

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
  (`crates/vlie-analysis/src/semantic/kotlin/receivers.rs`); FIR
  `SUPER_NOT_AVAILABLE`.

### K07003 AmbiguousSuper

- Trigger: `KotlinAmbiguousSuperCheck` flags an unqualified `super.m`
  (no `<Type>` qualifier child on `KT_SUPER_EXPR`) inside a
  `KT_CLASS_DECL`, `KT_OBJECT_DECL`, or `KT_OBJECT_LITERAL` when two or
  more resolved direct supertypes of the selected classifier are
  candidates for it. The classifier is the innermost one entered through
  its body, or the named enclosing classifier selected by `super@Label`.
  Qualified `super<Type>.m` and unresolved supertypes are skipped.
  (REQ-5903)
- Candidates: `vlie_infer::kotlin_super_candidates`, which follows FIR's
  `findTypesForSuperCandidates` and selects by name, not by argument
  types:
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
  (`crates/vlie-analysis/src/semantic/kotlin/receivers.rs`); FIR
  `AMBIGUOUS_SUPER`.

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
  implicit receiver (`vlie_infer::implicit_receivers_at`), as
  `with(outer) { name }` gives one, a companion object's member of any
  enclosing class, or a declaration of the file's package or imports. It
  is also skipped when the outer class is an object, inside a companion
  object, when a supertype of a class up to the innermost non-`inner`
  one doesn't resolve, when an implicit receiver isn't a class type, and
  in a lambda passed to a call that resolves to nothing.
- Message:
  `"The outer class '{0}' of a non-inner class cannot be used as a receiver. Mark '{1}' as 'inner', or pass the outer instance explicitly."`
- Emission: HIR analysis
  (`crates/vlie-analysis/src/hir/kotlin/outer_receivers.rs`); FIR
  `INACCESSIBLE_OUTER_CLASS_RECEIVER`.

### K07005 AbstractMemberAccessedDirectly

- Trigger: the call walk resolves a `super.member(...)` target and
  `method_is_abstract` (`crates/vlie-infer/src/walk/resolve.rs`)
  inspects the named source receiver type's own item-tree entry, finding
  at least one arity-compatible overload (accounting for `vararg`) and
  confirming every arity-compatible overload is `abstract`. An abstract
  member inherited from further up the hierarchy or reached through a
  bytecode receiver is not flagged. (REQ-5905)
- Message:
  `"Abstract function '{0}' cannot be called directly through 'super' — there is no implementation to call. Call a concrete implementation instead."`
- Emission: inference (`crates/vlie-infer/src/walk/call.rs`); FIR
  `ABSTRACT_SUPER_CALL`.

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
