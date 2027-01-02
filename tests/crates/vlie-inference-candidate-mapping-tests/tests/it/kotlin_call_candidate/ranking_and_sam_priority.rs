// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`KotlinCandidate::rank`], [`KotlinCandidate::uses_sam_conversion`],
//! and [`KotlinCandidate::has_low_priority_sam_conversion`].

use vlie_hir_queries::Expr;
use vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate;
use vlie_inference_candidate_preparation::kotlin_receiver_members::ConvertedParameters;
use vlie_inference_context::state::KotlinArgumentMapping;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, TypeArg};

use super::{
    KtCandidateOpts, applied1, kotlin_db, kt_ty, make_kt_candidate, mixed_db, top_level_fn_context,
    tp_ty,
};
use crate::common::{
    applied_ty, find_expr, fn_ty, make_own_type_params, member_index_named, resolve_class,
};

#[test]
fn rank_orders_vararg_omitted_defaults_generic_and_expect_lexicographically() {
    let (db, sf) = kotlin_db(
        "package p\n\
         fun plain(a: Int) {}\n\
         fun <T> generic(a: T) {}\n\
         fun varargFn(vararg a: Int) {}\n\
         fun defaults(a: Int = 1, b: Int = 2) {}\n\
         expect fun expectFn(a: Int)\n\
         fun caller() {\n\
             defaults()\n\
             defaults(1)\n\
         }",
    );
    let ctx = top_level_fn_context(db.db(), sf, 5);
    let file_id = sf.file_id(db.db());
    let int_ty = kt_ty(db.db(), "Int", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let any_tid = resolve_class(db.db(), "kotlin", "Any");

    let c_plain = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 0,
            },
            "plain",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_expect = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 4,
            },
            "expectFn",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_generic = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 1,
            },
            "generic",
            vec![tp_ty(db.db(), any_tid, 0)],
            unit_ty,
            KtCandidateOpts {
                type_params: Some(make_own_type_params(any_tid, &["T"], vec![vec![]])),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_def1 = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 3,
            },
            "defaults",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts {
                kotlin_mapping: Some(KotlinArgumentMapping {
                    omitted_defaults: 1,
                    varargs: false,
                    vararg_element: None,
                    declaration_params: None,
                }),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    let c_def2 = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 3,
            },
            "defaults",
            Vec::new(),
            unit_ty,
            KtCandidateOpts {
                kotlin_mapping: Some(KotlinArgumentMapping {
                    omitted_defaults: 2,
                    varargs: false,
                    vararg_element: None,
                    declaration_params: None,
                }),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        0,
        &[],
    );
    let c_vararg = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 2,
            },
            "varargFn",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts {
                varargs: true,
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );

    assert_eq!(c_plain.rank(), (false, 0, false, false));
    assert_eq!(c_expect.rank(), (false, 0, false, true));
    assert_eq!(c_generic.rank(), (false, 0, true, false));
    assert_eq!(c_def1.rank(), (false, 1, false, false));
    assert_eq!(c_def2.rank(), (false, 2, false, false));
    assert_eq!(c_vararg.rank(), (true, 0, false, false));

    // Verify strict lexicographic priority order:
    // plain < expect < generic < 1 omitted default < 2 omitted defaults < vararg.
    assert!(c_plain.rank() < c_expect.rank());
    assert!(c_expect.rank() < c_generic.rank());
    assert!(c_generic.rank() < c_def1.rank());
    assert!(c_def1.rank() < c_def2.rank());
    assert!(c_def2.rank() < c_vararg.rank());

    // When `kotlin_mapping` is present, `mapping.varargs` overrides `vararg_index`.
    let c_mapped_override = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 0,
            },
            "plain",
            vec![int_ty],
            unit_ty,
            KtCandidateOpts {
                kotlin_mapping: Some(KotlinArgumentMapping {
                    omitted_defaults: 0,
                    varargs: true,
                    vararg_element: Some(int_ty),
                    declaration_params: None,
                }),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    assert_eq!(c_mapped_override.rank(), (true, 0, false, false));
}

#[test]
fn uses_sam_conversion_reflects_converted_params_flag_and_for_call() {
    let (db, _java_sf, kt_sf) = mixed_db(
        "package p;\n\
         @FunctionalInterface public interface JAction { void go(); }\n",
        "package p\n\
         fun interface KtAction { fun go() }\n\
         fun take(a: JAction) {}\n\
         fun caller() { take {} }\n",
    );
    let ctx = top_level_fn_context(db.db(), kt_sf, 2);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let jaction_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "JAction"),
        &[],
        Nullability::NotNull,
    );
    let kaction_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "p", "KtAction"),
        &[],
        Nullability::NotNull,
    );
    let fn0_ty = applied1(
        db.db(),
        resolve_class(db.db(), "kotlin", "Function0"),
        TypeArg::Covariant(unit_ty),
        Nullability::NotNull,
    );
    let lam_fn = fn_ty(db.db(), None, &[], unit_ty, false);
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("expected call");
    };

    let mut cand = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: kt_sf.file_id(db.db()),
                item_index: 1,
            },
            "take",
            vec![jaction_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(!cand.uses_sam_conversion());

    // Kotlin `Function0` converts to structural `TypeKind::Function` with `sam = false`.
    let fn0_conv = ConvertedParameters::for_call(&ctx, &[fn0_ty], &[lam_fn], args)
        .expect("expected Function0 conversion");
    assert!(!fn0_conv.sam);
    assert!(!fn0_conv.java_sam);
    cand.converted_params = Some(fn0_conv);
    assert!(!cand.uses_sam_conversion());

    // Kotlin `fun interface` sets `sam = true`, `java_sam = false`.
    let kt_sam_conv = ConvertedParameters::for_call(&ctx, &[kaction_ty], &[lam_fn], args)
        .expect("expected KtAction SAM conversion");
    assert!(kt_sam_conv.sam);
    assert!(!kt_sam_conv.java_sam);
    cand.converted_params = Some(kt_sam_conv);
    assert!(cand.uses_sam_conversion());

    // Java `@FunctionalInterface` sets `sam = true`, `java_sam = true`.
    let java_sam_conv = ConvertedParameters::for_call(&ctx, &[jaction_ty], &[lam_fn], args)
        .expect("expected JAction SAM conversion");
    assert!(java_sam_conv.sam);
    assert!(java_sam_conv.java_sam);
    cand.converted_params = Some(java_sam_conv);
    assert!(cand.uses_sam_conversion());
}

#[test]
fn has_low_priority_sam_conversion_distinguishes_java_kotlin_overrides_extensions_and_ctors() {
    let (db, _java_sf, kt_sf) = mixed_db(
        "package p;\n\
         public class JBase {\n\
             public void run(java.lang.Runnable r) {}\n\
             public void other(String s) {}\n\
         }\n\
         public interface JFace {\n\
             void accept(java.lang.Runnable r);\n\
         }\n",
        "package p\n\
         fun topLevel(r: java.lang.Runnable) {}\n\
         open class KtPlain(r: java.lang.Runnable) {\n\
             fun own(r: java.lang.Runnable) {}\n\
             fun String.memberExt(r: java.lang.Runnable) {}\n\
         }\n\
         class KtSubClass : JBase() {\n\
             override fun run(r: java.lang.Runnable) {}\n\
             fun other(r: java.lang.Runnable) {}\n\
         }\n\
         class KtImplFace : JFace {\n\
             override fun accept(r: java.lang.Runnable) {}\n\
         }\n\
         fun caller() {}\n",
    );
    let ctx = top_level_fn_context(db.db(), kt_sf, 4);
    let file_id = kt_sf.file_id(db.db());
    let runnable_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Runnable"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = kt_ty(db.db(), "String", Nullability::NotNull);
    let unit_ty = kt_ty(db.db(), "Unit", Nullability::NotNull);
    let lam_fn = fn_ty(db.db(), None, &[], unit_ty, false);

    let make_java_sam = || ConvertedParameters {
        types: vec![lam_fn],
        sam: true,
        java_sam: true,
    };
    let make_kt_sam = || ConvertedParameters {
        types: vec![lam_fn],
        sam: true,
        java_sam: false,
    };

    let jbase_tid = resolve_class(db.db(), "p", "JBase");
    let ktplain_tid = resolve_class(db.db(), "p", "KtPlain");
    let ktsub_tid = resolve_class(db.db(), "p", "KtSubClass");
    let ktimpl_tid = resolve_class(db.db(), "p", "KtImplFace");

    // 1. No `converted_params` -> false.
    let mut c_top = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::TopLevelFn {
                file: file_id,
                item_index: 0,
            },
            "topLevel",
            vec![runnable_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    assert!(!c_top.has_low_priority_sam_conversion(&ctx));

    // 2. Kotlin SAM (`java_sam == false`) -> false.
    c_top.converted_params = Some(make_kt_sam());
    assert!(!c_top.has_low_priority_sam_conversion(&ctx));

    // 3. Top-level Kotlin function with `java_sam == true` (`called_member` is None / facade) -> true.
    c_top.converted_params = Some(make_java_sam());
    assert!(c_top.has_low_priority_sam_conversion(&ctx));

    // 4. Java declaration (`JBase.run`) with `java_sam == true` -> false (Java competes normally).
    let jrun_idx = member_index_named(db.db(), jbase_tid, "run");
    let mut c_jbase = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: jbase_tid,
                member_index: jrun_idx,
            },
            "run",
            vec![runnable_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_jbase.converted_params = Some(make_java_sam());
    assert!(!c_jbase.has_low_priority_sam_conversion(&ctx));

    // 5. Kotlin class plain member NOT overriding Java -> true.
    let own_idx = member_index_named(db.db(), ktplain_tid, "own");
    let mut c_kt_own = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: ktplain_tid,
                member_index: own_idx,
            },
            "own",
            vec![runnable_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_kt_own.converted_params = Some(make_java_sam());
    assert!(c_kt_own.has_low_priority_sam_conversion(&ctx));

    // 6. Kotlin member extension (`extension_receiver: Some(_)`) -> true.
    let mext_idx = member_index_named(db.db(), ktplain_tid, "memberExt");
    let mut c_kt_ext = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: ktplain_tid,
                member_index: mext_idx,
            },
            "memberExt",
            vec![runnable_ty],
            unit_ty,
            KtCandidateOpts {
                extended: Some(str_ty),
                ..KtCandidateOpts::default()
            },
        ),
        None,
        &[],
        1,
        &[],
    );
    c_kt_ext.converted_params = Some(make_java_sam());
    assert!(c_kt_ext.has_low_priority_sam_conversion(&ctx));

    // 7. Kotlin constructor (`method_name == "<init>"`) -> true.
    let ctor_idx = member_index_named(db.db(), ktplain_tid, "<init>");
    let mut c_kt_ctor = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: ktplain_tid,
                member_index: ctor_idx,
            },
            "<init>",
            vec![runnable_ty],
            applied_ty(db.db(), ktplain_tid, &[], Nullability::NotNull),
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_kt_ctor.converted_params = Some(make_java_sam());
    assert!(c_kt_ctor.has_low_priority_sam_conversion(&ctx));

    // 8. Kotlin member overriding Java base class method (`KtSubClass.run`) -> false!
    let sub_run_idx = member_index_named(db.db(), ktsub_tid, "run");
    let mut c_override_cls = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: ktsub_tid,
                member_index: sub_run_idx,
            },
            "run",
            vec![runnable_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_override_cls.converted_params = Some(make_java_sam());
    assert!(!c_override_cls.has_low_priority_sam_conversion(&ctx));

    // 9. Same override with `dispatch_receiver` cleared -> true (no dispatch receiver).
    c_override_cls.dispatch_receiver = None;
    assert!(c_override_cls.has_low_priority_sam_conversion(&ctx));

    // 10. Kotlin member with same name as Java method (`other`) but DIFFERENT parameter type -> NOT an override -> true!
    let sub_other_idx = member_index_named(db.db(), ktsub_tid, "other");
    let mut c_overload = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: ktsub_tid,
                member_index: sub_other_idx,
            },
            "other",
            vec![runnable_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_overload.converted_params = Some(make_java_sam());
    assert!(c_overload.has_low_priority_sam_conversion(&ctx));

    // 11. Kotlin member implementing Java interface method (`KtImplFace.accept`) -> false!
    let impl_acc_idx = member_index_named(db.db(), ktimpl_tid, "accept");
    let mut c_override_iface = KotlinCandidate::new(
        &ctx,
        make_kt_candidate(
            ResolvedName::Member {
                owner: ktimpl_tid,
                member_index: impl_acc_idx,
            },
            "accept",
            vec![runnable_ty],
            unit_ty,
            KtCandidateOpts::default(),
        ),
        None,
        &[],
        1,
        &[],
    );
    c_override_iface.converted_params = Some(make_java_sam());
    assert!(!c_override_iface.has_low_priority_sam_conversion(&ctx));
}
