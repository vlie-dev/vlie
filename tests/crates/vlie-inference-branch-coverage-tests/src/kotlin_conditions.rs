// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Arm pattern conditions, boolean/type-test matching, and modeled builtin conditions.

use vlie_declaration_index::{kotlin_builtin_type_id_in_view, resolve_type_id_in_view};
use vlie_hir_queries::flow::WhenCoverage;
use vlie_hir_queries::{
    Expr, ExprTypeMap, FunctionLoc, InferenceResult, MatchArm, Pat, TypeRefSource, function_body,
};
use vlie_inference_branch_coverage::flow_match::{in_progress_when_coverage, kotlin_when_coverage};
use vlie_inference_context::context::InferenceContext;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::support::{
    check_coverage, context, first_match, literal_pattern_exprs, lookup, lookup_in, nominal,
    published_result, type_test_patterns,
};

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

#[test]
fn boolean_coverage_uses_only_recorded_facts_and_unguarded_arms() {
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
        (
            "fun f(x: Boolean) = when(x) { true -> 1; else if x -> 2 }",
            Some(WhenCoverage::Missing { finite: true }),
        ),
        ("fun f(x: Boolean) = when(x) { true -> 1; else -> 2 }", None),
        ("fun f(x: Boolean) = when { x -> 1 }", None),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let (id, scrutinee) = first_match(&ctx);
        let bool_type = Type::new_primitive(db, PrimitiveType::Boolean);
        ctx.in_progress
            .record_expr(scrutinee, InferTy::Resolved(bool_type));
        assert_eq!(in_progress_when_coverage(&ctx, id), expected, "{source}");

        let infer = published_result(&ctx, scrutinee, bool_type, &[]);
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
fn unresolved_and_recovered_patterns_preserve_exhaustive_and_mask_missing() {
    // 1. Kotlin syntax-error recovery (`-> 2` without a condition) lowers to
    //    `Pat::Literal(Expr::Missing)`. Without an attributed type it suppresses
    //    cascading `Missing` as `Unknown`, while an already exhaustive match
    //    remains `Exhaustive`.
    for (source, expected) in [
        (
            "fun f(x: Boolean) = when(x) { true -> 1\n -> 2 }",
            WhenCoverage::Unknown,
        ),
        (
            "fun f(x: Boolean) = when(x) { true -> 1; false -> 2\n -> 3 }",
            WhenCoverage::Exhaustive,
        ),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        assert!(
            ctx.bwsm
                .body
                .pats
                .iter()
                .any(|(_, pat)| matches!(pat, Pat::Literal(e) if matches!(ctx.bwsm.body.exprs[*e], Expr::Missing))),
            "recovered empty entry lowers to Pat::Literal(Expr::Missing)"
        );
        let bool_ty = Type::new_primitive(db, PrimitiveType::Boolean);
        let (id, scrutinee) = first_match(&ctx);
        ctx.in_progress
            .record_expr(scrutinee, InferTy::Resolved(bool_ty));
        assert_eq!(in_progress_when_coverage(&ctx, id), Some(expected));
        let infer = published_result(&ctx, scrutinee, bool_ty, &[]);
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, expected)]
        );
    }

    // 2. Non-`when` HIR pattern variants (`Pat::Missing`, `Pat::Destructure`, nested
    //    in `Pat::Or`) on a `BodyWithSourceMap` contribute zero coverage without
    //    marking the `when` unresolved.
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Boolean) = when(x) { true -> 1 }");
    fixture.seal_workspace();
    let db = fixture.db();
    let seed_func = FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let mut bwsm = (*function_body(db, seed_func)).clone();
    let (match_id, scrutinee) = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Match { scrutinee, .. } => Some((id, *scrutinee)),
            _ => None,
        })
        .expect("when");
    let missing_pat = bwsm.body.pats.alloc(Pat::Missing);
    let destructure_pat = bwsm.body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([]),
    });
    let combined_non_when = bwsm
        .body
        .pats
        .alloc(Pat::Or(Box::new([missing_pat, destructure_pat])));
    let arm_body = bwsm.body.exprs.alloc(Expr::Missing);
    if let Expr::Match { arms, .. } = &mut bwsm.body.exprs[match_id] {
        let mut extended = arms.to_vec();
        extended.push(MatchArm {
            pat: combined_non_when,
            guard: None,
            body: arm_body,
            falls_through: false,
        });
        *arms = extended.into_boxed_slice();
    }
    let mut slots = vec![None; bwsm.body.exprs.len()];
    slots[scrutinee.into_raw().into_u32() as usize] =
        Some(Type::new_primitive(db, PrimitiveType::Boolean));
    let mut infer = InferenceResult::empty();
    infer.expr_types = ExprTypeMap::from_slots(slots);
    assert_eq!(
        kotlin_when_coverage(db, sf.file_id(db), &bwsm, &infer),
        [(match_id, WhenCoverage::Missing { finite: true })]
    );

    // 3. Unresolved or error-typed `Pat::TypeTest` turns `Missing` into `Unknown`,
    //    while leaving an already `Exhaustive` match `Exhaustive`.
    for (source, use_error_ty, expected) in [
        (
            "fun f(x: Boolean) = when(x) { is Other -> 0; true -> 1 }",
            false,
            WhenCoverage::Unknown,
        ),
        (
            "fun f(x: Boolean) = when(x) { is Other -> 0; true -> 1 }",
            true,
            WhenCoverage::Unknown,
        ),
        (
            "fun f(x: Boolean) = when(x) { is Other -> 0; true -> 1; false -> 2 }",
            false,
            WhenCoverage::Exhaustive,
        ),
    ] {
        let (mut fixture, sf) = TestDb::single_kotlin(source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let (id, scrutinee) = first_match(&ctx);
        let bool_ty = Type::new_primitive(db, PrimitiveType::Boolean);
        ctx.in_progress
            .record_expr(scrutinee, InferTy::Resolved(bool_ty));
        let pat = type_test_patterns(&ctx)[0];
        let mut pat_pairs = Vec::new();
        if use_error_ty {
            let err = Type::new_error(db);
            ctx.in_progress
                .type_ref_resolutions
                .insert(TypeRefSource::Pattern { pat }, err);
            pat_pairs.push((pat, err));
        }
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "in-progress: {source} error={use_error_ty}"
        );
        let infer = published_result(&ctx, scrutinee, bool_ty, &pat_pairs);
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, expected)],
            "published: {source} error={use_error_ty}"
        );
    }

    // 4. Error-typed expression condition (`Pat::Literal(expr)` where `ty.has_error(db)`)
    //    sets `unresolved = true`, whereas a valid non-constant expression or a
    //    modeled Kotlin builtin (`kotlin.String` without stdlib) does not.
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun f(x: Boolean, y: Boolean) = when(x) { y -> 1 }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let (id, scrutinee) = first_match(&ctx);
    let bool_ty = Type::new_primitive(db, PrimitiveType::Boolean);
    let y_expr = literal_pattern_exprs(&ctx)[0];
    ctx.in_progress
        .record_expr(scrutinee, InferTy::Resolved(bool_ty));
    ctx.in_progress
        .record_expr(y_expr, InferTy::Resolved(Type::new_error(db)));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Unknown),
        "error-typed condition expression masks Missing"
    );
    let modeled_string = nominal(
        db,
        kotlin_builtin_type_id_in_view(db, ctx.view, "String").expect("modeled String"),
    );
    assert!(modeled_string.has_error(db));
    ctx.in_progress
        .record_expr(y_expr, InferTy::Resolved(modeled_string));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Missing { finite: true }),
        "modeled builtin condition expression does not mask Missing"
    );
}

#[test]
fn type_parameter_and_function_alias_type_tests_cover_matching_domains() {
    let declarations = "\
package kotlin
open class Any
interface Function0<out R>

sealed interface Root
class FnSub : Root, Function0<String>
class PlainSub : Root
class Generic<T, U : T, V : Root>";

    // 1. Type-parameter self/bound `is T` checks: `x: T` with `is T`, `x: U` (`U : T`)
    //    with `is T`, `x: T?` with `is T?` vs `is T`, and `!is T` / `is T` against a
    //    sealed hierarchy `Root` (where a type variable cannot cover concrete leaves).
    for (condition, subject_index, subject_nullable, subject_is_root, pat_nullable) in [
        (
            "is T -> 1",
            0u16,
            Nullability::NotNull,
            false,
            Nullability::NotNull,
        ),
        (
            "is T -> 1",
            1u16,
            Nullability::NotNull,
            false,
            Nullability::NotNull,
        ),
        (
            "is T -> 1",
            0u16,
            Nullability::Nullable,
            false,
            Nullability::NotNull,
        ),
        (
            "is T? -> 1",
            0u16,
            Nullability::Nullable,
            false,
            Nullability::Nullable,
        ),
        (
            "!is T -> 1",
            0u16,
            Nullability::NotNull,
            true,
            Nullability::NotNull,
        ),
        (
            "is T -> 1",
            0u16,
            Nullability::NotNull,
            true,
            Nullability::NotNull,
        ),
    ] {
        let expected = match (subject_is_root, subject_nullable, pat_nullable) {
            (true, _, _) => WhenCoverage::Missing { finite: true },
            (false, Nullability::Nullable, Nullability::NotNull) => {
                WhenCoverage::Missing { finite: false }
            }
            _ => WhenCoverage::Exhaustive,
        };
        check_coverage(
            declarations,
            condition,
            |ctx: &InferenceContext<'_>| {
                let subject = if subject_is_root {
                    nominal(ctx.db, lookup_in(ctx, "kotlin", "Root"))
                } else {
                    Type::new(
                        ctx.db,
                        TypeKind::TypeParam {
                            owner: lookup_in(ctx, "kotlin", "Generic"),
                            index: subject_index,
                        },
                        subject_nullable,
                    )
                };
                let pat_ty = Type::new(
                    ctx.db,
                    TypeKind::TypeParam {
                        owner: lookup_in(ctx, "kotlin", "Generic"),
                        index: 0,
                    },
                    pat_nullable,
                );
                (subject, vec![pat_ty])
            },
            expected,
        );
    }

    // 2. Regression (Bug 3 + flexible platform sibling): a `TypeKind::Function` tested
    //    type (from `typealias AnyFn = () -> Any?`) covers `FnSub : Root, Function0<String>`,
    //    and a `TypeKind::Flexible` platform exclusion covers `PlainSub`.
    check_coverage(
        declarations,
        "is AnyFn -> 1; is PlainSub -> 2",
        |ctx| {
            let db = ctx.db;
            let root = nominal(db, lookup_in(ctx, "kotlin", "Root"));
            let any_nullable = nominal(db, lookup_in(ctx, "kotlin", "Any"))
                .with_top_nullability(db, Nullability::Nullable);
            let fn_type = Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([]),
                    ret: any_nullable,
                    suspend: false,
                },
                Nullability::NotNull,
            );
            let plain = nominal(db, lookup_in(ctx, "kotlin", "PlainSub"));
            let flexible_plain = Type::new(
                db,
                TypeKind::Flexible {
                    lower: plain,
                    upper: plain.with_top_nullability(db, Nullability::Nullable),
                },
                Nullability::Unknown,
            );
            (root, vec![fn_type, flexible_plain])
        },
        WhenCoverage::Exhaustive,
    );

    // 3. Modeled Kotlin builtins without declared `package kotlin` sources:
    //    `() -> Any?` maps to modeled `kotlin.Function0`, `suspend () -> Any?`
    //    maps to modeled `kotlin.coroutines.SuspendFunction0`, negated function
    //    tests exclude matching functional subtypes while covering non-functional
    //    siblings, and 23-parameter function types exceed `Function22` and fall
    //    back to `None` cleanly.
    let modeled_decls = "\
sealed interface FnRoot
class FnLeaf : FnRoot, () -> Any?
class SuspendLeaf : FnRoot, suspend () -> Any?
class OtherLeaf : FnRoot";

    fn mk_fn<'db>(
        db: &'db dyn vlie_salsa::Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        suspend: bool,
    ) -> Type<'db> {
        let modeled_any = nominal(
            db,
            kotlin_builtin_type_id_in_view(db, view, "Any").expect("modeled Any"),
        )
        .with_top_nullability(db, Nullability::Nullable);
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret: modeled_any,
                suspend,
            },
            Nullability::NotNull,
        )
    }

    for (label, branches, pat_kinds, expected) in [
        (
            "modeled Function0 covers FnLeaf only (misses SuspendLeaf and OtherLeaf)",
            "is FnAlias -> 1; is OtherLeaf -> 2",
            vec![(Some(false), None), (None, Some("OtherLeaf"))],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "modeled SuspendFunction0 covers SuspendLeaf only (misses FnLeaf and OtherLeaf)",
            "is SuspendAlias -> 1; is OtherLeaf -> 2",
            vec![(Some(true), None), (None, Some("OtherLeaf"))],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "modeled Function0 + SuspendFunction0 + OtherLeaf exhaust FnRoot without stdlib",
            "is FnAlias -> 1; is SuspendAlias -> 2; is OtherLeaf -> 3",
            vec![
                (Some(false), None),
                (Some(true), None),
                (None, Some("OtherLeaf")),
            ],
            WhenCoverage::Exhaustive,
        ),
        (
            "negated Function0 alias alone leaves FnLeaf uncovered",
            "!is FnAlias -> 1",
            vec![(Some(false), None)],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "negated Function0 alias paired with FnLeaf covers FnRoot",
            "is FnLeaf -> 1; !is FnAlias -> 2",
            vec![(None, Some("FnLeaf")), (Some(false), None)],
            WhenCoverage::Exhaustive,
        ),
        (
            "positive and negated Function0 aliases partition FnRoot",
            "is FnAlias -> 1; !is FnAlias -> 2",
            vec![(Some(false), None), (Some(false), None)],
            WhenCoverage::Exhaustive,
        ),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin(&format!("fun f(x: Any) = when(x) {{ {branches} }}"));
        fixture.add_kotlin(modeled_decls);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let root = nominal(db, lookup(&ctx, "FnRoot"));
        let pat_tys: Vec<_> = pat_kinds
            .into_iter()
            .map(|(suspend, named)| match (suspend, named) {
                (Some(s), None) => mk_fn(db, ctx.view, s),
                (None, Some(name)) => nominal(db, lookup(&ctx, name)),
                _ => unreachable!(),
            })
            .collect();
        let id = crate::support::attribute_when(&mut ctx, root, &pat_tys);
        let (_, scrutinee) = first_match(&ctx);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "in-progress: {label}"
        );
        let pat_pairs: Vec<_> = type_test_patterns(&ctx).into_iter().zip(pat_tys).collect();
        let infer = published_result(&ctx, scrutinee, root, &pat_pairs);
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, expected)],
            "published: {label}"
        );
    }

    check_coverage(
        "sealed interface Root\nclass PlainSub : Root",
        "is Unmodeled23ArityFn -> 1",
        |ctx| {
            let db = ctx.db;
            let root = nominal(db, lookup(ctx, "Root"));
            let modeled_any = nominal(
                db,
                kotlin_builtin_type_id_in_view(db, ctx.view, "Any").expect("modeled Any"),
            );
            let arity_23_fn = Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: vec![modeled_any; 23].into_boxed_slice(),
                    ret: modeled_any,
                    suspend: false,
                },
                Nullability::NotNull,
            );
            (root, vec![arity_23_fn])
        },
        WhenCoverage::Missing { finite: true },
    );
}
