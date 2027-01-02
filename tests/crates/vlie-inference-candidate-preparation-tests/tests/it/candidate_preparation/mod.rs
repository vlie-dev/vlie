// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::candidate_preparation`.

mod diamond_constructors;
mod diamond_selection_and_applicability;
mod extension_constraints;
mod kotlin_and_delegated_constructors;
mod method_refs_and_builder_lambdas;
mod raw_erasure;
mod receiver_properties_and_coercion;
mod unchecked_constraints;
mod value_callees_and_results;

use std::collections::{BTreeMap, BTreeSet};

use smol_str::SmolStr;
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_hir_queries::{BindingId, Expr, ExprId, FunctionLoc, function_body};
use vlie_inference_candidate_preparation::candidate_preparation::{CalledValue, ReceiverRecovery};
use vlie_inference_context::context::{InferenceContext, Invocation};
use vlie_inference_overload_applicability::call_constraints::{Influence, Solution};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, DeclOrigin, DiagnosticsConfig, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{CaptureSite, InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr,
    member_index_named, resolve_class,
};

/// Creates a [`TestDb`] preloaded with Java stubs and a single Java file, sealed.
pub(super) fn java_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();
    (db, sf)
}

/// Creates a [`TestDb`] preloaded with Kotlin and Java stubs and a single Kotlin file, sealed.
pub(super) fn kotlin_db(src: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(src);
    db.seal_workspace();
    (db, sf)
}

/// Builds an [`InferenceContext`] for the member named `method_name` of a top-level class.
pub(super) fn ctx_for_member_named<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    top_level: u32,
    owner: TypeId<'db>,
    method_name: &str,
) -> InferenceContext<'db> {
    let member_index = member_index_named(db, owner, method_name);
    context_for(db, sf, top_level, member_index)
}

/// Builds an [`InferenceContext`] for the `class_init` body of a top-level Kotlin class.
pub(super) fn ctx_for_class_init<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    top_level: u32,
) -> InferenceContext<'db> {
    let func = FunctionLoc::class_init(db, sf.file_id(db), ItemLoc::top_level(top_level));
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

/// Enables `KPlatformTypeCoercion` (`K46001`) on `db` before running queries.
pub(super) fn enable_platform_coercion(db: &mut TestDb) {
    let mut overrides = BTreeMap::new();
    overrides.insert(
        DiagnosticKind::KPlatformTypeCoercion.code().to_string(),
        Severity::Warning,
    );
    let config = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        overrides,
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(db.db());
    db.db_mut().set_diagnostics_config(config);
}

/// Disables `KPlatformTypeCoercion` (`K46001`) on `db` before running queries.
pub(super) fn disable_platform_coercion(db: &mut TestDb) {
    let mut disabled = BTreeSet::new();
    disabled.insert(DiagnosticKind::KPlatformTypeCoercion.code().to_string());
    let config = DiagnosticsConfig::builder(
        disabled,
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(db.db());
    db.db_mut().set_diagnostics_config(config);
}

/// Builds a `TypeKind::TypeParam` with `NotNull` nullability.
pub(super) fn type_param_ty<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

/// Builds a raw `TypeKind::Applied` with empty args and `NotNull` nullability.
pub(super) fn raw_ty<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied_ty(db, base, &[], Nullability::NotNull)
}

/// Resolves a nested class directly declared inside `parent`.
pub(super) fn resolve_nested<'db>(db: &'db dyn Db, parent: TypeId<'db>, name: &str) -> TypeId<'db> {
    vlie_declaration_index::declared_nested_type_id(db, parent, name)
        .unwrap_or_else(|| panic!("expected nested class `{name}` on `{parent:?}`"))
}

/// Builds an `Applied` type with an explicit enclosing `outer` type.
pub(super) fn applied_with_outer<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer,
        },
        nullability,
    )
}

/// Builds a transient capture `CAP <: upper` at `CaptureSite::Argument(0)`.
pub(super) fn transient_capture_ty<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site: CaptureSite::Argument(0),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    )
}

/// Builds a synthetic `DeclOrigin::Error` [`TypeId`] for error-path tests.
pub(super) fn error_type_id<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::new(SmolStr::new(pkg), Box::new([SmolStr::new(name)])),
    )
}

/// Finds the first `Expr::Call` with the given method name.
pub(super) fn find_call_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    find_expr(
        ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == name),
    )
}

/// Finds the first `Expr::New` expression in `ctx`.
pub(super) fn find_new_expr<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::New { .. }))
}

/// Finds the first `Expr::NewAnonymous` expression in `ctx`.
pub(super) fn find_new_anon_expr<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    find_expr(ctx, |e| matches!(e, Expr::NewAnonymous { .. }))
}

/// Finds the first `BindingId` in `ctx`'s body matching `name`.
pub(super) fn find_binding_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, binding)| (binding.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}` in body"))
}

/// Constructs a baseline [`Solution`] with customizable `types`, `inputs`, `unsettled`, and `completed_partially`.
pub(super) fn make_solution<'db>(
    types: Vec<Option<Type<'db>>>,
    inputs: Vec<Option<Type<'db>>>,
    unsettled: bool,
    completed_partially: bool,
) -> Solution<'db> {
    let n = types.len();
    Solution {
        types,
        informed: vec![true; n],
        inconsistent: false,
        violates_declared_bound: false,
        declared_bound_violations: Vec::new(),
        denotable: vec![true; n],
        mismatched_argument: None,
        unsettled,
        pcla_bounds: Vec::new(),
        pcla_substitutions: Vec::new(),
        nested: Vec::new(),
        inputs,
        resolutions: vec![None; n],
        influence: Influence::default(),
        target_irreducible: false,
        target_contradicted: false,
        completed_partially,
        unchecked_conversion: false,
        nested_unchecked: Vec::new(),
    }
}

/// Constructs an [`Invocation`] record for a member with optional unchecked state.
pub(super) fn make_invocation<'db>(
    owner: TypeId<'db>,
    member_index: u32,
    unchecked_args: Vec<(ExprId<'db>, Type<'db>)>,
    unchecked_bound: bool,
) -> Invocation<'db> {
    Invocation {
        polymorphic_signature: false,
        member: (owner, member_index),
        vararg_element: None,
        method_type_params: None,
        signature_parameters: None,
        signature_result: None,
        unchecked_args,
        unchecked_bound,
    }
}

#[test]
fn called_value_records_type_and_receiver_flag() {
    let (db, _sf) = kotlin_db("package p\nclass Holder\n");
    let holder = resolve_class(db.db(), "p", "Holder");
    let ty = raw_ty(db.db(), holder);

    let with_recv = CalledValue {
        ty: InferTy::Resolved(ty),
        takes_receiver: true,
    };
    let without_recv = CalledValue {
        ty: InferTy::IntLiteral,
        takes_receiver: false,
    };

    assert_eq!(with_recv.ty, InferTy::Resolved(ty));
    assert!(with_recv.takes_receiver);
    assert_eq!(without_recv.ty, InferTy::IntLiteral);
    assert!(!without_recv.takes_receiver);
}

#[test]
fn receiver_recovery_distinguishes_extension_and_function_value() {
    let (db, _sf) = kotlin_db("package p\nclass Box\n");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let box_ty = raw_ty(db.db(), box_tid);
    let reached = Reached::declared(ResolvedName::Type(box_tid));

    let ext = ReceiverRecovery::Extension(reached.clone());
    let fn_val = ReceiverRecovery::FunctionValue(box_ty);

    match ext {
        ReceiverRecovery::Extension(r) => {
            assert_eq!(r, reached);
            assert!(!r.is_dispatched());
        }
        ReceiverRecovery::FunctionValue(_) => panic!("expected Extension recovery"),
    }

    match fn_val {
        ReceiverRecovery::FunctionValue(t) => assert_eq!(t, box_ty),
        ReceiverRecovery::Extension(_) => panic!("expected FunctionValue recovery"),
    }
}
