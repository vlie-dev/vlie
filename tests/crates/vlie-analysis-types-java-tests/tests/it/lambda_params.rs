// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::lambda_params::MixedLambdaAttributionCheck;
use vlie_diagnostics::{DiagnosticKind::*, JavacStage};

use crate::{expect, run, selected_text};

#[test]
fn consistent_lambda_parameter_styles_do_not_get_recovery_diagnostics() {
    for params in ["x,y", "int x,int y", "var x,var y", "", "x"] {
        let source = format!("class C {{ Object f = ({params}) -> 1; }}");
        expect(MixedLambdaAttributionCheck, &source, &[]);
    }
}

#[test]
fn mixed_untyped_parameter_names_are_resolved_as_types() {
    let source = "class C { Object f = (int x, y) -> 0; }";
    let found = run(MixedLambdaAttributionCheck, source);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, UnresolvedTypeRef);
    assert_eq!(found[0].args[0], "y");
    assert_eq!(selected_text(source, &found[0]), "y");
    expect(
        MixedLambdaAttributionCheck,
        "class T {} class C { Object f = (int x, T) -> 0; }",
        &[],
    );
    expect(
        MixedLambdaAttributionCheck,
        "class C { Object f = (var x, y) -> 0; }",
        &[UnresolvedTypeRef],
    );
}

#[test]
fn var_after_explicit_type_reports_attribution_error() {
    let source = "class C { Object f = (int x, var y) -> 0; }";
    let found = run(MixedLambdaAttributionCheck, source);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, JVarWithoutInitializer);
    assert_eq!(
        found[0].context.as_ref().unwrap().javac_stage,
        Some(JavacStage::Attribution)
    );
    assert_eq!(selected_text(source, &found[0]), "y");
    expect(
        MixedLambdaAttributionCheck,
        "class C { Object f = (var x, int y) -> 0; }",
        &[],
    );
}

#[test]
fn each_missing_type_name_is_reported_in_mixed_lambda_parameter_order() {
    let source = "class C { Object f = (a, int b, c, var d) -> 0; }";
    let found = run(MixedLambdaAttributionCheck, source);
    crate::assert_kinds(
        &found,
        &[UnresolvedTypeRef, UnresolvedTypeRef, JVarWithoutInitializer],
        source,
    );
    assert_eq!(selected_text(source, &found[0]), "a");
    assert_eq!(selected_text(source, &found[1]), "c");
    assert_eq!(selected_text(source, &found[2]), "d");
}

#[test]
fn mixed_parameter_name_resolves_in_the_enclosing_class_scope() {
    let source = "class C { class Known {} Object first = (Known, int x) -> 0; Object second = (Unknown, int x) -> 0; }";
    let found = run(MixedLambdaAttributionCheck, source);
    crate::assert_kinds(&found, &[UnresolvedTypeRef], source);
    assert_eq!(found[0].args[0], "Unknown");
}

#[test]
fn mixed_lambda_recovery_resolves_type_variables_and_local_class_names() {
    let source = "class C<T> { void f() { class Local {} Object a = (T, int x) -> 0; Object b = (int x, Local) -> 0; Object c = (Missing, int x) -> 0; } }";
    let found = run(MixedLambdaAttributionCheck, source);
    crate::assert_kinds(&found, &[UnresolvedTypeRef], source);
    assert_eq!(found[0].args[0], "Missing");
    assert_eq!(selected_text(source, &found[0]), "Missing");
}

#[test]
fn mixed_lambda_parameter_type_resolution_revalidates_after_import_edit() {
    let mut db = crate::database();
    db.add_java("package p; public class Value {}");
    let source = "import p.Value; class C { Object f = (int x, Value) -> 0; }";
    let (file, _) = db.add_java(source);
    assert!(crate::check_file(&mut db, file, MixedLambdaAttributionCheck, &[]).is_empty());
    let corrected = "class C { Object f = (int x, Value) -> 0; }";
    db.set_file_text(file, corrected);
    let found = crate::check_file(&mut db, file, MixedLambdaAttributionCheck, &[]);
    crate::assert_kinds(&found, &[UnresolvedTypeRef], corrected);
    assert_eq!(selected_text(corrected, &found[0]), "Value");
    db.set_file_text(file, source);
    assert!(crate::check_file(&mut db, file, MixedLambdaAttributionCheck, &[]).is_empty());
}

#[test]
fn mixed_lambda_recovery_revalidates_after_a_binary_type_is_removed() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};
    let mut db = crate::database();
    let source = "import p.*; class C { Object f = (int[] x, Value) -> 0; }";
    let (file, _) = db.add_java(source);
    for (name, expected) in [
        ("Value", &[][..]),
        ("Other", &[UnresolvedTypeRef][..]),
        ("Value", &[][..]),
    ] {
        let internal_name = format!("p/{name}");
        let entry = format!("{internal_name}.class");
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: &internal_name,
            ..Default::default()
        });
        install_class_archive(&mut db, "mixed-lambda-edit", &[(&entry, &bytes)]);
        let found = crate::check_file(&mut db, file, MixedLambdaAttributionCheck, &[]);
        crate::assert_kinds(&found, expected, source);
        assert!(found.iter().all(|d| selected_text(source, d) == "Value"));
    }
}

#[test]
fn pre_java_10_treats_var_lambda_parameters_as_explicit_type_var() {
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;

    let mut db = crate::database();
    let source = "class var {} class C { Object a = (int x, var y) -> 0; Object b = (var x, int y) -> 0; Object c = (missing, var y) -> 0; }";
    let (file, _) = db.add_java(source);

    for (release, expected) in [
        (8, &[UnresolvedTypeRef][..]),
        (9, &[UnresolvedTypeRef][..]),
        (
            10,
            &[
                JVarWithoutInitializer,
                UnresolvedTypeRef,
                JVarWithoutInitializer,
            ][..],
        ),
        (
            11,
            &[
                JVarWithoutInitializer,
                UnresolvedTypeRef,
                JVarWithoutInitializer,
            ][..],
        ),
    ] {
        let versions = LanguageVersions::new(
            db.db(),
            Default::default(),
            TargetVersions {
                java: JavaVersion(release),
                java_compiler: JavaVersion(25),
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let found = crate::check_file(&mut db, file, MixedLambdaAttributionCheck, &[]);
        crate::assert_kinds(&found, expected, source);
    }
}

#[test]
fn var_first_mixed_list_does_not_report_later_var_parameters() {
    let source = "class C { Object f = (var first, int second, var third, Missing) -> 0; }";
    let found = run(MixedLambdaAttributionCheck, source);
    crate::assert_kinds(&found, &[UnresolvedTypeRef], source);
    assert_eq!(selected_text(source, &found[0]), "Missing");
}

#[test]
fn unparenthesized_single_parameter_and_malformed_unnamed_parameters_recover() {
    expect(
        MixedLambdaAttributionCheck,
        "class C { Object f = item -> item; }",
        &[],
    );
    let malformed = "class C { Object f = (int, Missing) -> 0; }";
    let found = run(MixedLambdaAttributionCheck, malformed);
    crate::assert_kinds(&found, &[UnresolvedTypeRef], malformed);
    assert_eq!(selected_text(malformed, &found[0]), "Missing");
}

#[test]
fn array_explicit_parameters_and_check_metadata_preserve_attribution_contract() {
    use vlie_analysis_semantic_context::semantic::SemanticCheck;

    assert_eq!(
        MixedLambdaAttributionCheck.name(),
        "MixedLambdaAttributionCheck"
    );
    assert_eq!(
        MixedLambdaAttributionCheck.codes(),
        &[UnresolvedTypeRef, JVarWithoutInitializer]
    );
    let source = "class C { Object f = (int[] xs, var ys, Unknown) -> 0; }";
    let found = run(MixedLambdaAttributionCheck, source);
    crate::assert_kinds(&found, &[JVarWithoutInitializer, UnresolvedTypeRef], source);
    assert_eq!(selected_text(source, &found[0]), "ys");
    assert_eq!(selected_text(source, &found[1]), "Unknown");
}
