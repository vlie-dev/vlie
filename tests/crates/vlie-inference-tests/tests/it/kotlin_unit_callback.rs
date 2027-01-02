// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for Java callbacks targeting Kotlin `Unit`-returning
//! function types (`Function1<Bundle, Unit>`).

use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

fn infer_java_diagnostics(java_source: &str) -> Vec<DiagnosticKind> {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nobject Unit");
    db.add_java(
        "package kotlin.jvm.functions;\npublic interface Function1<P1, R> { R invoke(P1 p1); }",
    );
    db.add_java("package java.util.function;\npublic interface Consumer<T> { void accept(T t); }");
    db.add_kotlin(
        r#"
import java.util.function.Consumer

class Bundle

class Api {
    fun withProperties(configure: Bundle.() -> Unit): Api = this

    fun acceptVoid(consumer: Consumer<Bundle>): Api = this
}
"#,
    );
    let (java_file, _) = db.add_java(java_source);
    db.seal_workspace();
    let db = db.db();
    vlie_hir_queries::file_functions(db, java_file)
        .into_iter()
        .flat_map(|func| {
            vlie_inference_bodies::inference(db, func)
                .diagnostics
                .iter()
                .map(|diag| diag.kind)
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn java_lambda_returning_kotlin_unit_for_receiver_function_type() {
    let diagnostics = infer_java_diagnostics(
        r#"
public class Use {
    public Api check(Api api) {
        api.acceptVoid(bundle -> {
            return;
        });
        api.withProperties(bundle -> kotlin.Unit.INSTANCE);
        return api.withProperties(bundle -> {
            return kotlin.Unit.INSTANCE;
        });
    }
}
"#,
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics for Java callbacks returning kotlin.Unit.INSTANCE, got {diagnostics:?}"
    );
}

#[test]
fn java_empty_lambda_for_kotlin_unit_receiver_function_type_reports_missing_return() {
    let diagnostics = infer_java_diagnostics(
        r#"
public class Use {
    public void check(Api api) {
        api.withProperties(bundle -> {});
        api.acceptVoid(bundle -> {
            return kotlin.Unit.INSTANCE;
        });
    }
}
"#,
    );
    assert_eq!(
        diagnostics,
        vec![
            DiagnosticKind::LambdaMissingReturnValue,
            DiagnosticKind::LambdaReturnsValueForVoid,
        ],
        "expected LambdaMissingReturnValue for Function1<Bundle, Unit> and LambdaReturnsValueForVoid for Consumer<Bundle>"
    );
}
