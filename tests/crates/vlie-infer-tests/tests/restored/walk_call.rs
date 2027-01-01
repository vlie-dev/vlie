// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/call.rs`.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir::FunctionLoc;
    use vlie_salsa::TestDb;

    fn body_diagnostics(
        db: &dyn vlie_salsa::Db,
        sf: vlie_salsa::SourceFile,
        top_level: u32,
        member_index: u32,
    ) -> Vec<vlie_diagnostics::Diagnostic> {
        let func = FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_def::ItemLoc::top_level(top_level),
            member_index,
        );
        crate::infer_compat::inference_cyclic(db, func).diagnostics.to_vec()
    }

    #[test]
    fn kotlin_fun_interface_sam_constructor_wrong_arity_emits_diagnostic() {
        let (mut db, sf) = TestDb::single_kotlin(
            "fun interface Action { fun run() }\n\
             fun zero() { Action() }\n\
             fun two() { Action({}, {}) }",
        );
        db.seal_workspace();
        let zero_diags = body_diagnostics(db.db(), sf, 1, 0);
        assert!(
            zero_diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KInvalidArgumentCount),
            "0-arg fun interface SAM constructor must emit K11002, got {zero_diags:?}"
        );
        let two_diags = body_diagnostics(db.db(), sf, 2, 0);
        assert!(
            two_diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KInvalidArgumentCount),
            "2-arg fun interface SAM constructor must emit K11002, got {two_diags:?}"
        );
    }

    #[test]
    fn nested_diamonds_on_sibling_nested_classes_do_not_collide_ctor_owner() {
        let (mut db, sf) = TestDb::single_java(
            "class Outer {\n\
                 static class A<T> { A(T t) {} }\n\
                 static class B<U> { B(U u) {} }\n\
             }\n\
             class Use {\n\
                 Outer.A<Outer.B<String>> f(String s) {\n\
                     return new Outer.A<>(new Outer.B<>(s));\n\
                 }\n\
             }",
        );
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String extends Object {}");
        db.seal_workspace();
        let diags = body_diagnostics(db.db(), sf, 1, 0);
        assert!(
            diags.is_empty(),
            "nested sibling diamonds must not collide on synthetic ctor_owner, got {diags:?}"
        );
    }

    #[test]
    fn explicit_this_receiver_inline_self_recursion_reports_recursion_in_inline() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class C {\n\
                 inline fun f() { this.f() }\n\
             }",
        );
        db.seal_workspace();
        let diags = body_diagnostics(db.db(), sf, 0, 0);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::KRecursionInInline),
            "explicit `this.f()` in inline fun must report recursion in inline, got {diags:?}"
        );
    }

    #[test]
    fn kotlin_explicit_type_arg_finalizes_nested_generic_branch_arg() {
        let (mut db, sf) = TestDb::single_kotlin(
            "interface MyList<out T>\n\
             class Item\n\
             class Ops {\n\
                 fun <E> emptyList(): MyList<E> = emptyList()\n\
             }\n\
             fun <T> take(x: T) {}\n\
             fun f(c: Boolean, ops: Ops) {\n\
                 take<MyList<Item>>(if (c) ops.emptyList() else ops.emptyList())\n\
             }",
        );
        db.seal_workspace();
        let diags = body_diagnostics(db.db(), sf, 4, 0);
        assert!(
            diags.is_empty(),
            "explicit type arg must finalize nested generic branch args without K10003, got {diags:?}"
        );
    }
