// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for `super` typing inside nested classes extending sibling,
//! shadowed, generic, or private nested superclasses.

use std::sync::Arc;

use vlie_hir_queries::Expr;
use vlie_salsa::{ClasspathInput, WellKnownType};
use vlie_test_mocks::TestDb;
use vlie_type_model::{PrimitiveType, TypeKind};

#[test]
fn super_in_nested_class_resolves_generic_shadowed_and_private_superclasses() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let _library_cache = vlie_library_index::open_stub_cache();

    let source = r#"
class Base {
    int topOnly() { return 1; }
}

class Outer {
    static class Box<T> {
        T value() { return null; }
    }

    static class StringBox extends Box<String> {
        String get() { return super.value(); }
    }

    static class Base {
        String nestedOnly() { return ""; }
    }

    static class ShadowedSub extends Base {
        String get() { return super.nestedOnly(); }
    }

    private static class PrivateBase {
        int secret() { return 42; }
    }

    static class PrivateSub extends PrivateBase {
        int get() { return super.secret(); }
    }
}
"#;

    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();

    let mut checked = 0usize;
    for func in vlie_hir_queries::file_functions(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            result.diagnostics.is_empty(),
            "unexpected inference diagnostics: {:?}",
            result.diagnostics
        );
        for (id, expr) in body.body.exprs.iter() {
            let Expr::Call { method_name, .. } = expr else {
                continue;
            };
            let ty = result
                .expr_types
                .get(id)
                .expect("super call must have an inferred type");
            match method_name.as_str() {
                "value" | "nestedOnly" => {
                    assert!(
                        ty.is_bare(db, WellKnownType::JavaLangString),
                        "super.{method_name}() expected java.lang.String, got: {ty:?}"
                    );
                    checked += 1;
                }
                "secret" => {
                    assert!(
                        matches!(ty.kind(db), TypeKind::Primitive(PrimitiveType::Int)),
                        "super.secret() expected int, got: {ty:?}"
                    );
                    checked += 1;
                }
                _ => {}
            }
        }
    }
    assert_eq!(checked, 3, "expected to verify all three super calls");
}
