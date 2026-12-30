// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{DeclOrigin, FqName, TestDb};
use vlie_types::Nullability;
use vlie_types::PrimitiveType;

use vlie_hir::Expr;

use crate::context::InferenceContext;

use super::*;

fn db() -> TestDb {
    TestDb::default()
}

fn first_function(db: &dyn Db, file: vlie_salsa::SourceFile) -> vlie_hir::FunctionLoc<'_> {
    vlie_hir::FunctionLoc::of_member(db, file.file_id(db), vlie_def::ItemLoc::top_level(0), 0)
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
    let mut map = TypeRefinementMap::new(db.db(), vlie_def::ClassViewKey::POOL);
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
        receiver: vlie_hir::PropertyReceiver::Dispatch(owner),
        name: "p".into(),
    };
    let added = NarrowTarget::Property {
        receiver: vlie_hir::PropertyReceiver::Dispatch(other),
        name: "p".into(),
    };
    map.narrow_target(kept.clone(), Narrowing::NotNull);
    map.narrow_target(written.clone(), Narrowing::NotNull);
    map.save_top();
    map.clear_target(&written);
    map.narrow_target(added.clone(), Narrowing::NotNull);
    map.join_saved();
    assert!(map.has_narrowing(&kept));
    assert!(!map.has_narrowing(&written));
    assert!(!map.has_narrowing(&added));
    assert!(map.saved.is_empty());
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
        let hir = vlie_hir::function_body(db, func);
        let imports = vlie_resolve::import_map::file_import_map(db, file);
        let ty = nullable_object(db);
        let ctx = InferenceContext::new(db, func, hir, imports);
        let (yes, no) = extract_narrowings(&ctx, ctx.bwsm.body.body_expr.unwrap(), &|_| Some(ty));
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
    let hir = vlie_hir::function_body(db, func);
    // Wrap lowered HIR directly so parser depth limits cannot truncate the test.
    let imports = vlie_resolve::import_map::file_import_map(db, file);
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
    let mut map: TypeRefinementMap<'_> =
        TypeRefinementMap::new(db.db(), vlie_def::ClassViewKey::POOL);
    map.narrow_target(a_inner.clone(), Narrowing::NotNull);
    map.narrow_target(a_inner_text.clone(), Narrowing::NotNull);
    map.narrow_target(a_other.clone(), Narrowing::NotNull);
    map.narrow_target(b_inner.clone(), Narrowing::NotNull);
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
            vlie_hir::NarrowRoot::Local(id) if *id == a => Some(vlie_hir::NarrowRoot::Local(b)),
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
    let mut map: TypeRefinementMap<'_> =
        TypeRefinementMap::new(db.db(), vlie_def::ClassViewKey::POOL);
    let b = make_binding_id();
    let ty = Type::new_primitive(db.db(), PrimitiveType::Int);
    map.narrow_target(NarrowTarget::Local(b), Narrowing::IsType(ty));
    let base = nullable_object(db.db());
    let narrowed = map.narrowed_type(b, base, db.db());
    assert_ne!(narrowed, base);
    map.clear_target(&NarrowTarget::Local(b));
    assert_eq!(map.narrowed_type(b, base, db.db()), base);
}

#[test]
fn not_null_narrowing_strips_nullable() {
    let db = db();
    let mut map: TypeRefinementMap<'_> =
        TypeRefinementMap::new(db.db(), vlie_def::ClassViewKey::POOL);
    let b = make_binding_id();
    map.narrow_target(NarrowTarget::Local(b), Narrowing::NotNull);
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

    let mut then_layer = RefinementLayer::default();
    then_layer.narrowings.insert(
        NarrowTarget::Local(b),
        smallvec::smallvec![narrowing.clone()],
    );

    let mut else_layer = RefinementLayer::default();
    else_layer.narrowings.insert(
        NarrowTarget::Local(b),
        smallvec::smallvec![narrowing.clone()],
    );

    let merged = TypeRefinementMap::merge_layers(
        db.db(),
        vlie_def::ClassViewKey::POOL,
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

    let mut then_layer = RefinementLayer::default();
    then_layer.narrowings.insert(
        NarrowTarget::Local(b),
        smallvec::smallvec![Narrowing::IsType(ty)],
    );

    let else_layer = RefinementLayer::default(); // no narrowings

    let merged = TypeRefinementMap::merge_layers(
        db.db(),
        vlie_def::ClassViewKey::POOL,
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
    let java_view = vlie_def::ClassViewKey::of_file(db, java.file_id(db));
    let kotlin_view = vlie_def::ClassViewKey::of_file(db, kotlin.file_id(db));
    let target = NarrowTarget::Local(make_binding_id());
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    fn layer<'db>(
        target: &NarrowTarget<'db>,
        facts: SmallVec<[Narrowing<'db>; 2]>,
    ) -> RefinementLayer<'db> {
        RefinementLayer {
            narrowings: std::iter::once((target.clone(), facts)).collect(),
            ..RefinementLayer::default()
        }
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
        let merged = TypeRefinementMap::merge_layers(db, view, left, Some(right));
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
    let view = vlie_def::ClassViewKey::of_file(db, file);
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
                site: vlie_types::CaptureSite::Receiver,
                siblings: Box::default(),
            },
            Nullability::NotNull,
        )
    };
    let alias = |expansion| {
        Type::new(
            db,
            TypeKind::Alias {
                alias_id: id("MaybeA"),
                expansion,
            },
            Nullability::NotNull,
        )
    };
    let infer_var = Type::new(
        db,
        TypeKind::InferVar {
            id: vlie_types::InferVarId::new(0),
            flavour: vlie_types::InferVarFlavour::Invocation,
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
            crate::kotlin_view::definitely_non_null(db, view, t),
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
        ("nullable alias expansion", alias(nullable_a), false),
        ("non-null alias expansion", alias(a), true),
        (
            "nested nullable compounds",
            alias(flexible(captured(intersection(vec![t, u])))),
            false,
        ),
    ] {
        assert_eq!(type_excludes_null(db, view, ty), expected, "{label}");
    }
}

#[test]
fn save_restore_top() {
    let db = db();
    let mut map: TypeRefinementMap<'_> =
        TypeRefinementMap::new(db.db(), vlie_def::ClassViewKey::POOL);
    let b = make_binding_id();
    map.save_top();
    map.narrow_target(NarrowTarget::Local(b), Narrowing::NotNull);
    assert!(
        map.layers
            .last()
            .unwrap()
            .narrowings
            .contains_key(&NarrowTarget::Local(b))
    );
    map.restore_saved();
    assert!(
        !map.layers
            .last()
            .unwrap()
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
    let mut map = TypeRefinementMap::new(db.db(), vlie_def::ClassViewKey::POOL);
    map.narrow_target(y.clone(), Narrowing::NotNull);
    map.begin_try();
    map.narrow_target(x.clone(), Narrowing::NotNull);
    map.finish_try_body(false, &empty);
    assert!(
        !map.has_narrowing(&x),
        "catch cannot assume body assertions"
    );
    assert!(
        map.has_narrowing(&y),
        "catch keeps entry facts not written in body"
    );
    map.clear_target(&y);
    map.finish_try_catch(true, &writes_y);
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
    assert!(map.try_stack.is_empty());

    // 2. Finally writes x without re-narrowing: continuation drops x.
    map.begin_try();
    map.finish_try_body(false, &empty);
    map.begin_try_finally();
    map.clear_target(&x);
    let writes_x: FxHashSet<_> = std::iter::once(x.clone()).collect();
    map.finish_try_finally(&writes_x);
    assert!(
        !map.has_narrowing(&x),
        "finally write invalidates normal-exit x"
    );
    assert!(map.try_stack.is_empty());

    // 3. Finally writes x and re-asserts NotNull: stale pre-finally IsType
    //    is dropped while finally's NotNull reaches the continuation.
    let int_ty = Type::new_primitive(db.db(), PrimitiveType::Int);
    map.begin_try();
    map.narrow_target(x.clone(), Narrowing::IsType(int_ty));
    map.finish_try_body(false, &empty);
    map.begin_try_finally();
    map.clear_target(&x);
    map.narrow_target(x.clone(), Narrowing::NotNull);
    map.finish_try_finally(&writes_x);
    assert_eq!(
        map.layers
            .last()
            .unwrap()
            .narrowings
            .get(&x)
            .map(|v| v.as_slice()),
        Some(&[Narrowing::NotNull][..]),
        "stale IsType from try body must be dropped when finally overwrites x"
    );
    assert!(map.try_stack.is_empty());
}

#[test]
fn diverging_try_and_finally_preserve_unreachable_flag() {
    let db = db();
    let empty = FxHashSet::default();

    // Diverging finally overrides a normally-completing try body.
    let mut map = TypeRefinementMap::new(db.db(), vlie_def::ClassViewKey::POOL);
    map.begin_try();
    map.finish_try_body(false, &empty);
    map.begin_try_finally();
    map.mark_unreachable();
    map.finish_try_finally(&empty);
    assert!(
        map.is_unreachable(),
        "diverging finally must mark the continuation unreachable"
    );

    // Try and all catches diverging without finally marks continuation unreachable.
    let mut map = TypeRefinementMap::new(db.db(), vlie_def::ClassViewKey::POOL);
    map.begin_try();
    map.finish_try_body(true, &empty);
    map.finish_try_catch(true, &empty);
    map.finish_try_without_finally();
    assert!(
        map.is_unreachable(),
        "try whose body and all catches diverge must be unreachable"
    );
}

#[test]
fn nullable_intersection_and_platform_capture_preserve_nullability() {
    let (mut fixture, file) = TestDb::single_kotlin("open class A; interface B");
    fixture.seal_workspace();
    let db = fixture.db();
    let file = file.file_id(db);
    let view = vlie_def::ClassViewKey::of_file(db, file);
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

    let mut map = TypeRefinementMap::new(db, view);
    let x = NarrowTarget::Local(make_binding_id());
    map.narrow_target(x.clone(), Narrowing::IsType(nullable_b));
    map.narrow_target(x.clone(), Narrowing::IsType(nullable_b));
    assert_eq!(
        map.layers.last().unwrap().narrowings.get(&x).unwrap().len(),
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
            site: vlie_types::CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    assert!(
        !type_excludes_null(db, view, platform_capture),
        "a platform capture with Unknown outer nullability does not exclude null"
    );
}
