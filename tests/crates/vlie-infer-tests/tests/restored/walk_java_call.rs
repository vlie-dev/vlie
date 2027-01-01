// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/java_call.rs`.

    use vlie_diagnostics::DiagnosticKind;
use vlie_runtime::depth;
    use vlie_salsa::TestDb;
    use vlie_types::TypeKind;

    fn add_java_lang_stubs(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public interface CharSequence {}");
        db.add_java("package java.lang; public final class String implements CharSequence {}");
        db.add_java("package java.lang; public abstract class Number {}");
        db.add_java("package java.lang; public final class Integer extends Number {}");
    }

    #[test]
    fn self_cyclic_unary_operator_callback_is_attributed() {
        let (mut db, sf) = TestDb::single_java(
            "interface UnaryOperator<T> {
                 T apply(T t);
             }
             class Use {
                 static <T> T apply(UnaryOperator<T> op) { return null; }
                 void f() {
                     var r = apply(x -> \"hi\");
                 }
             }",
        );
        add_java_lang_stubs(&mut db);
        db.seal_workspace();

        let tree = vlie_def::queries::item_tree(db.db(), sf);
        let func = vlie_hir::file_functions(db.db(), sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db.db(), tree)
                    .is_some_and(|i| i.name.as_str() == "f")
            })
            .expect("Use.f");
        let body = vlie_hir::function_body(db.db(), func);
        let inference = crate::infer_compat::inference_cyclic(db.db(), func);
        assert!(
            inference.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            inference.diagnostics
        );
        let object_id = vlie_def::workspace_type_index(db.db()).lookup("java.lang", "Object")[0];
        for name in ["r", "x"] {
            let binding = body
                .body
                .bindings
                .iter()
                .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
                .expect("binding");
            let ty = inference.binding_types.get(binding).expect("binding type");
            assert!(
                matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == object_id),
                "expected {name} to have type Object, got {ty:?}"
            );
        }
    }

    #[test]
    fn generic_varargs_mismatch_reports_non_empty_want() {
        let (mut db, sf) = TestDb::single_java(
            "interface Fn<A, B> {
                 B apply(A a);
             }
             class Use {
                 static <T> void run(T first, Fn<T, String>... fns) {}
                 void f() {
                     run(\"hi\", x -> x, x -> 1);
                 }
             }",
        );
        add_java_lang_stubs(&mut db);
        db.seal_workspace();

        let tree = vlie_def::queries::item_tree(db.db(), sf);
        let func = vlie_hir::file_functions(db.db(), sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db.db(), tree)
                    .is_some_and(|i| i.name.as_str() == "f")
            })
            .expect("Use.f");
        let inference = crate::infer_compat::inference_cyclic(db.db(), func);
        let mismatch = inference
            .diagnostics
            .iter()
            .find(|d| d.kind == DiagnosticKind::ArgumentTypeMismatch)
            .expect("expected J11003 ArgumentTypeMismatch for mismatched varargs callback");
        let want = mismatch.args.get(2).map(|s| s.as_str()).unwrap_or("");
        assert!(
            !want.is_empty(),
            "expected non-empty formal type in J11003, got {:?}",
            mismatch.args
        );
        assert!(
            !mismatch.message().contains("<error>"),
            "diagnostic leaked <error>: {}",
            mismatch.message()
        );
    }

    #[test]
    fn deeply_nested_lambdas_do_not_overflow_stack_in_finish_lambda() {
        let nesting = 200;
        let chain = format!("{}null", "() -> ".repeat(nesting));
        let source = format!(
            "interface F {{
                 F get();
             }}
             class Use {{
                 static <T> T id(T x) {{ return x; }}
                 void f() {{
                     F r = id({chain});
                 }}
             }}"
        );
        let (db, sf) = std::thread::Builder::new()
            .stack_size(depth::stack_size())
            .spawn(move || {
                let (mut db, sf) = TestDb::single_java(&source);
                add_java_lang_stubs(&mut db);
                db.seal_workspace();
                let func = vlie_hir::file_functions(db.db(), sf)
                    .last()
                    .copied()
                    .expect("Use.f");
                let _ = vlie_hir::function_body(db.db(), func);
                (db, sf)
            })
            .expect("spawn warm thread")
            .join()
            .expect("join warm thread");

        std::thread::Builder::new()
            .name("deep-nested-lambdas-inference".into())
            .spawn(move || {
                let func = vlie_hir::file_functions(db.db(), sf)
                    .last()
                    .copied()
                    .expect("Use.f");
                let inference = crate::infer_compat::inference_cyclic(db.db(), func);
                assert!(
                    inference.diagnostics.is_empty(),
                    "unexpected diagnostics: {:?}",
                    inference.diagnostics
                );
            })
            .expect("spawn inference thread")
            .join()
            .expect("join inference thread");
    }
