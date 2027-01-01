// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/overload.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn add_java_lang_stubs(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public interface CharSequence {}");
        db.add_java("package java.lang; public final class String implements CharSequence {}");
        db.add_java("package java.lang; public abstract class Number {}");
        db.add_java("package java.lang; public final class Integer extends Number {}");
    }

    #[test]
    fn failed_overloaded_call_with_lambda_or_erroneous_arg_never_prints_error() {
        let (mut db, sf) = TestDb::single_java(
            "interface Fn<A, B> {
                 B apply(A a);
             }
             interface List<E> {}
             class Use {
                 static void m(int a, Fn<String, String> f) {}
                 static void m(long a, Fn<Integer, Integer> f) {}
                 static void g(int a) {}
                 static void g(long a) {}
                 void f(List<Missing> xs, boolean cond) {
                     m(\"bad\", x -> x);
                     g(xs);
                     m(1, cond ? missingVar : (x -> x));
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
        let no_overload = inference
            .diagnostics
            .iter()
            .find(|d| d.kind == DiagnosticKind::NoApplicableOverload)
            .expect("expected J11002 NoApplicableOverload for m(\"bad\", x -> x)");
        assert!(
            no_overload.message().contains("lambda"),
            "expected 'lambda' in J11002 message, got: {}",
            no_overload.message()
        );
        for d in &inference.diagnostics {
            assert!(
                !d.message().contains("<error>"),
                "diagnostic leaked <error>: {:?}",
                d.message()
            );
        }
    }

    #[test]
    fn exact_method_ref_unrelated_functional_interfaces_differing_params_is_ambiguous() {
        let (mut db, sf) = TestDb::single_java(
            "interface StrToInt {
                 Integer apply(String s);
             }
             interface CsToNum {
                 Number apply(CharSequence c);
             }
             interface Fn1<A, B> {
                 B apply(A a);
             }
             interface Fn2<A, B> {
                 B apply(A a);
             }
             class Use {
                 static Integer parse(CharSequence c) { return null; }
                 static void pick(StrToInt f) {}
                 static void pick(CsToNum f) {}
                 static <R> void pickGeneric(Fn1<String, Integer> f) {}
                 static <R> void pickGeneric(Fn2<CharSequence, R> f) {}
                 void f() {
                     pick(Use::parse);
                     pickGeneric(Use::parse);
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
        let ambiguous_count = inference
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::AmbiguousMethodInvocation)
            .count();
        assert_eq!(
            ambiguous_count, 2,
            "expected J11006 AmbiguousMethodInvocation for both calls, got: {:?}",
            inference.diagnostics
        );
    }

    #[test]
    fn erroneous_type_arg_does_not_trigger_cascading_ambiguity() {
        let (mut db, sf) = TestDb::single_java(
            "interface List<E> {}
             class Use {
                 static void accept(List<String> xs) {}
                 static void accept(List<Integer> xs) {}
                 void f(List<Missing> xs) {
                     accept(xs);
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
        assert!(
            !inference
                .diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::AmbiguousMethodInvocation),
            "List<Missing> should not trigger cascading J11006: {:?}",
            inference.diagnostics
        );
    }
