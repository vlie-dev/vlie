---
id: SPC-0610
artifact: spec
status: live
revised: 2026-12-23
states:
  [
    REQ-2600,
    REQ-2601,
    REQ-2602,
    REQ-2603,
    REQ-2604,
    REQ-2605,
    REQ-2606,
    REQ-2607,
    REQ-2608,
    REQ-2609,
    REQ-2610,
    REQ-2612,
    REQ-2617,
    REQ-2618,
    REQ-2619,
    REQ-2620,
    REQ-2621,
    REQ-2622,
    REQ-2623,
    REQ-2624,
    REQ-2625,
    REQ-7607,
    REQ-7905,
    REQ-8137,
    REQ-8138,
    REQ-8139,
    REQ-8362,
    REQ-8366,
    REQ-8519,
    REQ-8527,
    REQ-9307,
    REQ-9313,
  ]
---

# HIR and body lowering (vlie-hir)

## Status

| Aspect                                                                                                                                                                                 | State           | Owning crates / modules                                                                      |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------- | -------------------------------------------------------------------------------------------- |
| Overall                                                                                                                                                                                | **Implemented** | `crates/vlie-hir`                                                                            |
| Shared arena HIR, `BodySourceMap`, `BodyScopes`, `InferenceResult`                                                                                                                     | Implemented     | `crates/vlie-hir/src/{lib,expr,stmt,pat,binding,def_id,scopes,source_map,inference,walk}.rs` |
| Java lowering (statements, expressions, patterns, JLS 6.3.1–6.3.3 scopes, switch, TWR, inner/local/anonymous classes, fields, enum constants, default constructors, annotation bodies) | Implemented     | `crates/vlie-hir/src/lower/lower_java/`, `crates/vlie-hir/src/local_anon_lookup.rs`          |
| Kotlin lowering (expressions, statements, destructuring, `when`, `by` delegates, class initialization bodies)                                                                          | Implemented     | `crates/vlie-hir/src/lower/lower_kotlin/`, `crates/vlie-hir/src/lower/class_init.rs`         |

## Scope

`vlie-hir` defines Vlie's language-neutral High-level Intermediate Representation (HIR) for Java and Kotlin executable bodies (`REQ-8362`) and performs one-way dehydration from full Rowan CSTs (`full_cst`) and `ItemTree`s into arena-allocated `Body` values. Using one shared HIR rather than running semantic consumers directly on per-language CSTs avoids duplicating desugaring, name resolution, type inference, CFG construction, and analysis across Java and Kotlin in `vlie-resolve`, `vlie-infer`, `vlie-cfg`, `vlie-analysis`, and `vlie-service`. The shared `Body` carries single-language constructs where needed (such as Kotlin `SafeCall`/`Elvis`/`NotNullAssert`/`when` subjects and Java `Synchronized`/`Yield` and loop/statement metadata tables), while language-specific diagnostics recover original CST shape via `BodySourceMap` (`parenthesized`, `statement_keywords`, `invocation_sites`, `selection_sites`, or `CstPtr::to_node`) rather than duplicating CST syntax into HIR nodes. This unified representation holds while shared variants outnumber per-language variants and downstream analyses remain predominantly language-neutral.

HIR covers executable bodies—methods, constructors, initializers, Java field initializers, Java enum constant creations, Java implicit default constructors, Java annotation element values, anonymous and local class members, Kotlin class initialization sequences, and Kotlin default values and property accessors—while declaration structure belongs to `vlie-def`. `vlie-hir` also defines `BodySourceMap`, `BodyScopes` (defined in `crates/vlie-hir/src/scopes.rs` and re-exported by `crates/vlie-resolve/src/scopes.rs` to keep the crate dependency strictly one-way from `vlie-resolve` to `vlie-hir`, `REQ-2539`), `DefId`/`MemberId`, the non-recursive traversal primitives (`walk.rs`), local and anonymous class signature lookup (`local_anon_lookup.rs`), and the compact `InferenceResult` side-table types populated downstream by `vlie-infer`. Lowering leaves names, calls, field accesses, and type references unresolved as text for `vlie-resolve` and `vlie-infer`.

## Boundary

This specification governs the owning workspace crate(s) listed in `## Status`. Callers interact exclusively through the public traits, Salsa queries, and data structures documented in `## Behaviour`; cross-layer dependencies follow the workspace layer hierarchy enforced by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Crate layout

| Module                            | Responsibility                                                                                                                                                                                                                                                                                                                                                                                              |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lib.rs`                          | `FunctionLoc`, `Annotated`, `Body`, `BodyWithSourceMap`, `AnonymousClassInfo`, `LocalClassInfo`, `InnerBodies`, Salsa queries (`function_body`, `body_sites`, `decl_name_ranges`), body enumerators (`file_functions`, `all_file_functions`, `file_field_initializers`, `file_kotlin_initializers`, `file_kotlin_declaration_values`, `file_annotation_bodies`, `inner_class_bodies`), and `validate_body`. |
| `expr.rs`                         | `Expr`, `BinaryOp`, `UnaryOp`, `Literal`, `LiteralKind`, `Path`.                                                                                                                                                                                                                                                                                                                                            |
| `stmt.rs`, `pat.rs`, `binding.rs` | `Stmt`, `Pat`, `Binding`, `Label`, `MatchArm`, `CatchClause`, `AnnotationRef`.                                                                                                                                                                                                                                                                                                                              |
| `def_id.rs`                       | `DefId`, `DefKind`, `MemberId`.                                                                                                                                                                                                                                                                                                                                                                             |
| `scopes.rs`                       | `BodyScopes`, `ScopeData`, `ScopeIdx`, `ScopeKind`, `ImplicitReceiver`, `ImplicitReceiverKind`, `PatternIntroduction`, `IntroductionRule` (re-exported by `vlie-resolve::scopes`).                                                                                                                                                                                                                          |
| `source_map.rs`                   | `CstPtr` (`O(depth)` range lookup), `BodySourceMap`, `ResourceClose`.                                                                                                                                                                                                                                                                                                                                       |
| `inference.rs`                    | `InferenceResult`, `InferenceExtras`, `ExprTypeMap`, `SparseMap`, `SparseSet`, `TypeRefSource`, `TypeName`.                                                                                                                                                                                                                                                                                                 |
| `walk.rs`                         | Non-recursive worklist traversal primitives (`HirNode`, `WalkStep`, `each_child`, `each_pat_expr`, `walk_body`), including pattern-embedded expressions (`Pat::Literal`) and qualified creation outer expressions.                                                                                                                                                                                          |
| `local_anon_lookup.rs`            | Canonical `TypeId` minting (`anonymous_class_type_id`, `local_class_type_id`, `body_class_type_id`) and member/signature/type-parameter lookup for body-local and anonymous classes.                                                                                                                                                                                                                        |
| `lower/`                          | `entry.rs` (`lower_function_body`, `lower_class_init`), `ctx.rs` (`LoweringCtx`), `class_init.rs` (`class_init_sequence`), `util.rs`, `lower_java/` (`mod`, `expr`, `field_init`, `introduction`, `kind`, `stmt/`, `switch`), and `lower_kotlin/` (`mod`, `expr/`, `kind`, `stmt`).                                                                                                                         |
| `counters.rs`                     | Lowering telemetry counters (`BODIES_LOWERED`, `CLASS_INIT_BODIES_LOWERED`, `EXPRS_LOWERED`).                                                                                                                                                                                                                                                                                                               |

### Salsa queries and `FunctionLoc` addressing

`vlie-hir` exposes three Salsa tracked queries (`crates/vlie-hir/src/lib.rs`):

```rust
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn function_body<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<BodyWithSourceMap<'db>>;

#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_sites<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<BodySites<'db>>;

#[salsa::tracked(lru = 128, returns(clone))]
pub fn decl_name_ranges(db: &dyn Db, file: SourceFile) -> Arc<[TextRange]>;
```

`vlie_infer::inference` dispatches to bounded `inference_acyclic` or uncapped `inference_cyclic`, returning `Arc<InferenceResult<'db>>` using the types defined in `vlie-hir::inference`. Kotlin omitted return types use a separate uncapped `implicit_return` fixpoint (`REQ-1065`, `SPC-0540`).

`FunctionLoc` (`#[salsa::interned]`) addresses every lowerable body, and the address is injective: `function_body` lowers exactly one body per address, so a `ScopeIdx` that `function_body(db, func)` mints always indexes that body's scope tree (`REQ-9107`):

```rust
#[salsa::interned(debug)]
pub struct FunctionLoc {
 pub file: FileId,
 pub item_loc: Option<ItemLoc>,
 pub owner: BodyOwner,
 pub inner_path: Option<Box<[InnerStep]>>,
}
```

- **Item-tree members** (`BodyOwner::Member(index)`, `inner_path: None`): `item_loc` and `index` identify a method, constructor, initializer block, Java field initializer, or Java enum constant creation (`REQ-9313`, `vlie_hir::is_enum_constant`); a top-level function is member 0 of itself.
- **Implicit default constructors** (`BodyOwner::DefaultConstructor`): Addresses a Java class's implicit default constructor (`super`) without colliding with declared or plugin-synthesized members.
- **Kotlin class initialization** (`BodyOwner::ClassInit`, `FunctionLoc::class_init`): Addresses a Kotlin class's property initializers, property delegates and `init` blocks, lowered as one body with the primary constructor's parameters as parameters. `FunctionLoc::member` is `None` for it, and its address never names a member's body.
- **Kotlin default values and accessors** (`BodyOwner::ParameterDefaults(index)`, `BodyOwner::Accessors(index)`): Address what member `index` writes beside its own body, or a top-level function or property, which is member 0 of itself. The first body holds the default values of a function's or constructor's parameters, with those parameters as its parameters. The second holds the bodies of a property's accessors, each in a scope of its own, so a setter's parameter is in scope in the setter alone. Each is one block with a statement for each expression, in source order. `FunctionLoc::member` is `None` for both. `FunctionLoc::signature_member`, `signature_function`, `accessed_property` and `extension` give the declaration whose parameters, type parameters and receiver are in scope.
- **Annotation element-value bodies** use `FunctionLoc::annotations` and `BodyOwner::Annotations(Annotated::{Member, RecordComponents, Package})` to resolve Java annotation values in their declaring scope (JLS 6.3). Top-level types and package annotations use the file scope (`item_loc: None`, tested by `FunctionLoc::in_file_scope`). A member type's annotations use its enclosing class's scope. Annotations on members, method and constructor parameters, and record components use the declaring class's scope, as do annotation-interface element `default` values.
- **Inner bodies** (`inner_path: Some(...)`): Each `InnerStep { class: InnerClass, member: InnerMember }` descends into an anonymous class (`InnerClass::Anonymous(i)`) or local class (`InnerClass::Local(i)`) declared in the parent body, addressing its `Method(i)`, `Field(i)`, `Initializer(i)`, or `DefaultConstructor`. `FunctionLoc::child` extends a path and `FunctionLoc::parent` pops the last step.
- **Bodies without an address**: A body built outside `function_body`, such as the Java field-initializer body constant evaluation lowers, mints scopes of its own; `vlie-resolve` entry points therefore take the `&BodyWithSourceMap<'db>` whose arena minted the scope they resolve in rather than re-deriving it via `function_body(db, func)`.
- **File enumerators**:
- `file_functions(db, file)` enumerates top-level functions and methods, constructors, and initializers of top-level classes in Kotlin, and classes at every nesting depth in Java (plus Java default constructors and anonymous/local class bodies in breadth-first order).
- `all_file_functions(db, file)`: Enumerates all item-tree functions including nested classes for editor requests and full-file traversal (both Java and Kotlin).
- `file_field_initializers(db, file)`: Enumerates Java field initializers and enum constant creations at all depths, including anonymous and local class fields (empty for Kotlin).
- `file_kotlin_initializers(db, file)`: Enumerates the initialization body of each Kotlin class at any depth and each top-level property's initializer (empty for Java).
- `file_kotlin_declaration_values(db, file)`: Enumerates the bodies of the default values and accessors a Kotlin file's declarations write, at any depth (empty for Java). Requests that read what a name resolves to search both Kotlin lists, and `K10001` reports in them; no other semantic check does.
- `file_annotation_bodies(db, file)`: Enumerates Java annotation element-value bodies for packages, types, members, and record components (empty for Kotlin). Excluded from `file_functions` and `vlie_infer::type_diagnostics` so inference does not duplicate or conflict with semantic annotation element-value checks.

No HIR structure retains a Rowan `SyntaxNode` (`REQ-2600`), and lowered `Body` values are immutable across revisions (`REQ-2622`).

### `Body`, arenas, and IDs

```rust
pub struct Body<'db> {
 pub exprs: Arena<Expr<'db>>,
 pub pats: Arena<Pat<'db>>,
 pub stmts: Arena<Stmt<'db>>,
 pub bindings: Arena<Binding<'db>>,
 pub labels: Arena<Label>,
 pub params: Box<[PatId<'db>]>,
 pub body_expr: Option<ExprId<'db>>,
 pub anonymous_classes: Box<[AnonymousClassInfo]>,
 pub local_classes: Box<[LocalClassInfo]>,
 pub for_update_exprs: Box<[ExprId<'db>]>,
 pub loop_condition_tests: Box<[ExprId<'db>]>,
 pub do_while_loops: Box<[ExprId<'db>]>,
 pub statement_exprs: Box<[ExprId<'db>]>,
}
```

Arena indices (`ExprId`, `PatId`, `StmtId`, `BindingId`, `LabelId`, `MatchArmId`, `CatchClauseId`) are 32-bit `la_arena::Idx` handles. Arenas grow monotonically during lowering. `validate_body` verifies that every referenced arena index lies in bounds (`REQ-2601`). `body_expr: None` stays distinct from `Some(Expr::Missing)` so consumers and corpus checks distinguish bodyless declarations from CST error recovery.

The four trailing `Box<[ExprId]>` tables preserve syntactic distinctions across lowering for `vlie-cfg` (reachability `J20001` and `K20003`, and loop routing) and `vlie-infer`:

- `for_update_exprs`: Marks `ForUpdate` statement-expressions in basic `for` loops (exempt from JLS 14.21 unreachable-statement errors).
- `loop_condition_tests`: Distinguishes synthetic `if (!cond) break` loop tests from source `if` statements (which allow JLS 14.21 conditional compilation). Kotlin `while`, `do-while` and `for` use the same test. A Kotlin `for` tests `hasNext()` before `next()`, so exhaustion can exit before the first iteration. A label directly on a Kotlin loop supplies its `LabelId`, including for the loop inside the lowered `for` block.
- `do_while_loops`: Marks `Expr::Loop` nodes originating from `do`/`while` so `vlie-cfg` routes `continue` to the condition test rather than the top of the body (JLS 14.16).
- `statement_exprs`: Records every Java expression statement's expression in lowering order (including unbraced `if`/`else`/loop bodies, basic `for` init and update items, and switch-statement rule expressions, but not switch-expression rules), so `vlie-infer` can tell a discarded value from one a context reads (such as `void` result typing for signature-polymorphic invocations, JLS 15.12.3).

### Expressions, operators, and literals

Java integer literals retain their two's-complement bits at the declared width. The decimal magnitude `9223372036854775808L` is legal only under unary minus (JLS 3.10.1). Lowering preserves its high bit so wrapping negation produces `Long.MIN_VALUE` during constant evaluation.

Defined in `crates/vlie-hir/src/expr.rs`:

| `Expr` variant                                                                                | Description                                                                                                                                                                                         |
| --------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Missing`                                                                                     | Recovery placeholder for an unlowerable CST / `ERROR` node.                                                                                                                                         |
| `Literal(Literal)`                                                                            | `LiteralKind`: `Unit`, `Bool(bool)`, `Int(i64)`, `Long(i64)`, `Float(f32)`, `Double(f64)`, `Char(u16)` (UTF-16 code unit, preserving lone surrogates), `String(SmolStr)` (decoded escapes), `Null`. |
| `LocalRef(BindingId)`                                                                         | Local variable resolved during lowering.                                                                                                                                                            |
| `Path(Path)`                                                                                  | Unresolved name segments (`Box<[SmolStr]>`) resolved by `vlie-resolve`/`vlie-infer`.                                                                                                                |
| `This { qualifier }` / `Super { qualifier }`                                                  | Optional qualifier for `Outer.this` or `this@Label`.                                                                                                                                                |
| `ClassLiteral(TypeRef)`                                                                       | Java `T.class` or Kotlin `T::class`.                                                                                                                                                                |
| `Call { receiver, method_name, args, arg_names, type_args, outer }`                           | Unqualified or receiver call; `arg_names` holds Kotlin named-argument labels; `outer` holds the outer instance of Java `outer.super(...)`.                                                          |
| `FieldAccess { receiver, name }`                                                              | Field or property read.                                                                                                                                                                             |
| `Index { base, index }`                                                                       | Single-index access; Kotlin multi-index lowers to `Call("get", ...)`.                                                                                                                               |
| `MethodRef { receiver, type_ref, method_name, type_args }`                                    | Java method reference (including `Type::<T>method`) or Kotlin callable reference.                                                                                                                   |
| `BinaryOp { lhs, rhs, op }` / `UnaryOp { expr, op }`                                          | `UnaryOp`: `Plus` (Java unary `+` promotion, JLS 15.15.3, and Kotlin `unaryPlus`), `Neg`, `Not`, `BitNot`.                                                                                          |
| `Assign { target, value }` / `CompoundAssign { target, value, op }`                           | Simple and compound assignment.                                                                                                                                                                     |
| `PreIncrement`, `PreDecrement`, `PostIncrement`, `PostDecrement`                              | Prefix and postfix increment/decrement.                                                                                                                                                             |
| `If { condition, then_branch, else_branch }`                                                  | `if` statement/expression and Java ternary `?:`.                                                                                                                                                    |
| `Loop { body, label }`                                                                        | Canonical loop node for `for`, `while`, `do-while`, and enhanced `for`.                                                                                                                             |
| `Break { label, value }` / `Continue { label }`                                               | Loop/switch exit and continuation (`value` for Kotlin labeled breaks).                                                                                                                              |
| `Return { value, target }` / `Yield { value }` / `Throw(ExprId)`                              | Control-flow exits (`target` for Kotlin labeled returns).                                                                                                                                           |
| `Block { stmts, tail, label }`                                                                | Statement block with optional result `tail` and label.                                                                                                                                              |
| `Match { scrutinee, arms, is_expression }`                                                    | Java `switch` and Kotlin `when`.                                                                                                                                                                    |
| `Cast { expr, target_type, safe }`                                                            | Cast (`safe: true` for Kotlin `as?`).                                                                                                                                                               |
| `TypeCheck { expr, target_type, negated, binding, pattern }`                                  | Java `instanceof` (optional type-pattern `binding` or record `pattern`) and Kotlin `is`/`!is`.                                                                                                      |
| `New { type_ref, args, type_args, outer, diamond }`                                           | Object creation, including qualified `outer.new Inner` and diamond `new Foo<>`.                                                                                                                     |
| `NewAnonymous { base_type, args, anonymous_type_id, outer }`                                  | Java anonymous class or Kotlin object literal (`DeclOrigin::Anonymous`).                                                                                                                            |
| `ArrayNew { element_type, dimensions, initializer }` / `ArrayInit { element_type, elements }` | Array creation (`dimensions` holds sized bounds; unsized `[]` layers are on `element_type`) and array/Kotlin collection literals.                                                                   |
| `Lambda { params, param_types, param_defaults, return_type, body }`                           | Lambda or anonymous function.                                                                                                                                                                       |
| `SafeCall { receiver, call }`                                                                 | Kotlin `?.` (`call` is `FieldAccess` or `Call`, `REQ-2603`).                                                                                                                                        |
| `Elvis { expr, fallback }` / `NotNullAssert(ExprId)`                                          | Kotlin `?:` and `!!`.                                                                                                                                                                               |
| `Try { body, catches, finally }` / `Synchronized { lock, body }`                              | Exception handling and Java `synchronized`.                                                                                                                                                         |
| `StringConcat(Box<[ExprId]>)` / `Spread(ExprId)` / `Annotated { expr, annotations }`          | Kotlin string templates, spread `*expr`, and annotated expressions.                                                                                                                                 |
| `SuspendPoint`, `Dynamic`, `Opaque { expr, repr }`, `Foreign(CstPtr)`                         | Reserved / unrecognized CST fallback nodes.                                                                                                                                                         |

`BinaryOp` variants are `Add`, `Sub`, `Mul`, `Div`, `Mod`, `And`, `Or`, `BitAnd`, `BitOr`, `Xor`, `Shl`, `Shr`, `UShr`, `Eq`, `Ne`, `Lt`, `Gt`, `Le`, `Ge`, `In`, and `NotIn`. `And`/`Or` stay distinct from `BitAnd`/`BitOr` in HIR (`&&`/`||` vs. Java `&`, `|`, `&=`, `|=`, `REQ-2608`) rather than splitting during inference because `vlie-cfg` needs short-circuit control-flow edges while taking no `InferenceResult` (`REQ-2700`).

### Statements, patterns, bindings, and `DefId`

- `Stmt<'db>` (`crates/vlie-hir/src/stmt.rs`):
- `Let { pat, type_ref, initializer, delegate, is_mutable }` — `delegate` holds Kotlin `by <expr>` property delegates (for both local `val x by d` properties and class-member `by` properties lowered in the class's initialization body (`function_body` at `FunctionLoc::class_init`) and checked by `vlie-infer::walk::member_delegate::member_delegate_diagnostics` for `K16007`, `K16016` and `K16017`) separately from `initializer` (`REQ-7905`). Keeping `delegate` distinct from `initializer` prevents a delegate expression's own type (such as `Lazy<Int>`) from mis-typing the binding or corrupting declared-vs-initializer checks. Both `initializer` and `delegate` lower against the pre-declaration scope before the binding's own scope is pushed. Every `Stmt::Let` consumer (`each_child`, `validate_body`, `vlie-cfg`, `vlie-infer`, `vlie-gold::hir::StmtDebug`) traverses `delegate`, and `vlie-cfg` treats `delegate` as evaluating and definitely assigning the binding.
- `Expr(ExprId<'db>)`.
- `Pat<'db>` (`crates/vlie-hir/src/pat.rs`): `Missing`, `Wild`, `Bind { binding, subpat }`, `Literal(ExprId)`, `TypeTest { type_ref, binding, negated }`, `Destructure { type_ref, fields }`, `Or(Box<[PatId]>)`, `Path(Path)`.
- Auxiliary records (`crates/vlie-hir/src/binding.rs`):
- `Binding { name, is_mutable, annotations }`
- `Label { name }`
- `MatchArm { pat, guard, body, falls_through }` — for Java colon-form switch groups, `body` holds only that group's own statements and `falls_through` is `true` for every group except the last.
- `CatchClause { binding, exception_types, body }`
- `AnnotationRef { name, qualifier, arguments }`
- `DefId<'db>` (`crates/vlie-hir/src/def_id.rs`): Plain struct deriving `Clone, PartialEq, Eq, Hash` (not `#[salsa::interned]`, because `DefKind<'db>` already wraps Salsa-interned handles `TypeId<'db>` and `FunctionLoc<'db>` or small keys `u32`/`u16`/`BindingId`, avoiding a second Salsa interning table and indirection overhead). `DefKind<'db>` variants are `Type(TypeId)`, `Function(MemberId)`, `Field(MemberId)`, `Property(MemberId)`, `Constructor(MemberId)`, `Local { body_owner, binding }`, `TypeParam { owner, index }`, and `Package(vlie_salsa::Name)`, where `MemberId<'db>` pairs `owner: TypeId<'db>` with `index: u32`. The interned package name keeps `size_of::<DefId<'db>>` at most 16 bytes. Equality and hashing compare `DefKind` structurally. `DefKind::Local` is valid only within the inference revision (and Salsa-tracked queries directly invalidated by that body's `function_body`/`inference`) that produced it (`REQ-2621`), and persistent or cross-request structures (`SymbolId`, `FileUsages`) exclude `DefKind::Local`.

### Source map (`BodySourceMap`)

`CstPtr { range: TextRange, kind: SyntaxKind }` (`crates/vlie-hir/src/source_map.rs`) holds no syntax-tree reference and resolves back to a `SyntaxNode` in `O(depth)` by descending via `child_or_token_at_range`.

`BodySourceMap<'db>` stores:

- Bidirectional forward/back maps for expressions, patterns, statements, and bindings (`expr_map`/`expr_map_back`, `pat_map`/`pat_map_back`, `stmt_map`/`stmt_map_back`, `binding_map`/`binding_map_back`). Synthetic nodes map to `None`; every source-backed node maps to its `CstPtr` (`REQ-2602`, `REQ-8139`). For an annotated Java name such as `@A C.f`, the receiver `C` maps to its `NAME_REF` and the complete field access maps to the enclosing `NAME_EXPR`. Each intermediate selection in a longer chain owns its corresponding `NAME_REF`.
- `binding_names`: Identifier `TextRange` of each source-declared binding (`binding_name_range`).
- `unresolved_jump_labels`: Kotlin labeled jumps (`return@forEach`, etc.) targeting an enclosing inline call site for inference to resolve.
- `labeled_exprs` and `trailing_lambda_calls`: Explicit `label@` `LabelId`s attached to lowered expressions (unwrapping `Expr::Annotated`) and Kotlin `Expr::Call` nodes whose final argument was written as a trailing lambda outside parentheses.
- `fun_receivers`: the receiver type that each Kotlin `Expr::Lambda` of a local extension function, or of a `fun` expression with a receiver, declares. The body walk gives the function's type that receiver.
- `implicit_return_funs` and `block_braces`: Kotlin `Expr::Lambda` nodes of a `fun` with an expression body and no return type, and the offset of the `{` of each `Expr::Block` written with braces (a lambda literal's body records none).
- Diagnostic positioning and semantic metadata maps: `report_sites` (where a synthetic node such as enhanced-`for` `next`, implicit `super`, or TWR `close` reports diagnostics), `catch_keywords`, `statement_keywords`, `binding_pattern_heads` (JLS 14.11.1 fall-through into pattern bindings), `member_names`, `conflicting_pattern_variables` (JLS 6.3.1), `invocation_sites`, `selection_sites`, `method_selection_sites`, `resource_closes` (`ResourceClose::{Declared, Expression}`), and `parenthesized`.
- Java lowering unwraps `PAREN_EXPR` to its inner `ExprId` and records the outermost parenthesized `TextRange` in `BodySourceMap::parenthesized` rather than adding an `Expr::Paren` HIR node, so flow, constant evaluation, inference, and shared Kotlin/Java walkers never need to unwrap parentheses for the single `Attr.visitParens` rule (`J01107`).
- `diagnostics`: Reserved exclusively for internal recursion-depth limit diagnostics (`J90002` `JInternalLimit` / `K90002` `KInternalLimit`) emitted by `LoweringCtx::depth_exceeded` (`REQ-9889`).

### Non-recursive HIR traversal (`walk.rs`)

`crates/vlie-hir/src/walk.rs` provides `HirNode::{Expr, Stmt}`, `each_child`, `each_pat_expr`, and `walk_body` so analyses traverse arbitrarily deep HIR trees (including pattern-embedded expressions) using an explicit worklist without risking stack overflow.

### Lowering driver and language lowering

`lower::lower_function_body(db, func)` (`crates/vlie-hir/src/lower/entry.rs`) dispatches:

1. `func.inner_step(db)` -> `lower_inner_member` (anonymous/local class methods, fields, initializers, local default constructors).
2. `func.annotated(db)` -> `lower_annotation_body` (Java annotation element-value bodies).
3. `BodyOwner::DefaultConstructor` -> `lower_java::lower_default_constructor`.
4. `BodyOwner::ClassInit` -> the Kotlin class initialization lowering, over `class_init_sequence` with the primary constructor's parameters.
5. `BodyOwner::ParameterDefaults` and `BodyOwner::Accessors` -> `lower_kotlin::declaration_values::lower`.
6. Otherwise resolves the `ItemTree` member/top-level function via `vlie_def::declaration_node`, creates `LoweringCtx`, and dispatches to `lower_java` (methods, constructors, initializers, field initializers, enum constants) or `lower_kotlin` (both `Language::Kotlin` and `Language::KotlinScript`). If the CST node is missing, returns `empty_body_with_source_map` (`body_expr: None`).

Lowering records lexical scopes in `BodyScopes` (`crates/vlie-hir/src/scopes.rs`, re-exported by `vlie-resolve::scopes`) for functions, blocks, Java post-declaration regions (`ScopeKind::Declaration`), `for` loops, lambdas, `when` subjects, `catch` clauses, try-with-resources headers, and Java pattern scopes (`REQ-8366`). Because `vlie-hir` has no access to name resolution or resolved types, `ScopeData` stores unresolved `PatternIntroduction` rules evaluated downstream by `vlie-resolve`.

`BodyScopes` is read-only once built and carries an index of its tree (`crates/vlie-hir/src/scope_index.rs`) that lowering builds with it, once every binding is lowered. One iterative depth-first walk from the parentless scopes numbers each scope as an interval holding exactly the intervals of the scopes it encloses, so a scope reparented during lowering is numbered under its new parent. Per binding name the index keeps the scopes declaring it in walk order (with the binding of the name a scope declares last), and separately the scopes holding implicit receivers, each entry linked to the nearest entry around it. A list of more than one entry also records the walk positions where its innermost open entry changes, with the entry active from there. `BodyScopes::bindings_named(scope, name)` and `BodyScopes::receiver_scopes(scope)` find the entry active at `scope`'s position by one binary search over those changes (a single entry is checked against its interval), then follow the links outward, nearest first, whatever the depth of the tree and however many closed sibling entries precede `scope`; each search adds the positions it inspects to the `scope_probes` counter. `BodyScopes::encloses` compares two intervals. Scope indices are relative to their own arena: the same raw index can name a scope of another body, so a caller passes only scopes of the body whose index it reads, and an index beyond the arena finds nothing. `BodyScopes::without_bindings_of` builds the tree with the bindings of some scopes removed, and its index with it.

#### Java lowering highlights

When a switch case lacks its colon, the parser can still attach statements to the case. The first statement starts the body and ends the label list. Lowering keeps an empty statement in that body and never treats it as a constant expression.

- **Declarations and type-use annotations**: `LOCAL_VAR_DECL` lowers to one `Stmt::Let` per declarator, skipping `MODIFIER_LIST`, type nodes, and type-use annotations when locating initializers (`REQ-2619`). Type-use annotations on `new @A T @B [n]`, `@A T::m`, and `(@A T) expr` are ignored as metadata (`REQ-2620`) so metadata never becomes a synthetic initializer or operand that misleads definite assignment or type checking; every Java grammar position accepting type-use annotations applies this guard. Local `CLASS_DECL`/`INTERFACE_DECL`/`ENUM_DECL`/`RECORD_DECL` declarations register in `Body.local_classes` without emitting a statement (`REQ-8138`).
- **Implicit `super` and default constructors**: `lower_java::insert_implicit_super_call` prepends a synthetic `super` call with `report_sites` at the body's `{` whenever a Java constructor body contains no explicit `this(...)` or `super(...)` invocation. `lower_java::lower_default_constructor` synthesizes a body containing a single `super` call with `report_sites` at the `class` keyword for any Java `class` (excluding enums, records, and interfaces) without a declared or plugin-synthesized constructor, addressed via `BodyOwner::DefaultConstructor` or `InnerMember::DefaultConstructor` so `ItemTree` remains source-faithful while reusing inference's overload, access, deprecation, and checked-exception passes. A Java local class (excluding local interfaces, enums, and records) declaring no constructor gets an `InnerMember::DefaultConstructor` body whose `super` reports at the `class` keyword; an anonymous class gets no default constructor body because its constructor is selected at the `new` creation site (reported at `new` and at the class body's `{`).
- **Java annotation element-value bodies**: `lower_annotation_values` lowers element values (including array elements, recursive nested-annotation values, and annotation-interface `default` values) as `Stmt::Expr` inside a synthetic `Expr::Block`, omitting annotation names and `key = value` element keys (which stay on `vlie-service::navigation::in_annotation` header-path resolution). Multi-declarator fields attach annotations only to the first declarator's body.
- **Java pattern-variable scopes (JLS 6.3.1–6.3.3)**: `lower_java/introduction.rs` computes bindings introduced when-true and when-false across `instanceof` patterns, `!`, `&&`, and `||`, pushing `ScopeKind::Pattern` scopes for conditional operands, branches, loops, switch guards, and switch bodies, and recording JLS 6.3.1 conflicts in `BodySourceMap::conflicting_pattern_variables`. Statement-level introductions (after `if`, `while`, `do`, `for`, and labeled statements) are recorded as `PatternIntroduction` on `ScopeData::introduced_by` and evaluated on demand by `vlie-resolve::completion::introduction_in_force`.
- **Java switch lowering (`lower_java/switch.rs`)**: Both statement and expression switches lower to `Expr::Match` without diagnostics (`REQ-2612`). `lower_switch_body` pushes a `ScopeKind::Block` scope around the entire switch body because colon-form `SWITCH_CASE` nodes have no `BLOCK` CST node of their own (preventing case-local declarations from leaking into the enclosing block and shadowing declarations after the switch). Arrow-form rules (`case P -> body`) lower directly with `falls_through: false` (`REQ-2623`). Colon-form groups merge label-only prefixes (`case 1: case 2:`) into `Pat::Or` and lower each group's statements **once** into its own `MatchArm` with `falls_through: i + 1 < n` (`REQ-2625`); lowering never duplicates later groups' statements into earlier arms, because duplicating statements breaks `vlie-cfg`'s one-to-one `expr_block_map` invariant, disagrees with constant-aware JLS 14.22 completion, and would create duplicate `BindingId`s for switch-block locals. An empty statement `;` inside a colon-form switch group is lowered as a `Stmt` (rather than dropped as in ordinary blocks) so the group counts as non-empty for `J19007` and `case 1: break; ;` reports `J20001` at `;`, matching javac's `JCCase.stats`. Local variables declared in a group open a `ScopeKind::Declaration` scope carried forward to subsequent groups in the switch block (JLS 6.3), while pattern variables stay confined to their own group.
- **Kotlin `when` lowering** represents an `else` entry with `Pat::Wild`, a single condition with its own pattern and comma-separated conditions with `Pat::Or` in source order. `is T` and `!is T` are a `Pat::TypeTest`, `negated` for the latter. An expression condition is a `Pat::Literal`, including in a subjectless `when`. An `in` or `!in` condition is a `Pat::Literal` of `Expr::WhenIn`, which holds the subject, the operand and the negation.
- **Java try-with-resources (`lower_java/stmt/exception.rs`)**: Lowers `try (R r = init; ...) { body } catch ... finally ...` per JLS 14.20.3.2 to a nested `Try`: an inner `Try { body: { r = init; ...; body }, finally: { if (r != null) r.close; ... } }` (closing resources in reverse order, `REQ-2617`), wrapped in an outer `Try` carrying user `catch` and `finally` clauses when present (`REQ-2618`). Lowering to nested `Expr::Try` rather than a dedicated resource-list variant lets definite assignment, reachability, flow, checked-exception analysis, and inference handle try-with-resources as ordinary `Try` and `Call` nodes. `ScopeKind::TryResource` is popped before lowering user `catch` and `finally` clauses so resource variables stay in scope only in the resource list, try body, and implicit closes (JLS 6.3). Expression resources (`try (ac)`) bind to a synthetic `<resource>` variable; each implicit `close` is recorded in `BodySourceMap::resource_closes` (`ResourceClose::{Declared, Expression}`) and `report_sites` (`J23005`). Consumers identify implicit `close` calls exclusively via `BodySourceMap::resource_closes` and never by checking for a missing source pointer in `expr_map_back`. `Throwable.addSuppressed` is not modeled.
- **Java enum constants (`REQ-9313`)**: Each Java enum constant is a body of its own addressed by `(enum ItemLoc, constant member_index)`, listed in `file_field_initializers` (per JLS 8.9.3, implicit `public static final` field) and walked by `java_inner_bodies` so methods, fields, and initializer blocks inside a constant's class body are inferred and checked; keeping one body per constant preserves incremental edit isolation and stable `DeclOrigin::Anonymous` identities. `lower_enum_constant` lowers `FIRST(1)` to `Expr::New` and `SECOND { ... }` to `Expr::NewAnonymous`, with `BodySourceMap::invocation_sites` mapping the creation to the `(` of `ARG_LIST` (or `NAME` when absent), matching `JavacParser.enumeratorDeclaration`. Inference resolves the creation directly to the enclosing enum (regardless of shadowing), evaluates arguments in a static context, exempts `is_enum_constant` bodies from `J14008`, and treats `DeclOrigin::Anonymous` declared at an `ENUM_CONSTANT` as extending the enum.

#### Kotlin lowering highlights

Lambda destructuring reads the `KT_DESTRUCTURING_COMPONENT` nodes in source order. The synthetic lambda parameter supplies the receiver for each component access. The entry's name supplies the binding and its source range, and an optional type or `var` applies to that binding. An explicit selected property supplies the field name. A positional access uses the entry's original index, including skipped underscore entries.

- **Bodies and ordering**: `lower_kotlin::lower_function_body` checks `KT_FUNCTION_BODY`, `EXPRESSION_BODY_STUB`, direct `= expr`, `KT_BLOCK`, or an `ERROR` child (lowered to `Some(Expr::Missing)` mapped to that node). Top-level functions after classes with `val`/`var` primary-constructor parameters lower normally (`REQ-8519`).
- **Calls and operators (`REQ-9307`)**: Call shaping follows the callee's syntax alone: `g(...)` lowers to `Call { receiver: None, method_name: "g" }` (with resolution and inference falling back to value lookup plus `invoke` when `g` is a function-typed local or property), `a.b(...)` to `Call { receiver: Some(a), method_name: "b" }`, `a?.b(...)` (`KT_SAFE_ACCESS_EXPR`) to `SafeCall { receiver, call: Call }`, nested `f<T> { ... }` unwraps `KT_CALL_EXPR` without `KT_VALUE_ARG_LIST` in `call_target`, trailing lambdas append to `args` (`f(a) { ... }`, which parses as an outer `KT_CALL_EXPR` holding the lambda around an inner one holding the parenthesized arguments, lowers as one `Call` whose head `call_head` finds in the inner node, so its `args` are the parenthesized arguments followed by the lambda, `REQ-2265`), named arguments populate `arg_names`, infix calls lower to receiver `Call`, ranges lower to `Call("rangeTo")`, multi-index access lowers to `Call("get")`, and arbitrary callable expressions lower to an explicit `invoke` call. Binary arithmetic (`+`, `-`, etc.) lowers to `BinaryOp` and is desugared to operator conventions during inference.
- **Destructuring, local functions, delegates, `when`**: Destructuring declarations (`val (a, b) = x`, `for ((a, b) in xs)`, lambda destructuring parameters) lower to `componentN` calls (or field access for name-based destructuring) and per-component `Stmt::Let`s; `_` emits nothing. Local `fun` lowers to `Stmt::Let` of `Expr::Lambda` (`REQ-8138`). A local `fun` and a `fun` expression keep the return type they declare in `Expr::Lambda::return_type` and their parameters' default values in `Expr::Lambda::param_defaults`, and `BodySourceMap::implicit_return_funs` holds those with an expression body and no declared type. Local `val x by d` and class-member `by` properties set `Stmt::Let::delegate` (`REQ-7905`). Property delegate lambdas resolve names in the lowering body's scopes (`REQ-8527`). Subject-less `when` uses `Literal(Bool(true))` as its scrutinee; `when (val x = e)` wraps a `Stmt::Let` and `Path("x")` in a synthetic block; `KT_WHEN_GUARD` lowers to `MatchArm::guard`.
- **Loops (`lower_kotlin/stmt.rs`)**: Every loop lowers to `Expr::Loop` and leaves it through one exit test `if (!cond) break`, recorded in `loop_condition_tests`. `while (c) body` lowers to `loop { if (!c) break; body }` and `do body while (c)` to `loop { body; if (!c) break }`, recorded in `do_while_loops`, with `c` lowered inside the scopes of the body's block so that it reads the locals the body declares. `for (x in c) body` lowers to `{ val $iter = c.iterator(); loop { if (!$iter.hasNext()) break; val x = $iter.next(); body } }`, as Java's enhanced `for` does: `$iter` is a synthetic binding that no scope publishes, so no name lookup finds it and a source local spelled `` `$iter` `` keeps naming itself; each step call reads it through `Expr::LocalRef` and reports at `c` through `report_sites`, so `c` is evaluated once, before the loop, and the code after a `for` loop is reachable through the exit test. A destructuring `for` lowers each component from the one `$iter.next()` call. `label@` written directly on a loop is that loop's `Expr::Loop::label`, the target `break@label` and `continue@label` jump to.
- **Kotlin class initialization (`class_init.rs`, `lower_class_init`)**: `class_init_sequence` collects a `KT_CLASS_BODY`'s `KT_PROPERTY_DECL`s (flagging direct `=` initializers or `KT_PROPERTY_DELEGATE`s while excluding accessor-only `get = ...`) and `KT_INIT_BLOCK`s in source order, and `function_body` at a `BodyOwner::ClassInit` address lowers them with primary-constructor parameters into one synthetic `Body` for `vlie-cfg` initialization analysis and `member_delegate_diagnostics`. Each `init` block is a block statement of its own whose `{` `BodySourceMap::block_braces` records.

### Anonymous and local classes

Each Java anonymous class or Kotlin object literal receives a canonical `TypeId` minted by `local_anon_lookup::anonymous_class_type_id` with `DeclOrigin::Anonymous { file, top_level, nesting, member_index, inner, anon_index }` (`REQ-2604`), and each local class receives one from `local_class_type_id` with `DeclOrigin::Local`.

- `AnonymousClassInfo` records `base_type`, `other_supertypes` (Kotlin multi-supertype object expressions), `diamond`, `qualified`, `declaration_site`, `methods` (`Box<[AnonMethodInfo]>`), and `bodies` (`InnerBodies { fields, initializers }`).
- `LocalClassInfo` records `name`, `declaration_site`, `methods`, `bodies`, `parent_local_index`, `parent_anonymous_index` (for member types inside local or anonymous classes), `type_params`, `superclass`, `interfaces`, and `kind`.
- `local_anon_lookup.rs` extracts member items, fields, methods, nested types, and method type parameters (`DeclOrigin::InnerMethodTypeParams`) directly from the CST on demand, since `ItemTree` never descends into bodies and `vlie_def::type_decl` returns the error sentinel for `DeclOrigin::Anonymous` and `DeclOrigin::Local`.

### `InferenceResult` side tables

Defined in `crates/vlie-hir/src/inference.rs`:

```rust
pub struct InferenceResult<'db> {
 pub expr_types: ExprTypeMap<'db>,
 pub call_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
 pub path_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
 pub field_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
 pub binding_types: SparseMap<BindingId<'db>, Type<'db>>,
 pub diagnostics: Box<[Diagnostic]>,
 extras: Option<Box<InferenceExtras<'db>>>,
}
```

Because `inference_cyclic` retains body results without an LRU (`REQ-1065`), `InferenceResult<'db>` stays compact (`<= 128` bytes inline, enforced by `def_id_and_inference_result_sizes_stay_compact` in `crates/vlie-hir/src/tests.rs`):

- `ExprTypeMap<'db>` stores `Box<[Option<Type<'db>>]>` (4 bytes per slot) with trailing `None` entries trimmed and zero heap allocation when empty.
- `SparseMap<K, V>` and `SparseSet<K>` store sorted, deduplicated contiguous `Box<[(K, V)]>` and `Box<[K]>` slices keyed by `SparseKey::key_u32` (arena `RawIdx` or `u32`), binary-searched in `O(log n)` (fitting typical 0–32-entry bodies in 1–2 cache lines), allocating zero bytes when empty, keeping the last value on duplicate keys, and providing deterministic `PartialEq` for Salsa backdating.
- Thirteen rare side tables (`method_ref_resolutions`, `constructor_resolutions`, `type_ref_resolutions` stored as a sorted `Box<[(TypeRefSource<'db>, Type<'db>)]>` binary-searched by `TypeRefSource::sort_key`, `type_names`, `self_recursive_calls`, `final_bindings`, `record_component_types`, `anonymous_creation_throws`, `anonymous_supertypes`, `serializable_functions`, `compound_assign_operators`, `implicit_return_calls`, the calls whose Kotlin callee omits its return type, and `implicit_returns_read`, the Kotlin functions whose omitted return type the body uses, stored as a `Box<[FunctionLoc<'db>]>` deduplicated and sorted by interned id) live behind `extras: Option<Box<InferenceExtras<'db>>>`, stored as `None` whenever all thirteen tables are empty (`InferenceExtras::is_empty`, checked by `InferenceResult::new`), so a body that reads one implicit return type keeps the allocation alive on that table alone.

### HIR diagnostics

HIR lowering owns no structural or language-rule diagnostics (`REQ-2624`) and reserves `BodySourceMap::diagnostics` exclusively for internal recursion-depth limit diagnostics: `LoweringCtx::depth_exceeded` (`crates/vlie-hir/src/lower/ctx.rs`, `REQ-9889`) records at most one `J90002` (`JInternalLimit`) or `K90002` (`KInternalLimit`) per body when expression nesting exceeds the thread's recursion budget, and `vlie_analysis::hir::hir_diagnostics` (`crates/vlie-analysis/src/hir.rs`) drains it into `all_diagnostics` (also read by `crates/vlie-corpus/src/corpus/check/hir.rs`). Jump-context checks (`J19001`–`J19005`, `K19001`–`K19002`), undefined labels (`J06002`), empty `when` (`K22004`), and valueless `yield` (`J01064`) live in `vlie-parser` syntax analysis to avoid duplicating CST checks, while resolved-call-aware Kotlin non-local jump checks (`K19010`/`K19011`) live in flow analysis. Tolerating `Expr::Missing` for lowering diagnostics would hide real lowering bugs behind unrelated diagnostics, so any cleanly parsed construct without an HIR form is either rejected by syntax or semantic checks or fixed as a lowering bug.

### `BodyOwner`, `body_sites`, and split inference dispatch

- **`FunctionLoc` and `BodyOwner`:** `FunctionLoc` stores `item_loc: Option<ItemLoc>` (`None` for file-scope annotation bodies) and `owner: BodyOwner` (`Member(u32)`, `DefaultConstructor`, `ClassInit`, `ParameterDefaults(u32)`, `Accessors(u32)`, or `Annotations(Annotated)`). `DeclOrigin::Anonymous` and `DeclOrigin::Local` carry `owner` alongside `top_level`, `nesting`, and `inner`.
- **`body_sites`:** A separate Salsa tracked query, for every address including a class initialization, records `BodySites::java` and `BodySites::kotlin` (owned diagnostic ranges, offsets, names, and type references) on demand from the lowered body and CST, so `vlie-infer` holds zero `full_cst` dependencies and does not compete for `full_cst` LRU capacity.
- **Inference dispatch:** `inference` routes cyclic-eligible bodies (those declaring local/anonymous classes or Kotlin expression bodies without declared return types) to fixpoint `inference_cyclic` (no LRU) and all other bodies to `inference_acyclic` (`lru = 128`).

## Failure paths

- `SyntaxKind::ERROR` nodes lower via `alloc_expr_with_ptr` to `Expr::Missing` mapped to that node's `CstPtr` (`REQ-2606`, `REQ-7607`).
- A member access whose source selects no name, a `.` with no identifier after it or a keyword the parser reported in the identifier's place, lowers to `Expr::FieldAccess` with the name `vlie_hir::MISSING_NAME` (`<missing>`), which no Java or Kotlin identifier spells: its receiver is lowered and inferred as written, and field-access inference gives the access the error type and reports no failed member lookup, as javac's parser gives such a selection its reserved error name (`REQ-4106`).
- A binary, unary, postfix, or Kotlin `in` expression whose operator token is absent lowers to `Expr::Missing` mapped to that expression's CST node, with no default operator substituted (`REQ-2607`); lowering checks the operator token before it lowers an operand, so no operand is left unreachable in the arena. Every `Expr::Missing` and `Pat::Missing` is allocated through `alloc_expr_with_ptr` / `alloc_pat_with_ptr` at the enclosing recovery node, so each carries a `CstPtr` in `BodySourceMap` (`REQ-7607`). A `Missing` that stands in for an absent child (an absent operand, body, receiver, or loop parameter) is recorded in `expr_map_back` / `pat_map_back` only, through `LoweringCtx::absent_expr` / `absent_pat`, so the forward `expr_map` / `pat_map` entry of that node stays with the expression that owns it, or with none, and position lookups such as completion scope never land on a stand-in; a `Missing` that is itself the result for its node (an `ERROR` node or an absent operator) also owns the forward entry. A present operator with an absent operand keeps the operator and lowers the operand to `Missing` at the parser's `ERROR` node, or, where the parser adds none (Java at end of file), at the enclosing expression's node.
- A Kotlin function with a CST `ERROR` where a body is expected lowers to `Some(Expr::Missing)` mapped to that error node.
- Abstract, interface, native, `expect`, and Kotlin primary-constructor declarations lower with `body_expr: None` (`REQ-2605`).
- A declaration whose CST node cannot be located yields `empty_body_with_source_map` (`body_expr: None`).
- `validate_body` (`crates/vlie-hir/src/lib.rs`) checks arena index bounds (`REQ-2601`) and that every `Expr::SafeCall`'s `call` is an `Expr::Call` or `Expr::FieldAccess` (`REQ-2603`); `lower_kt_safe_access_expr` always builds a `FieldAccess` on the receiver, so `a?.` with no member name lowers to `SafeCall` over a `FieldAccess` named `MISSING_NAME`; corpus checking (`crates/vlie-corpus/src/corpus/check/hir.rs`) additionally verifies that `Expr::Missing` maps to a CST `SyntaxKind::ERROR` node.
