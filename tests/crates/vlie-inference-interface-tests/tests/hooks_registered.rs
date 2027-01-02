// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for `vlie_inference_interface::body_inference_hooks` when a
//! `BodyInferenceProvider` is registered via `inventory::submit!`.
//!
//! Link-time `inventory` registration is process-wide, so this test runs in its
//! own binary isolated from the unregistered fallback tests.

use vlie_test_support as _;

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declaration_index::{ClassViewKey, resolve_type_id_from};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{BodyOwner, FunctionLoc, InnerClass, InnerMember, InnerStep};
use vlie_inference_interface::body_inference_hooks::{
    anonymous_supertype, as_viewed, completed_lexical_ancestor, declared_member_function,
    first_stage_inference, fn_inferred_return_type, implicit_return_is_acyclic, inference_cyclic,
    inferred_member_return_type, omitted_member_type, property_type_from_body,
};
use vlie_item_tree::TypeRef;
use vlie_salsa::{Compilation, CompilationId, Db, FileCompilations, SourceFile, TestDb};
use vlie_test_mocks::body_inference::{
    FunctionLocKey, HookCall, recording_body_inference_provider, take_recorded_hook_calls,
};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

inventory::submit! {
    recording_body_inference_provider()
}

/// Serializes tests in this binary so concurrent threads in one test never
/// interleave with the exact call-sequence assertions of another.
static RECORD_LOCK: Mutex<()> = Mutex::new(());

fn member_index_of<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<u32> {
    match func.owner(db) {
        BodyOwner::Member(idx) => Some(idx),
        _ => None,
    }
}

fn sample_kotlin_db() -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_kotlin("package demo\nclass Target { val x = 1 }");
    let file_id = file.file_id(db.db());
    let comp_id = CompilationId {
        module: "demo".into(),
        name: "main".into(),
    };
    let mut by_file = std::collections::BTreeMap::new();
    by_file.insert(file_id, comp_id.clone());
    let mut compilations = std::collections::BTreeMap::new();
    compilations.insert(
        comp_id,
        Compilation {
            archives: Some(Arc::from([])),
            ..Compilation::default()
        },
    );
    let fc = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(fc);
    db.seal_workspace();
    (db, file)
}

#[test]
fn registered_provider_dispatches_all_hooks() {
    let _serial = RECORD_LOCK.lock();
    let _ = take_recorded_hook_calls();
    let (db, file) = sample_kotlin_db();
    let db = db.db();
    let file_id = file.file_id(db);
    let view = ClassViewKey::of_file(db, file_id);
    let owner = resolve_type_id_from(db, file_id, "demo", "Target").expect("Target");
    let loc = ItemLoc::top_level(0);
    let func_even = FunctionLoc::of_member(db, file_id, loc.clone(), 2);
    let func_odd = FunctionLoc::of_member(db, file_id, loc.clone(), 3);
    let func_prop = FunctionLoc::of_member(db, file_id, loc.clone(), 4);
    let func_class_init = FunctionLoc::class_init(db, file_id, loc.clone());
    let nested_step = InnerStep {
        class: InnerClass::Anonymous(0),
        member: InnerMember::Method(1),
    };
    let func_nested = func_even.child(db, nested_step);
    let comp_view_label = format!("{:?}", view.compilation_view(db));

    // 1. anonymous_supertype (Member, ClassInit, and nested inner_path FunctionLoc)
    assert_eq!(
        anonymous_supertype(db, func_even, 0),
        Some(Type::new_primitive(db, PrimitiveType::Int))
    );
    assert_eq!(
        anonymous_supertype(db, func_class_init, 1),
        Some(Type::new_primitive(db, PrimitiveType::Long))
    );
    assert_eq!(anonymous_supertype(db, func_nested, 2), None);

    // 2. omitted_member_type
    assert_eq!(
        omitted_member_type(db, view, owner, 5, &TypeRef::Error),
        Some((
            FunctionLoc::of_member(db, file_id, ItemLoc::top_level(0), 5),
            Type::new_primitive(db, PrimitiveType::Double),
        ))
    );
    assert_eq!(
        omitted_member_type(
            db,
            ClassViewKey::POOL,
            owner,
            5,
            &TypeRef::Primitive(vlie_item_tree::PrimitiveType::Int)
        ),
        None
    );

    // 3. inferred_member_return_type
    assert_eq!(
        inferred_member_return_type(db, view, file, &loc, 2),
        Some(Type::new_primitive(db, PrimitiveType::Boolean))
    );
    assert_eq!(
        inferred_member_return_type(db, ClassViewKey::POOL, file, &loc, 0),
        None
    );

    // 4. fn_inferred_return_type
    assert_eq!(
        fn_inferred_return_type(db, func_odd),
        Some(Type::new_primitive(db, PrimitiveType::Char))
    );
    assert_eq!(fn_inferred_return_type(db, func_class_init), None);

    // 5. property_type_from_body
    assert_eq!(
        property_type_from_body(db, func_prop),
        Some(Type::new_primitive(db, PrimitiveType::Float))
    );
    assert_eq!(property_type_from_body(db, func_nested), None);

    // 6. declared_member_function
    let declared = declared_member_function(db, view, file, &loc, 7);
    assert_eq!(member_index_of(db, declared), Some(107));

    // 7. as_viewed (with real type arguments and an enclosing outer type)
    let outer_ty = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let target_ty = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([
                TypeArg::Invariant(Type::new_primitive(db, PrimitiveType::Int)),
                TypeArg::Covariant(outer_ty.or_null(db)),
                TypeArg::Star,
            ]),
            outer: Some(outer_ty),
        },
        Nullability::NotNull,
    );
    let viewed = as_viewed(db, view, file, target_ty);
    assert_eq!(viewed.nullability(db), Nullability::Nullable);

    // 8-10. inference_cyclic, first_stage_inference, completed_lexical_ancestor
    let cyclic = inference_cyclic(db, func_even);
    assert_eq!(
        cyclic.anonymous_supertype(0),
        Some(Type::new_primitive(db, PrimitiveType::Byte))
    );
    let first = first_stage_inference(db, func_odd);
    assert_eq!(
        first.anonymous_supertype(1),
        Some(Type::new_primitive(db, PrimitiveType::Short))
    );
    let ancestor = completed_lexical_ancestor(db, func_nested);
    assert_eq!(
        ancestor.anonymous_supertype(2),
        Some(Type::new_primitive(db, PrimitiveType::Int))
    );

    // 11. implicit_return_is_acyclic
    assert!(implicit_return_is_acyclic(db, func_even));
    assert!(!implicit_return_is_acyclic(db, func_odd));

    let calls = take_recorded_hook_calls();
    let expected = vec![
        HookCall::AnonymousSupertype {
            func: FunctionLocKey::of(db, func_even),
            anon_index: 0,
        },
        HookCall::AnonymousSupertype {
            func: FunctionLocKey::of(db, func_class_init),
            anon_index: 1,
        },
        HookCall::AnonymousSupertype {
            func: FunctionLocKey::of(db, func_nested),
            anon_index: 2,
        },
        HookCall::OmittedMemberType {
            view_label: comp_view_label.clone(),
            owner_fqn: "demo.Target".to_owned(),
            member_index: 5,
            written: TypeRef::Error,
        },
        HookCall::OmittedMemberType {
            view_label: "POOL".to_owned(),
            owner_fqn: "demo.Target".to_owned(),
            member_index: 5,
            written: TypeRef::Primitive(vlie_item_tree::PrimitiveType::Int),
        },
        HookCall::InferredMemberReturnType {
            view_label: comp_view_label.clone(),
            file: file_id,
            loc: loc.clone(),
            member_index: 2,
        },
        HookCall::InferredMemberReturnType {
            view_label: "POOL".to_owned(),
            file: file_id,
            loc: loc.clone(),
            member_index: 0,
        },
        HookCall::FnInferredReturnType {
            func: FunctionLocKey::of(db, func_odd),
        },
        HookCall::FnInferredReturnType {
            func: FunctionLocKey::of(db, func_class_init),
        },
        HookCall::PropertyTypeFromBody {
            func: FunctionLocKey::of(db, func_prop),
        },
        HookCall::PropertyTypeFromBody {
            func: FunctionLocKey::of(db, func_nested),
        },
        HookCall::DeclaredMemberFunction {
            view_label: comp_view_label.clone(),
            file: file_id,
            loc: loc.clone(),
            member_index: 7,
        },
        HookCall::AsViewed {
            view_label: comp_view_label,
            file: file_id,
            input_type: "Applied(demo.Target<Inv(Primitive(Int):NotNull), Out(Applied(demo.Target<>, outer=None):Nullable), *>, outer=Applied(demo.Target<>, outer=None):NotNull):NotNull".to_owned(),
            input_nullability: Nullability::NotNull,
        },
        HookCall::InferenceCyclic {
            func: FunctionLocKey::of(db, func_even),
        },
        HookCall::FirstStageInference {
            func: FunctionLocKey::of(db, func_odd),
        },
        HookCall::CompletedLexicalAncestor {
            func: FunctionLocKey::of(db, func_nested),
        },
        HookCall::ImplicitReturnIsAcyclic {
            func: FunctionLocKey::of(db, func_even),
        },
        HookCall::ImplicitReturnIsAcyclic {
            func: FunctionLocKey::of(db, func_odd),
        },
    ];
    assert_eq!(calls, expected);
}

#[test]
fn registered_provider_lookup_is_thread_safe_and_stable() {
    let _serial = RECORD_LOCK.lock();
    let _ = take_recorded_hook_calls();
    let handles: Vec<_> = (0..4)
        .map(|i| {
            std::thread::spawn(move || {
                let (db, file) = sample_kotlin_db();
                let db = db.db();
                let func =
                    FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), i * 2);
                assert_eq!(
                    anonymous_supertype(db, func, 0),
                    Some(Type::new_primitive(db, PrimitiveType::Int))
                );
                assert!(implicit_return_is_acyclic(db, func));
                let declared = declared_member_function(
                    db,
                    ClassViewKey::POOL,
                    file,
                    &ItemLoc::top_level(0),
                    i,
                );
                assert_eq!(member_index_of(db, declared), Some(i + 100));
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("worker thread finished");
    }
    assert_eq!(take_recorded_hook_calls().len(), 12);
}
