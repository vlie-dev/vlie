// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/captured_type.rs`.

use crate::prelude::*;
    use vlie_hir::FunctionLoc;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{CaptureBounds, Nullability};

    use crate::infer_compat::walk::captured_type::*;

    #[test]
    fn bare_receiver_terminates_on_mutually_bounded_captures() {
        let mut fixture = TestDb::new();
        let (sf, file) = fixture.add_kotlin("class Box<A : B, B : A>\nfun f() {}\n");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(1), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = vlie_resolve::file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let box_id = TypeId::new(
            db,
            DeclOrigin::Source(file),
            FqName::from_segments("", &["Box"]),
        );
        let self_a = Type::capture_self_placeholder(db, box_id, 0);
        let self_b = Type::capture_self_placeholder(db, box_id, 1);
        let cap_a = Type::new(
            db,
            TypeKind::Captured {
                owner: box_id,
                index: 0,
                upper: self_b,
                lower: None,
                site: CaptureSite::Receiver,
                siblings: Box::new([CaptureBounds {
                    index: 1,
                    upper: self_a,
                    lower: None,
                }]),
            },
            Nullability::NotNull,
        );
        // Confirm the captures really cycle (`A -> B -> A`) before invoking `bare_receiver`.
        let cap_b = cap_a.captured_upper(db).unwrap();
        assert_eq!(cap_b.captured_upper(db), Some(cap_a));

        let result = bare_receiver(&ctx, cap_a);
        assert!(matches!(result.kind(db), TypeKind::Captured { .. }));
    }

    #[test]
    fn ordinary_block_before_when_is_not_captured_subject() {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin(
            "class Box<T>(private val v: T) { fun get(): T = v }\n\
             fun f(box: Box<out Any>) {\n\
                 val x = box.get()\n\
                 when (x) {\n\
                     else -> Unit\n\
                 }\n\
             }\n\
             fun g(box: Box<out Any>, other: Any) {\n\
                 val x = box.get()\n\
                 when (other) {\n\
                     else -> Unit\n\
                 }\n\
             }\n\
             fun h(box: Box<out Any>) {\n\
                 when (val x = box.get()) {\n\
                     else -> Unit\n\
                 }\n\
             }\n",
        );
        fixture.seal_workspace();
        let db = fixture.db();

        for top_level in [1, 2] {
            let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(top_level), 0);
            let bwsm = vlie_hir::function_body(db, func);
            let result = crate::infer_compat::inference_cyclic(db, func);
            let scrutinee = bwsm
                .body
                .exprs
                .iter()
                .find_map(|(_, e)| match e {
                    Expr::Match { scrutinee, .. } => Some(*scrutinee),
                    _ => None,
                })
                .expect("when expression");
            assert!(
                !result.is_captured_subject(scrutinee),
                "ordinary block before when (top_level={top_level}) must not be recorded as a captured subject"
            );
        }

        // Control: a declared `when (val x = box.get())` subject IS captured.
        let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(3), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let result = crate::infer_compat::inference_cyclic(db, func);
        let scrutinee = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match e {
                Expr::Match { scrutinee, .. } => Some(*scrutinee),
                _ => None,
            })
            .expect("when expression");
        assert!(
            result.is_captured_subject(scrutinee),
            "declared `when (val x = box.get())` subject should be recorded as captured"
        );
    }
