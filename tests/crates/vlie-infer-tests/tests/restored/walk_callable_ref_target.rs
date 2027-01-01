// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/callable_ref/target.rs`.

use crate::prelude::*;
    use crate::infer_compat::walk::callable_ref::target::*;
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::{DeclOrigin, FqName, TestDb};
    use vlie_types::Nullability;

    #[test]
    fn expected_callable_of_max_usize_function_arity_does_not_panic() {
        let (mut tdb, sf) = TestDb::single_kotlin("fun m() {}");
        tdb.seal_workspace();
        let db = tdb.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let max_name = format!("Function{}", usize::MAX);
        for name in ["Function18446744073709551615", max_name.as_str()] {
            let base = TypeId::new(
                db,
                DeclOrigin::Bytecode,
                FqName::from_segments("kotlin", &[name]),
            );
            let empty_ty = Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            assert!(expected_callable_of(&ctx, empty_ty).is_none());

            let one_arg_ty = Type::new(
                db,
                TypeKind::Applied {
                    base,
                    args: Box::new([TypeArg::Invariant(Type::new_unit(db))]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            assert!(expected_callable_of(&ctx, one_arg_ty).is_none());
        }
    }

    #[test]
    fn expected_callable_of_suspend_fun_interface_preserves_suspend() {
        let (mut tdb, sf) = TestDb::single_kotlin(
            "fun interface Runner { suspend fun run(x: Int): String }\n\
             suspend fun work(x: Int): String = \"\"\n\
             fun use() { val r: Runner = ::work }",
        );
        tdb.seal_workspace();
        let db = tdb.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(2), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let runner_tid = vlie_resolve::resolve_type_ref_to_id(
            db,
            ctx.fim(),
            &vlie_def::TypeRef::named([], vlie_def::Name::new("Runner")),
        )
        .expect("Runner should resolve");
        let runner_ty = Type::new(
            db,
            TypeKind::Applied {
                base: runner_tid,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let expected = expected_callable_of(&ctx, runner_ty).expect("Runner is a SAM target");
        assert!(
            expected.suspend,
            "suspend fun interface must preserve suspend: true"
        );
        assert!(!expected.takes_receiver);
        assert!(matches!(expected.kind, TargetKind::Sam(_)));
        assert_eq!(expected.params.as_ref().map(Vec::len), Some(1));

        let diags = crate::infer_compat::type_diagnostics(db, sf);
        assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
    }
