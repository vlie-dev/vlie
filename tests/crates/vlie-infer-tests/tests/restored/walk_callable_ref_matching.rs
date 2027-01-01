// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/walk/callable_ref/matching.rs`.

use crate::prelude::*;
    use crate::infer_compat::walk::callable_ref::matching::*;

    #[test]
    fn kind_fits_target_enforces_reflection_families() {
        let fn_kind = CallableKind::Function;
        let ctor_kind = CallableKind::Constructor;
        let val_prop = CallableKind::Property { mutable: false };
        let var_prop = CallableKind::Property { mutable: true };

        assert!(kind_fits_target(fn_kind, &TargetKind::ReflectionFunction));
        assert!(kind_fits_target(ctor_kind, &TargetKind::ReflectionFunction));
        assert!(!kind_fits_target(val_prop, &TargetKind::ReflectionFunction));
        assert!(!kind_fits_target(var_prop, &TargetKind::ReflectionFunction));

        let ro_prop = TargetKind::ReflectionProperty { mutable: false };
        let mut_prop = TargetKind::ReflectionProperty { mutable: true };
        assert!(!kind_fits_target(fn_kind, &ro_prop));
        assert!(!kind_fits_target(ctor_kind, &ro_prop));
        assert!(kind_fits_target(val_prop, &ro_prop));
        assert!(kind_fits_target(var_prop, &ro_prop));
        assert!(!kind_fits_target(val_prop, &mut_prop));
        assert!(kind_fits_target(var_prop, &mut_prop));

        let k_callable = TargetKind::BaseReflection(BaseReflectionKind::KCallable);
        let k_fn = TargetKind::BaseReflection(BaseReflectionKind::KFunction);
        let kt_fn = TargetKind::BaseReflection(BaseReflectionKind::KotlinFunction);
        let k_prop = TargetKind::BaseReflection(BaseReflectionKind::KProperty);
        let k_mut_prop = TargetKind::BaseReflection(BaseReflectionKind::KMutableProperty);

        for kind in [fn_kind, ctor_kind, val_prop, var_prop] {
            assert!(kind_fits_target(kind, &k_callable));
        }
        assert!(kind_fits_target(fn_kind, &k_fn));
        assert!(kind_fits_target(ctor_kind, &k_fn));
        assert!(!kind_fits_target(val_prop, &k_fn));
        assert!(!kind_fits_target(var_prop, &k_fn));
        assert!(kind_fits_target(fn_kind, &kt_fn));
        assert!(!kind_fits_target(val_prop, &kt_fn));
        assert!(!kind_fits_target(fn_kind, &k_prop));
        assert!(kind_fits_target(val_prop, &k_prop));
        assert!(kind_fits_target(var_prop, &k_prop));
        assert!(!kind_fits_target(fn_kind, &k_mut_prop));
        assert!(!kind_fits_target(val_prop, &k_mut_prop));
        assert!(kind_fits_target(var_prop, &k_mut_prop));
    }

    #[test]
    fn unbound_extension_ref_rejects_unrelated_first_param() {
        let (mut ok_db, ok_sf) = vlie_salsa::TestDb::single_kotlin(
            "open class Base\n\
             class SubA : Base\n\
             class SubB : Base\n\
             fun Base.ext(): SubA = SubA()\n\
             fun use() { val f: (SubA) -> SubA = SubA::ext }",
        );
        ok_db.seal_workspace();
        let ok_diags = crate::infer_compat::type_diagnostics(ok_db.db(), ok_sf);
        assert!(
            ok_diags.is_empty(),
            "expected no diagnostics, got {ok_diags:?}"
        );

        let (mut bad_db, bad_sf) = vlie_salsa::TestDb::single_kotlin(
            "open class Base\n\
             class SubA : Base\n\
             class SubB : Base\n\
             fun Base.ext(): SubA = SubA()\n\
             fun use() { val f: (SubB) -> SubA = SubA::ext }",
        );
        bad_db.seal_workspace();
        let bad_diags = crate::infer_compat::type_diagnostics(bad_db.db(), bad_sf);
        assert!(
            bad_diags
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KTypeMismatch),
            "expected SubA::ext to reject (SubB) -> SubA, got {bad_diags:?}"
        );
    }

    #[test]
    fn unparameterized_list_member_ref_rejects_nullable_receiver() {
        let (mut ok_db, ok_sf) = vlie_salsa::TestDb::single_kotlin(
            "class Item\n\
             class Size\n\
             interface BoxList<out E> { val size: Size }\n\
             fun use() { val f: (BoxList<Item>) -> Size = BoxList::size }",
        );
        ok_db.seal_workspace();
        let ok_diags = crate::infer_compat::type_diagnostics(ok_db.db(), ok_sf);
        assert!(
            ok_diags.is_empty(),
            "expected no diagnostics, got {ok_diags:?}"
        );

        let (mut bad_db, bad_sf) = vlie_salsa::TestDb::single_kotlin(
            "class Item\n\
             class Size\n\
             interface BoxList<out E> { val size: Size }\n\
             fun use() { val f: (BoxList<Item>?) -> Size = BoxList::size }",
        );
        bad_db.seal_workspace();
        let bad_diags = crate::infer_compat::type_diagnostics(bad_db.db(), bad_sf);
        assert!(
            bad_diags
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KTypeMismatch),
            "expected BoxList::size to reject (BoxList<Item>?) -> Size, got {bad_diags:?}"
        );
    }

    #[test]
    fn bound_nullable_receiver_prefers_nullable_extension() {
        let (mut ok_db, ok_sf) = vlie_salsa::TestDb::single_kotlin(
            "class Target\n\
             class ResA\n\
             class ResB\n\
             fun Target?.ext(): ResA = ResA()\n\
             fun Target.ext(): ResB = ResB()\n\
             fun use(s: Target?) { val f: () -> ResA = s::ext }",
        );
        ok_db.seal_workspace();
        let ok_diags = crate::infer_compat::type_diagnostics(ok_db.db(), ok_sf);
        assert!(
            ok_diags.is_empty(),
            "expected no diagnostics, got {ok_diags:?}"
        );

        let (mut bad_db, bad_sf) = vlie_salsa::TestDb::single_kotlin(
            "class Target\n\
             class ResA\n\
             class ResB\n\
             fun Target?.ext(): ResA = ResA()\n\
             fun Target.ext(): ResB = ResB()\n\
             fun use(s: Target?) { val f: () -> ResB = s::ext }",
        );
        bad_db.seal_workspace();
        let bad_diags = crate::infer_compat::type_diagnostics(bad_db.db(), bad_sf);
        assert!(
            bad_diags.iter().any(|d| matches!(
                d.kind,
                vlie_diagnostics::DiagnosticKind::KTypeMismatch
                    | vlie_diagnostics::DiagnosticKind::KInapplicableCandidate
            )),
            "expected nullable s::ext to reject () -> ResB (resolving only Target?.ext), got {bad_diags:?}"
        );
    }

    #[test]
    fn annotation_class_with_same_named_function_resolves_callable_candidate() {
        let (mut ok_db, ok_sf) = vlie_salsa::TestDb::single_kotlin(
            "annotation class Foo\n\
             fun Foo(): Int = 1\n\
             fun use(): Int { val f: () -> Int = ::Foo; return f() }",
        );
        ok_db.seal_workspace();
        let ok_diags = crate::infer_compat::type_diagnostics(ok_db.db(), ok_sf);
        assert!(
            ok_diags.is_empty(),
            "expected ::Foo to resolve fun Foo() without K06012, got {ok_diags:?}"
        );

        let (mut bad_db, bad_sf) = vlie_salsa::TestDb::single_kotlin(
            "annotation class Ann\n\
             class Outer { annotation class NestedAnn }\n\
             fun use() { val a = ::Ann; val b = Outer::NestedAnn }",
        );
        bad_db.seal_workspace();
        let k06012_count = crate::infer_compat::type_diagnostics(bad_db.db(), bad_sf)
            .iter()
            .filter(|d| d.kind == vlie_diagnostics::DiagnosticKind::KCallableReferenceLhsNotAClass)
            .count();
        assert_eq!(k06012_count, 2);
    }

    #[test]
    fn generic_producer_ref_targeting_unit_infers_cleanly() {
        let (mut tdb, sf) = vlie_salsa::TestDb::single_kotlin(
            "fun <T> make(): T = make()\n\
             fun <T> id(x: T): T = x\n\
             fun use() {\n\
                 val f: () -> Unit = ::make\n\
                 val g: (Int) -> Unit = ::id\n\
             }",
        );
        tdb.seal_workspace();
        let db = tdb.db();
        let func = vlie_hir::FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_def::ItemLoc::top_level(2),
            0,
        );
        let bwsm = vlie_hir::function_body(db, func);
        let fim = vlie_resolve::import_map::file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, bwsm, fim);
        crate::infer_compat::walk::entry::walk_body(&mut ctx);
        assert!(
            ctx.in_progress.diagnostics.is_empty(),
            "expected no diagnostics, got {:?}",
            ctx.in_progress.diagnostics
        );

        let mut make_adapted = None;
        let mut id_adapted = None;
        for (id, expr) in ctx.bwsm.body.exprs.iter() {
            if let vlie_hir::Expr::MethodRef { method_name, .. } = expr {
                let meta = ctx.kotlin_callable_refs.get(&id).copied();
                match method_name.as_str() {
                    "make" => make_adapted = meta.map(|m| m.adapted),
                    "id" => id_adapted = meta.map(|m| m.adapted),
                    _ => {}
                }
            }
        }
        assert_eq!(
            make_adapted,
            Some(false),
            "::make targeting () -> Unit should infer T = Unit without Unit coercion"
        );
        assert_eq!(
            id_adapted,
            Some(true),
            "::id targeting (Int) -> Unit should retry without return_target and adapt to Unit"
        );
    }
