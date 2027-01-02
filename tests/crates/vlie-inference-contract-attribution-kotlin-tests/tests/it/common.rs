// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared in-memory fixtures and builders for `vlie-inference-contract-attribution-kotlin` unit tests.

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, function_body};
use vlie_inference_context::context::InferenceContext;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

/// Minimal Kotlin stdlib + contracts stubs for contract and narrow-place unit tests.
pub fn add_kotlin_stdlib_stubs(db: &mut TestDb) {
    db.add_kotlin(
        "package kotlin\n\
         open class Any\n\
         class Unit\n\
         class Nothing\n\
         class Boolean : Any()\n\
         class Int : Any()\n\
         class Long : Any()\n\
         class String : Any() { val length: Int = 0 }\n\
         class Array<T> : Any()\n\
         interface Function<out R>\n\
         interface Function0<out R> : Function<R> { operator fun invoke(): R }\n\
         interface Function1<in P1, out R> : Function<R> { operator fun invoke(p1: P1): R }\n",
    );
    db.add_kotlin(
        "package kotlin.contracts\n\
         enum class InvocationKind { AT_MOST_ONCE, AT_LEAST_ONCE, EXACTLY_ONCE, UNKNOWN }\n\
         interface Effect\n\
         interface SimpleEffect : Effect { infix fun implies(booleanExpression: Boolean): Effect }\n\
         interface ContractBuilder {\n\
             fun returns(): SimpleEffect\n\
             fun returns(value: Any?): SimpleEffect\n\
             fun returnsNotNull(): SimpleEffect\n\
             fun <R> callsInPlace(lambda: kotlin.Function<R>, kind: InvocationKind = InvocationKind.UNKNOWN): Effect\n\
         }\n\
         inline fun contract(builder: ContractBuilder.() -> Unit) {}\n",
    );
}

/// Constructs an [`InferenceContext`] for the given top-level item and member index.
pub fn context_for<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    top_level: u32,
    member_index: u32,
) -> InferenceContext<'db> {
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        ItemLoc::top_level(top_level),
        member_index,
    );
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

/// Builds an applied class type `base<args...>` with the given nullability.
pub fn applied_ty<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer: None,
        },
        nullability,
    )
}

/// Resolves a class by package and name or panics.
pub fn resolve_class<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id(db, pkg, name)
        .unwrap_or_else(|| panic!("expected class `{pkg}.{name}`"))
}

/// Finds the first expression in `ctx`'s body matching `predicate`.
pub fn find_expr<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&Expr<'db>) -> bool,
) -> ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| predicate(expr).then_some(id))
        .expect("expected matching expression in body")
}

/// Finds all expressions matching `predicate` sorted by source start offset.
pub fn find_all_exprs_sorted<'db>(
    ctx: &InferenceContext<'db>,
    predicate: impl Fn(&Expr<'db>) -> bool,
) -> Vec<ExprId<'db>> {
    let mut found: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| predicate(expr).then_some(id))
        .collect();
    found.sort_by_key(|&id| ctx.expr_diagnostic_range(id).start());
    found
}

/// Finds the member index of the first member named `method_name` on `owner`.
pub fn member_index_named<'db>(db: &'db dyn Db, owner: TypeId<'db>, method_name: &str) -> u32 {
    let decl = vlie_declaration_index::type_decl(db, owner);
    decl.members(db)
        .iter()
        .find(|m| m.name.as_str() == method_name)
        .map(|m| m.member_index)
        .unwrap_or_else(|| panic!("expected member `{method_name}` on `{owner:?}`"))
}
