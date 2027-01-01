// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/extension.rs`.

    use vlie_hir::{Expr, ExprId, FunctionLoc, MemberId};
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use crate::infer_compat::walk::extension::{ExtensionKind, callables_applicable_to_call};

    #[test]
    fn callables_applicable_to_call_with_out_of_bounds_expr_id_does_not_panic() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin("fun f() {}");
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, file_id, vlie_def::ItemLoc::top_level(0), 0);
        let invalid = ExprId::from_raw(la_arena::RawIdx::from_u32(999));
        let owner = TypeId::new(db, DeclOrigin::Source(file_id), FqName::empty());
        let out = callables_applicable_to_call::<vlie_infer::drive::WorklistWalk>(
            db,
            func,
            invalid,
            None,
            &[(MemberId::new(owner, 0), ExtensionKind::Function)],
        );
        assert_eq!(out, vec![false]);
    }

    #[test]
    fn callables_applicable_to_call_checks_generic_extension_receiver_against_argument() {
        let mut db = TestDb::new();
        let (_, ext_file) = db.add_file_at(
            "/w/ext/Ext.kt",
            "package ext
             class Box<T>
             class A
             class B
             fun <T> Box<T>.foo(x: T) {}",
            vlie_salsa::Language::Kotlin,
        );
        let (_, use_file) = db.add_file_at(
            "/w/use/Use.kt",
            "package use
             import ext.Box
             import ext.A
             import ext.B
             fun mismatch(box: Box<A>, b: B) { box.foo(b) }
             fun matches(box: Box<A>, a: A) { box.foo(a) }",
            vlie_salsa::Language::Kotlin,
        );
        db.seal_workspace();
        let db = db.db();
        let facade = TypeId::new(
            db,
            DeclOrigin::Source(ext_file),
            FqName::new(
                smol_str::SmolStr::new_static("ext"),
                vec![smol_str::SmolStr::new_static("ExtKt")].into_boxed_slice(),
            ),
        );
        let ext_candidate = [(MemberId::new(facade, 3), ExtensionKind::Function)];

        let check = |item_index: u32| {
            let func =
                FunctionLoc::of_member(db, use_file, vlie_def::ItemLoc::top_level(item_index), 0);
            let body = vlie_hir::function_body(db, func);
            let inferred = crate::infer_compat::inference_cyclic(db, func);
            let (call_id, recv_id) = body
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::Call {
                        receiver: Some(recv),
                        method_name,
                        ..
                    } if method_name == "foo" => Some((id, *recv)),
                    _ => None,
                })
                .expect("foo call");
            let recv_ty = inferred.expr_types.get(recv_id).expect("receiver type");
            callables_applicable_to_call::<vlie_infer::drive::WorklistWalk>(db, func, call_id, Some(recv_ty), &ext_candidate)
        };

        assert_eq!(
            check(0),
            vec![false],
            "generic extension `fun <T> Box<T>.foo(x: T)` must reject `Box<A>().foo(B())`"
        );
        assert_eq!(
            check(1),
            vec![true],
            "generic extension `fun <T> Box<T>.foo(x: T)` must accept `Box<A>().foo(A())`"
        );
    }
