// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Value conditions (null-only, singletons, companions, enum entries), flow exclusions, and multi-when bodies.

use vlie_hir_queries::flow::WhenCoverage;
use vlie_hir_queries::{
    DefId, DefKind, Expr, ExprTypeMap, InferenceExtras, InferenceResult, MemberId, SparseMap,
    TypeName, TypeRefSource, WhenCase,
};
use vlie_inference_branch_coverage::flow_match::{in_progress_when_coverage, kotlin_when_coverage};
use vlie_inference_flow_facts::Narrowing;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::support::{
    attribute_when, context, first_match, literal_pattern_exprs, lookup, lookup_in, nominal,
    type_test_patterns,
};

#[test]
fn null_only_expressions_open_singletons_and_companion_objects_cover_exact_cases() {
    // 1. A non-literal expression of type `Nothing?` (`val n: Nothing? = null; n -> 1`)
    //    covers `WhenCase::Null` in both in-progress and published `InferenceResult`.
    let (mut fixture, sf) = TestDb::single_kotlin(
        "fun f(x: Boolean?, n: Nothing?) = when(x) { n -> 0; true -> 1; false -> 2 }",
    );
    fixture.add_kotlin("package kotlin\nclass Boolean");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let (id, scrutinee) = first_match(&ctx);
    let boolean = lookup_in(&ctx, "kotlin", "Boolean");
    let nullable_bool = nominal(db, boolean).with_top_nullability(db, Nullability::Nullable);
    let null_only = Type::new_never(db, Nullability::Nullable);
    let n_expr = literal_pattern_exprs(&ctx)[0];
    ctx.in_progress
        .record_expr(scrutinee, InferTy::Resolved(nullable_bool));
    ctx.in_progress
        .record_expr(n_expr, InferTy::Resolved(null_only));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Exhaustive),
        "in-progress Nothing? expression covers null"
    );
    let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
    slots[scrutinee.into_raw().into_u32() as usize] = Some(nullable_bool);
    slots[n_expr.into_raw().into_u32() as usize] = Some(null_only);
    let mut infer = InferenceResult::empty();
    infer.expr_types = ExprTypeMap::from_slots(slots);
    assert_eq!(
        kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
        [(id, WhenCoverage::Exhaustive)],
        "published Nothing? expression covers null"
    );

    // 2. An open standalone `object Singleton` subject is covered by `Singleton -> 1`.
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(s: Any) = when(s) { Singleton -> 1 }");
    fixture.add_kotlin("object Singleton");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let singleton_id = lookup(&ctx, "Singleton");
    let singleton_ty = nominal(db, singleton_id);
    let (id, scrutinee) = first_match(&ctx);
    let case_expr = literal_pattern_exprs(&ctx)[0];
    ctx.in_progress
        .record_expr(scrutinee, InferTy::Resolved(singleton_ty));
    ctx.in_progress.record_type_name(case_expr, singleton_id);
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Exhaustive),
        "open singleton object self-covers in progress"
    );
    let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
    slots[scrutinee.into_raw().into_u32() as usize] = Some(singleton_ty);
    let extras = InferenceExtras {
        type_names: SparseMap::from_entries(vec![(case_expr, TypeName::Type(singleton_id))]),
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
        "open singleton object self-covers via published TypeName"
    );

    // 3. Regression (Bug 2): a bare companion-object reference `Host -> 1` (where
    //    `path_resolutions` records `Type(Host)` and `expr_types` records
    //    `Applied(Host.Companion)`) covers `Host.Companion : Root` identically in
    //    both `in_progress_when_coverage` and `kotlin_when_coverage`.
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun f(x: Any) = when(x) { Host -> 1; Other -> 2 }");
    fixture.add_kotlin(
        "sealed interface Root\n\
         class Host { companion object : Root }\n\
         object Other : Root",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let root_ty = nominal(db, lookup(&ctx, "Root"));
    let host_id = lookup(&ctx, "Host");
    let companion_id =
        vlie_declaration_index::companion_type_id_in(db, ctx.view, host_id).expect("companion");
    let companion_ty = nominal(db, companion_id);
    let other_id = lookup(&ctx, "Other");
    let other_ty = nominal(db, other_id);
    let (id, scrutinee) = first_match(&ctx);
    let [host_expr, other_expr] = literal_pattern_exprs(&ctx)[..] else {
        panic!("two value conditions");
    };
    ctx.in_progress
        .record_expr(scrutinee, InferTy::Resolved(root_ty));
    ctx.in_progress
        .path_resolutions
        .insert(host_expr, vlie_name_resolution::ResolvedName::Type(host_id));
    ctx.in_progress
        .record_expr(host_expr, InferTy::Resolved(companion_ty));
    ctx.in_progress.path_resolutions.insert(
        other_expr,
        vlie_name_resolution::ResolvedName::Type(other_id),
    );
    ctx.in_progress
        .record_expr(other_expr, InferTy::Resolved(other_ty));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Exhaustive),
        "in-progress bare companion reference covers its sealed companion case"
    );

    let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
    slots[scrutinee.into_raw().into_u32() as usize] = Some(root_ty);
    slots[host_expr.into_raw().into_u32() as usize] = Some(companion_ty);
    let exhaustive_infer = InferenceResult::new(
        ExprTypeMap::from_slots(slots.clone()),
        SparseMap::empty(),
        SparseMap::from_entries(vec![
            (host_expr, DefId::new(DefKind::Type(host_id))),
            (other_expr, DefId::new(DefKind::Type(other_id))),
        ]),
        SparseMap::empty(),
        SparseMap::empty(),
        vec![],
        InferenceExtras::default(),
    );
    assert_eq!(
        kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &exhaustive_infer),
        [(id, WhenCoverage::Exhaustive)],
        "published bare companion reference covers its sealed companion case"
    );

    slots[other_expr.into_raw().into_u32() as usize] = Some(root_ty);
    let param_binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .expect("parameter binding")
        .0;
    let local_def = DefId::new(DefKind::Local {
        body_owner: ctx.func,
        binding: param_binding,
    });
    let non_singleton_infer = InferenceResult::new(
        ExprTypeMap::from_slots(slots),
        SparseMap::empty(),
        SparseMap::from_entries(vec![
            (host_expr, DefId::new(DefKind::Type(host_id))),
            (other_expr, local_def),
        ]),
        SparseMap::empty(),
        SparseMap::empty(),
        vec![],
        InferenceExtras::default(),
    );
    assert_eq!(
        kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &non_singleton_infer),
        [(id, WhenCoverage::Missing { finite: true })],
        "DefKind::Local condition covers no sealed case"
    );
}

#[test]
fn enum_and_object_conditions_resolve_from_published_path_and_field_records() {
    let declarations =
        "sealed interface Root\nobject Left: Root\nobject Right: Root\nenum class Choice { A, B }";
    for (subject, labels, members, expected) in [
        (
            "Choice",
            "Choice.A -> 1; Choice.B -> 2",
            vec!["A", "B"],
            WhenCoverage::Exhaustive,
        ),
        (
            "Choice",
            "Choice.A -> 1; Choice.A -> 2",
            vec!["A", "A"],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "Root",
            "Left -> 1; Right -> 2",
            vec!["Left", "Right"],
            WhenCoverage::Exhaustive,
        ),
        (
            "Root",
            "Left -> 1; Left -> 2",
            vec!["Left", "Left"],
            WhenCoverage::Missing { finite: true },
        ),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin(&format!("fun f(x: Any) = when(x) {{ {labels} }}"));
        fixture.add_kotlin(declarations);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let owner = lookup(&ctx, subject);
        let selector_type = nominal(db, owner);
        let id = attribute_when(&mut ctx, selector_type, &[]);
        let (_, scrutinee) = first_match(&ctx);
        let cases = literal_pattern_exprs(&ctx);
        let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
        slots[scrutinee.into_raw().into_u32() as usize] = Some(selector_type);
        let mut paths = Vec::new();
        let mut fields = Vec::new();
        for (index, (case, name)) in cases.into_iter().zip(members).enumerate() {
            if subject == "Choice" {
                let member = ctx
                    .type_decl(owner)
                    .members(db)
                    .iter()
                    .find(|member| member.name.as_str() == name)
                    .expect("enum entry")
                    .member_index;
                if index == 0 {
                    fields.push((
                        case,
                        DefId::new(DefKind::Field(MemberId::new(owner, member))),
                    ));
                    ctx.in_progress
                        .field_resolutions
                        .insert(case, Some((owner, member)));
                } else {
                    paths.push((
                        case,
                        DefId::new(DefKind::Property(MemberId::new(owner, member))),
                    ));
                    ctx.in_progress.path_resolutions.insert(
                        case,
                        vlie_name_resolution::ResolvedName::Member {
                            owner,
                            member_index: member,
                        },
                    );
                }
            } else {
                let named = lookup(&ctx, name);
                paths.push((case, DefId::new(DefKind::Type(named))));
                ctx.in_progress
                    .path_resolutions
                    .insert(case, vlie_name_resolution::ResolvedName::Type(named));
            }
        }
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "{labels}"
        );
        let infer = InferenceResult::new(
            ExprTypeMap::from_slots(slots),
            SparseMap::empty(),
            SparseMap::from_entries(paths),
            SparseMap::from_entries(fields),
            SparseMap::empty(),
            vec![],
            InferenceExtras::default(),
        );
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, expected)],
            "{labels}"
        );
    }
}

#[test]
fn data_flow_exclusions_are_counted_but_unstable_exclusions_are_not() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Boolean) = when(x) { true -> 1 }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let (id, selector) = first_match(&ctx);
    ctx.in_progress.record_expr(
        selector,
        InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Boolean)),
    );
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Missing { finite: true })
    );
    ctx.ruled_out.insert(
        id,
        Box::new([
            Narrowing::NotNull,
            Narrowing::NotEqualTo(WhenCase::Boolean(false)),
        ]),
    );
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Exhaustive)
    );
    ctx.ruled_out_locals.insert(id, Default::default());
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Missing { finite: true })
    );
}

#[test]
fn finalized_excluded_type_and_object_value_match_progress_coverage() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { is Leaf -> 1 }");
    fixture.add_kotlin("sealed interface Root\nclass Leaf: Root\nobject Other: Root");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let root = nominal(db, lookup(&ctx, "Root"));
    let nullable_root = root.with_top_nullability(db, Nullability::Nullable);
    let leaf = nominal(db, lookup(&ctx, "Leaf"));
    let other = lookup(&ctx, "Other");
    let other_ty = nominal(db, other);
    let flexible_other = Type::new(
        db,
        TypeKind::Flexible {
            lower: other_ty,
            upper: other_ty.with_top_nullability(db, Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    let flexible_leaf = Type::new(
        db,
        TypeKind::Flexible {
            lower: leaf,
            upper: leaf.with_top_nullability(db, Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    let id = attribute_when(&mut ctx, root, &[leaf]);
    let (_, scrutinee) = first_match(&ctx);
    let pat = type_test_patterns(&ctx)[0];
    let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
    for (label, subject, facts, expected) in [
        (
            "empty",
            root,
            vec![],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "non-excluding narrowings",
            root,
            vec![
                Narrowing::IsType(other_ty),
                Narrowing::NotNull,
                Narrowing::Null,
            ],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "IsNotType Other covers remaining leaf",
            root,
            vec![Narrowing::IsNotType(other_ty)],
            WhenCoverage::Exhaustive,
        ),
        (
            "IsNotType flexible Other! covers remaining leaf",
            root,
            vec![Narrowing::IsNotType(flexible_other)],
            WhenCoverage::Exhaustive,
        ),
        (
            "IsNotType flexible Leaf! leaves Other uncovered",
            root,
            vec![Narrowing::IsNotType(flexible_leaf)],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "IsNotType flexible Other! on nullable Root? still misses null",
            nullable_root,
            vec![Narrowing::IsNotType(flexible_other)],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "NotEqualTo Other covers singleton",
            root,
            vec![Narrowing::NotEqualTo(WhenCase::Class(other))],
            WhenCoverage::Exhaustive,
        ),
        (
            "IsNotType Leaf leaves Other uncovered",
            root,
            vec![Narrowing::IsNotType(leaf)],
            WhenCoverage::Missing { finite: true },
        ),
    ] {
        ctx.in_progress
            .record_expr(scrutinee, InferTy::Resolved(subject));
        ctx.ruled_out.insert(id, facts.clone().into_boxed_slice());
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "in-progress: {label}"
        );
        slots[scrutinee.into_raw().into_u32() as usize] = Some(subject);
        let extras = InferenceExtras {
            type_ref_resolutions: Box::new([(TypeRefSource::Pattern { pat }, leaf)]),
            ruled_out: SparseMap::from_entries(vec![(id, facts.into_boxed_slice())]),
            ..InferenceExtras::default()
        };
        let infer = InferenceResult::new(
            ExprTypeMap::from_slots(slots.clone()),
            SparseMap::empty(),
            SparseMap::empty(),
            SparseMap::empty(),
            SparseMap::empty(),
            vec![],
            extras,
        );
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, expected)],
            "published: {label}"
        );
    }
}

#[test]
fn multi_when_body_collects_non_defaulted_subject_matches_in_arena_order() {
    let source = "\
fun f(b: Boolean, o: Any) {
    val a = when { b -> 1 }
    val c = when (b) { true -> 1; else -> 2 }
    val d = when (b) { true, false -> 1 }
    val e = when (o) { true -> 1 }
}";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(db, sf, 0);
    let matches: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
            _ => None,
        })
        .collect();
    assert_eq!(matches.len(), 4);
    let bool_ty = Type::new_primitive(db, PrimitiveType::Boolean);
    let modeled_any = nominal(
        db,
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, ctx.view, "Any")
            .expect("modeled Any"),
    );
    let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
    slots[matches[1].1.into_raw().into_u32() as usize] = Some(bool_ty);
    slots[matches[2].1.into_raw().into_u32() as usize] = Some(bool_ty);
    slots[matches[3].1.into_raw().into_u32() as usize] = Some(modeled_any);
    for expr in literal_pattern_exprs(&ctx) {
        slots[expr.into_raw().into_u32() as usize] = Some(bool_ty);
    }
    let mut infer = InferenceResult::empty();
    infer.expr_types = ExprTypeMap::from_slots(slots);
    assert_eq!(
        kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
        vec![
            (matches[2].0, WhenCoverage::Exhaustive),
            (matches[3].0, WhenCoverage::Missing { finite: false }),
        ]
    );
}
