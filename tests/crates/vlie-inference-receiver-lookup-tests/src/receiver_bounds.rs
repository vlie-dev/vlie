// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::FunctionLoc;
use vlie_inference_context::context::InferenceContext;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_receiver_lookup::receiver_bounds::*;

#[test]
fn applied_with_error_origin_returns_unresolved() {
    let mut fixture = TestDb::new();
    let (sf, file) = fixture.add_kotlin("fun f() {}\n");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file, vlie_declaration_types::ItemLoc::top_level(0), 0);
    let bwsm = vlie_hir_queries::function_body(db, func);
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let ctx = InferenceContext::new(db, func, bwsm, fim);

    let missing_id = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("p", &["Missing"]),
    );
    let missing_ty = Type::new(
        db,
        TypeKind::Applied {
            base: missing_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    // Fast path.
    assert!(matches!(
        receiver_bound_classes(&ctx, missing_ty),
        ReceiverBounds::Unresolved(_)
    ));
    // A flexible type goes through the pending bounds loop.
    let flexible = Type::new(
        db,
        TypeKind::Flexible {
            lower: missing_ty,
            upper: missing_ty.or_null(db),
        },
        Nullability::Unknown,
    );
    assert!(matches!(
        receiver_bound_classes(&ctx, flexible),
        ReceiverBounds::Unresolved(_)
    ));
    // Modeled Kotlin builtin without stdlib still resolves to `Classes`.
    let string_id = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("kotlin", &["String"]),
    );
    let string_ty = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    assert!(matches!(
        receiver_bound_classes(&ctx, string_ty),
        ReceiverBounds::Classes(_)
    ));
}

#[test]
fn receiver_bound_walk_retains_known_bounds_when_another_is_unresolved() {
    use crate::fixture::{applied, context, kotlin};
    let (fixture, file) = kotlin("class C\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let class = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let known = applied(db, class, &[]);
    let error = Type::new_error(db);
    let ty = Type::new(
        db,
        TypeKind::Intersection(Box::new([known, known, error])),
        Nullability::NotNull,
    );
    let bounds = receiver_bound_classes(&ctx, ty);
    assert!(
        matches!(&bounds, ReceiverBounds::Unresolved(classes) if classes.as_slice() == [known])
    );
    assert_eq!(
        vlie_inference_receiver_lookup::receiver_scope::member_classes(&ctx, ty),
        [known]
    );
    assert!(has_incomplete_members(&ctx, ty));
}

#[test]
fn receiver_bottom_keeps_selection_open() {
    use crate::fixture::{context, kotlin};
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    for ty in [
        Type::new_never(db, Nullability::NotNull),
        Type::null_type(db),
    ] {
        let bounds = receiver_bound_classes(&ctx, ty);
        assert!(
            matches!(&bounds, ReceiverBounds::Open(classes) if classes.is_empty()),
            "{ty:?}"
        );
        assert!(
            vlie_inference_receiver_lookup::receiver_scope::member_classes(&ctx, ty).is_empty(),
            "{ty:?}"
        );
        assert!(!has_incomplete_members(&ctx, ty));
    }
}

#[test]
fn transitive_type_parameter_bounds_resolve_all_classes_and_interfaces() {
    use crate::fixture::{context, kotlin};
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    let (fixture, file) = kotlin(
        "interface First\ninterface Second\nclass Holder<A, B> where A: B, B: First, B: Second\nfun f() {}",
    );
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let holder = vlie_declaration_index::resolve_type_id(db, "", "Holder").unwrap();
    let bounds = receiver_bound_classes(&ctx, placeholder(db, holder, 0));
    let ReceiverBounds::Classes(classes) = bounds else {
        panic!("expected class bounds")
    };
    let names = classes
        .iter()
        .filter_map(|ty| match ty.kind(db) {
            TypeKind::Applied { base, .. } => Some(base.fqn(db).display()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["First", "Second"]);
}

#[test]
fn capture_flexible_and_open_variable_bounds_keep_actual_class_information() {
    use crate::fixture::{applied, context, flexible, kotlin};
    use vlie_type_model::{CaptureSite, InferVarFlavour, InferVarId};
    let (fixture, file) = kotlin("class C\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let known = applied(db, owner, &[]);
    let captured = Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 0,
            upper: known,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    let actual = flexible(db, captured, known.or_null(db));
    assert!(
        matches!(receiver_bound_classes(&ctx,actual),ReceiverBounds::Classes(classes) if classes.as_slice()==[known])
    );
    let open = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let ty = Type::new(
        db,
        TypeKind::Intersection(Box::new([known, open])),
        Nullability::NotNull,
    );
    let bounds = receiver_bound_classes(&ctx, ty);
    assert!(matches!(bounds,ReceiverBounds::Open(classes) if classes.as_slice()==[known]));
}
