// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for [`vlie_inference_contract_attribution_kotlin::contracts`].

use vlie_declaration_index::{locate_class_path, source_declarations, type_decl};
use vlie_hir_model::unwrap_annotated_lambda;
use vlie_hir_queries::{BindingId, Expr, ExprId, FunctionLoc, function_body};
use vlie_inference_context::context::InferenceContext;
use vlie_item_tree::Item;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_type_model::{InferTy, Type};

use crate::common::{context_for, find_all_exprs_sorted, find_expr, member_index_named};

mod effects_members_and_getters;
mod effects_top_level;
mod in_place_recording;
mod preclassify_and_complete;
mod refine_and_hierarchies;

/// Adds minimal `java.lang` stubs for Java no-op and interop tests.
pub(super) fn add_java_lang_stubs(db: &mut TestDb) {
    db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public final class String extends Object {}\n\
         public interface Runnable { void run(); }\n",
    );
}

/// Adds Kotlin stdlib-style contract declarations (`require`, `check`,
/// `requireNotNull`, `checkNotNull`, `let`, `run`, `with`, `apply`, `also`,
/// `takeIf`, `takeUnless`, `repeat`, `isNullOrEmpty`, `isNullOrBlank`) with
/// source `contract { ... }` blocks, returning `(kotlin_sf, text_sf)`.
pub(super) fn add_stdlib_contract_functions(db: &mut TestDb) -> (SourceFile, SourceFile) {
    let (kotlin_sf, _) = db.add_kotlin(
        "package kotlin\n\
         import kotlin.contracts.*\n\
         fun require(value: Boolean) {\n\
             contract {\n\
                 returns() implies value\n\
             }\n\
         }\n\
         inline fun require(value: Boolean, lazyMessage: () -> Any) {\n\
             contract {\n\
                 returns() implies value\n\
                 callsInPlace(lazyMessage, InvocationKind.AT_MOST_ONCE)\n\
             }\n\
         }\n\
         fun check(value: Boolean) {\n\
             contract {\n\
                 returns() implies value\n\
             }\n\
         }\n\
         inline fun check(value: Boolean, lazyMessage: () -> Any) {\n\
             contract {\n\
                 returns() implies value\n\
                 callsInPlace(lazyMessage, InvocationKind.AT_MOST_ONCE)\n\
             }\n\
         }\n\
         fun <T : Any> requireNotNull(value: T?): T {\n\
             contract {\n\
                 returns() implies (value != null)\n\
             }\n\
             return value!!\n\
         }\n\
         inline fun <T : Any> requireNotNull(value: T?, lazyMessage: () -> Any): T {\n\
             contract {\n\
                 returns() implies (value != null)\n\
                 callsInPlace(lazyMessage, InvocationKind.AT_MOST_ONCE)\n\
             }\n\
             return value!!\n\
         }\n\
         fun <T : Any> checkNotNull(value: T?): T {\n\
             contract {\n\
                 returns() implies (value != null)\n\
             }\n\
             return value!!\n\
         }\n\
         inline fun <T : Any> checkNotNull(value: T?, lazyMessage: () -> Any): T {\n\
             contract {\n\
                 returns() implies (value != null)\n\
                 callsInPlace(lazyMessage, InvocationKind.AT_MOST_ONCE)\n\
             }\n\
             return value!!\n\
         }\n\
         inline fun <T, R> T.let(block: (T) -> R): R {\n\
             contract {\n\
                 callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             return block(this)\n\
         }\n\
         inline fun <R> run(block: () -> R): R {\n\
             contract {\n\
                 callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             return block()\n\
         }\n\
         inline fun <T, R> T.run(block: T.() -> R): R {\n\
             contract {\n\
                 callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             return block()\n\
         }\n\
         inline fun <T, R> with(receiver: T, block: T.() -> R): R {\n\
             contract {\n\
                 callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             return receiver.block()\n\
         }\n\
         inline fun <T> T.apply(block: T.() -> Unit): T {\n\
             contract {\n\
                 callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             block()\n\
             return this\n\
         }\n\
         inline fun <T> T.also(block: (T) -> Unit): T {\n\
             contract {\n\
                 callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             block(this)\n\
             return this\n\
         }\n\
         inline fun <T> T.takeIf(predicate: (T) -> Boolean): T? {\n\
             contract {\n\
                 callsInPlace(predicate, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             return if (predicate(this)) this else null\n\
         }\n\
         inline fun <T> T.takeUnless(predicate: (T) -> Boolean): T? {\n\
             contract {\n\
                 callsInPlace(predicate, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
             return if (!predicate(this)) this else null\n\
         }\n\
         inline fun repeat(times: Int, action: (Int) -> Unit) {\n\
             contract {\n\
                 callsInPlace(action, InvocationKind.UNKNOWN)\n\
             }\n\
         }\n",
    );
    let (text_sf, _) = db.add_kotlin(
        "package kotlin.text\n\
         import kotlin.contracts.*\n\
         fun String?.isNullOrEmpty(): Boolean {\n\
             contract {\n\
                 returns(false) implies (this@isNullOrEmpty != null)\n\
             }\n\
             return this == null || this.length == 0\n\
         }\n\
         fun String?.isNullOrBlank(): Boolean {\n\
             contract {\n\
                 returns(false) implies (this@isNullOrBlank != null)\n\
             }\n\
             return this == null || this.length == 0\n\
         }\n",
    );
    (kotlin_sf, text_sf)
}

/// Finds the first call expression in `ctx` whose method name equals `name`.
pub(super) fn find_call_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    find_expr(
        ctx,
        |expr| matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == name),
    )
}

/// Finds all call expressions named `name` sorted by source start offset.
pub(super) fn find_calls_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> Vec<ExprId<'db>> {
    find_all_exprs_sorted(
        ctx,
        |expr| matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == name),
    )
}

/// Returns all unwrapped lambda argument expression IDs of `call_id` in argument order.
pub(super) fn call_lambda_args<'db>(
    ctx: &InferenceContext<'db>,
    call_id: ExprId<'db>,
) -> Vec<ExprId<'db>> {
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call_id] else {
        panic!("expected Expr::Call for {call_id:?}");
    };
    args.iter()
        .filter_map(|&arg| unwrap_annotated_lambda(&ctx.bwsm.body, arg))
        .collect()
}

/// Returns the sole unwrapped lambda argument of `call_id`, panicking if there is not exactly one.
pub(super) fn call_single_lambda<'db>(
    ctx: &InferenceContext<'db>,
    call_id: ExprId<'db>,
) -> ExprId<'db> {
    let lambdas = call_lambda_args(ctx, call_id);
    assert_eq!(
        lambdas.len(),
        1,
        "expected exactly one lambda argument on call {call_id:?}, found {}",
        lambdas.len()
    );
    lambdas[0]
}

/// Returns the explicit receiver expression of `call_id`.
pub(super) fn call_receiver_expr<'db>(
    ctx: &InferenceContext<'db>,
    call_id: ExprId<'db>,
) -> ExprId<'db> {
    let Expr::Call {
        receiver: Some(recv),
        ..
    } = &ctx.bwsm.body.exprs[call_id]
    else {
        panic!("expected explicit receiver on call {call_id:?}");
    };
    *recv
}

/// Finds the first local/parameter binding in `ctx` with the given name.
pub(super) fn find_binding<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

/// Records `InferTy::Resolved(ty)` for the binding named `name` in `ctx.binding_types`.
pub(super) fn bind_local_type<'db>(ctx: &mut InferenceContext<'db>, name: &str, ty: Type<'db>) {
    let binding = find_binding(ctx, name);
    ctx.binding_types.insert(binding, InferTy::Resolved(ty));
}

/// Returns all member indices on `owner` whose name matches `method_name`, in declaration order.
pub(super) fn member_indices_named<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    method_name: &str,
) -> Vec<u32> {
    let decl = type_decl(db, owner);
    decl.members(db)
        .iter()
        .filter(|m| m.name.as_str() == method_name)
        .map(|m| m.member_index)
        .collect()
}

/// Returns the top-level `ItemTree` index of the first function or property named `name` in `sf`.
pub(super) fn top_level_index_named(db: &dyn Db, sf: SourceFile, name: &str) -> u32 {
    let tree = source_declarations(db, sf);
    tree.items
        .iter()
        .enumerate()
        .find_map(|(idx, item)| match item {
            Item::Function(f) if f.name.as_str() == name => Some(idx as u32),
            Item::Property(p) if p.name.as_str() == name => Some(idx as u32),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected top-level item `{name}`"))
}

/// Returns all top-level `ItemTree` indices of functions named `name` in `sf`.
pub(super) fn top_level_indices_named(db: &dyn Db, sf: SourceFile, name: &str) -> Vec<u32> {
    let tree = source_declarations(db, sf);
    tree.items
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| match item {
            Item::Function(f) if f.name.as_str() == name => Some(idx as u32),
            _ => None,
        })
        .collect()
}

/// Constructs an [`InferenceContext`] for the top-level function named `name` in `sf`.
pub(super) fn context_for_top_level_named<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    name: &str,
) -> InferenceContext<'db> {
    let idx = top_level_index_named(db, sf, name);
    context_for(db, sf, idx, 0)
}

/// Constructs an [`InferenceContext`] for a method on a possibly nested class `owner`.
pub(super) fn context_for_class_member<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    owner: TypeId<'db>,
    method_name: &str,
) -> InferenceContext<'db> {
    let tree = source_declarations(db, sf);
    let loc = locate_class_path(tree, &owner.fqn(db).class_path)
        .unwrap_or_else(|| panic!("expected class path for `{owner:?}`"));
    let member_index = member_index_named(db, owner, method_name);
    let func = FunctionLoc::of_member(db, sf.file_id(db), loc, member_index);
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}
