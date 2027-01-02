// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::ClasspathInput;
use vlie_test_mocks::TestDb;

#[test]
fn captured_wildcard_arguments_apply_to_overloaded_generic_calls() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let _library_cache = vlie_library_index::open_stub_cache();
    let source = include_str!(
        "../../../../../tests/diagnostics/java/11-call-application/NoApplicableOverload_captured_wildcard_arguments_negative.java"
    );
    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();

    let mut false_j11002 = Vec::new();
    for func in vlie_hir_queries::file_functions(db, file) {
        let result = vlie_inference_bodies::inference(db, func);
        for diag in &result.diagnostics {
            if diag.kind == DiagnosticKind::NoApplicableOverload {
                false_j11002.push(format!("{:?}", diag.args));
            }
        }
    }
    assert!(
        false_j11002.is_empty(),
        "expected no J11002 diagnostics on valid captured wildcard calls, got: {false_j11002:?}"
    );
}

#[test]
fn recursive_capture_bound_projects_into_implicit_java_lambda_parameter() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let _library_cache = vlie_library_index::open_stub_cache();
    let source = r#"
import java.util.function.Consumer;

interface Self<T extends Self<T>> {
    T next();
}

class RecursiveCaptureLambda {
    <A> void onSelf(Self<A> value, Consumer<A> consumer) {}

    void test(Self<?> s) {
        onSelf(s, a -> {
            Self<?> n = a.next();
            n.hashCode();
        });
    }
}
"#;
    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();

    let mut diags = Vec::new();
    for func in vlie_hir_queries::file_functions(db, file) {
        let result = vlie_inference_bodies::inference(db, func);
        for diag in &result.diagnostics {
            diags.push(format!("{:?}: {:?}", diag.kind, diag.args));
        }
    }
    assert!(
        diags.is_empty(),
        "expected no diagnostics on recursive capture bound in implicit lambda parameter, got: {diags:?}"
    );
}

#[test]
fn an_exact_capture_is_its_bound_for_the_parameters_declared_after_it() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let _library_cache = vlie_library_index::open_stub_cache();
    let source = "class Later<A, B extends A> {} class Earlier<B extends A, A> {} class Pair<X, Y> {}
        class C {
            <X, Y extends X> Pair<X, Y> later(Later<X, Y> l) { return null; }
            <Y extends X, X> Pair<Y, X> earlier(Earlier<Y, X> e) { return null; }
            void m(Later<? super Object, ? super Object> l, Earlier<? super Object, ? super Object> e) {
                later(l);
                earlier(e);
            }
        }";
    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let printer = vlie_inference_bodies::TypePrinter::new(db).with_kotlin_style(false);
    let types: Vec<String> = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .flat_map(|func| {
            let body = vlie_hir_queries::function_body(db, func);
            let result = vlie_inference_bodies::inference(db, func);
            body.body
                .exprs
                .iter()
                .filter(|(_, e)| {
                    matches!(e, vlie_hir_queries::Expr::Call { method_name, .. }
                        if method_name == "later" || method_name == "earlier")
                })
                .map(|(id, _)| printer.display_type(result.expr_types.get(id).expect("a type")))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        types,
        [
            "Pair<Object, Object>",
            "Pair<capture#1 of ? super Object, Object>"
        ]
    );
}
