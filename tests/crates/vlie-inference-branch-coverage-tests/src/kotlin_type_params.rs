// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unbounded, chained, captured, cyclic, diamond, and unavailable Kotlin type-parameter subjects.

use vlie_declaration_index::kotlin_builtin_type_id_in_view;
use vlie_hir_queries::flow::WhenCoverage;
use vlie_hir_queries::{
    Expr, ExprTypeMap, InferenceExtras, InferenceResult, SparseMap, SparseSet, TypeRefSource,
};
use vlie_inference_branch_coverage::flow_match::{in_progress_when_coverage, kotlin_when_coverage};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_hierarchy::declared_bounds::function_type_params;
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, Type, TypeKind};

use crate::support::{
    attribute_when, context, first_match, lookup, lookup_in, nominal, published_result,
    type_test_patterns,
};

#[test]
fn unbounded_chained_captured_and_cyclic_type_parameters_agree_in_progress_and_published() {
    let kotlin_any_src = "package kotlin\nopen class Any";
    let declarations = "\
sealed interface Root
class Sub1 : Root
class Sub2 : Root
class Box<T>(val v: T)
class Unbounded<T, U : T>
class Cyclic<A : B, B : A>
class Diamond<U : Root, V : Root, T> where T : U, T : V";

    // 1. Real generic method + star-projected `b.v` capture shape in both entry points,
    //    including published capture approximation (`Any?` + `captured_subjects`).
    let (mut method_fixture, method_sf) = TestDb::single_kotlin(
        "fun <T, U : T> probe(x: T, y: U, b: Box<*>) = when (b.v) { is Any -> 1; null -> 2 }",
    );
    method_fixture.add_kotlin(kotlin_any_src);
    method_fixture.add_kotlin(declarations);
    method_fixture.seal_workspace();
    let db = method_fixture.db();
    let base_ctx = context(db, method_sf, 0);
    let kotlin_any = nominal(db, lookup_in(&base_ctx, "kotlin", "Any"));
    let kotlin_any_nullable = kotlin_any.with_top_nullability(db, Nullability::Nullable);
    let (_, method_tp_owner) =
        function_type_params(db, base_ctx.func).expect("generic function type params");
    let box_owner = lookup(&base_ctx, "Box");
    let unbounded = lookup(&base_ctx, "Unbounded");
    let cyclic = lookup(&base_ctx, "Cyclic");
    let diamond = lookup(&base_ctx, "Diamond");

    let method_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: method_tp_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let method_u = Type::new(
        db,
        TypeKind::TypeParam {
            owner: method_tp_owner,
            index: 1,
        },
        Nullability::NotNull,
    );
    let class_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: unbounded,
            index: 0,
        },
        Nullability::NotNull,
    );
    let box_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: box_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let star_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: box_owner,
            index: 0,
            upper: box_t,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    for (label, live_subject, published_subject, mark_captured) in [
        ("method unbounded T", method_t, method_t, false),
        ("method chained U : T", method_u, method_u, false),
        ("class unbounded T", class_t, class_t, false),
        (
            "star-projection capture b.v (approximated to Any? on publish)",
            star_capture,
            kotlin_any_nullable,
            true,
        ),
        (
            "direct captured subject over unbounded T",
            star_capture,
            star_capture,
            true,
        ),
    ] {
        let mut ctx = context(db, method_sf, 0);
        let id = attribute_when(&mut ctx, live_subject, &[kotlin_any]);
        let (_, scrutinee) = first_match(&ctx);
        if mark_captured {
            let access = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(eid, e)| matches!(e, Expr::FieldAccess { .. }).then_some(eid))
                .expect("b.v access");
            ctx.captured_results.insert(access, star_capture);
        }
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(WhenCoverage::Exhaustive),
            "in-progress `{label}`"
        );
        let pat = type_test_patterns(&ctx)[0];
        let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
        slots[scrutinee.into_raw().into_u32() as usize] = Some(published_subject);
        let extras = InferenceExtras {
            type_ref_resolutions: Box::new([(TypeRefSource::Pattern { pat }, kotlin_any)]),
            captured_subjects: if mark_captured {
                SparseSet::from_keys(vec![scrutinee])
            } else {
                SparseSet::empty()
            },
            ..InferenceExtras::default()
        };
        let infer = InferenceResult::new(
            ExprTypeMap::from_slots(slots),
            SparseMap::empty(),
            SparseMap::empty(),
            SparseMap::empty(),
            SparseMap::empty(),
            vec![],
            extras,
        );
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, WhenCoverage::Exhaustive)],
            "published `{label}`"
        );
    }

    // 2. Near misses: without `null`, unbounded `T`, chained `U : T`, and `Box<*>`
    //    are Missing in both entry points, whereas definitely non-null `T & Any` is Exhaustive.
    let (mut fixture_no_null, sf_no_null) =
        TestDb::single_kotlin("fun <T, U : T> f(x: T) = when(x) { is Any -> 1 }");
    fixture_no_null.add_kotlin(kotlin_any_src);
    fixture_no_null.add_kotlin(declarations);
    fixture_no_null.seal_workspace();
    let db2 = fixture_no_null.db();
    let ctx2 = context(db2, sf_no_null, 0);
    let any2 = nominal(db2, lookup_in(&ctx2, "kotlin", "Any"));
    let (_, tp_owner2) = function_type_params(db2, ctx2.func).expect("generic fun");
    let t2 = Type::new(
        db2,
        TypeKind::TypeParam {
            owner: tp_owner2,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u2 = Type::new(
        db2,
        TypeKind::TypeParam {
            owner: tp_owner2,
            index: 1,
        },
        Nullability::NotNull,
    );
    let dnn_t2 = Type::new(
        db2,
        TypeKind::Intersection(Box::new([t2, any2])),
        Nullability::NotNull,
    );
    for (label, subject, expected) in [
        (
            "unbounded T without null",
            t2,
            WhenCoverage::Missing { finite: false },
        ),
        (
            "chained U : T without null",
            u2,
            WhenCoverage::Missing { finite: false },
        ),
        (
            "definitely non-null T & Any",
            dnn_t2,
            WhenCoverage::Exhaustive,
        ),
    ] {
        let mut ctx_case = context(db2, sf_no_null, 0);
        let id_case = attribute_when(&mut ctx_case, subject, &[any2]);
        let (_, scrutinee) = first_match(&ctx_case);
        assert_eq!(
            in_progress_when_coverage(&ctx_case, id_case),
            Some(expected),
            "in-progress `{label}`"
        );
        let pat = type_test_patterns(&ctx_case)[0];
        let infer = published_result(&ctx_case, scrutinee, subject, &[(pat, any2)]);
        assert_eq!(
            kotlin_when_coverage(db2, ctx_case.file, &ctx_case.bwsm, &infer),
            [(id_case, expected)],
            "published `{label}`"
        );
    }

    // 3. Cyclic `<A : B, B : A>` and diamond `<U : Root, V : Root, T>` bounds in both entry points.
    let cyclic_a = Type::new(
        db,
        TypeKind::TypeParam {
            owner: cyclic,
            index: 0,
        },
        Nullability::NotNull,
    );
    let diamond_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: diamond,
            index: 2,
        },
        Nullability::NotNull,
    );
    for (label, subject, expected) in [
        (
            "cyclic <A : B, B : A>",
            cyclic_a,
            WhenCoverage::Missing { finite: false },
        ),
        (
            "diamond <T : U, T : V>",
            diamond_t,
            WhenCoverage::Exhaustive,
        ),
    ] {
        let mut ctx_case = context(db, method_sf, 0);
        let id_case = attribute_when(&mut ctx_case, subject, &[kotlin_any]);
        let (_, scrutinee) = first_match(&ctx_case);
        assert_eq!(
            in_progress_when_coverage(&ctx_case, id_case),
            Some(expected),
            "in-progress `{label}`"
        );
        let pat = type_test_patterns(&ctx_case)[0];
        let infer = published_result(&ctx_case, scrutinee, subject, &[(pat, kotlin_any)]);
        assert_eq!(
            kotlin_when_coverage(db, ctx_case.file, &ctx_case.bwsm, &infer),
            [(id_case, expected)],
            "published `{label}`"
        );
    }

    // 4. Modeled builtin `kotlin.Any` without declared `package kotlin` in both entry points.
    let (mut bare_fixture, bare_sf) =
        TestDb::single_kotlin("fun <T> f(x: T) = when(x) { is Any -> 1; null -> 2 }");
    bare_fixture.seal_workspace();
    let bare_db = bare_fixture.db();
    let mut bare_ctx = context(bare_db, bare_sf, 0);
    let (_, bare_owner) = function_type_params(bare_db, bare_ctx.func).expect("bare fun <T>");
    let bare_t = Type::new(
        bare_db,
        TypeKind::TypeParam {
            owner: bare_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let modeled_any = nominal(
        bare_db,
        kotlin_builtin_type_id_in_view(bare_db, bare_ctx.view, "Any").expect("modeled Any"),
    );
    assert!(modeled_any.has_error(bare_db));
    let bare_id = attribute_when(&mut bare_ctx, bare_t, &[modeled_any]);
    let (_, bare_scrutinee) = first_match(&bare_ctx);
    assert_eq!(
        in_progress_when_coverage(&bare_ctx, bare_id),
        Some(WhenCoverage::Exhaustive),
        "in-progress modeled Any covers unbounded T + null"
    );
    let bare_pat = type_test_patterns(&bare_ctx)[0];
    let bare_infer = published_result(
        &bare_ctx,
        bare_scrutinee,
        bare_t,
        &[(bare_pat, modeled_any)],
    );
    assert_eq!(
        kotlin_when_coverage(bare_db, bare_ctx.file, &bare_ctx.bwsm, &bare_infer),
        [(bare_id, WhenCoverage::Exhaustive)],
        "published modeled Any covers unbounded T + null"
    );
}

#[test]
fn unavailable_and_out_of_range_type_parameters_stay_unknown_in_both_entry_points() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun f(x: Any?) = when(x) { is Any -> 1; null -> 2 }");
    let (_, extra_file) = fixture.add_kotlin("class Box<T>");
    fixture.seal_workspace();
    let db = fixture.db();
    let base_ctx = context(db, sf, 0);
    let box_owner = lookup(&base_ctx, "Box");
    let modeled_any = nominal(
        db,
        kotlin_builtin_type_id_in_view(db, base_ctx.view, "Any").expect("modeled Any"),
    );

    let error_owner = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("", &["MissingOwner"]),
    );
    let vanished_owner = TypeId::new(
        db,
        DeclOrigin::Source(extra_file),
        FqName::from_segments("", &["VanishedOwner"]),
    );
    let unloadable_bytecode_owner = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("pkg", &["MissingBytecodeOwner"]),
    );
    let out_of_range = Type::new(
        db,
        TypeKind::TypeParam {
            owner: box_owner,
            index: 99,
        },
        Nullability::NotNull,
    );
    let self_placeholder = Type::capture_self_placeholder(db, box_owner, 0);
    let captured_over_corrupt = Type::new(
        db,
        TypeKind::Captured {
            owner: box_owner,
            index: 0,
            upper: out_of_range,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cyclic_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: box_owner,
            index: 0,
            upper: self_placeholder,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    for (label, corrupt_subject) in [
        (
            "DeclOrigin::Error owner",
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: error_owner,
                    index: 0,
                },
                Nullability::NotNull,
            ),
        ),
        (
            "vanished DeclOrigin::Source owner",
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: vanished_owner,
                    index: 0,
                },
                Nullability::NotNull,
            ),
        ),
        (
            "unloadable DeclOrigin::Bytecode owner",
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: unloadable_bytecode_owner,
                    index: 0,
                },
                Nullability::NotNull,
            ),
        ),
        ("out-of-range TypeParam index", out_of_range),
        (
            "nullable out-of-range TypeParam?",
            out_of_range.with_top_nullability(db, Nullability::Nullable),
        ),
        ("raw capture_self_placeholder", self_placeholder),
        ("capture over out-of-range TypeParam", captured_over_corrupt),
        ("self-cyclic capture", cyclic_capture),
    ] {
        let mut ctx = context(db, sf, 0);
        let id = attribute_when(&mut ctx, corrupt_subject, &[modeled_any]);
        let (_, scrutinee) = first_match(&ctx);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(WhenCoverage::Unknown),
            "in-progress `{label}` must retain Unknown rather than synthesizing Any?"
        );
        let pat = type_test_patterns(&ctx)[0];
        let infer = published_result(&ctx, scrutinee, corrupt_subject, &[(pat, modeled_any)]);
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, WhenCoverage::Unknown)],
            "published `{label}` must retain Unknown rather than synthesizing Any?"
        );
    }
}

#[test]
fn nullable_bounded_chained_and_captured_type_parameters_preserve_nullability() {
    let kotlin_any_src = "package kotlin\nopen class Any";
    let declarations = "\
sealed interface Root
class Sub1 : Root
class Sub2 : Root
class Box<T : Root>(val v: T?)
class NullableBound<T : Root?, U : T>
class NonNullBound<T : Root, U : T?>";

    let (mut no_null_fixture, no_null_sf) =
        TestDb::single_kotlin("fun f(x: Any?) = when(x) { is Sub1 -> 1; is Sub2 -> 2 }");
    no_null_fixture.add_kotlin(kotlin_any_src);
    no_null_fixture.add_kotlin(declarations);
    no_null_fixture.seal_workspace();
    let db = no_null_fixture.db();
    let base_ctx = context(db, no_null_sf, 0);
    let any = nominal(db, lookup_in(&base_ctx, "kotlin", "Any"));
    let root = nominal(db, lookup(&base_ctx, "Root"));
    let sub1 = nominal(db, lookup(&base_ctx, "Sub1"));
    let sub2 = nominal(db, lookup(&base_ctx, "Sub2"));
    let box_owner = lookup(&base_ctx, "Box");
    let nullable_bound = lookup(&base_ctx, "NullableBound");
    let nonnull_bound = lookup(&base_ctx, "NonNullBound");

    let t_nullable_bound = Type::new(
        db,
        TypeKind::TypeParam {
            owner: nullable_bound,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_chained_nullable_bound = Type::new(
        db,
        TypeKind::TypeParam {
            owner: nullable_bound,
            index: 1,
        },
        Nullability::NotNull,
    );
    let nullable_captured_root = Type::new(
        db,
        TypeKind::Captured {
            owner: box_owner,
            index: 0,
            upper: root,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::Nullable,
    );
    let dnn_nullable_bound = Type::new(
        db,
        TypeKind::Intersection(Box::new([t_nullable_bound, any])),
        Nullability::NotNull,
    );
    let dnn_nullable_captured = Type::new(
        db,
        TypeKind::Intersection(Box::new([nullable_captured_root, any])),
        Nullability::NotNull,
    );
    // kotlinc 2.5.0 keeps each declared bound's own nullability when unwrapping a
    // type parameter, so use-site `T?` with non-null bound `T : Root` is covered
    // by `is Sub1; is Sub2`.
    let t_use_site_nullable = Type::new(
        db,
        TypeKind::TypeParam {
            owner: nonnull_bound,
            index: 0,
        },
        Nullability::Nullable,
    );
    let u_bound_use_site_nullable = Type::new(
        db,
        TypeKind::TypeParam {
            owner: nonnull_bound,
            index: 1,
        },
        Nullability::NotNull,
    );

    for (label, subject, expected) in [
        (
            "T : Root? without null",
            t_nullable_bound,
            WhenCoverage::Missing { finite: true },
        ),
        (
            "U : T with T : Root? without null",
            u_chained_nullable_bound,
            WhenCoverage::Missing { finite: true },
        ),
        (
            "nullable Captured(out Root)? without null",
            nullable_captured_root,
            WhenCoverage::Missing { finite: true },
        ),
        (
            "T & Any overrides nullable bound T : Root?",
            dnn_nullable_bound,
            WhenCoverage::Exhaustive,
        ),
        (
            "Captured? & Any overrides nullable capture",
            dnn_nullable_captured,
            WhenCoverage::Exhaustive,
        ),
        (
            "use-site T? over non-null T : Root matches kotlinc 2.5",
            t_use_site_nullable,
            WhenCoverage::Exhaustive,
        ),
        (
            "chained U : T? over non-null T : Root matches kotlinc 2.5",
            u_bound_use_site_nullable,
            WhenCoverage::Exhaustive,
        ),
    ] {
        let mut ctx = context(db, no_null_sf, 0);
        let id = attribute_when(&mut ctx, subject, &[sub1, sub2]);
        let (_, scrutinee) = first_match(&ctx);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "in-progress `{label}`"
        );
        let pats = type_test_patterns(&ctx);
        let infer = published_result(
            &ctx,
            scrutinee,
            subject,
            &[(pats[0], sub1), (pats[1], sub2)],
        );
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, expected)],
            "published `{label}`"
        );
    }

    // Adding `null` makes every nullable-bound and nullable-capture subject exhaustive.
    let (mut with_null_fixture, with_null_sf) =
        TestDb::single_kotlin("fun f(x: Any?) = when(x) { is Sub1 -> 1; is Sub2 -> 2; null -> 3 }");
    with_null_fixture.add_kotlin(kotlin_any_src);
    with_null_fixture.add_kotlin(declarations);
    with_null_fixture.seal_workspace();
    let db_null = with_null_fixture.db();
    let ctx_null = context(db_null, with_null_sf, 0);
    let root_n = nominal(db_null, lookup(&ctx_null, "Root"));
    let sub1_n = nominal(db_null, lookup(&ctx_null, "Sub1"));
    let sub2_n = nominal(db_null, lookup(&ctx_null, "Sub2"));
    let box_n = lookup(&ctx_null, "Box");
    let nb_n = lookup(&ctx_null, "NullableBound");
    for (label, subject) in [
        (
            "T : Root? with null",
            Type::new(
                db_null,
                TypeKind::TypeParam {
                    owner: nb_n,
                    index: 0,
                },
                Nullability::NotNull,
            ),
        ),
        (
            "U : T with T : Root? with null",
            Type::new(
                db_null,
                TypeKind::TypeParam {
                    owner: nb_n,
                    index: 1,
                },
                Nullability::NotNull,
            ),
        ),
        (
            "nullable Captured(out Root)? with null",
            Type::new(
                db_null,
                TypeKind::Captured {
                    owner: box_n,
                    index: 0,
                    upper: root_n,
                    lower: None,
                    site: CaptureSite::Expression(0),
                    siblings: Box::default(),
                },
                Nullability::Nullable,
            ),
        ),
    ] {
        let mut ctx = context(db_null, with_null_sf, 0);
        let id = attribute_when(&mut ctx, subject, &[sub1_n, sub2_n]);
        let (_, scrutinee) = first_match(&ctx);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(WhenCoverage::Exhaustive),
            "in-progress `{label}`"
        );
        let pats = type_test_patterns(&ctx);
        let infer = published_result(
            &ctx,
            scrutinee,
            subject,
            &[(pats[0], sub1_n), (pats[1], sub2_n)],
        );
        assert_eq!(
            kotlin_when_coverage(db_null, ctx.file, &ctx.bwsm, &infer),
            [(id, WhenCoverage::Exhaustive)],
            "published `{label}`"
        );
    }
}

#[test]
fn compound_and_chained_corrupt_type_parameters_propagate_unknown_and_preserve_positive_proofs() {
    let (mut fixture, sf_partial) =
        TestDb::single_kotlin("fun f(x: Any) = when(x) { is Sub1 -> 1 }");
    let (sf_complete, _) =
        fixture.add_kotlin("fun g(x: Any) = when(x) { is Sub1 -> 1; is Sub2 -> 2 }");
    fixture.add_kotlin(
        "\
sealed interface Root
class Sub1 : Root
class Sub2 : Root
open class Open
class Box<T>
class Pair<A, B>
class BadBound<U : MissingBound>
class ChainedBad<V : U, U : MissingBound>
class Diamond<U : Root, V : Root, T> where T : U, T : V",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let base_ctx = context(db, sf_partial, 0);
    let root = nominal(db, lookup(&base_ctx, "Root"));
    let sub1 = nominal(db, lookup(&base_ctx, "Sub1"));
    let sub2 = nominal(db, lookup(&base_ctx, "Sub2"));
    let open = nominal(db, lookup(&base_ctx, "Open"));
    let box_owner = lookup(&base_ctx, "Box");
    let pair_owner = lookup(&base_ctx, "Pair");
    let bad_bound_owner = lookup(&base_ctx, "BadBound");
    let chained_bad_owner = lookup(&base_ctx, "ChainedBad");
    let diamond_owner = lookup(&base_ctx, "Diamond");

    let out_of_range = Type::new(
        db,
        TypeKind::TypeParam {
            owner: box_owner,
            index: 99,
        },
        Nullability::NotNull,
    );
    let placeholder = Type::capture_self_placeholder(db, box_owner, 0);
    let self_cyclic_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: box_owner,
            index: 0,
            upper: placeholder,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let mutual_cyclic_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: pair_owner,
            index: 0,
            upper: Type::capture_self_placeholder(db, pair_owner, 1),
            lower: None,
            site: CaptureSite::Expression(1),
            siblings: Box::new([CaptureBounds {
                index: 1,
                upper: Type::capture_self_placeholder(db, pair_owner, 0),
                lower: None,
            }]),
        },
        Nullability::NotNull,
    );
    let diamond_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: diamond_owner,
            index: 2,
        },
        Nullability::NotNull,
    );
    let error_ty = Type::new_error(db);
    let bad_bound_u = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bad_bound_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let chained_bad_v = Type::new(
        db,
        TypeKind::TypeParam {
            owner: chained_bad_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let inter = |parts: Vec<_>| {
        Type::new(
            db,
            TypeKind::Intersection(parts.into_boxed_slice()),
            Nullability::NotNull,
        )
    };

    for (label, subject) in [
        ("Open & OutOfRangeParam", inter(vec![open, out_of_range])),
        ("Open & CapturePlaceholder", inter(vec![open, placeholder])),
        (
            "Open & SelfCyclicCapture",
            inter(vec![open, self_cyclic_capture]),
        ),
        (
            "Open & MutualCyclicCapture",
            inter(vec![open, mutual_cyclic_capture]),
        ),
        (
            "Root & OutOfRangeParam uncovered",
            inter(vec![root, out_of_range]),
        ),
        ("Open & Error", inter(vec![open, error_ty])),
        ("U : MissingBound", bad_bound_u),
        ("V : U with U : MissingBound", chained_bad_v),
    ] {
        let mut ctx = context(db, sf_partial, 0);
        let id = attribute_when(&mut ctx, subject, &[sub1]);
        let (_, scrutinee) = first_match(&ctx);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(WhenCoverage::Unknown),
            "in-progress `{label}`"
        );
        let pat = type_test_patterns(&ctx)[0];
        let infer = published_result(&ctx, scrutinee, subject, &[(pat, sub1)]);
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, WhenCoverage::Unknown)],
            "published `{label}`"
        );
    }

    // Legitimate diamond bounds are not treated as cycles and still report Missing.
    {
        let mut ctx = context(db, sf_partial, 0);
        let id = attribute_when(&mut ctx, diamond_t, &[sub1]);
        let (_, scrutinee) = first_match(&ctx);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(WhenCoverage::Missing { finite: true }),
            "in-progress diamond missing"
        );
        let pat = type_test_patterns(&ctx)[0];
        let infer = published_result(&ctx, scrutinee, diamond_t, &[(pat, sub1)]);
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, WhenCoverage::Missing { finite: true })],
            "published diamond missing"
        );
    }

    // Positive proofs survive even beside a corrupt or unresolved sibling component.
    for (label, subject) in [
        (
            "Root & OutOfRangeParam covered",
            inter(vec![root, out_of_range]),
        ),
        (
            "Root & CapturePlaceholder covered",
            inter(vec![root, placeholder]),
        ),
        (
            "Root & SelfCyclicCapture covered",
            inter(vec![root, self_cyclic_capture]),
        ),
        (
            "Root & MutualCyclicCapture covered",
            inter(vec![root, mutual_cyclic_capture]),
        ),
        ("Root & Error covered", inter(vec![root, error_ty])),
    ] {
        let mut ctx = context(db, sf_complete, 0);
        let id = attribute_when(&mut ctx, subject, &[sub1, sub2]);
        let (_, scrutinee) = first_match(&ctx);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(WhenCoverage::Exhaustive),
            "in-progress `{label}`"
        );
        let pats = type_test_patterns(&ctx);
        let infer = published_result(
            &ctx,
            scrutinee,
            subject,
            &[(pats[0], sub1), (pats[1], sub2)],
        );
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, WhenCoverage::Exhaustive)],
            "published `{label}`"
        );
    }
}
