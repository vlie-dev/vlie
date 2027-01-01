// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/func.rs`.

    use crate::infer_compat::walk::func::bytecode_member_result;
    use vlie_hir::FunctionLoc;
    use vlie_salsa::TestDb;
    use vlie_types::{Type, TypeKind};

    #[test]
    fn a_bytecode_member_with_no_return_type_has_an_unknown_result() {
        let (db, _) = TestDb::single_java("class A {}");
        let ty = bytecode_member_result(db.db(), None, |_| Type::new_unit(db.db()));
        assert!(matches!(ty.kind(db.db()), TypeKind::Error), "{ty:?}");
    }

    #[test]
    fn a_bytecode_member_with_a_return_type_has_it_resolved() {
        let (db, _) = TestDb::single_java("class A {}");
        let ret = vlie_def::TypeRef::named([], vlie_def::Name::new("Object"));
        let ty = bytecode_member_result(db.db(), Some(ret), |_| Type::new_unit(db.db()));
        assert_eq!(ty, Type::new_unit(db.db()));
    }

    #[test]
    fn bound_varargs_method_ref_does_not_misclassify_as_unbound() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        let (sf, _) = db.add_java(
            "interface BiFunction<T, U, R> { R apply(T t, U u); }
             class A {
                 String f(String... xs) { return null; }
                 void m(A a) {
                     BiFunction<String, String, String> g = a::f;
                 }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_def::ItemLoc::top_level(1),
            1,
        );
        let bwsm = vlie_hir::function_body(db.db(), func);
        let mref = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, vlie_hir::Expr::MethodRef { .. }).then_some(id))
            .expect("method reference expression");
        let inferred = crate::infer_compat::body_inference_with_facts(db.db(), func);
        assert!(
            inferred.result.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            inferred.result.diagnostics
        );
        let sig = inferred
            .facts
            .intrinsic_signatures
            .get(mref)
            .copied()
            .expect("intrinsic signature for bound varargs method reference");
        let TypeKind::Function { params, .. } = sig.kind(db.db()) else {
            panic!("expected Function signature, got {:?}", sig.kind(db.db()));
        };
        assert_eq!(
            params.len(),
            2,
            "bound varargs a::f targeting BiFunction<String, String, String> must take 2 params, got {:?}",
            params
        );
    }

    #[test]
    fn nested_java_lambdas_report_inner_invocation_deterministically() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        let (sf, _) = db.add_java(
            "interface Fn<T, R> { R apply(T t); }
             class A {}
             class Test {
                 static <T> void outer(Fn<A, T> f) {}
                 static <U> A inner(U seed, Fn<U, A> f) { return null; }
                 void m(boolean flag) {
                     outer(a -> inner(a, x -> { if (flag) return a; }));
                 }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_def::ItemLoc::top_level(2),
            2,
        );
        let bwsm = vlie_hir::function_body(db.db(), func);
        let sites = vlie_hir::body_sites(db.db(), func);
        let inner_call = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                vlie_hir::Expr::Call { method_name, .. } if method_name == "inner" => Some(id),
                _ => None,
            })
            .expect("inner call");
        let outer_call = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                vlie_hir::Expr::Call { method_name, .. } if method_name == "outer" => Some(id),
                _ => None,
            })
            .expect("outer call");
        let expected_at = *sites
            .java()
            .invocation_position_in_body(&inner_call)
            .expect("inner invocation position");
        let outer_at = *sites
            .java()
            .invocation_position_in_body(&outer_call)
            .expect("outer invocation position");
        assert_ne!(expected_at, outer_at);
        let result = crate::infer_compat::inference_cyclic(db.db(), func);
        let diag = result
            .diagnostics
            .iter()
            .find(|d| d.kind == vlie_diagnostics::DiagnosticKind::LambdaMissingReturnValue)
            .unwrap_or_else(|| {
                panic!(
                    "expected LambdaMissingReturnValue, got {:?}",
                    result.diagnostics
                )
            });
        assert_eq!(diag.reported_at(), expected_at);
    }

    #[test]
    fn method_ref_with_error_type_arg_does_not_leak_error_in_mismatch() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.util; public class List<E> { public int size() { return 0; } }");
        let (sf, _) = db.add_java(
            "interface Runnable { void run(); }
             class Test {
                 void m() {
                     Runnable r = java.util.List<Unknown>::size;
                 }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_def::ItemLoc::top_level(1),
            0,
        );
        let result = crate::infer_compat::inference_cyclic(db.db(), func);
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::MethodReferenceNotApplicable),
            "unexpected J08010 for error-typed qualifier: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn kotlin_case_b_suspend_fun_interface_sam_records_suspend_true() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class Box
             fun interface SuspendAction {
                 suspend fun run(x: Box): Box
             }
             fun use(a: SuspendAction) {}
             fun test() {
                 use { x -> x }
             }",
        );
        db.seal_workspace();
        let func = FunctionLoc::of_member(
            db.db(),
            sf.file_id(db.db()),
            vlie_def::ItemLoc::top_level(3),
            0,
        );
        let inferred = crate::infer_compat::body_inference_with_facts(db.db(), func);
        let sam = inferred
            .facts
            .coercions
            .iter()
            .find(|(_, c)| c.kind == crate::infer_compat::CoercionKind::SamConversion)
            .unwrap_or_else(|| {
                panic!(
                    "expected SamConversion coercion, got {:?}",
                    inferred.facts.coercions
                )
            });
        assert!(
            matches!(
                sam.1.from.kind(db.db()),
                TypeKind::Function { suspend: true, .. }
            ),
            "expected suspend: true in SAM source function type, got {:?}",
            sam.1.from.kind(db.db())
        );
    }

    #[test]
    fn deeply_nested_if_else_chain_in_collect_normal_exit_exprs_does_not_overflow() {
        let mut body = vlie_hir::Body::default();
        let depth = 10_000usize;
        let final_else = body.exprs.alloc(vlie_hir::Expr::Missing);
        let mut expected_ifs = Vec::with_capacity(depth);
        let mut expected_thens = Vec::with_capacity(depth);
        let mut cur = final_else;
        for _ in 0..depth {
            let cond = body.exprs.alloc(vlie_hir::Expr::Missing);
            let then_branch = body.exprs.alloc(vlie_hir::Expr::Missing);
            let if_expr = body.exprs.alloc(vlie_hir::Expr::If {
                condition: cond,
                then_branch,
                else_branch: Some(cur),
            });
            expected_ifs.push(if_expr);
            expected_thens.push(then_branch);
            cur = if_expr;
        }
        let mut out = Vec::new();
        crate::infer_compat::walk::func::collect_normal_exit_exprs(&body, cur, &mut out);
        assert_eq!(out.len(), depth * 2 + 1);
        for (idx, (&if_expr, &then_branch)) in expected_ifs
            .iter()
            .rev()
            .zip(expected_thens.iter().rev())
            .enumerate()
        {
            assert_eq!(out[idx * 2], if_expr);
            assert_eq!(out[idx * 2 + 1], then_branch);
        }
        assert_eq!(out[depth * 2], final_else);
    }
