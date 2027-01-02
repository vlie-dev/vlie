// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::flow::WhenCoverage;
use vlie_hir_queries::{Body, Expr, Pat, TypeRefSource, WhenCase};
use vlie_inference_context::context::InferenceContext;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, PrimitiveType};
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_branch_coverage::flow_match::*;

#[test]
fn negated_non_null_type_test_does_not_cover_null_case() {
    for (condition, tested_nullable, expected) in [
        ("!is Base", false, WhenCoverage::Missing { finite: true }),
        ("!is Base?", true, WhenCoverage::Missing { finite: true }),
        ("is Base?", true, WhenCoverage::Exhaustive),
        ("is Base", false, WhenCoverage::Missing { finite: true }),
    ] {
        check_coverage(
            "sealed class Base\nclass Sub: Base()",
            &format!("{condition} -> 1"),
            |ctx| {
                let base = nominal(ctx.db, lookup(ctx, "Base"));
                let nullable = base.with_top_nullability(ctx.db, Nullability::Nullable);
                (
                    nullable,
                    vec![if tested_nullable { nullable } else { base }],
                )
            },
            expected,
        );
    }
    // Cover every non-null value separately. Either negated test alone
    // cannot satisfy the remaining null case regardless of its type.
    for (condition, tested_nullable) in [("!is Base", false), ("!is Base?", true)] {
        check_coverage(
            "sealed class Base\nclass Sub: Base()",
            &format!("is Sub -> 1; {condition} -> 2"),
            |ctx| {
                let base = nominal(ctx.db, lookup(ctx, "Base"));
                let nullable = base.with_top_nullability(ctx.db, Nullability::Nullable);
                let tested = if tested_nullable { nullable } else { base };
                (nullable, vec![nominal(ctx.db, lookup(ctx, "Sub")), tested])
            },
            WhenCoverage::Missing { finite: true },
        );
    }
}

#[test]
fn cyclic_sealed_hierarchy_coverage_terminates() {
    for (declarations, condition, tested, expected) in [
        (
            "sealed class A extends B permits B {}\nsealed class B extends A permits A {}",
            "is A",
            "A",
            WhenCoverage::Exhaustive,
        ),
        (
            "sealed class A extends B permits B {}\nsealed class B extends A permits A {}",
            "is Unrelated",
            "Unrelated",
            WhenCoverage::Missing { finite: true },
        ),
        (
            "sealed class A extends B permits B {}\nabstract sealed class B extends A permits A {}",
            "is Unrelated",
            "Unrelated",
            WhenCoverage::Missing { finite: true },
        ),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin(&format!("fun f(x: Any) = when(x) {{ {condition} -> 1 }}"));
        fixture.add_java(declarations);
        fixture.add_java("class Unrelated {}");
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let a = nominal(ctx.db, lookup(&ctx, "A"));
        let tested_ty = nominal(ctx.db, lookup(&ctx, tested));
        let id = attribute_when(&mut ctx, a, &[tested_ty]);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "{declarations}; {condition}"
        );
    }
}

#[test]
fn deep_or_pattern_checks_without_stack_overflow() {
    let mut body = Body::default();
    let mut wild_or = body.pats.alloc(Pat::Wild);
    for _ in 0..20_000 {
        wild_or = body.pats.alloc(Pat::Or(Box::new([wild_or])));
    }
    assert!(has_default_pat(&body, wild_or));
    assert!(!has_pattern_or_null_label(&body, wild_or));

    let mut test_or = body.pats.alloc(Pat::TypeTest {
        type_ref: vlie_item_tree::TypeRef::Error,
        binding: None,
        negated: false,
    });
    for _ in 0..20_000 {
        test_or = body.pats.alloc(Pat::Or(Box::new([test_or])));
    }
    assert!(has_pattern_or_null_label(&body, test_or));
    assert!(!has_default_pat(&body, test_or));
}

#[test]
fn value_conditions_match_only_the_exact_case() {
    for (condition, expected) in [
        (
            "true -> 1; true -> 2; null -> 3",
            WhenCoverage::Missing { finite: true },
        ),
        (
            "false -> 1; false -> 2; null -> 3",
            WhenCoverage::Missing { finite: true },
        ),
        ("null -> 1; true -> 2; false -> 3", WhenCoverage::Exhaustive),
        (
            "true -> 1; false -> 2",
            WhenCoverage::Missing { finite: true },
        ),
    ] {
        check_coverage(
            "package kotlin\nclass Boolean",
            condition,
            |ctx| {
                let boolean = resolve_type_id_in_view(ctx.db, ctx.view, "kotlin", "Boolean")
                    .expect("Boolean");
                let ty =
                    nominal(ctx.db, boolean).with_top_nullability(ctx.db, Nullability::Nullable);
                (ty, vec![])
            },
            expected,
        );
    }
    // A type test unrelated to Boolean cannot cover true or false, even
    // when the other values (including null) have their own arms.
    for (labels, expected) in [
        (
            "is Unrelated -> 1; null -> 2; true -> 3",
            WhenCoverage::Missing { finite: true },
        ),
        (
            "is Unrelated -> 1; null -> 2; false -> 3",
            WhenCoverage::Missing { finite: true },
        ),
        (
            "is Unrelated -> 1; null -> 2; false -> 3; true -> 4",
            WhenCoverage::Exhaustive,
        ),
    ] {
        check_coverage(
            "package kotlin\nclass Boolean\nclass Unrelated",
            labels,
            |ctx| {
                let boolean = resolve_type_id_in_view(ctx.db, ctx.view, "kotlin", "Boolean")
                    .expect("Boolean");
                let unrelated = resolve_type_id_in_view(ctx.db, ctx.view, "kotlin", "Unrelated")
                    .expect("unrelated type");
                (
                    nominal(ctx.db, boolean).with_top_nullability(ctx.db, Nullability::Nullable),
                    vec![nominal(ctx.db, unrelated)],
                )
            },
            expected,
        );
    }
}

#[test]
fn negated_type_condition_excludes_both_ancestor_and_descendant() {
    let declarations = "sealed class Root\nopen class A: Root()\nclass B: A()\nclass C";
    for (condition, name, expected) in [
        ("is A", "A", WhenCoverage::Exhaustive),
        ("is B", "B", WhenCoverage::Missing { finite: true }),
        ("!is B", "B", WhenCoverage::Missing { finite: true }),
        ("!is A", "A", WhenCoverage::Missing { finite: true }),
        ("!is C", "C", WhenCoverage::Exhaustive),
    ] {
        check_coverage(
            declarations,
            &format!("{condition} -> 1"),
            |ctx| {
                (
                    nominal(ctx.db, lookup(ctx, "Root")),
                    vec![nominal(ctx.db, lookup(ctx, name))],
                )
            },
            expected,
        );
    }
    // The enumerated leaf B is a proper subtype of A rather than A itself.
    // The branch testing its ancestor covers it only on a positive type test.
    for (condition, expected) in [
        ("is A", WhenCoverage::Exhaustive),
        ("!is A", WhenCoverage::Missing { finite: true }),
        ("is B", WhenCoverage::Exhaustive),
        ("!is B", WhenCoverage::Missing { finite: true }),
    ] {
        check_coverage(
            "sealed class Root\nsealed class A: Root()\nclass B: A()",
            &format!("{condition} -> 1"),
            |ctx| {
                let tested = lookup(ctx, condition.split_whitespace().last().expect("type name"));
                (
                    nominal(ctx.db, lookup(ctx, "Root")),
                    vec![nominal(ctx.db, tested)],
                )
            },
            expected,
        );
    }
}

fn nominal<'db>(db: &'db dyn vlie_salsa::Db, base: vlie_salsa::TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            outer: None,
            args: Box::new([]),
        },
        Nullability::NotNull,
    )
}

#[test]
fn domain_distinguishes_boolean_enum_sealed_and_open_types() {
    let declarations = "sealed interface Root\nsealed interface Mid: Root\nclass Leaf: Mid\nobject Other: Root\nenum class Choice { A, B }\nclass Open";
    for (subject, names, conditions, expected) in [
        (
            "Root",
            vec!["Leaf", "Other"],
            "is Leaf -> 1; is Other -> 2",
            WhenCoverage::Exhaustive,
        ),
        (
            "Root",
            vec!["Leaf"],
            "is Leaf -> 1",
            WhenCoverage::Missing { finite: true },
        ),
        (
            "Choice",
            vec![],
            "true -> 1",
            WhenCoverage::Missing { finite: true },
        ),
        (
            "Open",
            vec![],
            "true -> 1",
            WhenCoverage::Missing { finite: false },
        ),
        (
            "Open",
            vec!["Open"],
            "is Open -> 1",
            WhenCoverage::Exhaustive,
        ),
    ] {
        check_coverage(
            declarations,
            conditions,
            |ctx| {
                let selector = nominal(ctx.db, lookup(ctx, subject));
                let tested = names
                    .iter()
                    .map(|name| nominal(ctx.db, lookup(ctx, name)))
                    .collect();
                (selector, tested)
            },
            expected,
        );
    }
    for (primitive, expected) in [
        (
            PrimitiveType::Boolean,
            WhenCoverage::Missing { finite: true },
        ),
        (PrimitiveType::Int, WhenCoverage::Missing { finite: false }),
    ] {
        check_coverage(
            declarations,
            "true -> 1",
            |ctx| (Type::new_primitive(ctx.db, primitive), vec![]),
            expected,
        );
    }
    check_coverage(
        declarations,
        "true -> 1",
        |ctx| {
            let unresolved = vlie_salsa::TypeId::new(
                ctx.db,
                vlie_salsa::DeclOrigin::Error,
                vlie_salsa::FqName::from_segments("", &["Missing"]),
            );
            (nominal(ctx.db, unresolved), vec![])
        },
        WhenCoverage::Unknown,
    );
}

fn context<'db>(
    db: &'db dyn vlie_salsa::Db,
    sf: vlie_salsa::SourceFile,
    item: u32,
) -> InferenceContext<'db> {
    let func = vlie_hir_queries::FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(item),
        0,
    );
    let body = vlie_hir_queries::function_body(db, func);
    let imports = vlie_name_resolution::import_map::file_import_map(db, sf);
    InferenceContext::new(db, func, body, imports)
}

fn lookup<'db>(ctx: &InferenceContext<'db>, name: &str) -> vlie_salsa::TypeId<'db> {
    resolve_type_id_in_view(ctx.db, ctx.view, "", name).expect("declared type")
}

fn attribute_when<'db>(
    ctx: &mut InferenceContext<'db>,
    ty: Type<'db>,
    tested: &[Type<'db>],
) -> vlie_hir_queries::ExprId<'db> {
    let (id, selector) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
            _ => None,
        })
        .expect("when");
    ctx.in_progress.record_expr(selector, InferTy::Resolved(ty));
    let patterns = ctx
        .bwsm
        .body
        .pats
        .iter()
        .filter_map(|(id, pat)| matches!(pat, Pat::TypeTest { .. }).then_some(id))
        .collect::<Vec<_>>();
    assert_eq!(patterns.len(), tested.len());
    for (pat, &ty) in patterns.into_iter().zip(tested) {
        ctx.in_progress
            .type_ref_resolutions
            .insert(TypeRefSource::Pattern { pat }, ty);
    }
    id
}

fn check_coverage(
    declarations: &str,
    conditions: &str,
    types: impl for<'db> Fn(&InferenceContext<'db>) -> (Type<'db>, Vec<Type<'db>>),
    expected: WhenCoverage,
) {
    let (mut fixture, sf) =
        TestDb::single_kotlin(&format!("fun f(x: Any) = when(x) {{ {conditions} }}"));
    fixture.add_kotlin(declarations);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let (ty, tested) = types(&ctx);
    let id = attribute_when(&mut ctx, ty, &tested);
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(expected),
        "{conditions}"
    );
}

#[test]
fn boolean_coverage_uses_only_recorded_facts_and_unguarded_arms() {
    use vlie_hir_queries::flow::WhenCoverage;
    use vlie_hir_queries::{Expr, ExprTypeMap, FunctionLoc, InferenceResult};
    use vlie_inference_context::context::InferenceContext;
    use vlie_type_model::{InferTy, PrimitiveType};

    for (source, expected) in [
        (
            "fun f(x: Boolean) = when(x) { true -> 1; false -> 2 }",
            Some(WhenCoverage::Exhaustive),
        ),
        (
            "fun f(x: Boolean) = when(x) { true -> 1 }",
            Some(WhenCoverage::Missing { finite: true }),
        ),
        (
            "fun f(x: Boolean) = when(x) { true, false -> 1 }",
            Some(WhenCoverage::Exhaustive),
        ),
        ("fun f(x: Boolean) = when(x) { true -> 1; else -> 2 }", None),
        ("fun f(x: Boolean) = when { x -> 1 }", None),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let body = vlie_hir_queries::function_body(db, func);
        let fim = vlie_name_resolution::import_map::file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, body, fim);
        let (id, scrutinee) = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
                _ => None,
            })
            .expect("when");
        let bool_type = Type::new_primitive(db, PrimitiveType::Boolean);
        ctx.in_progress
            .record_expr(scrutinee, InferTy::Resolved(bool_type));
        assert_eq!(in_progress_when_coverage(&ctx, id), expected, "{source}");
        let mut infer = InferenceResult::empty();
        let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
        slots[scrutinee.into_raw().into_u32() as usize] = Some(bool_type);
        infer.expr_types = ExprTypeMap::from_slots(slots);
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            expected
                .into_iter()
                .map(|coverage| (id, coverage))
                .collect::<Vec<_>>(),
            "{source}"
        );
        assert_eq!(
            in_progress_when_coverage(&ctx, scrutinee),
            None,
            "non-match expression"
        );
    }
}

#[test]
fn unresolved_selector_has_no_coverage_and_open_selector_requires_a_supertype() {
    use vlie_hir_queries::flow::WhenCoverage;
    use vlie_hir_queries::{Expr, FunctionLoc, InferenceResult};
    use vlie_inference_context::context::InferenceContext;
    use vlie_type_model::{InferTy, PrimitiveType};

    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Int) = when(x) { 1 -> 0 }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let body = vlie_hir_queries::function_body(db, func);
    let imports = vlie_name_resolution::import_map::file_import_map(db, sf);
    let mut ctx = InferenceContext::new(db, func, body, imports);
    let (id, scrutinee, pat) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Match {
                scrutinee, arms, ..
            } => Some((id, *scrutinee, arms[0].pat)),
            _ => None,
        })
        .expect("when");
    let Pat::Literal(case) = ctx.bwsm.body.pats[pat] else {
        panic!("literal pattern");
    };
    // No subject attributed yet, no coverage can be inferred.
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Unknown)
    );
    assert!(kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &InferenceResult::empty()).is_empty());
    let ty = Type::new_primitive(db, PrimitiveType::Int);
    ctx.in_progress
        .record_expr(scrutinee, InferTy::Resolved(ty));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Unknown)
    );
    ctx.in_progress.record_expr(case, InferTy::Resolved(ty));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Missing { finite: false })
    );
}

#[test]
fn java_switch_exhaustiveness_depends_on_expression_labels_and_selector_type() {
    use vlie_hir_queries::{Expr, ExprTypeMap, InferenceResult, Literal, LiteralKind, MatchArm};
    use vlie_type_model::PrimitiveType;

    let db = TestDb::default();
    let db = db.db();
    let mut body = Body::default();
    let mut types = Vec::new();
    let mut expected = Vec::new();
    for (selector_type, expression, pattern, exhaustive) in [
        (Some(PrimitiveType::Int), false, false, false),
        (Some(PrimitiveType::Int), true, false, true),
        (Some(PrimitiveType::Boolean), false, false, true),
        (Some(PrimitiveType::Long), false, false, true),
        (None, false, false, false),
        (None, true, false, true),
        (None, false, true, true),
    ] {
        let selector = body.exprs.alloc(Expr::Missing);
        types.push((
            selector,
            selector_type.map(|ty| Type::new_primitive(db, ty)),
        ));
        let pattern = if pattern {
            body.pats.alloc(Pat::TypeTest {
                type_ref: vlie_item_tree::TypeRef::Error,
                binding: None,
                negated: false,
            })
        } else {
            let one = body.exprs.alloc(Expr::Literal(Literal {
                kind: LiteralKind::Int(1),
            }));
            body.pats.alloc(Pat::Literal(one))
        };
        let result = body.exprs.alloc(Expr::Missing);
        let switch = body.exprs.alloc(Expr::Match {
            scrutinee: selector,
            arms: Box::new([MatchArm {
                pat: pattern,
                guard: None,
                body: result,
                falls_through: false,
            }]),
            is_expression: expression,
        });
        if exhaustive {
            expected.push(switch);
        }
    }
    let mut slots = vec![None; body.exprs.len()];
    for (selector, ty) in types {
        slots[selector.into_raw().into_u32() as usize] = ty;
    }
    let mut infer = InferenceResult::empty();
    infer.expr_types = ExprTypeMap::from_slots(slots);
    assert_eq!(
        expected_exhaustive_switches(db, ClassViewKey::POOL, &body, &infer),
        expected
    );
}

#[test]
fn java_null_and_record_patterns_make_a_switch_enhanced() {
    use vlie_hir_queries::{Expr, Literal, LiteralKind};

    let mut body = Body::default();
    let null = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Null,
    }));
    let integer = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(0),
    }));
    let null_pat = body.pats.alloc(Pat::Literal(null));
    let int_pat = body.pats.alloc(Pat::Literal(integer));
    let record_pat = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([]),
    });
    let missing = body.pats.alloc(Pat::Missing);
    let wild = body.pats.alloc(Pat::Wild);
    let combined = body.pats.alloc(Pat::Or(Box::new([int_pat, null_pat])));
    let default_combined = body.pats.alloc(Pat::Or(Box::new([record_pat, wild])));
    for (pat, enhanced, default) in [
        (null_pat, true, false),
        (int_pat, false, false),
        (record_pat, true, false),
        (missing, false, false),
        (wild, false, true),
        (combined, true, false),
        (default_combined, true, true),
    ] {
        assert_eq!(
            has_pattern_or_null_label(&body, pat),
            enhanced,
            "{:?}",
            body.pats[pat]
        );
        assert_eq!(has_default_pat(&body, pat), default, "{:?}", body.pats[pat]);
    }
}

#[test]
fn data_flow_exclusions_are_counted_but_unstable_exclusions_are_not() {
    use vlie_hir_queries::flow::WhenCoverage;
    use vlie_hir_queries::{Expr, FunctionLoc};
    use vlie_inference_context::context::InferenceContext;
    use vlie_inference_flow_facts::Narrowing;
    use vlie_type_model::{InferTy, PrimitiveType};

    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Boolean) = when(x) { true -> 1 }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let body = vlie_hir_queries::function_body(db, func);
    let imports = vlie_name_resolution::import_map::file_import_map(db, sf);
    let mut ctx = InferenceContext::new(db, func, body, imports);
    let (id, selector) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| match e {
            Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
            _ => None,
        })
        .expect("when");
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
fn nullable_boolean_needs_null_case_or_nullable_type_test() {
    use vlie_hir_queries::flow::WhenCoverage;
    use vlie_hir_queries::{Expr, FunctionLoc, TypeRefSource};
    use vlie_inference_context::context::InferenceContext;
    use vlie_type_model::InferTy;

    for (condition, expected) in [
        (
            "true -> 1; false -> 2",
            WhenCoverage::Missing { finite: true },
        ),
        ("true -> 1; false -> 2; null -> 3", WhenCoverage::Exhaustive),
        ("is Boolean? -> 1", WhenCoverage::Exhaustive),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin(&format!("fun f(x: Boolean?) = when(x) {{ {condition} }}"));
        // Supply a resolvable modeled type in the in-memory declaration index.
        fixture.add_kotlin("package kotlin\nclass Boolean");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_declaration_types::ItemLoc::top_level(0),
            0,
        );
        let body = vlie_hir_queries::function_body(db, func);
        let imports = vlie_name_resolution::import_map::file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, body, imports);
        let (id, selector) = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
                _ => None,
            })
            .expect("when");
        let boolean = resolve_type_id_in_view(db, ctx.view, "kotlin", "Boolean").expect("Boolean");
        let ty = nominal(db, boolean).with_top_nullability(db, Nullability::Nullable);
        ctx.in_progress.record_expr(selector, InferTy::Resolved(ty));
        for (pat, pattern) in ctx.bwsm.body.pats.iter() {
            if matches!(pattern, Pat::TypeTest { .. }) {
                ctx.in_progress
                    .type_ref_resolutions
                    .insert(TypeRefSource::Pattern { pat }, ty);
            }
        }
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "{condition}"
        );
    }
}

#[test]
fn compound_subject_coverage_obligation_depends_on_component_origin_and_version() {
    use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
    use vlie_type_model::CaptureSite;

    for (language, compiler, part_required, bound_required) in [
        (
            KotlinVersion::V2_0,
            KotlinCompilerVersion::new(2, 0, 0),
            false,
            false,
        ),
        (
            KotlinVersion::V2_0,
            KotlinCompilerVersion::new(2, 1, 20),
            true,
            false,
        ),
        (
            KotlinVersion::V2_1,
            KotlinCompilerVersion::new(2, 1, 20),
            true,
            true,
        ),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { true -> 1 }");
        fixture.add_kotlin("sealed interface Root\nclass Leaf: Root\nopen class OpenPart: Root\ninterface Other\ninterface Super\nsealed interface Specific: Super\nclass Impl: Specific\nclass Generic<T: Root>");
        fixture.seal_workspace();
        let versions = vlie_salsa::LanguageVersions::new(
            fixture.db(),
            Default::default(),
            TargetVersions {
                kotlin: language,
                kotlin_compiler: Some(compiler),
                ..TargetVersions::default()
            },
        );
        fixture.db_mut().set_language_versions(versions);
        let db = fixture.db();
        let root = lookup(&context(db, sf, 0), "Root");
        let ctx = context(db, sf, 0);
        let root_ty = nominal(db, root);
        let other = nominal(db, lookup(&ctx, "Other"));
        let open_part = nominal(db, lookup(&ctx, "OpenPart"));
        let generic = lookup(&ctx, "Generic");
        let specific = nominal(db, lookup(&ctx, "Specific"));
        let supertype = nominal(db, lookup(&ctx, "Super"));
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
        for (ty, finite) in [
            (intersection(vec![root_ty, other]), part_required),
            (intersection(vec![root_ty, open_part]), false),
            (intersection(vec![open_part, root_ty]), false),
            (intersection(vec![root_ty, root_ty]), true),
            (intersection(vec![specific, supertype]), true),
            (captured, part_required),
            (type_parameter, bound_required),
            (flexible, true),
        ] {
            let mut ctx = context(db, sf, 0);
            let id = attribute_when(&mut ctx, ty, &[]);
            assert_eq!(
                in_progress_when_coverage(&ctx, id),
                Some(WhenCoverage::Missing { finite }),
                "{language:?}: {:?}",
                ty.kind(db)
            );
        }
    }
}

#[test]
fn expect_domains_and_guarded_arms_remain_uncovered() {
    for name in ["Root", "Choice", "Plain"] {
        check_coverage(
            "expect sealed interface Root\nexpect enum class Choice { A, B }\nexpect class Plain",
            &format!("is {name} -> 1"),
            |ctx| {
                let ty = nominal(ctx.db, lookup(ctx, name));
                (ty, vec![ty])
            },
            WhenCoverage::Missing {
                finite: name != "Plain",
            },
        );
    }
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun f(x: Any) = when(x) { is Root if false -> 1 }");
    fixture.add_kotlin("sealed interface Root\nclass Leaf: Root");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let root = nominal(ctx.db, lookup(&ctx, "Root"));
    let id = attribute_when(&mut ctx, root, &[root]);
    let Expr::Match { arms, .. } = &ctx.bwsm.body.exprs[id] else {
        panic!("when");
    };
    assert!(arms[0].guard.is_some());
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Missing { finite: true })
    );
}

#[test]
fn enum_entries_cover_only_their_own_case() {
    for (conditions, expected) in [
        ("Choice.A -> 1", WhenCoverage::Missing { finite: true }),
        ("Choice.A -> 1; Choice.B -> 2", WhenCoverage::Exhaustive),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin(&format!("fun f(x: Any) = when(x) {{ {conditions} }}"));
        fixture.add_kotlin("enum class Choice { A, B }");
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let choice = lookup(&ctx, "Choice");
        let ty = nominal(ctx.db, choice);
        let id = attribute_when(&mut ctx, ty, &[]);
        let labels = ctx
            .bwsm
            .body
            .pats
            .iter()
            .filter_map(|(_, pat)| match pat {
                Pat::Literal(expr) => Some(*expr),
                _ => None,
            })
            .collect::<Vec<_>>();
        let decl = ctx.type_decl(choice);
        for (expr, name) in labels.into_iter().zip(["A", "B"]) {
            let index = decl
                .members(ctx.db)
                .iter()
                .find(|member| member.name.as_str() == name)
                .expect("enum entry")
                .member_index;
            ctx.in_progress.path_resolutions.insert(
                expr,
                vlie_name_resolution::ResolvedName::Member {
                    owner: choice,
                    member_index: index,
                },
            );
        }
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "{conditions}"
        );
    }
}

#[test]
fn finalized_subject_capture_origin_controls_statement_coverage_obligation() {
    use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
    use vlie_hir_queries::{ExprTypeMap, InferenceExtras, InferenceResult, SparseMap, SparseSet};

    for (compiler, finite_when_captured) in [
        (KotlinCompilerVersion::new(2, 1, 10), false),
        (KotlinCompilerVersion::new(2, 1, 20), true),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { true -> 1 }");
        fixture.add_kotlin("sealed interface Root\nclass Child: Root");
        fixture.seal_workspace();
        let versions = vlie_salsa::LanguageVersions::new(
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
        let ty = nominal(db, lookup(&ctx, "Root"));
        let id = attribute_when(&mut ctx, ty, &[]);
        let Expr::Match { scrutinee, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("when");
        };
        let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
        slots[scrutinee.into_raw().into_u32() as usize] = Some(ty);
        for captured in [false, true] {
            let extras = InferenceExtras {
                captured_subjects: if captured {
                    SparseSet::from_keys(vec![scrutinee])
                } else {
                    SparseSet::empty()
                },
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
            assert_eq!(infer.is_captured_subject(scrutinee), captured);
            let finite = !captured || finite_when_captured;
            assert_eq!(
                kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
                [(id, WhenCoverage::Missing { finite })],
                "{compiler:?} capture={captured}",
            );
        }
    }
}

#[test]
fn finalized_excluded_type_and_object_value_match_progress_coverage() {
    use vlie_hir_queries::{ExprTypeMap, InferenceExtras, InferenceResult, SparseMap};
    use vlie_inference_flow_facts::Narrowing;

    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { is Leaf -> 1 }");
    fixture.add_kotlin("sealed interface Root\nclass Leaf: Root\nobject Other: Root");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let root = nominal(db, lookup(&ctx, "Root"));
    let leaf = nominal(db, lookup(&ctx, "Leaf"));
    let other = lookup(&ctx, "Other");
    let id = attribute_when(&mut ctx, root, &[leaf]);
    let Expr::Match {
        scrutinee,
        ref arms,
        ..
    } = ctx.bwsm.body.exprs[id]
    else {
        panic!("when");
    };
    let pat = arms[0].pat;
    let mut slots = vec![None; ctx.bwsm.body.exprs.len()];
    slots[scrutinee.into_raw().into_u32() as usize] = Some(root);
    for (facts, expected) in [
        (vec![], WhenCoverage::Missing { finite: true }),
        (
            vec![
                Narrowing::IsType(nominal(db, other)),
                Narrowing::NotNull,
                Narrowing::Null,
            ],
            WhenCoverage::Missing { finite: true },
        ),
        (
            vec![Narrowing::IsNotType(nominal(db, other))],
            WhenCoverage::Exhaustive,
        ),
        (
            vec![Narrowing::NotEqualTo(WhenCase::Class(other))],
            WhenCoverage::Exhaustive,
        ),
        (
            vec![Narrowing::IsNotType(leaf)],
            WhenCoverage::Missing { finite: true },
        ),
    ] {
        ctx.ruled_out.insert(id, facts.clone().into_boxed_slice());
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "{facts:?}"
        );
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
            [(id, expected)]
        );
    }
}

#[test]
fn enum_and_object_conditions_resolve_from_published_path_and_field_records() {
    use vlie_hir_queries::{
        DefId, DefKind, ExprTypeMap, InferenceExtras, InferenceResult, MemberId, SparseMap,
    };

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
        let Expr::Match { scrutinee, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("when");
        };
        let cases = ctx
            .bwsm
            .body
            .pats
            .iter()
            .filter_map(|(_, pat)| match pat {
                Pat::Literal(expr) => Some(*expr),
                _ => None,
            })
            .collect::<Vec<_>>();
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
fn bottom_subject_is_exhaustive_except_for_the_nullable_value() {
    for (nullability, conditions, expected) in [
        (Nullability::NotNull, "true -> 1", WhenCoverage::Exhaustive),
        (
            Nullability::Nullable,
            "true -> 1",
            WhenCoverage::Missing { finite: false },
        ),
        (Nullability::Nullable, "null -> 1", WhenCoverage::Exhaustive),
    ] {
        check_coverage(
            "class Other",
            conditions,
            |ctx| (Type::new_never(ctx.db, nullability), vec![]),
            expected,
        );
    }
}

#[test]
fn missing_permitted_children_and_empty_sealed_domains_are_unknown() {
    for source in [
        "sealed class A permits Missing {}",
        "abstract sealed class A permits Missing {}",
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { true -> 1 }");
        fixture.add_java(source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let ty = nominal(ctx.db, lookup(&ctx, "A"));
        let id = attribute_when(&mut ctx, ty, &[]);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(WhenCoverage::Unknown),
            "{source}"
        );
    }
    check_coverage(
        "sealed interface Root",
        "true -> 1",
        |ctx| (nominal(ctx.db, lookup(ctx, "Root")), vec![]),
        WhenCoverage::Unknown,
    );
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
