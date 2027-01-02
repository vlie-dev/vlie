// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_diagnostics::check_switch_labels;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, PrimitiveType};

use crate::support::{class, context, count, primitive, snippets};

fn type_selectors<'db>(ctx: &mut InferenceContext<'db>, ty: &InferTy<'db>) {
    let selectors: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Match { scrutinee, .. } => Some(*scrutinee),
            _ => None,
        })
        .collect();
    assert!(!selectors.is_empty());
    for id in selectors {
        ctx.in_progress.record_expr(id, ty.clone());
    }
}

#[test]
fn floating_duplicate_keys_distinguish_signed_zero_and_canonicalize_nan() {
    for (name, suffix, primitive_type) in [
        ("float", "f", PrimitiveType::Float),
        ("double", "d", PrimitiveType::Double),
    ] {
        let source = format!(
            "class Use {{ void run({name} x) {{ switch(x) {{ case 0.0{suffix}: break; case -0.0{suffix}: break; case 0.0{suffix} / 0.0{suffix}: break; case -0.0{suffix} / 0.0{suffix}: break; case -0.0{suffix}: break; default: break; }} }} }}"
        );
        let (mut db, file) = TestDb::single_java(&source);
        let mut versions = vlie_salsa::resolve_target_versions(db.db(), file.file_id(db.db()));
        versions.java_preview = true;
        let input = vlie_salsa::LanguageVersions::new(db.db(), Default::default(), versions);
        db.db_mut().set_language_versions(input);
        db.seal_workspace();
        let mut ctx = context(&db, file, 0, 0);
        let ty = primitive(&ctx, primitive_type);
        type_selectors(&mut ctx, &ty);
        check_switch_labels(&mut ctx);
        let duplicate = format!("case -0.0{suffix} / 0.0{suffix}");
        let duplicate_zero = format!("case -0.0{suffix}");
        assert_eq!(
            snippets(&ctx, &source, DiagnosticKind::DuplicateCaseLabel),
            [duplicate.as_str(), duplicate_zero.as_str()]
        );
    }
}

#[test]
fn null_and_string_duplicate_keys_do_not_confuse_distinct_strings() {
    let source = "class Use { void run(String x) { switch(x) { case null: break; case \"ab\": break; case \"abc\": break; case null: break; case \"a\" + \"b\": break; default: break; } } }";
    let (mut db, file) = TestDb::single_java(source);
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String extends Object {}");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let string = class(&ctx, "java.lang", "String");
    type_selectors(&mut ctx, &InferTy::Resolved(string));
    check_switch_labels(&mut ctx);
    assert_eq!(
        snippets(&ctx, source, DiagnosticKind::DuplicateCaseLabel),
        ["case null", "case \"a\" + \"b\""]
    );
}

#[test]
fn numeric_duplicate_keys_merge_integral_widths() {
    let source = "class Use { void run(int x) { switch(x) { case 65: break; case (byte) 66: break; case 'A': break; case (short) 66: break; case 67: break; default: break; } } }";
    let (db, file) = crate::support::java(source);
    let mut ctx = context(&db, file, 0, 0);
    let ty = primitive(&ctx, PrimitiveType::Int);
    type_selectors(&mut ctx, &ty);
    check_switch_labels(&mut ctx);
    assert_eq!(
        snippets(&ctx, source, DiagnosticKind::DuplicateCaseLabel),
        ["case 'A'", "case (short) 66"]
    );
}

#[test]
fn boolean_labels_report_duplication_and_collective_exhaustiveness() {
    let source = "class Use { void run(boolean x) { switch(x) { case true: break; case false: break; case true: break; default: break; } } }";
    let (mut db, file) = TestDb::single_java(source);
    let mut versions = vlie_salsa::resolve_target_versions(db.db(), file.file_id(db.db()));
    versions.java_preview = true;
    let input = vlie_salsa::LanguageVersions::new(db.db(), Default::default(), versions);
    db.db_mut().set_language_versions(input);
    db.seal_workspace();
    let mut ctx = context(&db, file, 0, 0);
    let ty = primitive(&ctx, PrimitiveType::Boolean);
    type_selectors(&mut ctx, &ty);
    check_switch_labels(&mut ctx);
    assert_eq!(
        snippets(&ctx, source, DiagnosticKind::DuplicateCaseLabel),
        ["case true"]
    );
    assert_eq!(
        snippets(&ctx, source, DiagnosticKind::DefaultAndBothBooleanValues),
        ["default"]
    );
}

#[test]
fn earlier_pattern_dominates_subtype_only_when_unguarded() {
    for (guard, expected) in [("", 1), (" when b", 0)] {
        let source = format!(
            "class Use {{ void run(Object x, boolean b) {{ switch(x) {{ case Base base{guard}: break; case Derived derived: break; case Unrelated other: break; default: break; }} }} }}"
        );
        let (mut db, file) = TestDb::single_java(&source);
        db.add_java("package java.lang; public class Object {}");
        db.add_java("class Base {} class Derived extends Base {} class Unrelated {}");
        db.seal_workspace();
        let mut ctx = context(&db, file, 0, 0);
        let object = class(&ctx, "java.lang", "Object");
        type_selectors(&mut ctx, &InferTy::Resolved(object));
        check_switch_labels(&mut ctx);
        assert_eq!(count(&ctx, DiagnosticKind::PatternDominated), expected);
        if expected == 1 {
            assert_eq!(
                snippets(&ctx, &source, DiagnosticKind::PatternDominated),
                [" Derived derived"]
            );
        }
    }
}

#[test]
fn two_unconditional_patterns_report_second_only() {
    let source = "class Use { void run(Object x) { switch(x) { case Object first: break; case Object second: break; } } }";
    let (db, file) = crate::support::java(source);
    let mut ctx = context(&db, file, 0, 0);
    let object = class(&ctx, "java.lang", "Object");
    type_selectors(&mut ctx, &InferTy::Resolved(object));
    check_switch_labels(&mut ctx);
    assert_eq!(
        snippets(&ctx, source, DiagnosticKind::DuplicateUnconditionalPattern),
        [" Object second"]
    );
    assert_eq!(count(&ctx, DiagnosticKind::PatternDominated), 0);
}

#[test]
fn unguarded_string_pattern_dominates_constant_but_guarded_pattern_does_not() {
    for (guard, expected) in [("", 1), (" when b", 0)] {
        let source = format!(
            "class Use {{ void run(String x, boolean b) {{ switch(x) {{ case String s{guard}: break; case \"value\": break; case null: break; }} }} }}"
        );
        let (mut db, file) = TestDb::single_java(&source);
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String extends Object {}");
        db.seal_workspace();
        let mut ctx = context(&db, file, 0, 0);
        let string = class(&ctx, "java.lang", "String");
        type_selectors(&mut ctx, &InferTy::Resolved(string));
        check_switch_labels(&mut ctx);
        assert_eq!(count(&ctx, DiagnosticKind::PatternDominated), expected);
        if expected == 1 {
            assert_eq!(
                snippets(&ctx, &source, DiagnosticKind::PatternDominated),
                [" \"value\""]
            );
        }
    }
}
