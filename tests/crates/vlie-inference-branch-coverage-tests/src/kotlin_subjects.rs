// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subject shapes, compound types, version obligations, and capture origins.

use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_hir_queries::flow::WhenCoverage;
use vlie_hir_queries::{
    Expr, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult, Literal, LiteralKind,
    MatchArm, Pat, SparseMap, SparseSet, function_body,
};
use vlie_inference_branch_coverage::flow_match::{in_progress_when_coverage, kotlin_when_coverage};
use vlie_salsa::LanguageVersions;
use vlie_test_mocks::TestDb;
use vlie_type_model::{CaptureSite, InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::support::{attribute_when, check_coverage, context, first_match, lookup, nominal};

#[test]
fn unresolved_selector_and_solver_state_subjects_withhold_false_missing_reports() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Int) = when(x) { 1 -> 0 }");
    fixture.add_kotlin("class Box<T>(val v: T)");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let (id, scrutinee) = first_match(&ctx);
    let Expr::Match { arms, .. } = &ctx.bwsm.body.exprs[id] else {
        panic!("when");
    };
    let Pat::Literal(case) = ctx.bwsm.body.pats[arms[0].pat] else {
        panic!("literal pattern");
    };

    // Unattributed subject allocates a fresh solver variable, which has no ground type yet.
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Unknown)
    );
    assert!(kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &InferenceResult::empty()).is_empty());

    // A transient call-local capture carries `TypeFlags::SOLVER_STATE`, so `in_progress`
    // refuses to judge exhaustiveness until the call completes.
    let box_id = lookup(&ctx, "Box");
    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let transient_capture = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: int_ty,
            lower: None,
            site: CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert!(transient_capture.has_solver_state(db));
    ctx.in_progress
        .record_expr(scrutinee, InferTy::Resolved(transient_capture));
    assert_eq!(in_progress_when_coverage(&ctx, id), None);

    // Ground `Int` subject with an unattributed condition stays Unknown; once the
    // condition is typed as `Int`, the open domain reports `Missing { finite: false }`.
    ctx.in_progress
        .record_expr(scrutinee, InferTy::Resolved(int_ty));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Unknown)
    );
    ctx.in_progress
        .record_expr(case, InferTy::Resolved(transient_capture));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Unknown)
    );
    ctx.in_progress.record_expr(case, InferTy::Resolved(int_ty));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Missing { finite: false })
    );
}

#[test]
fn declared_when_subject_and_synthetic_source_map_boundaries_are_handled() {
    let declarations = "enum class Mode { READ, WRITE }";
    for (source, entries, expected) in [
        (
            "fun f(m: Mode) = when (val current = m) { Mode.READ -> 1 }",
            vec!["READ"],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "fun f(m: Mode) = when (val current = m) { Mode.READ -> 1; Mode.WRITE -> 2 }",
            vec!["READ", "WRITE"],
            WhenCoverage::Exhaustive,
        ),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.add_kotlin(declarations);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let mode_id = lookup(&ctx, "Mode");
        let mode_ty = nominal(db, mode_id);
        let (id, scrutinee) = first_match(&ctx);
        assert!(
            matches!(ctx.bwsm.body.exprs[scrutinee], Expr::LocalRef(_)),
            "declared subject lowers to LocalRef"
        );
        ctx.in_progress
            .record_expr(scrutinee, InferTy::Resolved(mode_ty));
        let decl = ctx.type_decl(mode_id);
        let mut paths = Vec::new();
        for (pat_expr, name) in crate::support::literal_pattern_exprs(&ctx)
            .into_iter()
            .zip(entries)
        {
            let index = decl
                .members(db)
                .iter()
                .find(|m| m.name.as_str() == name)
                .expect("enum entry")
                .member_index;
            ctx.in_progress.path_resolutions.insert(
                pat_expr,
                vlie_name_resolution::ResolvedName::Member {
                    owner: mode_id,
                    member_index: index,
                },
            );
            paths.push((
                pat_expr,
                vlie_hir_queries::DefId::new(vlie_hir_queries::DefKind::Field(
                    vlie_hir_queries::MemberId::new(mode_id, index),
                )),
            ));
        }
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "in-progress: {source}"
        );
        let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
        slots[scrutinee.into_raw().into_u32() as usize] = Some(mode_ty);
        let infer = InferenceResult::new(
            ExprTypeMap::from_slots(slots),
            SparseMap::empty(),
            SparseMap::from_entries(paths),
            SparseMap::empty(),
            SparseMap::empty(),
            vec![],
            InferenceExtras::default(),
        );
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, expected)],
            "published: {source}"
        );
    }

    // A synthetic non-LocalRef scrutinee whose ExprId has no entry in `source_map`
    // at all (`expr_source(scrutinee) == None`) is ignored like a subjectless `when`.
    let (mut fixture, sf) = TestDb::single_kotlin("fun f() = 1");
    fixture.seal_workspace();
    let db = fixture.db();
    let seed_func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let mut bwsm = (*function_body(db, seed_func)).clone();
    let lit = bwsm.body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Bool(true),
    }));
    let pat = bwsm.body.pats.alloc(Pat::Literal(lit));
    let body_expr = bwsm.body.exprs.alloc(Expr::Missing);
    let synthetic_when = bwsm.body.exprs.alloc(Expr::Match {
        scrutinee: lit,
        arms: Box::new([MatchArm {
            pat,
            guard: None,
            body: body_expr,
            falls_through: false,
        }]),
        is_expression: true,
    });
    let mut slots = vec![None; bwsm.body.exprs.len()];
    slots[lit.into_raw().into_u32() as usize] =
        Some(Type::new_primitive(db, PrimitiveType::Boolean));
    let mut infer = InferenceResult::empty();
    infer.expr_types = ExprTypeMap::from_slots(slots);
    assert!(bwsm.source_map.expr_source(lit).is_none());
    assert_eq!(
        kotlin_when_coverage(db, sf.file_id(db), &bwsm, &infer),
        Vec::<(vlie_hir_queries::ExprId<'_>, WhenCoverage)>::new(),
        "synthetic match without source_map entry"
    );
    let _ = synthetic_when;
}

#[test]
fn compound_subject_coverage_obligation_depends_on_component_origin_and_version() {
    for (language, compiler, part_required, bound_required) in [
        (
            KotlinVersion::V2_0,
            Some(KotlinCompilerVersion::new(2, 0, 0)),
            false,
            false,
        ),
        (
            KotlinVersion::V2_1,
            Some(KotlinCompilerVersion::new(2, 1, 10)),
            false,
            false,
        ),
        (
            KotlinVersion::V2_0,
            Some(KotlinCompilerVersion::new(2, 1, 20)),
            true,
            false,
        ),
        (KotlinVersion::V2_0, None, true, false),
        (
            KotlinVersion::V2_1,
            Some(KotlinCompilerVersion::new(2, 1, 20)),
            true,
            true,
        ),
        (KotlinVersion::V2_1, None, true, true),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { true -> 1 }");
        fixture.add_kotlin(
            "sealed interface Root\n\
             class Leaf: Root\n\
             open class OpenPart: Root\n\
             interface Other\n\
             interface Super\n\
             sealed interface Specific: Super\n\
             class Impl: Specific\n\
             class Generic<T: Root>",
        );
        fixture.seal_workspace();
        let versions = LanguageVersions::new(
            fixture.db(),
            Default::default(),
            TargetVersions {
                kotlin: language,
                kotlin_compiler: compiler,
                ..TargetVersions::default()
            },
        );
        fixture.db_mut().set_language_versions(versions);
        let db = fixture.db();
        let ctx = context(db, sf, 0);
        let root_ty = nominal(db, lookup(&ctx, "Root"));
        let other = nominal(db, lookup(&ctx, "Other"));
        let open_part = nominal(db, lookup(&ctx, "OpenPart"));
        let generic = lookup(&ctx, "Generic");
        let specific = nominal(db, lookup(&ctx, "Specific"));
        let supertype = nominal(db, lookup(&ctx, "Super"));
        let error_ty = Type::new_error(db);
        let intersection = |parts: Vec<_>| {
            Type::new(
                db,
                TypeKind::Intersection(parts.into_boxed_slice()),
                Nullability::NotNull,
            )
        };
        let captured = Type::new(
            db,
            TypeKind::Captured {
                owner: generic,
                index: 0,
                upper: root_ty,
                lower: None,
                site: CaptureSite::Expression(0),
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        let type_parameter = Type::new(
            db,
            TypeKind::TypeParam {
                owner: generic,
                index: 0,
            },
            Nullability::NotNull,
        );
        let flexible = Type::new(
            db,
            TypeKind::Flexible {
                lower: root_ty,
                upper: root_ty.with_top_nullability(db, Nullability::Nullable),
            },
            Nullability::Unknown,
        );
        for (ty, expected) in [
            (
                intersection(vec![root_ty, other]),
                WhenCoverage::Missing {
                    finite: part_required,
                },
            ),
            (
                intersection(vec![root_ty, open_part]),
                WhenCoverage::Missing { finite: false },
            ),
            (
                intersection(vec![open_part, root_ty]),
                WhenCoverage::Missing { finite: false },
            ),
            (
                intersection(vec![root_ty, root_ty]),
                WhenCoverage::Missing { finite: true },
            ),
            (
                intersection(vec![specific, supertype]),
                WhenCoverage::Missing { finite: true },
            ),
            (
                intersection(vec![supertype, specific]),
                WhenCoverage::Missing { finite: true },
            ),
            (intersection(vec![root_ty, error_ty]), WhenCoverage::Unknown),
            (intersection(vec![error_ty, root_ty]), WhenCoverage::Unknown),
            (
                captured,
                WhenCoverage::Missing {
                    finite: part_required,
                },
            ),
            (
                type_parameter,
                WhenCoverage::Missing {
                    finite: bound_required,
                },
            ),
            (flexible, WhenCoverage::Missing { finite: true }),
        ] {
            let mut ctx = context(db, sf, 0);
            let id = attribute_when(&mut ctx, ty, &[]);
            assert_eq!(
                in_progress_when_coverage(&ctx, id),
                Some(expected),
                "{language:?} {compiler:?}: {:?}",
                ty.kind(db)
            );
        }
    }
}

#[test]
fn intersection_with_non_null_component_removes_nullable_case_requirement() {
    for (other_nullability, expected) in [
        (Nullability::NotNull, WhenCoverage::Exhaustive),
        (
            Nullability::Nullable,
            WhenCoverage::Missing { finite: true },
        ),
    ] {
        check_coverage(
            "sealed interface Root\nclass Leaf: Root\nclass Second: Root\ninterface Other",
            "is Leaf -> 1; is Second -> 2",
            |ctx| {
                let db = ctx.db;
                let root = nominal(db, lookup(ctx, "Root"))
                    .with_top_nullability(db, Nullability::Nullable);
                let other =
                    nominal(db, lookup(ctx, "Other")).with_top_nullability(db, other_nullability);
                let intersection = Type::new(
                    db,
                    TypeKind::Intersection(Box::new([root, other])),
                    Nullability::Nullable,
                );
                let leaf = nominal(db, lookup(ctx, "Leaf"));
                let second = nominal(db, lookup(ctx, "Second"));
                (intersection, vec![leaf, second])
            },
            expected,
        );
    }
}

#[test]
fn subject_capture_origin_controls_statement_coverage_in_progress_and_finalized() {
    for (compiler, finite_when_captured) in [
        (KotlinCompilerVersion::new(2, 1, 10), false),
        (KotlinCompilerVersion::new(2, 1, 20), true),
    ] {
        for source in [
            "fun f(b: Box) = when (b.value) { true -> 1 }",
            "fun f(b: Box) = when (val v = b.value) { true -> 1 }",
        ] {
            let (mut fixture, sf) = TestDb::single_kotlin(source);
            fixture.add_kotlin(
                "sealed interface Root\n\
                 class Child: Root\n\
                 class Holder<T: Root>(val value: T)\n\
                 class Box(val value: Root)",
            );
            fixture.seal_workspace();
            let versions = LanguageVersions::new(
                fixture.db(),
                Default::default(),
                TargetVersions {
                    kotlin: KotlinVersion::V2_0,
                    kotlin_compiler: Some(compiler),
                    ..TargetVersions::default()
                },
            );
            fixture.db_mut().set_language_versions(versions);
            let db = fixture.db();
            let mut ctx = context(db, sf, 0);
            let root_ty = nominal(db, lookup(&ctx, "Root"));
            let holder = lookup(&ctx, "Holder");
            let id = attribute_when(&mut ctx, root_ty, &[]);
            let (_, scrutinee) = first_match(&ctx);
            let access_expr = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(eid, expr)| matches!(expr, Expr::FieldAccess { .. }).then_some(eid))
                .expect("field access");
            let captured_ty = Type::new(
                db,
                TypeKind::Captured {
                    owner: holder,
                    index: 0,
                    upper: root_ty,
                    lower: None,
                    site: CaptureSite::Expression(0),
                    siblings: Box::default(),
                },
                Nullability::NotNull,
            );

            for captured in [false, true] {
                if captured {
                    ctx.captured_results.insert(access_expr, captured_ty);
                } else {
                    ctx.captured_results.remove(&access_expr);
                }
                let finite = !captured || finite_when_captured;
                assert_eq!(
                    in_progress_when_coverage(&ctx, id),
                    Some(WhenCoverage::Missing { finite }),
                    "in-progress {compiler:?} captured={captured} {source}"
                );

                let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
                slots[scrutinee.into_raw().into_u32() as usize] = Some(root_ty);
                let extras = InferenceExtras {
                    captured_subjects: if captured {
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
                assert_eq!(infer.is_captured_subject(scrutinee), captured);
                assert_eq!(
                    kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
                    [(id, WhenCoverage::Missing { finite })],
                    "published {compiler:?} captured={captured} {source}",
                );
            }
        }
    }
}
