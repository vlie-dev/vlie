// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `bound_met_only_unchecked` and `record_unchecked_inferred_args`.

use vlie_hir_queries::{Expr, method_type_param_owner};
use vlie_inference_candidate_preparation::candidate_preparation::{
    bound_met_only_unchecked, record_unchecked_inferred_args,
};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, Type, TypeArg};

use super::{
    applied_ty, ctx_for_member_named, find_call_named, java_db, make_invocation, raw_ty,
    type_param_ty,
};
use crate::common::{
    array_ty, make_candidate, make_own_type_params, member_index_named, resolve_class,
};

#[test]
fn bound_met_only_unchecked_returns_false_without_parameterized_bounds() {
    let (db, sf) = java_db(
        "package p;\n\
         public class Box<T> {}\n\
         public class Host<U> {\n\
             <T extends Number> void m(T x) {}\n\
             void use() {}\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let number_tid = resolve_class(db.db(), "java.lang", "Number");
    let m_idx = member_index_named(db.db(), host, "m");
    let tp_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), host, m_idx)
        .expect("method tp owner");
    let t_var = type_param_ty(db.db(), tp_owner, 0);
    let raw_box = raw_ty(db.db(), box_tid);
    let number_ty = raw_ty(db.db(), number_tid);
    let ctx = ctx_for_member_named(db.db(), sf, 1, host, "use");

    assert!(!bound_met_only_unchecked(
        &ctx,
        tp_owner,
        vec![(t_var, raw_box)],
        &[vec![]],
    ));
    assert!(!bound_met_only_unchecked(
        &ctx,
        tp_owner,
        vec![(t_var, raw_box)],
        &[vec![number_ty]],
    ));
    let u_var = type_param_ty(db.db(), host, 0);
    assert!(!bound_met_only_unchecked(
        &ctx,
        tp_owner,
        vec![(t_var, raw_box)],
        &[vec![u_var]],
    ));
}

#[test]
fn bound_met_only_unchecked_returns_false_when_args_have_no_raw_or_type_var() {
    let (db, sf) = java_db(
        "package p;\n\
         public class MyEnum<E extends MyEnum<E>> {}\n\
         public class ConcreteEnum extends MyEnum<ConcreteEnum> {}\n\
         public class Token<T> {}\n\
         public class Host {\n\
             <T extends MyEnum<T>> T pick(Token<T> tok) { return null; }\n\
             void use() {}\n\
         }\n",
    );
    let host = resolve_class(db.db(), "p", "Host");
    let my_enum = resolve_class(db.db(), "p", "MyEnum");
    let concrete = resolve_class(db.db(), "p", "ConcreteEnum");
    let token = resolve_class(db.db(), "p", "Token");
    let pick_idx = member_index_named(db.db(), host, "pick");
    let tp_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), host, pick_idx)
        .expect("pick tp owner");
    let t_var = type_param_ty(db.db(), tp_owner, 0);
    let bound = applied_ty(
        db.db(),
        my_enum,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );
    let param = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );
    let arg = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(raw_ty(db.db(), concrete))],
        Nullability::NotNull,
    );
    let ctx = ctx_for_member_named(db.db(), sf, 3, host, "use");

    assert!(!bound_met_only_unchecked(
        &ctx,
        tp_owner,
        vec![(param, arg)],
        &[vec![bound]],
    ));
}

#[test]
fn bound_met_only_unchecked_detects_raw_bounded_type_variable_and_raw_argument() {
    let (db, sf) = java_db(
        "package p;\n\
         public class MyEnum<E extends MyEnum<E>> {}\n\
         public class Token<T> {}\n\
         public class RawHolder<U extends MyEnum> {\n\
             <T extends MyEnum<T>> T valueOf(Token<T> tok) { return null; }\n\
             <T extends MyEnum<T>> T direct(T val) { return null; }\n\
             void use() {}\n\
         }\n",
    );
    let my_enum = resolve_class(db.db(), "p", "MyEnum");
    let token = resolve_class(db.db(), "p", "Token");
    let holder = resolve_class(db.db(), "p", "RawHolder");
    let value_of_idx = member_index_named(db.db(), holder, "valueOf");
    let direct_idx = member_index_named(db.db(), holder, "direct");
    let vo_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), holder, value_of_idx)
        .expect("valueOf tp owner");
    let dir_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), holder, direct_idx)
        .expect("direct tp owner");

    let u_var = type_param_ty(db.db(), holder, 0);
    let t_vo = type_param_ty(db.db(), vo_owner, 0);
    let vo_bound = applied_ty(
        db.db(),
        my_enum,
        &[TypeArg::Invariant(t_vo)],
        Nullability::NotNull,
    );
    let param_tok = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(t_vo)],
        Nullability::NotNull,
    );
    let arg_tok_u = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(u_var)],
        Nullability::NotNull,
    );

    let ctx = ctx_for_member_named(db.db(), sf, 2, holder, "use");
    // `Token<U>` where `U extends MyEnum` (raw) meets `T extends MyEnum<T>` only unchecked.
    assert!(bound_met_only_unchecked(
        &ctx,
        vo_owner,
        vec![(param_tok, arg_tok_u)],
        &[vec![vo_bound]],
    ));

    // Passing raw `MyEnum` directly as `T` also meets `T extends MyEnum<T>` only unchecked.
    let t_dir = type_param_ty(db.db(), dir_owner, 0);
    let dir_bound = applied_ty(
        db.db(),
        my_enum,
        &[TypeArg::Invariant(t_dir)],
        Nullability::NotNull,
    );
    let raw_enum = raw_ty(db.db(), my_enum);
    assert!(bound_met_only_unchecked(
        &ctx,
        dir_owner,
        vec![(t_dir, raw_enum)],
        &[vec![dir_bound]],
    ));
}

#[test]
fn bound_met_only_unchecked_false_for_properly_parameterized_type_variable_and_inconsistent() {
    let (db, sf) = java_db(
        "package p;\n\
         public class MyEnum<E extends MyEnum<E>> {}\n\
         public class Token<T> {}\n\
         public class CleanHolder<V extends MyEnum<V>> {\n\
             <T extends MyEnum<T>> T valueOf(Token<T> tok) { return null; }\n\
             <T extends MyEnum<T>> T pair(Token<T> a, Token<T> b) { return null; }\n\
             void use() {}\n\
         }\n",
    );
    let my_enum = resolve_class(db.db(), "p", "MyEnum");
    let token = resolve_class(db.db(), "p", "Token");
    let holder = resolve_class(db.db(), "p", "CleanHolder");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let vo_idx = member_index_named(db.db(), holder, "valueOf");
    let pair_idx = member_index_named(db.db(), holder, "pair");
    let vo_owner =
        method_type_param_owner(db.db(), sf.file_id(db.db()), holder, vo_idx).expect("vo owner");
    let pair_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), holder, pair_idx)
        .expect("pair owner");

    let v_var = type_param_ty(db.db(), holder, 0);
    let t_vo = type_param_ty(db.db(), vo_owner, 0);
    let vo_bound = applied_ty(
        db.db(),
        my_enum,
        &[TypeArg::Invariant(t_vo)],
        Nullability::NotNull,
    );
    let param_tok = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(t_vo)],
        Nullability::NotNull,
    );
    let arg_tok_v = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(v_var)],
        Nullability::NotNull,
    );

    let ctx = ctx_for_member_named(db.db(), sf, 2, holder, "use");
    assert!(!bound_met_only_unchecked(
        &ctx,
        vo_owner,
        vec![(param_tok, arg_tok_v)],
        &[vec![vo_bound]],
    ));

    // Contradictory equality `Token<V>` vs `Token<String>` -> inconsistent solve -> false.
    let t_pair = type_param_ty(db.db(), pair_owner, 0);
    let pair_bound = applied_ty(
        db.db(),
        my_enum,
        &[TypeArg::Invariant(t_pair)],
        Nullability::NotNull,
    );
    let p_tok = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(t_pair)],
        Nullability::NotNull,
    );
    let arg_tok_s = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    assert!(!bound_met_only_unchecked(
        &ctx,
        pair_owner,
        vec![(p_tok, arg_tok_v), (p_tok, arg_tok_s)],
        &[vec![pair_bound]],
    ));
}

#[test]
fn bound_met_only_unchecked_checks_second_type_parameter_and_skips_error_bound() {
    let (db, sf) = java_db(
        "package p;\n\
         public class MyEnum<E extends MyEnum<E>> {}\n\
         public class Token<T> {}\n\
         public class Multi<U extends MyEnum> {\n\
             <A, B extends MyEnum<B>> void two(A a, Token<B> b) {}\n\
             void use() {}\n\
         }\n",
    );
    let my_enum = resolve_class(db.db(), "p", "MyEnum");
    let token = resolve_class(db.db(), "p", "Token");
    let multi = resolve_class(db.db(), "p", "Multi");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let two_idx = member_index_named(db.db(), multi, "two");
    let tp_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), multi, two_idx)
        .expect("two tp owner");

    let a_var = type_param_ty(db.db(), tp_owner, 0);
    let b_var = type_param_ty(db.db(), tp_owner, 1);
    let u_var = type_param_ty(db.db(), multi, 0);
    let b_bound = applied_ty(
        db.db(),
        my_enum,
        &[TypeArg::Invariant(b_var)],
        Nullability::NotNull,
    );
    let p_tok = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(b_var)],
        Nullability::NotNull,
    );
    let arg_tok_u = applied_ty(
        db.db(),
        token,
        &[TypeArg::Invariant(u_var)],
        Nullability::NotNull,
    );

    let ctx = ctx_for_member_named(db.db(), sf, 2, multi, "use");
    assert!(bound_met_only_unchecked(
        &ctx,
        tp_owner,
        vec![(a_var, str_ty), (p_tok, arg_tok_u)],
        &[vec![], vec![b_bound]],
    ));

    let err_bound = applied_ty(
        db.db(),
        my_enum,
        &[TypeArg::Invariant(Type::new_error(db.db()))],
        Nullability::NotNull,
    );
    assert!(!bound_met_only_unchecked(
        &ctx,
        tp_owner,
        vec![(a_var, str_ty), (p_tok, arg_tok_u)],
        &[vec![], vec![err_bound]],
    ));
}

#[test]
fn record_unchecked_inferred_args_records_raw_arg_against_parameterized_param_and_deduplicates() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         public class Util {\n\
             public <T> void accept(T x, List<T> l) {}\n\
             void use(String s, List raw) {\n\
                 accept(s, raw);\n\
             }\n\
         }\n",
    );
    let util = resolve_class(db.db(), "p", "Util");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let raw_list = raw_ty(db.db(), list_tid);
    let accept_idx = member_index_named(db.db(), util, "accept");
    let tp_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), util, accept_idx)
        .expect("accept tp owner");
    let t_var = type_param_ty(db.db(), tp_owner, 0);
    let list_t = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );

    let mut cand = make_candidate(
        ResolvedName::Member {
            owner: util,
            member_index: accept_idx,
        },
        "accept",
        vec![t_var, list_t],
        Type::new_unit(db.db()),
    );
    cand.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![]]));

    let mut ctx = ctx_for_member_named(db.db(), sf, 0, util, "use");
    let call_id = find_call_named(&ctx, "accept");
    let args = match &ctx.bwsm.body.exprs[call_id] {
        Expr::Call { args, .. } => args.clone(),
        _ => panic!("expected Call"),
    };

    // Without an `invocations` entry -> no-op.
    record_unchecked_inferred_args(&mut ctx, call_id, &cand, &[str_ty, raw_list], &args);
    assert!(!ctx.in_progress.invocations.contains_key(&call_id));

    // Insert invocation record, then call twice -> records `(args[1], List<T>)` exactly once.
    ctx.in_progress.invocations.insert(
        call_id,
        make_invocation(util, accept_idx, Vec::new(), false),
    );
    record_unchecked_inferred_args(&mut ctx, call_id, &cand, &[str_ty, raw_list], &args);
    record_unchecked_inferred_args(&mut ctx, call_id, &cand, &[str_ty, raw_list], &args);

    let inv = ctx.in_progress.invocations.get(&call_id).expect("inv");
    assert_eq!(inv.unchecked_args.len(), 1);
    assert_eq!(inv.unchecked_args[0], (args[1], list_t));
}

#[test]
fn record_unchecked_inferred_args_skips_non_generic_clean_or_inconsistent_calls() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         public class Util {\n\
             public void plain(Object a, List b) {}\n\
             public <T> void direct(T a) {}\n\
             public <T extends Number> void bounded(T a, List<T> b) {}\n\
             void use(String s, List raw) {\n\
                 plain(s, raw);\n\
                 direct(raw);\n\
                 bounded(s, raw);\n\
             }\n\
         }\n",
    );
    let util = resolve_class(db.db(), "p", "Util");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let num_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "Number"));
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let raw_list = raw_ty(db.db(), list_tid);

    let plain_idx = member_index_named(db.db(), util, "plain");
    let direct_idx = member_index_named(db.db(), util, "direct");
    let bounded_idx = member_index_named(db.db(), util, "bounded");
    let direct_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), util, direct_idx)
        .expect("direct tp owner");
    let bounded_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), util, bounded_idx)
        .expect("bounded tp owner");

    let mut ctx = ctx_for_member_named(db.db(), sf, 0, util, "use");
    let plain_call = find_call_named(&ctx, "plain");
    let direct_call = find_call_named(&ctx, "direct");
    let bounded_call = find_call_named(&ctx, "bounded");

    let plain_args = match &ctx.bwsm.body.exprs[plain_call] {
        Expr::Call { args, .. } => args.clone(),
        _ => panic!("expected Call"),
    };
    let direct_args = match &ctx.bwsm.body.exprs[direct_call] {
        Expr::Call { args, .. } => args.clone(),
        _ => panic!("expected Call"),
    };
    let bounded_args = match &ctx.bwsm.body.exprs[bounded_call] {
        Expr::Call { args, .. } => args.clone(),
        _ => panic!("expected Call"),
    };

    // 1. Non-generic candidate -> no-op.
    let plain_cand = make_candidate(
        ResolvedName::Member {
            owner: util,
            member_index: plain_idx,
        },
        "plain",
        vec![str_ty, raw_list],
        Type::new_unit(db.db()),
    );
    ctx.in_progress.invocations.insert(
        plain_call,
        make_invocation(util, plain_idx, Vec::new(), false),
    );
    record_unchecked_inferred_args(
        &mut ctx,
        plain_call,
        &plain_cand,
        &[str_ty, raw_list],
        &plain_args,
    );
    assert!(
        ctx.in_progress.invocations[&plain_call]
            .unchecked_args
            .is_empty()
    );

    // 2. `<T> void direct(T)` called with raw `List`: `T = raw List`, no unchecked conversion.
    let t_dir = type_param_ty(db.db(), direct_owner, 0);
    let mut direct_cand = make_candidate(
        ResolvedName::Member {
            owner: util,
            member_index: direct_idx,
        },
        "direct",
        vec![t_dir],
        Type::new_unit(db.db()),
    );
    direct_cand.type_params = Some(make_own_type_params(direct_owner, &["T"], vec![vec![]]));
    ctx.in_progress.invocations.insert(
        direct_call,
        make_invocation(util, direct_idx, Vec::new(), false),
    );
    record_unchecked_inferred_args(
        &mut ctx,
        direct_call,
        &direct_cand,
        &[raw_list],
        &direct_args,
    );
    assert!(
        ctx.in_progress.invocations[&direct_call]
            .unchecked_args
            .is_empty()
    );

    // 3. `<T extends Number> void bounded(T, List<T>)` with `("s", raw)` -> inconsistent -> no-op.
    let t_bnd = type_param_ty(db.db(), bounded_owner, 0);
    let list_tb = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(t_bnd)],
        Nullability::NotNull,
    );
    let mut bounded_cand = make_candidate(
        ResolvedName::Member {
            owner: util,
            member_index: bounded_idx,
        },
        "bounded",
        vec![t_bnd, list_tb],
        Type::new_unit(db.db()),
    );
    bounded_cand.type_params = Some(make_own_type_params(
        bounded_owner,
        &["T"],
        vec![vec![num_ty]],
    ));
    ctx.in_progress.invocations.insert(
        bounded_call,
        make_invocation(util, bounded_idx, Vec::new(), false),
    );
    record_unchecked_inferred_args(
        &mut ctx,
        bounded_call,
        &bounded_cand,
        &[str_ty, raw_list],
        &bounded_args,
    );
    assert!(
        ctx.in_progress.invocations[&bounded_call]
            .unchecked_args
            .is_empty()
    );
}

#[test]
fn record_unchecked_inferred_args_handles_varargs_and_shorter_args_slice() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         public class VarUtil {\n\
             public <T> void gather(T head, List<T>... lists) {}\n\
             void use(String s, List r1, List r2) {\n\
                 gather(s, r1, r2);\n\
             }\n\
         }\n",
    );
    let util = resolve_class(db.db(), "p", "VarUtil");
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let str_ty = raw_ty(db.db(), resolve_class(db.db(), "java.lang", "String"));
    let raw_list = raw_ty(db.db(), list_tid);
    let gather_idx = member_index_named(db.db(), util, "gather");
    let tp_owner = method_type_param_owner(db.db(), sf.file_id(db.db()), util, gather_idx)
        .expect("gather tp owner");
    let t_var = type_param_ty(db.db(), tp_owner, 0);
    let list_t = applied_ty(
        db.db(),
        list_tid,
        &[TypeArg::Invariant(t_var)],
        Nullability::NotNull,
    );
    let list_t_arr = array_ty(db.db(), list_t);

    let mut cand = make_candidate(
        ResolvedName::Member {
            owner: util,
            member_index: gather_idx,
        },
        "gather",
        vec![t_var, list_t_arr],
        Type::new_unit(db.db()),
    );
    cand.varargs = true;
    cand.type_params = Some(make_own_type_params(tp_owner, &["T"], vec![vec![]]));

    let mut ctx = ctx_for_member_named(db.db(), sf, 0, util, "use");
    let call_id = find_call_named(&ctx, "gather");
    let args = match &ctx.bwsm.body.exprs[call_id] {
        Expr::Call { args, .. } => args.clone(),
        _ => panic!("expected Call"),
    };
    assert_eq!(args.len(), 3);
    ctx.in_progress.invocations.insert(
        call_id,
        make_invocation(util, gather_idx, Vec::new(), false),
    );

    // Passing shorter `args` slice `[args[0], args[1]]` exercises `i < args.len()` bounds check.
    record_unchecked_inferred_args(
        &mut ctx,
        call_id,
        &cand,
        &[str_ty, raw_list, raw_list],
        &args[..2],
    );
    let inv = ctx.in_progress.invocations.get(&call_id).expect("inv");
    assert_eq!(inv.unchecked_args.len(), 1);
    assert_eq!(inv.unchecked_args[0], (args[1], list_t));

    // Passing full `args` adds the third argument without duplicating the second.
    record_unchecked_inferred_args(
        &mut ctx,
        call_id,
        &cand,
        &[str_ty, raw_list, raw_list],
        &args,
    );
    let inv = ctx.in_progress.invocations.get(&call_id).expect("inv");
    assert_eq!(inv.unchecked_args.len(), 2);
    assert_eq!(inv.unchecked_args[0], (args[1], list_t));
    assert_eq!(inv.unchecked_args[1], (args[2], list_t));
}
