// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;

use super::*;

fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
    use vlie_syntax::parser::AstNode;
    let parse = vlie_ast_kotlin::parse_kotlin(source, vlie_syntax::parser::ParseMode::Full);
    let file = parse.tree();
    let root = file.syntax().clone();
    let parent_map = vlie_syntax::analysis::ParentMap::build(&root);
    vlie_syntax::analysis::run_checks(
        &root,
        &parent_map,
        vlie_core::FileId::new(0),
        Language::Kotlin,
        &[Box::new(check)],
        vlie_core::TargetVersions::default(),
    )
}

#[test]
fn val_with_setter_detected() {
    let diags = check_kotlin("class C { val x: Int = 1\n  set(v) {} }", ValWithSetter);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KValWithSetter);
}

#[test]
fn var_with_setter_ok() {
    let diags = check_kotlin("class C { var x: Int = 1\n  set(v) {} }", ValWithSetter);
    assert!(diags.is_empty());
}

#[test]
fn const_without_initializer_detected() {
    let diags = check_kotlin("const val x: Int", ConstWithoutInitializer);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KConstWithoutInitializer);
}

#[test]
fn const_with_initializer_ok() {
    let diags = check_kotlin("const val x = 1", ConstWithoutInitializer);
    assert!(diags.is_empty());
}

#[test]
fn const_in_function_wrong_scope() {
    let diags = check_kotlin("fun f() { const val x = 1 }", ConstInWrongScope);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KConstInWrongScope);
}

#[test]
fn const_at_top_level_ok() {
    let diags = check_kotlin("const val x = 1", ConstInWrongScope);
    assert!(diags.is_empty());
}

#[test]
fn const_val_in_plain_object_ok() {
    // Regression: K02014 false positive — const val is valid in any object declaration
    let diags = check_kotlin(
        "object A { const val a: String = \"$\" }",
        PropertyDeclCheck,
    );
    let wrong_scope: Vec<_> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KConstInWrongScope)
        .collect();
    assert!(wrong_scope.is_empty());
}

#[test]
fn lateinit_on_val_detected() {
    let diags = check_kotlin("class C { lateinit val x: String }", LateinitOnVal);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KLateinitOnVal);
}

#[test]
fn lateinit_on_var_ok() {
    let diags = check_kotlin("class C { lateinit var x: String }", LateinitOnVal);
    assert!(diags.is_empty());
}

#[test]
fn lateinit_with_initializer_detected() {
    let diags = check_kotlin(
        "class C { lateinit var x: String = \"hi\" }",
        LateinitWithInitializer,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KLateinitWithInitializer);
}

#[test]
fn lateinit_without_initializer_ok() {
    let diags = check_kotlin(
        "class C { lateinit var x: String }",
        LateinitWithInitializer,
    );
    assert!(diags.is_empty());
}

#[test]
fn getter_with_params_detected() {
    let diags = check_kotlin(
        "class C { val x: Int\n  get(p: Int) = 1 }",
        GetterWithExplicitParameters,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KGetterWithExplicitParameters);
}

#[test]
fn getter_without_params_ok() {
    let diags = check_kotlin(
        "class C { val x: Int\n  get() = 1 }",
        GetterWithExplicitParameters,
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_property_in_non_abstract_detected() {
    let diags = check_kotlin(
        "class C { abstract val x: Int }",
        AbstractPropertyInNonAbstractClass,
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(
        diags[0].kind,
        DiagnosticKind::KAbstractPropertyInNonAbstractClass
    );
}

#[test]
fn abstract_property_in_abstract_class_ok() {
    let diags = check_kotlin(
        "abstract class C { abstract val x: Int }",
        AbstractPropertyInNonAbstractClass,
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_property_in_interface_ok() {
    let diags = check_kotlin(
        "interface I { abstract val x: Int }",
        AbstractPropertyInNonAbstractClass,
    );
    assert!(diags.is_empty());
}

#[test]
fn abstract_property_in_enum_class_ok() {
    // Regression: K02019 false positive — enum classes allow abstract properties
    let diags = check_kotlin(
        "enum class A { X { override val test: String get() = \"OK\" }; abstract val test: String }",
        PropertyDeclCheck,
    );
    let abs_in_non_abs: Vec<_> = diags
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KAbstractPropertyInNonAbstractClass)
        .collect();
    assert!(abs_in_non_abs.is_empty());
}

fn kinds(source: &str) -> Vec<DiagnosticKind> {
    check_kotlin(source, PropertyDeclCheck)
        .into_iter()
        .map(|d| d.kind)
        .collect()
}

#[test]
fn variable_no_type_no_initializer_detected() {
    assert!(kinds("fun f() { val x }").contains(&DiagnosticKind::KVariableWithNoTypeNoInitializer));
}

#[test]
fn variable_with_type_ok() {
    assert!(
        !kinds("fun f() { val x: Int }")
            .contains(&DiagnosticKind::KVariableWithNoTypeNoInitializer)
    );
}

#[test]
fn variable_with_initializer_ok() {
    assert!(
        !kinds("fun f() { val x = 1 }").contains(&DiagnosticKind::KVariableWithNoTypeNoInitializer)
    );
}

#[test]
fn variable_with_getter_ok() {
    assert!(!kinds("val x get() = 1").contains(&DiagnosticKind::KVariableWithNoTypeNoInitializer));
}

#[test]
fn interface_property_initializer_detected() {
    assert!(
        kinds("interface I { val x: Int = 1 }")
            .contains(&DiagnosticKind::KPropertyInitializerError)
    );
}

#[test]
fn class_property_initializer_ok() {
    assert!(
        !kinds("class C { val x: Int = 1 }").contains(&DiagnosticKind::KPropertyInitializerError)
    );
}

#[test]
fn interface_property_without_initializer_ok() {
    assert!(
        !kinds("interface I { val x: Int }").contains(&DiagnosticKind::KPropertyInitializerError)
    );
}
