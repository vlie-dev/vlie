// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/lint.rs`.

use crate::prelude::*;
    use crate::infer_compat::walk::lint::*;
    use vlie_salsa::TestDb;

    fn enable_kinds(db: &mut TestDb, kinds: &[DiagnosticKind]) {
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            Default::default(),
            Default::default(),
            kinds
                .iter()
                .map(|kind| (kind.code().to_string(), kind.default_severity()))
                .collect(),
            Default::default(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
    }

    fn add_java_lang_stubs(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String {}");
    }

    #[test]
    fn cast_with_unknown_type_argument_does_not_emit_redundant_cast() {
        let (mut db, sf) = TestDb::single_java(
            "
            interface List<E> {}
            class Use {
                void test(List<Unknown> listOfUnknown) {
                    List<Unknown> x = (List<Unknown>) listOfUnknown;
                }
            }
            ",
        );
        add_java_lang_stubs(&mut db);
        enable_kinds(&mut db, &[DiagnosticKind::RedundantCast]);
        db.seal_workspace();
        let diags: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::RedundantCast)
            .cloned()
            .collect();
        assert!(
            diags.is_empty(),
            "cast involving unresolved type argument must not emit RedundantCast or leak <error>: {diags:?}"
        );
    }

    #[test]
    fn raw_call_with_annotated_type_variable_parameter_emits_unchecked_call() {
        let (mut db, sf) = TestDb::single_java(
            "
            @interface Nullable {}
            class Box<E> {
                void add(@Nullable E e) {}
            }
            class Use {
                void test(Box raw) {
                    raw.add(null);
                }
            }
            ",
        );
        add_java_lang_stubs(&mut db);
        enable_kinds(&mut db, &[DiagnosticKind::UncheckedCallOnRawType]);
        db.seal_workspace();
        let diags: Vec<_> = crate::infer_compat::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UncheckedCallOnRawType)
            .cloned()
            .collect();
        assert_eq!(
            diags.len(),
            1,
            "raw call to void add(@Nullable E e) must emit J09013: {diags:?}"
        );
        let annotated = vlie_def::TypeRef::Annotated {
            annotations: Box::new([vlie_def::Annotation {
                qualifier: None,
                name: vlie_def::Name::new("Nullable"),
                arguments: Box::new([]),
                use_site: None,
            }]),
            outward: 0,
            inner: Box::new(vlie_def::TypeRef::named([], vlie_def::Name::new("E"))),
        };
        assert!(names_variable(&annotated, &[vlie_def::Name::new("E")]));
    }

    #[test]
    fn deeply_nested_ternary_chain_does_not_overflow_stack() {
        let depth = 300;
        let mut expr = String::from("raw");
        for _ in 0..depth {
            expr = format!("(b ? raw : {expr})");
        }
        let source = format!(
            "
            class Box<T> {{}}
            class Use {{
                void test(boolean b, Box raw) {{
                    Box<String> out = {expr};
                }}
            }}
            "
        );
        let (db, sf) = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let (mut db, sf) = TestDb::single_java(&source);
                add_java_lang_stubs(&mut db);
                enable_kinds(&mut db, &[DiagnosticKind::UncheckedAssignment]);
                db.seal_workspace();
                for func in vlie_hir::file_functions(db.db(), sf) {
                    let _ = vlie_hir::function_body(db.db(), func);
                }
                (db, sf)
            })
            .expect("spawn warm thread")
            .join()
            .expect("join warm thread");

        std::thread::Builder::new()
            .name("deep-ternary-lint".into())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || {
                let diags = crate::infer_compat::type_diagnostics(db.db(), sf);
                assert!(
                    diags
                        .iter()
                        .any(|d| d.kind == DiagnosticKind::UncheckedAssignment),
                    "expected UncheckedAssignment diagnostics from ternary chain: {diags:?}"
                );
            })
            .expect("spawn inference thread")
            .join()
            .expect("deep ternary chain should not overflow stack");
    }
