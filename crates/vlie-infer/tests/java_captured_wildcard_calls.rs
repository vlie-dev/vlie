// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_common::DiagnosticKind;
use vlie_salsa::{ClasspathInput, TestDb};

#[test]
fn captured_wildcard_arguments_apply_to_overloaded_generic_calls() {
    let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    vlie_stubs::open_stub_cache();
    let source = include_str!(
        "../../../tests/diagnostics/java/11-call-application/NoApplicableOverload_captured_wildcard_arguments_negative.java"
    );
    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();

    let mut false_j11002 = Vec::new();
    for func in vlie_hir::file_functions(db, file) {
        let result = vlie_infer::inference(db, func);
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
    let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    vlie_stubs::open_stub_cache();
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
    for func in vlie_hir::file_functions(db, file) {
        let result = vlie_infer::inference(db, func);
        for diag in &result.diagnostics {
            diags.push(format!("{:?}: {:?}", diag.kind, diag.args));
        }
    }
    assert!(
        diags.is_empty(),
        "expected no diagnostics on recursive capture bound in implicit lambda parameter, got: {diags:?}"
    );
}
