// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_contract_attribution_kotlin::narrow_places`.

use std::collections::BTreeMap;

use vlie_declaration_index::{ClassViewKey, declarations_in};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{
    BindingId, Expr, ExprId, FunctionLoc, InnerClass, InnerMember, InnerStep, NarrowTarget,
    Narrowing, ParameterlessLambda, ScopeIdx, function_body,
};
use vlie_inference_context::ExprWalk;
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_inference_context::state::{CallCandidates, ImplicitIt};
use vlie_item_tree::{Item, TypeRef};
use vlie_name_resolution::import_map::file_import_map;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{
    Compilation, CompilationId, Db, FileCompilations, FileId, SourceFile, TestDb, TypeId,
};
use vlie_type_model::{InferTy, Nullability, Type};

use crate::common::{add_kotlin_stdlib_stubs, applied_ty, resolve_class};

mod callee_targets;
mod chain_traversal;
mod receiver_chains;
mod resolve_chains_and_facts;
mod resolve_targets;
mod stability_and_aliases;
mod stable_sinks;

/// Minimal [`ExprWalk`] stub for isolated `narrow_places` unit tests.
#[derive(Copy, Clone)]
pub(super) struct StubWalk;

impl<'db> ExprWalk<'db> for StubWalk {
    fn infer_expr(_ctx: &mut InferenceContext<'db>, _root: ExprId<'db>) -> InferTy<'db> {
        unreachable!("StubWalk::infer_expr should not be called")
    }

    fn walk_body(_ctx: &mut InferenceContext<'db>) {
        unreachable!("StubWalk::walk_body should not be called")
    }

    fn retype_poly_argument_in_place(
        _ctx: &mut InferenceContext<'db>,
        _arg_id: ExprId<'db>,
        _target: Type<'db>,
    ) -> Option<Type<'db>> {
        unreachable!("StubWalk::retype_poly_argument_in_place should not be called")
    }

    fn post_call_args(_ctx: &mut InferenceContext<'db>, _expr_id: ExprId<'db>) {
        unreachable!("StubWalk::post_call_args should not be called")
    }

    fn infer_operator_call(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: ExprId<'db>,
        _convention: ConventionName,
        _args: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        unreachable!("StubWalk::infer_operator_call should not be called")
    }

    fn infer_kotlin_callable_ref(
        _ctx: &mut InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _receiver: Option<ExprId<'db>>,
        _type_ref: Option<&TypeRef>,
        _method_name: &str,
    ) -> InferTy<'db> {
        unreachable!("StubWalk::infer_kotlin_callable_ref should not be called")
    }

    fn record_implicit_it_at_class(
        _ctx: &mut InferenceContext<'db>,
        _class: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        unreachable!("StubWalk::record_implicit_it_at_class should not be called")
    }

    fn most_specific_extension_property(
        _ctx: &InferenceContext<'db>,
        names: &[ResolvedName<'db>],
        _dispatch: Option<Type<'db>>,
        _receiver: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        names.first().cloned()
    }

    fn operator_callback_candidates(
        _ctx: &InferenceContext<'db>,
        _expr_id: ExprId<'db>,
        _method_name: &str,
        _args: &[ExprId<'db>],
        _operand: ExprId<'db>,
        _receiver: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        unreachable!("StubWalk::operator_callback_candidates should not be called")
    }

    fn narrowings_of(
        _ctx: &InferenceContext<'db>,
        _condition: ExprId<'db>,
    ) -> (
        Vec<(NarrowTarget<'db>, Narrowing<'db>)>,
        Vec<(NarrowTarget<'db>, Narrowing<'db>)>,
    ) {
        unreachable!("StubWalk::narrowings_of should not be called")
    }
}

/// Adds minimal `java.lang` stubs alongside Kotlin stdlib stubs.
pub(super) fn add_kotlin_and_java_stubs(db: &mut TestDb) {
    add_kotlin_stdlib_stubs(db);
    db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public final class String extends Object {}\n",
    );
}

/// Builds a sealed `TestDb` with Kotlin stdlib stubs and one Kotlin source file.
pub(super) fn kotlin_fixture(source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(source);
    db.seal_workspace();
    (db, sf)
}

/// Builds a sealed `TestDb` with Kotlin + Java stubs, one Java file, and one Kotlin file.
pub(super) fn kotlin_with_java_fixture(
    java_source: &str,
    kotlin_source: &str,
) -> (TestDb, SourceFile, SourceFile) {
    let mut db = TestDb::new();
    add_kotlin_and_java_stubs(&mut db);
    let (java_sf, _) = db.add_java(java_source);
    let (kt_sf, _) = db.add_kotlin(kotlin_source);
    db.seal_workspace();
    (db, java_sf, kt_sf)
}

/// Locates the top-level item index of a class or function named `name` in `sf`.
fn top_level_index(db: &dyn Db, sf: SourceFile, name: &str) -> u32 {
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let tree = declarations_in(db, view, sf);
    tree.items
        .iter()
        .enumerate()
        .find_map(|(idx, item)| {
            let item_name = match item {
                Item::Class(c) => c.name.as_ref()?.as_str(),
                Item::Function(f) => f.name.as_str(),
                Item::Property(p) => p.name.as_str(),
                Item::TypeAlias(t) => t.name.as_str(),
                Item::Module(m) => m.name.as_str(),
            };
            (item_name == name).then_some(idx as u32)
        })
        .unwrap_or_else(|| panic!("expected top-level item `{name}`"))
}

/// Constructs an [`InferenceContext`] for a top-level Kotlin function named `fn_name`.
pub(super) fn top_level_fn_context<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    fn_name: &str,
) -> InferenceContext<'db> {
    let idx = top_level_index(db, sf, fn_name);
    let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(idx), 0);
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

/// Constructs an [`InferenceContext`] for a top-level Kotlin property getter or setter.
pub(super) fn top_level_property_accessor_context<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    prop_name: &str,
    setter: bool,
) -> InferenceContext<'db> {
    let idx = top_level_index(db, sf, prop_name);
    let func = FunctionLoc::accessor(db, sf.file_id(db), ItemLoc::top_level(idx), 0, setter);
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

/// Constructs an [`InferenceContext`] for a class member method named `method_name`.
pub(super) fn class_method_context<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    pkg: &str,
    class_name: &str,
    method_name: &str,
) -> InferenceContext<'db> {
    let top = top_level_index(db, sf, class_name);
    let tid = resolve_class(db, pkg, class_name);
    let member_idx = crate::common::member_index_named(db, tid, method_name);
    crate::common::context_for(db, sf, top, member_idx)
}

/// Constructs an [`InferenceContext`] for a class's initialization body (`ClassInit`).
pub(super) fn class_init_context<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    class_name: &str,
) -> InferenceContext<'db> {
    let top = top_level_index(db, sf, class_name);
    let func = FunctionLoc::class_init(db, sf.file_id(db), ItemLoc::top_level(top));
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

/// Constructs an [`InferenceContext`] for a method of a local or anonymous class inside `outer`.
pub(super) fn inner_class_method_context<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    outer: FunctionLoc<'db>,
    class: InnerClass,
    method_index: u32,
) -> InferenceContext<'db> {
    let func = outer.child(
        db,
        InnerStep {
            class,
            member: InnerMember::Method(method_index),
        },
    );
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

/// Resolves a class type with zero type arguments and the given nullability.
pub(super) fn class_ty<'db>(
    db: &'db dyn Db,
    pkg: &str,
    name: &str,
    nullability: Nullability,
) -> Type<'db> {
    let tid = resolve_class(db, pkg, name);
    applied_ty(db, tid, &[], nullability)
}

/// Finds the first single-segment `Expr::Path` matching `name`.
pub(super) fn find_path<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    crate::common::find_expr(
        ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == name),
    )
}

/// Finds all single-segment `Expr::Path` expressions matching `name`, sorted by start offset.
pub(super) fn find_all_paths<'db>(ctx: &InferenceContext<'db>, name: &str) -> Vec<ExprId<'db>> {
    crate::common::find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == name),
    )
}

/// Finds the first `Expr::FieldAccess` whose field name is `name`.
pub(super) fn find_field_access<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    crate::common::find_expr(
        ctx,
        |e| matches!(e, Expr::FieldAccess { name: field, .. } if field.as_str() == name),
    )
}

/// Finds all `Expr::FieldAccess` expressions with field name `name`, sorted by start offset.
pub(super) fn find_all_field_accesses<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> Vec<ExprId<'db>> {
    crate::common::find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::FieldAccess { name: field, .. } if field.as_str() == name),
    )
}

/// Finds the first `Expr::Call` whose method name is `name`.
pub(super) fn find_call<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    crate::common::find_expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    )
}

/// Finds all `Expr::Call` expressions with method name `name`, sorted by start offset.
pub(super) fn find_all_calls<'db>(ctx: &InferenceContext<'db>, name: &str) -> Vec<ExprId<'db>> {
    crate::common::find_all_exprs_sorted(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    )
}

/// Finds the first `Expr::This` matching `qualifier`.
pub(super) fn find_this<'db>(ctx: &InferenceContext<'db>, qualifier: Option<&str>) -> ExprId<'db> {
    crate::common::find_expr(
        ctx,
        |e| matches!(e, Expr::This { qualifier: q } if q.as_deref() == qualifier),
    )
}

/// Finds all `Expr::Lambda` expressions sorted by start offset.
pub(super) fn find_all_lambdas<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    crate::common::find_all_exprs_sorted(ctx, |e| matches!(e, Expr::Lambda { .. }))
}

/// Finds the first `BindingId` in `ctx`'s body whose name matches `name`.
pub(super) fn binding_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

/// Attaches a lambda receiver type to `lambda`'s `ScopeKind::Lambda` scope and returns that scope.
pub(super) fn attach_lambda_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    ty: Type<'db>,
) -> ScopeIdx<'db> {
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("expected Expr::Lambda");
    };
    let scope = ctx
        .bwsm
        .scopes
        .lambda_scopes(ctx.bwsm.scopes.scope_of(body))
        .next()
        .expect("expected lambda scope for lambda body");
    ctx.lambda_receiver_scopes
        .insert(scope, LambdaReceiver { lambda, ty });
    scope
}

/// Records an implicit `it` parameter of type `ty` for `lambda`.
pub(super) fn attach_implicit_it<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    ty: Option<Type<'db>>,
) {
    ctx.implicit_its.insert(
        lambda,
        Some(ImplicitIt {
            lambda: ParameterlessLambda::Own(lambda),
            ty,
        }),
    );
}

/// Records `field_resolutions` and receiver type for a `FieldAccess` expression.
pub(super) fn record_field<'db>(
    ctx: &mut InferenceContext<'db>,
    access: ExprId<'db>,
    owner: TypeId<'db>,
    member_name: &str,
    receiver_ty: Type<'db>,
) -> u32 {
    let member_idx = crate::common::member_index_named(ctx.db, owner, member_name);
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[access] else {
        panic!("expected Expr::FieldAccess");
    };
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(receiver_ty));
    ctx.in_progress
        .field_resolutions
        .insert(access, Some((owner, member_idx)));
    member_idx
}

/// Configures two Kotlin modules (`lib` and `app`) where `app` depends on `lib`,
/// optionally granting `lib` as a friend compilation of `app`.
pub(super) fn kotlin_two_module_fixture(
    lib_source: &str,
    app_source: &str,
    friend: bool,
) -> (TestDb, SourceFile, SourceFile) {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (lib_sf, _) = db.add_kotlin(lib_source);
    let (app_sf, app_file) = db.add_kotlin(app_source);
    db.seal_workspace();

    let all_files: Vec<FileId> = db
        .db()
        .workspace()
        .expect("workspace sealed")
        .files(db.db())
        .iter()
        .copied()
        .collect();
    let lib_id = CompilationId {
        module: "lib".into(),
        name: "main".into(),
    };
    let app_id = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let mut by_file = BTreeMap::new();
    for fid in all_files {
        if fid == app_file {
            by_file.insert(fid, app_id.clone());
        } else {
            by_file.insert(fid, lib_id.clone());
        }
    }

    let mut compilations = BTreeMap::new();
    compilations.insert(lib_id.clone(), Compilation::default());
    compilations.insert(
        app_id,
        Compilation {
            depends_on: vec![lib_id.clone()],
            friend_compilations: if friend { vec![lib_id] } else { Vec::new() },
            ..Compilation::default()
        },
    );
    let table = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(table);
    (db, lib_sf, app_sf)
}
