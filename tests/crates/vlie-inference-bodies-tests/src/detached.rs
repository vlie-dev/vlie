// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{
    DetachedBody, FunctionLoc, file_functions, lower_detached_java_expression,
    lower_detached_kotlin_function,
};
use vlie_inference_bodies::{detached_java_argument, detached_kotlin_inference};
use vlie_parse_queries::{ParseMode, parse_text};
use vlie_salsa::{Db, Language, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::TestDb;
use vlie_type_model::{PrimitiveType, Type};

fn java_expression<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expression: &str,
) -> DetachedBody<'db> {
    let source = format!("class Probe {{ void f() {{ consume({expression}); }} }}");
    let parsed = parse_text("Probe.java", &source, Language::Java, ParseMode::Full);
    assert!(parsed.errors.is_empty());
    let list = parsed
        .cst()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::ARG_LIST)
        .unwrap();
    let node = list.first_child().unwrap();
    lower_detached_java_expression(db, func, &node)
}

#[test]
fn invocation_conversion_does_not_narrow_an_integer_constant() {
    let (mut fixture, file) = TestDb::single_java("class A { void m() {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = file_functions(db, file)[0];
    let parameter = Type::new_primitive(db, PrimitiveType::Short);
    for (expression, lossy) in [("1", true), ("(short) 1", false), ("(byte) 1", false)] {
        let lowered = java_expression(db, func, expression);
        let argument = detached_java_argument(db, func, &lowered, parameter).unwrap();
        let matching = argument
            .types
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::LossyConversion)
            .count();
        assert_eq!(
            matching,
            usize::from(lossy),
            "{expression}: {:?}",
            argument.types.diagnostics
        );
        assert_eq!(argument.thrown, Some(vec![]));
    }
}

#[test]
fn detached_java_argument_accepts_simple_expression_and_rejects_anonymous_class() {
    let (mut fixture, file) = TestDb::single_java("class A { void m() {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = file_functions(db, file)[0];
    let parameter = Type::new_primitive(db, PrimitiveType::Int);
    let simple = java_expression(db, func, "5");
    let argument = detached_java_argument(db, func, &simple, parameter).unwrap();
    assert!(argument.types.diagnostics.is_empty());
    let expr = simple.body.body.body_expr.unwrap();
    assert_eq!(argument.types.expr_types.get(expr), Some(parameter));
    let anonymous = java_expression(db, func, "new A() {} ");
    assert!(detached_java_argument(db, func, &anonymous, parameter).is_none());
}

fn kotlin_function<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    source: &str,
) -> DetachedBody<'db> {
    let parsed = parse_text("probe.kt", source, Language::Kotlin, ParseMode::Full);
    assert!(parsed.errors.is_empty());
    let node = parsed
        .cst()
        .children()
        .find(|node| node.kind() == SyntaxKind::KT_FUN_DECL)
        .unwrap();
    lower_detached_kotlin_function(db, func, &node)
}

#[test]
fn detached_kotlin_body_distinguishes_val_var_and_local_classes() {
    let (mut fixture, file) = TestDb::single_kotlin("fun m() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = file_functions(db, file)[0];
    let immutable = kotlin_function(db, func, "fun probe() { val x = 1 }");
    let result = detached_kotlin_inference(db, func, &immutable).unwrap();
    assert!(result.diagnostics.is_empty());
    assert!(
        result
            .expr_types
            .iter()
            .any(|(_, ty)| ty.is_bare(db, WellKnownType::KotlinInt))
    );
    for unsupported in [
        "fun probe() { var x = 1 }",
        "fun probe() { class Local }",
        "fun probe() { val x = object {} }",
    ] {
        let detached = kotlin_function(db, func, unsupported);
        assert!(
            detached_kotlin_inference(db, func, &detached).is_none(),
            "{unsupported}"
        );
    }
}
