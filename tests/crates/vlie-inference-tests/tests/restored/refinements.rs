// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/refinements/tests.rs`.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use vlie_salsa::{DeclOrigin, FqName, TestDb};
use vlie_type_model::Nullability;
use vlie_type_model::PrimitiveType;

use vlie_hir_queries::Expr;

use crate::infer_compat::context::InferenceContext;

use crate::infer_compat::refinements::*;

fn db() -> TestDb {
    TestDb::default()
}

fn first_function(db: &dyn Db, file: vlie_salsa::SourceFile) -> vlie_hir_queries::FunctionLoc<'_> {
    vlie_hir_queries::FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    )
}

fn make_binding_id<'db>() -> BindingId<'db> {
    la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0))
}

// Reference types can be nullable; primitives cannot (use this in tests that need Nullable).
fn nullable_object<'db>(db: &'db dyn vlie_salsa::Db) -> Type<'db> {
    let id = vlie_salsa::TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("java.lang", &["Object"]),
    );
    Type::new(
        db,
        TypeKind::Applied {
            base: id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Nullable,
    )
}

#[test]
fn optional_region_keeps_only_common_facts() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let kept = NarrowTarget::Local(make_binding_id());
    let owner = vlie_salsa::TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("", &["C"]),
    );
    let other = vlie_salsa::TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("", &["D"]),
    );
    let written = NarrowTarget::Property {
        receiver: vlie_hir_queries::PropertyReceiver::Dispatch(owner),
        name: "p".into(),
    };
    let added = NarrowTarget::Property {
        receiver: vlie_hir_queries::PropertyReceiver::Dispatch(other),
        name: "p".into(),
    };
    map.narrow_target(&kept, Narrowing::NotNull);
    map.narrow_target(&written, Narrowing::NotNull);
    map.defer_continuation();
    map.clear_target(&written);
    map.narrow_target(&added, Narrowing::NotNull);
    map.join_continuation();
    assert!(map.has_narrowing(&kept));
    assert!(!map.has_narrowing(&written));
    assert!(!map.has_narrowing(&added));
    assert!(map.graph.pending.is_empty());
}

#[test]
fn type_tests_record_both_polarities() {
    for (source, negated) in [
        ("fun f(x: Any) = x is String", false),
        ("fun f(x: Any) = x !is String", true),
    ] {
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let db = db.db();
        let func = first_function(db, file);
        let hir = vlie_hir_queries::function_body(db, func);
        let imports = vlie_name_resolution::import_map::file_import_map(db, file);
        let ty = nullable_object(db);
        let ctx = InferenceContext::new(db, func, hir, imports);
        let (yes, no) =
            vlie_inference_flow_attribution_kotlin::refinements_conditions::extract_narrowings::<
                vlie_inference_bodies::worklist_walk::WorklistWalk,
            >(&ctx, ctx.bwsm.body.body_expr.unwrap(), |_| Some(ty));
        let (included, excluded) = if negated { (no, yes) } else { (yes, no) };
        let x = NarrowTarget::Local(make_binding_id());
        assert_eq!(included, [(x.clone(), Narrowing::IsType(ty))], "{source}");
        assert_eq!(excluded, [(x, Narrowing::IsNotType(ty))], "{source}");
    }
}

#[test]
fn deep_writes_reach_both_loop_and_capture_analysis() {
    let (mut db, file) = TestDb::single_kotlin(
        "class C { fun f() { var x = 0; val g = { x++; this.p-- } }; var p = 0 }",
    );
    db.seal_workspace();
    let db = db.db();
    let func = first_function(db, file);
    let hir = vlie_hir_queries::function_body(db, func);
    // Wrap lowered HIR directly so parser depth limits cannot truncate the test.
    let imports = vlie_name_resolution::import_map::file_import_map(db, file);
    let mut ctx = InferenceContext::new(db, func, hir, imports);
    let body = &mut std::sync::Arc::make_mut(&mut ctx.bwsm).body;
    for _ in 0..10_000 {
        body.body_expr = Some(body.exprs.alloc(Expr::Block {
            stmts: Box::new([]),
            tail: body.body_expr,
            label: None,
        }));
    }
    let x = make_binding_id();
    let root = body.body_expr.unwrap();
    let writes = collect_assigned_targets(&ctx, root);
    assert!(writes.contains(&NarrowTarget::Local(x)));
    assert!(
        writes
            .iter()
            .any(|key| matches!(key, NarrowTarget::Property { name, .. } if name == "p"))
    );
    assert!(compute_captured_mutated_locals(db, func, &ctx.bwsm).reassigns(x, |_| false));
}

#[test]
fn qualified_prefix_invalidation_root_remapping_and_deep_chain() {
    let db = db();
    let a = make_binding_id();
    let b = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(1));
    let root_a = NarrowTarget::Local(a);
    let a_inner = NarrowTarget::qualified(root_a.clone(), [smol_str::SmolStr::new("inner")]);
    let a_inner_text = NarrowTarget::qualified(a_inner.clone(), [smol_str::SmolStr::new("text")]);
    let a_other = NarrowTarget::qualified(root_a.clone(), [smol_str::SmolStr::new("other")]);
    let b_inner =
        NarrowTarget::qualified(NarrowTarget::Local(b), [smol_str::SmolStr::new("inner")]);

    assert!(a_inner_text.is_within(&root_a));
    assert!(a_inner_text.is_within(&a_inner));
    assert!(a_inner_text.is_within(&a_inner_text));
    assert!(!a_inner.is_within(&a_inner_text));
    assert!(!a_other.is_within(&a_inner));
    assert!(!b_inner.is_within(&root_a));

    // Clearing `a.inner` clears `a.inner` and `a.inner.text`, leaving `a.other` and `b.inner`.
    let mut map: InferenceFlow<'_> =
        InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    map.narrow_target(&a_inner, Narrowing::NotNull);
    map.narrow_target(&a_inner_text, Narrowing::NotNull);
    map.narrow_target(&a_other, Narrowing::NotNull);
    map.narrow_target(&b_inner, Narrowing::NotNull);
    map.clear_target(&a_inner);
    assert!(!map.has_narrowing(&a_inner));
    assert!(!map.has_narrowing(&a_inner_text));
    assert!(map.has_narrowing(&a_other));
    assert!(map.has_narrowing(&b_inner));

    // Clearing root `a` clears `a.other` too, leaving `b.inner`.
    map.clear_target(&root_a);
    assert!(!map.has_narrowing(&a_other));
    assert!(map.has_narrowing(&b_inner));

    // Root remapping preserves segments without recursion.
    let remapped = a_inner_text
        .map_root(|root| match root {
            vlie_hir_queries::NarrowRoot::Local(id) if *id == a => {
                Some(vlie_hir_queries::NarrowRoot::Local(b))
            }
            _ => None,
        })
        .expect("root remapped");
    assert_eq!(remapped.root_local(), Some(b));
    assert_eq!(remapped.segments(), a_inner_text.segments());
    assert!(remapped.is_within(&b_inner));

    // A 10,000-segment chain clones, compares, hashes, and drops without stack overflow.
    let deep = NarrowTarget::qualified(
        root_a.clone(),
        (0..10_000).map(|_| smol_str::SmolStr::new_static("p")),
    );
    let deep_clone = deep.clone();
    assert_eq!(deep, deep_clone);
    assert!(deep.is_within(&root_a));
}

#[test]
fn narrow_and_clear() {
    let db = db();
    let mut map: InferenceFlow<'_> =
        InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let b = make_binding_id();
    let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
    map.narrow_target(&NarrowTarget::Local(b), Narrowing::IsType(ty));
    let base = nullable_object(db.db());
    let narrowed = map.narrowed_type(b, base, db.db());
    assert_ne!(narrowed, base);
    map.clear_target(&NarrowTarget::Local(b));
    assert_eq!(map.narrowed_type(b, base, db.db()), base);
}

#[test]
fn not_null_narrowing_strips_nullable() {
    let db = db();
    let mut map: InferenceFlow<'_> =
        InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let b = make_binding_id();
    map.narrow_target(&NarrowTarget::Local(b), Narrowing::NotNull);
    let nullable = nullable_object(db.db());
    let narrowed = map.narrowed_type(b, nullable, db.db());
    assert_eq!(narrowed.nullability(db.db()), Nullability::NotNull);
}

#[test]
fn merge_layers_keeps_common_narrowings() {
    let db = db();
    let b = make_binding_id();
    let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
    let narrowing = Narrowing::IsType(ty);

    let mut then_layer = FlowFacts::default();
    Arc::make_mut(&mut then_layer.narrowings).insert(
        NarrowTarget::Local(b),
        smallvec::smallvec![narrowing.clone()],
    );

    let mut else_layer = FlowFacts::default();
    Arc::make_mut(&mut else_layer.narrowings).insert(
        NarrowTarget::Local(b),
        smallvec::smallvec![narrowing.clone()],
    );

    let merged = InferenceFlow::merge_facts(
        db.db(),
        vlie_declaration_index::ClassViewKey::POOL,
        &then_layer,
        Some(&else_layer),
    );
    assert!(merged.narrowings.contains_key(&NarrowTarget::Local(b)));
}

#[test]
fn merge_layers_drops_non_common_narrowings() {
    let db = db();
    let b = make_binding_id();
    let ty = Type::new_primitive(db.db(), PrimitiveType::Int);

    let mut then_layer = FlowFacts::default();
    Arc::make_mut(&mut then_layer.narrowings).insert(
        NarrowTarget::Local(b),
        smallvec::smallvec![Narrowing::IsType(ty)],
    );

    let else_layer = FlowFacts::default(); // no narrowings

    let merged = InferenceFlow::merge_facts(
        db.db(),
        vlie_declaration_index::ClassViewKey::POOL,
        &then_layer,
        Some(&else_layer),
    );
    assert!(!merged.narrowings.contains_key(&NarrowTarget::Local(b)));
}

#[test]
fn merge_layers_keeps_only_proven_non_null_facts() {
    let (mut fixture, java) = TestDb::single_java("class A {}");
    let (kotlin, _) = fixture.add_kotlin("class B");
    fixture.seal_workspace();
    let db = fixture.db();
    let java_view = vlie_declaration_index::ClassViewKey::of_file(db, java.file_id(db));
    let kotlin_view = vlie_declaration_index::ClassViewKey::of_file(db, kotlin.file_id(db));
    let target = NarrowTarget::Local(make_binding_id());
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    fn layer<'db>(
        target: &NarrowTarget<'db>,
        facts: SmallVec<[Narrowing<'db>; 2]>,
    ) -> FlowFacts<'db> {
        let mut flow = FlowFacts::default();
        flow.narrowings = Arc::new(std::iter::once((target.clone(), facts)).collect());
        flow
    }
    let assigned = layer(&target, smallvec::smallvec![Narrowing::IsType(int)]);
    let checked = layer(&target, smallvec::smallvec![Narrowing::NotNull]);
    let distinct = layer(&target, smallvec::smallvec![Narrowing::IsType(long)]);
    let common = layer(
        &target,
        smallvec::smallvec![Narrowing::IsType(int), Narrowing::NotNull],
    );
    for (view, left, right, expected) in [
        (kotlin_view, &assigned, &checked, &[Narrowing::NotNull][..]),
        (kotlin_view, &checked, &assigned, &[Narrowing::NotNull][..]),
        (kotlin_view, &assigned, &distinct, &[Narrowing::NotNull][..]),
        (
            kotlin_view,
            &assigned,
            &common,
            &[Narrowing::IsType(int)][..],
        ),
        (kotlin_view, &common, &checked, &[Narrowing::NotNull][..]),
        (java_view, &assigned, &checked, &[][..]),
        (java_view, &assigned, &distinct, &[][..]),
    ] {
        let merged = InferenceFlow::merge_facts(db, view, left, Some(right));
        assert_eq!(
            merged
                .narrowings
                .get(&target)
                .map_or(&[][..], |facts| facts.as_slice()),
            expected
        );
    }
}

#[test]
fn type_excludes_null_checks_compound_types_and_bounds() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "open class A; interface B; class Bounds<T : A?, U : B?, V : A>; typealias MaybeA = A?",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let file = file.file_id(db);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    let id = |name| {
        vlie_salsa::TypeId::new(
            db,
            DeclOrigin::Source(file),
            FqName::from_segments("", &[name]),
        )
    };
    let nominal = |name, nullability| {
        Type::new(
            db,
            TypeKind::Applied {
                base: id(name),
                args: Box::default(),
                outer: None,
            },
            nullability,
        )
    };
    let a = nominal("A", Nullability::NotNull);
    let nullable_a = nominal("A", Nullability::Nullable);
    let nullable_b = nominal("B", Nullability::Nullable);
    let owner = id("Bounds");
    let variable = |index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };
    let (t, u, v) = (variable(0), variable(1), variable(2));
    let intersection = |parts: Vec<_>| {
        Type::new(
            db,
            TypeKind::Intersection(parts.into_boxed_slice()),
            Nullability::NotNull,
        )
    };
    let flexible = |upper| {
        Type::new(
            db,
            TypeKind::Flexible { lower: a, upper },
            Nullability::NotNull,
        )
    };
    let captured = |upper| {
        Type::new(
            db,
            TypeKind::Captured {
                owner,
                index: 0,
                upper,
                lower: None,
                site: vlie_type_model::CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        )
    };
    let infer_var = Type::new(
        db,
        TypeKind::InferVar {
            id: vlie_type_model::InferVarId::new(0),
            flavour: vlie_type_model::InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    for (label, ty, expected) in [
        ("nullable nominal", nullable_a, false),
        ("non-null nominal", a, true),
        ("nullable parameter bound", t, false),
        ("non-null parameter bound", v, true),
        (
            "nullable nominal intersection",
            intersection(vec![nullable_a, nullable_b]),
            false,
        ),
        (
            "nullable parameter intersection",
            intersection(vec![t, u]),
            false,
        ),
        ("unknown parameter bound", variable(99), false),
        ("non-null component", intersection(vec![t, a]), true),
        (
            "definitely non-null parameter",
            crate::infer_compat::kotlin_view::definitely_non_null(db, view, t),
            true,
        ),
        ("unsolved variable", infer_var, false),
        (
            "unsolved variable with non-null component",
            intersection(vec![infer_var, a]),
            true,
        ),
        ("error", Type::new_error(db), false),
        (
            "error with non-null component",
            intersection(vec![Type::new_error(db), a]),
            true,
        ),
        ("nullable flexible upper", flexible(nullable_a), false),
        ("non-null flexible upper", flexible(a), true),
        (
            "platform type with non-null upper",
            Type::new(
                db,
                TypeKind::Flexible { lower: a, upper: a },
                Nullability::Unknown,
            ),
            true,
        ),
        ("nullable capture upper", captured(nullable_a), false),
        ("non-null capture upper", captured(a), true),
        (
            "nested nullable compounds",
            flexible(captured(intersection(vec![t, u]))),
            false,
        ),
    ] {
        assert_eq!(type_excludes_null(db, view, ty), expected, "{label}");
    }
}

#[test]
fn save_restore_top() {
    let db = db();
    let mut map: InferenceFlow<'_> =
        InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let b = make_binding_id();
    map.defer_continuation();
    map.narrow_target(&NarrowTarget::Local(b), Narrowing::NotNull);
    assert!(
        map.graph
            .current()
            .narrowings
            .contains_key(&NarrowTarget::Local(b))
    );
    map.follow_continuation();
    assert!(
        !map.graph
            .current()
            .narrowings
            .contains_key(&NarrowTarget::Local(b))
    );
}

#[test]
fn try_keeps_normal_body_facts_when_catch_diverges_or_finally_runs() {
    let db = db();
    let x = NarrowTarget::Local(make_binding_id());
    let y = NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(1)));
    let empty = FxHashSet::default();
    let writes_y: FxHashSet<_> = std::iter::once(y.clone()).collect();

    // 1. Body narrows x and completes; catch writes y and diverges; finally runs without writing x or y.
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    map.narrow_target(&y, Narrowing::NotNull);
    map.begin_try(ExprId::from_raw(la_arena::RawIdx::from_u32(0)));
    map.narrow_target(&x, Narrowing::NotNull);
    map.finish_try_body(&empty);
    assert!(
        !map.has_narrowing(&x),
        "catch cannot assume body assertions"
    );
    assert!(
        map.has_narrowing(&y),
        "catch keeps entry facts not written in body"
    );
    map.clear_target(&y);
    map.end_normal_flow();
    map.finish_try_catch(&writes_y);
    map.begin_try_finally();
    assert!(
        !map.has_narrowing(&x),
        "finally sees early/exceptional exits without x"
    );
    assert!(
        !map.has_narrowing(&y),
        "finally sees catch write that may have thrown"
    );
    map.finish_try_finally(&empty);
    assert!(
        map.has_narrowing(&x),
        "normal continuation keeps body's x narrowing"
    );
    assert!(
        map.has_narrowing(&y),
        "normal continuation is not cleared by diverging catch's write"
    );
    assert!(map.graph.try_regions.is_empty());

    // 2. Finally writes x without re-narrowing: continuation drops x.
    map.begin_try(ExprId::from_raw(la_arena::RawIdx::from_u32(0)));
    map.finish_try_body(&empty);
    map.begin_try_finally();
    map.clear_target(&x);
    let writes_x: FxHashSet<_> = std::iter::once(x.clone()).collect();
    map.finish_try_finally(&writes_x);
    assert!(
        !map.has_narrowing(&x),
        "finally write invalidates normal-exit x"
    );
    assert!(map.graph.try_regions.is_empty());

    // 3. Finally writes x and re-asserts NotNull: stale pre-finally IsType
    //    is dropped while finally's NotNull reaches the continuation.
    let int_ty = Type::new_primitive(db.db(), PrimitiveType::Int);
    map.begin_try(ExprId::from_raw(la_arena::RawIdx::from_u32(0)));
    map.narrow_target(&x, Narrowing::IsType(int_ty));
    map.finish_try_body(&empty);
    map.begin_try_finally();
    map.clear_target(&x);
    map.narrow_target(&x, Narrowing::NotNull);
    map.finish_try_finally(&writes_x);
    assert_eq!(
        map.graph.current().narrowings.get(&x).map(|v| v.as_slice()),
        Some(&[Narrowing::NotNull][..]),
        "stale IsType from try body must be dropped when finally overwrites x"
    );
    assert!(map.graph.try_regions.is_empty());
}

#[test]
fn diverging_try_and_finally_preserve_unreachable_flag() {
    let db = db();
    let empty = FxHashSet::default();

    // Diverging finally overrides a normally-completing try body.
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    map.begin_try(ExprId::from_raw(la_arena::RawIdx::from_u32(0)));
    map.finish_try_body(&empty);
    map.begin_try_finally();
    map.end_normal_flow();
    map.finish_try_finally(&empty);
    assert!(
        !map.has_normal_flow(),
        "diverging finally must mark the continuation unreachable"
    );

    // Try and all catches diverging without finally marks continuation unreachable.
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    map.begin_try(ExprId::from_raw(la_arena::RawIdx::from_u32(0)));
    map.end_normal_flow();
    map.finish_try_body(&empty);
    map.end_normal_flow();
    map.finish_try_catch(&empty);
    map.finish_try_without_finally();
    assert!(
        !map.has_normal_flow(),
        "try whose body and all catches diverge must be unreachable"
    );
}

#[test]
fn nullable_intersection_and_platform_capture_preserve_nullability() {
    let (mut fixture, file) = TestDb::single_kotlin("open class A; interface B");
    fixture.seal_workspace();
    let db = fixture.db();
    let file = file.file_id(db);
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file);
    let nominal = |name, nullability| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_salsa::TypeId::new(
                    db,
                    DeclOrigin::Source(file),
                    FqName::from_segments("", &[name]),
                ),
                args: Box::default(),
                outer: None,
            },
            nullability,
        )
    };
    let a = nominal("A", Nullability::NotNull);
    let nullable_a = nominal("A", Nullability::Nullable);
    let nullable_b = nominal("B", Nullability::Nullable);

    let mut map = InferenceFlow::new(db, view);
    let x = NarrowTarget::Local(make_binding_id());
    map.narrow_target(&x, Narrowing::IsType(nullable_b));
    map.narrow_target(&x, Narrowing::IsType(nullable_b));
    assert_eq!(
        map.graph.current().narrowings.get(&x).unwrap().len(),
        1,
        "identical narrowings must be deduplicated"
    );
    let narrowed = map.narrowed_type_target(&x, nullable_a, db);
    assert_eq!(
        narrowed.nullability(db),
        Nullability::Nullable,
        "intersection of two nullable types must remain nullable"
    );

    let platform_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: vlie_salsa::TypeId::new(
                db,
                DeclOrigin::Source(file),
                FqName::from_segments("", &["A"]),
            ),
            index: 0,
            upper: a,
            lower: None,
            site: vlie_type_model::CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    assert!(
        !type_excludes_null(db, view, platform_capture),
        "a platform capture with Unknown outer nullability does not exclude null"
    );
}

fn binding_id<'db>(raw: u32) -> BindingId<'db> {
    la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(raw))
}

#[test]
fn variable_implications_branch_join_keeps_only_common_facts() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let ok = binding_id(0);
    let x = NarrowTarget::Local(binding_id(1));
    let y = NarrowTarget::Local(binding_id(2));
    let alias_var = binding_id(3);

    map.record_implications(
        ok,
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            on_false: vec![(x.clone(), Narrowing::Null)],
            on_not_null: Vec::new(),
            on_null: Vec::new(),
        },
    );
    map.record_implications(
        alias_var,
        VariableImplications {
            on_true: Vec::new(),
            on_false: Vec::new(),
            on_not_null: vec![(y.clone(), Narrowing::NotNull)],
            on_null: vec![(y.clone(), Narrowing::Null)],
        },
    );

    // Branch 1 writes y (invalidating alias_var) and keeps ok untouched.
    map.defer_continuation();
    map.clear_target(&y);
    let branch_only = binding_id(4);
    map.record_implications(
        branch_only,
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    map.join_continuation();

    let kept = map
        .implications(ok)
        .expect("ok implication survives when x is unwritten");
    assert_eq!(kept.on_true, vec![(x.clone(), Narrowing::NotNull)]);
    assert_eq!(kept.on_false, vec![(x, Narrowing::Null)]);
    assert!(
        map.implications(alias_var).is_none(),
        "alias_var implication must be dropped when one branch writes y"
    );
    assert!(
        map.implications(branch_only).is_none(),
        "implication recorded only in one branch must not survive join"
    );
}

#[test]
fn variable_implications_write_invalidation_direct_and_qualified() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let holder = binding_id(0);
    let ok_deep = binding_id(1);
    let ok_sibling = binding_id(2);
    let ok_self = binding_id(3);

    let root = NarrowTarget::Local(holder);
    let path_a = NarrowTarget::Qualified {
        root: Box::new(vlie_hir_queries::NarrowRoot::Local(holder)),
        segments: Box::new([smol_str::SmolStr::new_static("a")]),
    };
    let path_ab = NarrowTarget::Qualified {
        root: Box::new(vlie_hir_queries::NarrowRoot::Local(holder)),
        segments: Box::new([
            smol_str::SmolStr::new_static("a"),
            smol_str::SmolStr::new_static("b"),
        ]),
    };
    let path_c = NarrowTarget::Qualified {
        root: Box::new(vlie_hir_queries::NarrowRoot::Local(holder)),
        segments: Box::new([smol_str::SmolStr::new_static("c")]),
    };

    map.record_implications(
        ok_deep,
        VariableImplications {
            on_true: vec![(path_ab.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    map.record_implications(
        ok_sibling,
        VariableImplications {
            on_not_null: vec![(path_c.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    map.record_implications(
        ok_self,
        VariableImplications {
            on_true: vec![(path_c.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );

    // Reassigning ok_self itself clears its own implications.
    map.clear_target(&NarrowTarget::Local(ok_self));
    assert!(map.implications(ok_self).is_none());

    // Writing holder.a invalidates holder.a.b while leaving holder.c intact.
    map.clear_target(&path_a);
    assert!(
        map.implications(ok_deep).is_none(),
        "writing holder.a must invalidate implications on holder.a.b"
    );
    assert!(
        map.implications(ok_sibling).is_some(),
        "writing holder.a must not invalidate unrelated holder.c"
    );

    // Writing holder invalidates holder.c as well.
    map.clear_target(&root);
    assert!(
        map.implications(ok_sibling).is_none(),
        "writing holder must invalidate implications on holder.c"
    );
}

#[test]
fn variable_implications_loop_entry_clears_written_targets_across_layers() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let ok_written = binding_id(0);
    let ok_stable = binding_id(1);
    let x = NarrowTarget::Local(binding_id(2));
    let y = NarrowTarget::Local(binding_id(3));

    map.record_implications(
        ok_written,
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    map.record_implications(
        ok_stable,
        VariableImplications {
            on_true: vec![(y.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );

    // Clear loop-mutated target x at loop entry, enter loop, record a break
    // exit where an additional implication is added, and join at loop exit.
    let loop_id: vlie_hir_queries::ExprId<'_> =
        la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0));
    let break_id: vlie_hir_queries::ExprId<'_> =
        la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(1));
    let break_only = binding_id(4);
    let empty_transparent: FxHashSet<vlie_hir_queries::ExprId<'_>> = FxHashSet::default();

    map.clear_target(&x);
    map.begin_loop(loop_id, 0);
    assert!(
        map.implications(ok_written).is_none(),
        "implication referencing loop-mutated x must be cleared at loop entry"
    );
    assert!(
        map.implications(ok_stable).is_some(),
        "implication referencing loop-invariant y must survive loop entry"
    );
    // Zero-iteration break exit (has ok_stable only) vs body break (also adds break_only).
    map.record_loop_jump(
        0,
        break_id,
        smallvec::SmallVec::new(),
        vlie_hir_queries::LoopJump::Break,
    );
    map.record_implications(
        break_only,
        VariableImplications {
            on_true: vec![(y.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    map.record_loop_jump(
        0,
        break_id,
        smallvec::SmallVec::new(),
        vlie_hir_queries::LoopJump::Break,
    );
    map.finish_loop(loop_id, &empty_transparent);

    assert!(
        map.implications(ok_written).is_none(),
        "loop exit must not restore implication invalidated by loop write"
    );
    assert!(
        map.implications(ok_stable).is_some(),
        "loop exit preserves implication valid on every break exit"
    );
    assert!(
        map.implications(break_only).is_none(),
        "implication recorded on only one break exit must not survive loop join"
    );
}

#[test]
fn variable_implications_try_catch_finally_invalidates_and_overlays() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let ok_x = binding_id(0);
    let ok_y = binding_id(1);
    let ok_finally = binding_id(2);
    let x = NarrowTarget::Local(binding_id(3));
    let y = NarrowTarget::Local(binding_id(4));
    let z = NarrowTarget::Local(binding_id(5));
    let empty: FxHashSet<NarrowTarget<'_>> = FxHashSet::default();
    let writes_x: FxHashSet<_> = std::iter::once(x.clone()).collect();
    let writes_y: FxHashSet<_> = std::iter::once(y.clone()).collect();

    map.record_implications(
        ok_x,
        VariableImplications {
            on_true: vec![(x.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    map.record_implications(
        ok_y,
        VariableImplications {
            on_true: vec![(y.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );

    // Write x inside try body: catch and finally must drop ok_x while keeping ok_y.
    map.begin_try(ExprId::from_raw(la_arena::RawIdx::from_u32(0)));
    map.clear_target(&x);
    map.finish_try_body(&writes_x);
    assert!(
        map.implications(ok_x).is_none(),
        "catch must drop implication invalidated by try body write"
    );
    assert!(
        map.implications(ok_y).is_some(),
        "catch keeps implication not written in try body"
    );
    map.end_normal_flow();
    map.finish_try_catch(&empty);

    // Finally writes y and records a new implication ok_finally for z.
    map.begin_try_finally();
    assert!(map.implications(ok_x).is_none());
    assert!(map.implications(ok_y).is_some());
    map.clear_target(&y);
    map.record_implications(
        ok_finally,
        VariableImplications {
            on_true: vec![(z.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    map.finish_try_finally(&writes_y);

    assert!(map.implications(ok_x).is_none());
    assert!(
        map.implications(ok_y).is_none(),
        "finally write must invalidate ok_y in normal continuation"
    );
    let kept_finally = map
        .implications(ok_finally)
        .expect("implication recorded in finally must overlay onto continuation");
    assert_eq!(kept_finally.on_true, vec![(z, Narrowing::NotNull)]);
    assert!(map.graph.try_regions.is_empty());
}

#[test]
fn alias_value_survives_representative_write_and_join() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let source = NarrowTarget::Local(binding_id(0));
    let first = NarrowTarget::Local(binding_id(1));
    let second = NarrowTarget::Local(binding_id(2));
    let condition = binding_id(3);
    map.alias(&first, &source);
    map.alias(&second, &first);
    map.narrow_target(&second, Narrowing::NotNull);
    map.record_implications(
        condition,
        VariableImplications {
            on_true: vec![(source.clone(), Narrowing::NotNull)],
            ..VariableImplications::default()
        },
    );
    assert_eq!(map.representative(&second), source);
    assert!(map.has_narrowing(&source));
    map.defer_continuation();
    map.clear_target(&source);
    assert_eq!(map.representative(&second), first);
    assert!(!map.has_narrowing(&source));
    assert!(map.has_narrowing(&first));
    assert_eq!(
        map.implications(condition).unwrap().on_true,
        vec![(first.clone(), Narrowing::NotNull)]
    );
    map.join_continuation();
    assert_eq!(map.representative(&second), first);
    assert!(map.has_narrowing(&first));
    assert!(!map.has_narrowing(&source));
    assert_eq!(
        map.implications(condition).unwrap().on_true,
        vec![(first.clone(), Narrowing::NotNull)]
    );
    map.clear_target(&second);
    assert!(!map.has_narrowing(&second));
    assert!(map.has_narrowing(&first));
}

#[test]
fn receiver_copy_preserves_its_property_value_after_source_write() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let source = NarrowTarget::Local(binding_id(0));
    let receiver = NarrowTarget::Local(binding_id(1));
    let copied_property = NarrowTarget::Local(binding_id(2));
    let source_property =
        NarrowTarget::qualified(source.clone(), [smol_str::SmolStr::new("value")]);
    let receiver_property =
        NarrowTarget::qualified(receiver.clone(), [smol_str::SmolStr::new("value")]);
    map.alias(&receiver, &source);
    map.alias(&copied_property, &receiver_property);
    map.narrow_target(&copied_property, Narrowing::NotNull);
    assert_eq!(map.representative(&copied_property), source_property);
    map.clear_target(&source);
    assert_eq!(map.representative(&copied_property), receiver_property);
    assert!(map.has_narrowing(&receiver_property));
    assert!(!map.has_narrowing(&source_property));
    map.clear_target(&receiver);
    assert_eq!(map.representative(&copied_property), copied_property);
    assert!(map.has_narrowing(&copied_property));
    assert!(!map.has_narrowing(&receiver_property));
}

#[test]
fn receiver_alias_uses_the_same_property_key_as_this() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let owner = vlie_salsa::TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("", &["Receiver"]),
    );
    let receiver = vlie_hir_queries::PropertyReceiver::Dispatch(owner);
    let this = NarrowTarget::Receiver(receiver);
    let copy = NarrowTarget::Local(binding_id(0));
    let property = NarrowTarget::Property {
        receiver,
        name: "value".into(),
    };
    let copy_property = NarrowTarget::qualified(copy.clone(), ["value".into()]);
    map.alias(&copy, &this);
    map.narrow_target(&copy_property, Narrowing::NotNull);
    assert_eq!(map.representative(&copy_property), property);
    assert!(map.has_narrowing(&property));
    map.clear_target(&property);
    assert!(!map.has_narrowing(&copy_property));
}

#[test]
fn branch_copies_of_different_sources_do_not_become_aliases() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let left = NarrowTarget::Local(binding_id(0));
    let right = NarrowTarget::Local(binding_id(1));
    let first = NarrowTarget::Local(binding_id(2));
    let second = NarrowTarget::Local(binding_id(3));
    map.defer_continuation();
    map.alias(&first, &left);
    map.alias(&second, &left);
    let then = map.freeze_point();
    map.follow_continuation();
    map.alias(&first, &right);
    map.alias(&second, &right);
    let other = map.freeze_point();
    let joined = map.join_nodes(then, other);
    map.follow_point(joined);
    map.narrow_target(&first, Narrowing::NotNull);
    assert!(!map.has_narrowing(&second));
    assert_ne!(map.representative(&first), map.representative(&second));
}

#[test]
fn safe_call_facts_follow_surviving_names_at_join() {
    let db = db();
    let mut map = InferenceFlow::new(db.db(), vlie_declaration_index::ClassViewKey::POOL);
    let source = NarrowTarget::Local(binding_id(0));
    let copy = NarrowTarget::Local(binding_id(1));
    let call = ExprId::from_raw(la_arena::RawIdx::from_u32(0));
    map.defer_continuation();
    map.alias(&copy, &source);
    map.narrow_target(&copy, Narrowing::NotNull);
    map.join_safe_call(call);
    let facts = map.non_null_result(call);
    assert!(facts.contains(&(source, Narrowing::NotNull)));
    assert!(facts.contains(&(copy, Narrowing::NotNull)));
}

#[test]
fn typealias_nullable_nothing_comparison_narrows_subject() {
    let (mut db, file) =
        TestDb::single_kotlin("typealias N = Nothing?\nfun f(x: Any?, n: N) = x != n");
    db.seal_workspace();
    let db = db.db();

    let imports = vlie_name_resolution::import_map::file_import_map(db, file);
    let alias_nullable_nothing = vlie_type_hierarchy::type_resolve::resolve_type_ref_impl(
        db,
        &imports,
        &vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("N")),
    );
    assert!(vlie_inference_flow_facts::is_null_only_type(
        db,
        alias_nullable_nothing
    ));
    let nothing = Type::new(db, TypeKind::Never, Nullability::NotNull);
    assert!(vlie_inference_flow_facts::is_null_only_type(
        db,
        nothing.or_null(db)
    ));
    assert!(!vlie_inference_flow_facts::is_null_only_type(db, nothing));

    let func = vlie_hir_queries::FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let hir = vlie_hir_queries::function_body(db, func);
    let mut ctx = InferenceContext::new(db, func, hir, imports);
    let body_expr = ctx.bwsm.body.body_expr.expect("body expr");
    let vlie_hir_queries::Expr::BinaryOp { rhs, .. } = ctx.bwsm.body.exprs[body_expr] else {
        panic!("expected binary comparison");
    };
    ctx.in_progress
        .record_expr(rhs, InferTy::Resolved(alias_nullable_nothing));

    let (positive, negative) =
        vlie_inference_flow_attribution_kotlin::refinements_conditions::extract_narrowings::<
            vlie_inference_bodies::worklist_walk::WorklistWalk,
        >(&ctx, body_expr, |_| None);
    let x = NarrowTarget::Local(la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0)));
    assert!(positive.contains(&(x.clone(), Narrowing::NotNull)));
    assert!(negative.contains(&(x, Narrowing::Null)));
}

#[test]
fn true_or_rhs_does_not_leak_rhs_negative_narrowings() {
    for source in [
        "fun f(x: Any) = true || x is String",
        "fun f(x: Any) = false && x is String",
    ] {
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let db = db.db();
        let func = vlie_hir_queries::FunctionLoc::of_member(
            db,
            file.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let hir = vlie_hir_queries::function_body(db, func);
        let imports = vlie_name_resolution::import_map::file_import_map(db, file);
        let ctx = InferenceContext::new(db, func, hir, imports);
        fn kotlin_string<'db>(ctx: &InferenceContext<'db>, _: ExprId<'db>) -> Option<Type<'db>> {
            let string_id = vlie_salsa::TypeId::new(
                ctx.db,
                DeclOrigin::Error,
                FqName::from_segments("kotlin", &["String"]),
            );
            Some(Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: string_id,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            ))
        }
        let body_expr = ctx.bwsm.body.body_expr.expect("body expr");
        let (positive, negative) =
            vlie_inference_flow_attribution_kotlin::refinements_conditions::extract_narrowings::<
                vlie_inference_bodies::worklist_walk::WorklistWalk,
            >(&ctx, body_expr, |e| kotlin_string(&ctx, e));
        assert!(
            positive.is_empty(),
            "{source}: leaked positive {positive:?}"
        );
        assert!(
            negative.is_empty(),
            "{source}: leaked negative {negative:?}"
        );
    }
}
