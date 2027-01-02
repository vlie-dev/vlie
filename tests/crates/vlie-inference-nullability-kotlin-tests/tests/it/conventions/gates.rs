// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the checks report nothing at all: in Java, where a rule is off and
//! before the compiler release that has the check.

use std::collections::{BTreeMap, BTreeSet};

use vlie_core::{KotlinCompilerVersion, Language, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::ExprId;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_nullability_kotlin::{
    check_call_arguments_for_warning_mismatch, check_enhanced_builtin_operator_receiver,
    check_enhanced_type_mismatch, check_kotlin_lambda_returns,
};
use vlie_salsa::{DiagnosticsConfig, LanguageVersions};
use vlie_type_model::{InferTy, Type};

use super::Target::{Extension, Member};
use super::check;
use crate::support::{Code, expr, literal, reported, ty};

const KOTLIN: &str = "fun MutableList<String>.ext() {}
fun test(x: Any) { x.toString(); run { x } }";
const JAVA: &str = "class A { void test(Object x) { x.toString(); run(() -> x); } }";

/// The four kinds of reports.
const KINDS: [DiagnosticKind; 4] = [
    DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations,
    DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations,
    DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
    DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava,
];

/// What each check reports of a value it has a mismatch for, by the name of
/// the check.
fn reports_by_check(code: &Code) -> Vec<(&'static str, Vec<String>)> {
    type Check = fn(&mut InferenceContext<'_>);
    let checks: [(&str, Check); 5] = [
        ("a value", |ctx| {
            let (value, actual, expected) = mismatch(ctx);
            check_enhanced_type_mismatch(ctx, value, actual, expected);
        }),
        ("a receiver", |ctx| {
            let (_, actual, _) = mismatch(ctx);
            let owner = match ctx.file_import_map.language {
                Language::Java => "Object",
                _ => "Any",
            };
            let to_string = Member(owner, "toString", 0);
            check(ctx, &InferTy::Resolved(actual), to_string);
        }),
        ("an operand", |ctx| {
            let (value, actual, _) = mismatch(ctx);
            check_enhanced_builtin_operator_receiver(ctx, value, &InferTy::Resolved(actual));
        }),
        ("an argument", |ctx| {
            let (value, actual, expected) = mismatch(ctx);
            let actual = [InferTy::Resolved(actual)];
            check_call_arguments_for_warning_mismatch(ctx, &[expected], false, &[value], &actual);
        }),
        ("a returned value", |ctx| {
            let (_, actual, expected) = mismatch(ctx);
            for (expr, _) in ctx.bwsm.clone().body.exprs.iter() {
                ctx.in_progress.record_expr(expr, InferTy::Resolved(actual));
            }
            ctx.lambda_targets.insert(literal(ctx), expected);
            check_kotlin_lambda_returns(ctx);
        }),
    ];
    (checks.into_iter())
        .map(|(name, check)| {
            let mut ctx = code.context();
            check(&mut ctx);
            (name, reported(&ctx))
        })
        .collect()
}

/// The value `x` with an enhanced type and the type it doesn't fit.
fn mismatch<'db>(ctx: &InferenceContext<'db>) -> (ExprId<'db>, Type<'db>, Type<'db>) {
    (
        expr(ctx, "x"),
        ty(ctx, "@Nullable String"),
        ty(ctx, "String"),
    )
}

/// Turn the rules `kinds` off.
fn disable(code: &mut Code, kinds: &[DiagnosticKind]) {
    let config = DiagnosticsConfig::new(
        code.db.db(),
        kinds.iter().map(|kind| kind.code().to_owned()).collect(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    code.db.db_mut().set_diagnostics_config(config);
}

#[test]
fn only_a_kotlin_file_is_checked() {
    for (check, reports) in reports_by_check(&Code::kotlin(KOTLIN)) {
        assert_eq!(reports.len(), 1, "{check} in Kotlin");
    }
    for (check, reports) in reports_by_check(&Code::java(JAVA)) {
        assert_eq!(reports, [""; 0], "{check} in Java");
    }
}

#[test]
fn a_java_call_records_nothing_for_its_lambda() {
    let code = Code::java(JAVA);
    let mut ctx = code.context();
    let (lambda, function) = (literal(&ctx), ty(&ctx, "() -> String"));
    check_call_arguments_for_warning_mismatch(
        &mut ctx,
        &[function],
        false,
        &[lambda],
        &[InferTy::Resolved(function)],
    );
    assert!(ctx.lambda_targets.is_empty());
}

#[test]
fn a_rule_that_is_off_reports_nothing() {
    let mut code = Code::kotlin(KOTLIN);
    disable(&mut code, &KINDS);
    for (check, reports) in reports_by_check(&code) {
        assert_eq!(reports, [""; 0], "{check}");
    }
}

#[test]
fn a_rule_that_is_off_leaves_the_others_on() {
    let both = "@Nullable @Unmodifiable j.List<String>";
    let add = Member("j.Collection", "add", 1);
    let ext = Extension("ext");
    let [mismatch, null, mutability, argument] = KINDS;
    for (off, receiver, target, expected) in [
        (
            null,
            both,
            add,
            &["mutability `x` List<String>? / kotlin.collections.MutableList"][..],
        ),
        (mutability, both, add, &["null `x` List<String>?"]),
        (
            mismatch,
            both,
            add,
            &[
                "null `x` List<String>?",
                "mutability `x` List<String>? / kotlin.collections.MutableList",
            ],
        ),
        (
            null,
            "arg String",
            Member("Any", "toString", 0),
            &["argument `x` String? / String"],
        ),
        (argument, "arg String", Member("Any", "toString", 0), &[]),
        (
            argument,
            "@Nullable String",
            Member("Any", "toString", 0),
            &["null `x` String?"],
        ),
        (mismatch, "@Unmodifiable j.List<String>", ext, &[]),
        (
            mutability,
            "@Unmodifiable j.List<String>",
            ext,
            &["type `x` List<String>! / MutableList<String>"],
        ),
        // The extension refuses the null first, whatever is reported of it.
        (null, both, ext, &[]),
    ] {
        let mut code = Code::kotlin(KOTLIN);
        disable(&mut code, &[off]);
        let mut ctx = code.context();
        let receiver_ty = InferTy::Resolved(ty(&ctx, receiver));
        check(&mut ctx, &receiver_ty, target);
        assert_eq!(
            reported(&ctx),
            expected,
            "`{}` of `{receiver}` without {}",
            target.name(),
            off.code()
        );
    }
}

#[test]
fn each_origin_of_a_mismatch_has_a_rule_of_its_own() {
    let [by_annotation, _, _, by_argument] = KINDS;
    for (off, actual, is_reported) in [
        (by_annotation, "@Nullable String", false),
        (by_annotation, "arg String", true),
        (by_argument, "@Nullable String", true),
        (by_argument, "arg String", false),
    ] {
        let mut code = Code::kotlin(KOTLIN);
        disable(&mut code, &[off]);
        let mut ctx = code.context();
        let (value, expected) = (expr(&ctx, "x"), ty(&ctx, "String"));
        let actual_ty = ty(&ctx, actual);
        check_enhanced_type_mismatch(&mut ctx, value, actual_ty, expected);
        assert_eq!(
            !reported(&ctx).is_empty(),
            is_reported,
            "`{actual}` without {}",
            off.code()
        );
    }
}

#[test]
fn returned_values_are_checked_from_the_release_that_checks_them() {
    for (version, count) in [
        (KotlinCompilerVersion::new(2, 1, 21), 0),
        (KotlinCompilerVersion::new(2, 2, 0), 1),
        (KotlinCompilerVersion::new(2, 4, 20), 1),
    ] {
        let mut code = Code::kotlin(KOTLIN);
        let versions = TargetVersions {
            kotlin_compiler: Some(version),
            ..TargetVersions::default()
        };
        let versions = LanguageVersions::new(code.db.db(), BTreeMap::new(), versions);
        code.db.db_mut().set_language_versions(versions);
        for (check, reports) in reports_by_check(&code) {
            let expected = match check {
                "a returned value" => count,
                _ => 1,
            };
            assert_eq!(reports.len(), expected, "{check} in {version:?}");
        }
    }
}
