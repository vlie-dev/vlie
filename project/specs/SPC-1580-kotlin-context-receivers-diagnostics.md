---
id: SPC-1580
artifact: spec
status: live
revised: 2026-12-19
states: [REQ-5901, REQ-5902, REQ-5903, REQ-5904, REQ-5905]
---

# Kotlin context and receiver diagnostics (K07)

## Status

- **Descriptors in `kind.rs`:** 5 (`K07001`–`K07005`), all `Error`, all
  emitted, all with `Counterpart::Kotlinc`, with 22 gold fixtures under
  `tests/diagnostics/kotlin/07-context-and-receivers/`, 9 of which fire
  a `K07*` code.
- **Reserved cards:** 0.
- **Emitting crates:**
- `vlie-analysis` (`semantic/kotlin/receivers.rs`): `K07001`–`K07004`.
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

- `K07001` through `K07004` run as semantic-analysis checks in
  `vlie-analysis` (`semantic/kotlin/receivers.rs`). `K07001` and
  `K07002` inspect receiver-scope ancestry over the CST; `K07003` and
  `K07004` resolve types via `SemanticContext::resolve_type_ref_at` and
  inspect `vlie_def::type_decl` / `members_by_name`.
- `K07005` is a model by-product of `vlie-infer`'s shared call walk
  (`walk/call.rs`), which selects `K07005` for Kotlin or `J07005` for
  Java based on the source file's language. `K13012` defers abstract
  `super` calls entirely to `K07005`.
- Following `SPC-1500`'s sound-subset policy, each check prefers
  under-reporting over false positives on compiling Kotlin code and
  skips on uncertainty: a labeled `this@`, an enclosing lambda whose
  callee may supply a receiver, an unresolved supertype, a nested class
  with explicit supertypes, an opaque bytecode supertype, or a name that
  binds nearer.

## Behaviour

Every descriptor in this theme has severity `Error` and carries
`Counterpart::Kotlinc` in `crates/vlie-common/src/diagnostics/kind.rs`.

| Code     | Descriptor                        | Level | Counterpart                                    | Stage             | Status  |
| -------- | --------------------------------- | ----- | ---------------------------------------------- | ----------------- | ------- |
| `K07001` | `KNoThis`                         | Error | `kotlinc["NO_THIS"]`                           | Semantic analysis | Emitted |
| `K07002` | `KSuperNotAvailable`              | Error | `kotlinc["SUPER_NOT_AVAILABLE"]`               | Semantic analysis | Emitted |
| `K07003` | `KAmbiguousSuper`                 | Error | `kotlinc["AMBIGUOUS_SUPER"]`                   | Semantic analysis | Emitted |
| `K07004` | `KInaccessibleOuterClassReceiver` | Error | `kotlinc["INACCESSIBLE_OUTER_CLASS_RECEIVER"]` | Semantic analysis | Emitted |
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
  whose ancestor chain contains no enclosing class, object, or anonymous
  object literal. Inside any class or object, `super` is available
  through the implicit `Any` supertype; a bare `super` value is owned by
  `K01064`, so the two never double-report. (REQ-5902)
- Message:
  `"No supertypes are accessible in this context. 'super' is only valid inside a class member that has a supertype."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/receivers.rs`); FIR
  `SUPER_NOT_AVAILABLE`.

### K07003 AmbiguousSuper

- Trigger: `KotlinAmbiguousSuperCheck` flags an unqualified `super.m`
  (no `<Type>` qualifier child on `KT_SUPER_EXPR`) inside a
  `KT_CLASS_DECL` or `KT_OBJECT_DECL` when two or more resolved direct
  supertypes in the explicit supertype list have a bounded supertype
  closure (depth `< 16`) declaring a member named `m`. The `Object`
  superclass of an interface isn't counted. Qualified `super<Type>.m`,
  unresolved supertypes, and fewer than two resolved matches are
  skipped. (REQ-5903)
- Message:
  `"Multiple supertypes define '{0}'. Specify the intended supertype in angle brackets, e.g. 'super<Type>.{0}'."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/receivers.rs`); FIR
  `AMBIGUOUS_SUPER`.

### K07004 InaccessibleOuterClassReceiver

- Trigger: `KotlinInaccessibleOuterClassReceiverCheck` flags a bare name
  (`KT_NAME_EXPR`) inside a nested, non-`inner` `KT_CLASS_DECL` whose
  direct enclosing declaration is an outer `KT_CLASS_DECL` when the name
  resolves to an instance method or property (neither `static`, `const`,
  nor `companion`) of that source-declared outer class and binds to
  nothing nearer (function parameter, lambda parameter, enclosing block
  local property, own nested-class member, or same-file top-level
  declaration). An `inner` class or a nested class declaring any
  explicit supertype is skipped. (REQ-5904)
- Message:
  `"The outer class '{0}' of a non-inner class cannot be used as a receiver. Mark '{1}' as 'inner', or pass the outer instance explicitly."`
- Emission: semantic analysis
  (`crates/vlie-analysis/src/semantic/kotlin/receivers.rs`); FIR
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
- `K07003`: binds to the first matching supertype.
- `K07005`: resolves through the declared signature without poisoning
  the expression type.
- Under `SPC-1500`'s sound-subset policy, widening coverage to skipped
  cases (such as labeled receivers, lambda-supplied receivers, inherited
  nested-class scopes, or bytecode supertypes) requires decidable
  backing models—classpath member tables, workspace module identity,
  constant evaluation, and HIR-level receiver and call inference—that
  introduce zero false positives against `kotlinc`.
