// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite, open, expect, cyclic, and unreadable Kotlin `when` coverage domains.

use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_declaration_index::resolve_type_id_in_view;
use vlie_hir_queries::flow::WhenCoverage;
use vlie_hir_queries::{Expr, Pat, TypeRefSource};
use vlie_inference_branch_coverage::flow_match::{in_progress_when_coverage, kotlin_when_coverage};
use vlie_salsa::{DeclOrigin, FqName, LanguageVersions, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::support::{
    attribute_when, check_coverage, context, first_match, literal_pattern_exprs, lookup, lookup_in,
    nominal, published_result, type_test_patterns,
};

#[test]
fn domain_distinguishes_boolean_enum_sealed_and_open_types() {
    let declarations = "\
sealed interface Root
sealed interface Mid: Root
class Leaf: Mid
object Other: Root
enum class Choice { A, B }
class Open";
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
            let unresolved = TypeId::new(
                ctx.db,
                DeclOrigin::Error,
                FqName::from_segments("", &["Missing"]),
            );
            (nominal(ctx.db, unresolved), vec![])
        },
        WhenCoverage::Unknown,
    );
}

#[test]
fn nullable_boolean_needs_null_case_or_nullable_type_test() {
    for (condition, tested_nullable, expected) in [
        (
            "true -> 1; false -> 2",
            false,
            WhenCoverage::Missing { finite: true },
        ),
        (
            "true -> 1; false -> 2; null -> 3",
            false,
            WhenCoverage::Exhaustive,
        ),
        ("is Boolean? -> 1", true, WhenCoverage::Exhaustive),
        (
            "is Boolean -> 1",
            false,
            WhenCoverage::Missing { finite: true },
        ),
        (
            "is Boolean -> 1; null -> 2",
            false,
            WhenCoverage::Exhaustive,
        ),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin(&format!("fun f(x: Boolean?) = when(x) {{ {condition} }}"));
        fixture.add_kotlin("package kotlin\nclass Boolean");
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let (_, selector) = first_match(&ctx);
        let boolean = resolve_type_id_in_view(db, ctx.view, "kotlin", "Boolean").expect("Boolean");
        let non_null_bool = nominal(db, boolean);
        let nullable_bool = non_null_bool.with_top_nullability(db, Nullability::Nullable);
        ctx.in_progress
            .record_expr(selector, InferTy::Resolved(nullable_bool));
        let pat_ty = if tested_nullable {
            nullable_bool
        } else {
            non_null_bool
        };
        let mut pat_pairs = Vec::new();
        for pat in type_test_patterns(&ctx) {
            ctx.in_progress
                .type_ref_resolutions
                .insert(TypeRefSource::Pattern { pat }, pat_ty);
            pat_pairs.push((pat, pat_ty));
        }
        let (id, _) = first_match(&ctx);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "in-progress: {condition}"
        );
        let infer = published_result(&ctx, selector, nullable_bool, &pat_pairs);
        assert_eq!(
            kotlin_when_coverage(db, ctx.file, &ctx.bwsm, &infer),
            [(id, expected)],
            "published: {condition}"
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
        let labels = literal_pattern_exprs(&ctx);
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
fn sealed_hierarchy_with_enum_subtype_covers_via_type_tests_and_entries() {
    let declarations = "\
sealed interface Root
interface Tag
enum class SubEnum : Root, Tag { A, B }
class Leaf : Root
class Unrelated";
    for (conditions, names, enum_entries, expected) in [
        (
            "is SubEnum -> 1; is Leaf -> 2",
            vec!["SubEnum", "Leaf"],
            vec![],
            WhenCoverage::Exhaustive,
        ),
        (
            "is Tag -> 1; is Leaf -> 2",
            vec!["Tag", "Leaf"],
            vec![],
            WhenCoverage::Exhaustive,
        ),
        (
            "is SubEnum -> 1",
            vec!["SubEnum"],
            vec![],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "!is SubEnum -> 1",
            vec!["SubEnum"],
            vec![],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "!is Tag -> 1",
            vec!["Tag"],
            vec![],
            WhenCoverage::Missing { finite: true },
        ),
        (
            "!is Unrelated -> 1",
            vec!["Unrelated"],
            vec![],
            WhenCoverage::Exhaustive,
        ),
        (
            "SubEnum.A -> 1; SubEnum.B -> 2; is Leaf -> 3",
            vec!["Leaf"],
            vec!["A", "B"],
            WhenCoverage::Exhaustive,
        ),
        (
            "SubEnum.A -> 1; is Leaf -> 2",
            vec!["Leaf"],
            vec!["A"],
            WhenCoverage::Missing { finite: true },
        ),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin(&format!("fun f(x: Root) = when(x) {{ {conditions} }}"));
        fixture.add_kotlin(declarations);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let root = nominal(ctx.db, lookup(&ctx, "Root"));
        let tested: Vec<_> = names
            .iter()
            .map(|name| nominal(ctx.db, lookup(&ctx, name)))
            .collect();
        let id = attribute_when(&mut ctx, root, &tested);
        let sub_enum = lookup(&ctx, "SubEnum");
        let decl = ctx.type_decl(sub_enum);
        for (expr, entry_name) in literal_pattern_exprs(&ctx).into_iter().zip(enum_entries) {
            let member_index = decl
                .members(ctx.db)
                .iter()
                .find(|member| member.name.as_str() == entry_name)
                .expect("enum entry")
                .member_index;
            ctx.in_progress.path_resolutions.insert(
                expr,
                vlie_name_resolution::ResolvedName::Member {
                    owner: sub_enum,
                    member_index,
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
fn java_sealed_intermediates_include_concrete_self_and_flag_incomplete_children() {
    let complete_java = "\
abstract sealed class Root permits Mid {}
sealed class Mid extends Root permits Leaf {}
final class Leaf extends Mid {}";
    for (conditions, tested_names, expected) in [
        (
            "is Leaf -> 1",
            vec!["Leaf"],
            WhenCoverage::Missing { finite: true },
        ),
        ("is Mid -> 1", vec!["Mid"], WhenCoverage::Exhaustive),
    ] {
        let (mut fixture, sf) =
            TestDb::single_kotlin(&format!("fun f(x: Any) = when(x) {{ {conditions} }}"));
        fixture.add_java(complete_java);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 0);
        let root = nominal(ctx.db, lookup(&ctx, "Root"));
        let tested: Vec<_> = tested_names
            .iter()
            .map(|name| nominal(ctx.db, lookup(&ctx, name)))
            .collect();
        let id = attribute_when(&mut ctx, root, &tested);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(expected),
            "{conditions}"
        );
    }

    // Empty abstract sealed intermediate contributes zero cases of its own.
    check_coverage(
        "sealed interface Root\nsealed interface EmptyMid : Root\nclass Leaf : Root",
        "is Leaf -> 1",
        |ctx| {
            (
                nominal(ctx.db, lookup(ctx, "Root")),
                vec![nominal(ctx.db, lookup(ctx, "Leaf"))],
            )
        },
        WhenCoverage::Exhaustive,
    );

    // Incomplete nested Java sealed child makes the whole root domain Unreadable.
    let nested_incomplete = "\
abstract sealed class Root permits Mid {}
abstract sealed class Mid extends Root permits MissingLeaf {}";
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { true -> 1 }");
    fixture.add_java(nested_incomplete);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let root = nominal(ctx.db, lookup(&ctx, "Root"));
    let id = attribute_when(&mut ctx, root, &[]);
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Unknown)
    );
}

#[test]
fn missing_permitted_children_unreadable_bytecode_and_empty_sealed_domains_are_unknown() {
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
        // Nullable unreadable sealed hierarchy without a null branch stays Unknown.
        let nullable_ty = ty.with_top_nullability(ctx.db, Nullability::Nullable);
        let id = attribute_when(&mut ctx, nullable_ty, &[]);
        assert_eq!(
            in_progress_when_coverage(&ctx, id),
            Some(WhenCoverage::Unknown),
            "nullable {source}"
        );
    }

    check_coverage(
        "sealed interface Root",
        "true -> 1",
        |ctx| (nominal(ctx.db, lookup(ctx, "Root")), vec![]),
        WhenCoverage::Unknown,
    );

    // An unloadable bytecode TypeId has `!ty.has_error(db)` because its origin is
    // `DeclOrigin::Bytecode`, while `type_decl_from` yields `DeclKind::Error`.
    check_coverage(
        "class Present",
        "true -> 1",
        |ctx| {
            let unloadable = TypeId::new(
                ctx.db,
                DeclOrigin::Bytecode,
                FqName::from_segments("pkg", &["MissingClassFile"]),
            );
            assert!(!nominal(ctx.db, unloadable).has_error(ctx.db));
            (nominal(ctx.db, unloadable), vec![])
        },
        WhenCoverage::Unknown,
    );

    // A source-origin TypeId pointing to a class absent from that file's item tree
    // also yields `DeclKind::Error` without setting `TypeFlags::HAS_ERROR`.
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { true -> 1 }");
    let (_, extra_id) = fixture.add_kotlin("sealed interface Holder\nclass Present : Holder");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let vanished = TypeId::new(
        ctx.db,
        DeclOrigin::Source(extra_id),
        FqName::from_segments("", &["VanishedClass"]),
    );
    let vanished_ty = nominal(ctx.db, vanished);
    let id = attribute_when(&mut ctx, vanished_ty, &[]);
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Unknown)
    );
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

    // Even if `kotlin.Boolean` carries `expect` in common stdlib sources, its
    // two truth values remain a closed 2-element domain.
    check_coverage(
        "package kotlin\nexpect class Boolean",
        "true -> 1; false -> 2",
        |ctx| (nominal(ctx.db, lookup_in(ctx, "kotlin", "Boolean")), vec![]),
        WhenCoverage::Exhaustive,
    );

    // An `expect sealed` intersection component at `Origin::Part` before kotlinc 2.1.20
    // is neither coverable nor counted as finite for statement exhaustiveness.
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(x: Any) = when(x) { is Root -> 1 }");
    fixture.add_kotlin("expect sealed interface Root\ninterface Other");
    fixture.seal_workspace();
    let versions = LanguageVersions::new(
        fixture.db(),
        Default::default(),
        TargetVersions {
            kotlin: KotlinVersion::V2_0,
            kotlin_compiler: Some(KotlinCompilerVersion::new(2, 1, 10)),
            ..TargetVersions::default()
        },
    );
    fixture.db_mut().set_language_versions(versions);
    let mut ctx = context(fixture.db(), sf, 0);
    let root = nominal(ctx.db, lookup(&ctx, "Root"));
    let other = nominal(ctx.db, lookup(&ctx, "Other"));
    let compound = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([root, other])),
        Nullability::NotNull,
    );
    let id = attribute_when(&mut ctx, compound, &[root]);
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Missing { finite: false })
    );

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
    assert!(matches!(
        ctx.bwsm.body.pats[arms[0].pat],
        Pat::TypeTest { .. }
    ));
    assert_eq!(
        in_progress_when_coverage(&ctx, id),
        Some(WhenCoverage::Missing { finite: true })
    );
}
