// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `undecided` and `CallSelectionOps::invocation_type`.

use vlie_hir_queries::Expr;
use vlie_inference_context::state::{CallSelection, Phase};
use vlie_inference_overload_applicability::overload_selection::{CallSelectionOps as _, undecided};
use vlie_inference_receiver_lookup::overload_inputs::Potential;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg};

use super::{
    call_args, class_ty, generic_candidate, generic_class_ty, java_setup, synthetic_member,
    synthetic_owner, type_param_ty, varargs_candidate,
};
use crate::common::{array_ty, context_for, make_candidate, prim_ty, resolve_class, unit_ty};

#[test]
fn undecided_is_false_for_zero_one_same_result_or_fully_resolved_arguments() {
    let body = "\
package p;
public class T {
    void m(Object a) {
        f(a);
    }
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let err = Type::new_error(d);

    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));

    // Zero candidates -> false.
    assert!(!undecided(&ctx, &[], &[err], &args, &[]));

    // Single candidate -> false even with unresolved argument.
    let c_str = make_candidate(synthetic_member(d, "U", 0), "f", vec![str_ty], str_ty);
    assert!(!undecided(
        &ctx,
        std::slice::from_ref(&c_str),
        &[err],
        &args,
        &[]
    ));

    // Two candidates with identical return type (modulo nullability) -> false.
    let c_same_ret = make_candidate(
        synthetic_member(d, "U", 1),
        "f",
        vec![int_obj],
        str_ty.with_top_nullability(d, Nullability::Nullable),
    );
    assert!(!undecided(
        &ctx,
        &[c_str.clone(), c_same_ret],
        &[err],
        &args,
        &[]
    ));

    // Two candidates with differing return types, but argument is resolved -> false.
    let c_int = make_candidate(synthetic_member(d, "U", 2), "f", vec![int_obj], int_obj);
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(str_ty));
    assert!(!undecided(
        &ctx,
        &[c_str.clone(), c_int.clone()],
        &[str_ty],
        &args,
        &[]
    ));

    // Empty args slice -> no unresolved args -> false.
    assert!(!undecided(
        &ctx,
        &[c_str.clone(), c_int.clone()],
        &[err],
        &[],
        &[]
    ));

    // Unresolved InferTy::Var (not Resolved(Error)) does not trigger undecided.
    let var_ty = ctx.table.fresh_var();
    ctx.in_progress.expr_tys.insert(args[0], var_ty);
    assert!(!undecided(&ctx, &[c_str, c_int], &[err], &args, &[]));
}

#[test]
fn undecided_is_true_when_unresolved_arg_leaves_differing_return_candidates_open() {
    let body = "\
package p;
public class T {
    void m(Object a) {
        f(a);
    }
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let err = Type::new_error(d);

    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));

    // String f(String) vs Integer f(Integer) with f(err): neither certain, differing results -> true.
    let c_str = make_candidate(synthetic_member(d, "U", 0), "f", vec![str_ty], str_ty);
    let c_int = make_candidate(synthetic_member(d, "U", 1), "f", vec![int_obj], int_obj);
    assert!(undecided(&ctx, &[c_str, c_int], &[err], &args, &[]));

    // String f(Object) (certain in Strict) beside Integer f(String) (invocable in Strict, not certain) -> true!
    let c_obj = make_candidate(synthetic_member(d, "U", 2), "f", vec![obj_ty], str_ty);
    let c_str_ret_int = make_candidate(synthetic_member(d, "U", 3), "f", vec![str_ty], int_obj);
    assert!(undecided(&ctx, &[c_obj, c_str_ret_int], &[err], &args, &[]));

    // Nested error inside parameterized argument type `List<Error>` also counts as unresolved.
    let list_err = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(err)]);
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(list_err));
    let list_str = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(str_ty)]);
    let list_int = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(int_obj)]);
    let c_ls = make_candidate(synthetic_member(d, "U", 4), "f", vec![list_str], str_ty);
    let c_li = make_candidate(synthetic_member(d, "U", 5), "f", vec![list_int], int_obj);
    assert!(undecided(&ctx, &[c_ls, c_li], &[list_err], &args, &[]));
}

#[test]
fn undecided_handles_certain_candidates_and_cross_phase_separation() {
    let body = "\
package p;
public class T {
    void m(Object x) {
        g(x, 1);
        h(x);
    }
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, g_args) = call_args(&ctx, "g");
    let (_, h_args) = call_args(&ctx, "h");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let int_t = prim_ty(d, PrimitiveType::Int);
    let err = Type::new_error(d);

    ctx.in_progress
        .expr_tys
        .insert(g_args[0], InferTy::Resolved(err));
    ctx.in_progress
        .expr_tys
        .insert(g_args[1], InferTy::Resolved(int_t));
    ctx.in_progress
        .expr_tys
        .insert(h_args[0], InferTy::Resolved(err));

    // Case 1: String g(Object, int) vs Integer g(String, Integer) with [err, int_t].
    // Because an unknown argument could be primitive, certainty starts at Phase::Loose, where
    // g(String, Integer) is also invocable -> undecided (true). When the second overload cannot
    // take `int` even in Loose (String g(Object, int) vs Integer g(String, String)), it is decided (false).
    let c_obj_int = make_candidate(
        synthetic_member(d, "Ph", 0),
        "g",
        vec![obj_ty, int_t],
        str_ty,
    );
    let c_str_boxed = make_candidate(
        synthetic_member(d, "Ph", 1),
        "g",
        vec![str_ty, int_obj],
        int_obj,
    );
    assert!(undecided(
        &ctx,
        &[c_obj_int.clone(), c_str_boxed],
        &[err, int_t],
        &g_args,
        &[]
    ));
    let c_str_str = make_candidate(
        synthetic_member(d, "Ph", 10),
        "g",
        vec![str_ty, str_ty],
        int_obj,
    );
    assert!(!undecided(
        &ctx,
        &[c_obj_int, c_str_str],
        &[err, int_t],
        &g_args,
        &[]
    ));

    // Case 2: String g(String, int) [Strict, not certain] vs Integer g(Object, Integer) [Loose, certain].
    // Strict leaves g(String, int) invocable; Loose hits certain g(Object, Integer) -> both invocable with
    // differing return types -> undecided (true)!
    let c_str_int = make_candidate(
        synthetic_member(d, "Ph", 2),
        "g",
        vec![str_ty, int_t],
        str_ty,
    );
    let c_obj_boxed = make_candidate(
        synthetic_member(d, "Ph", 3),
        "g",
        vec![obj_ty, int_obj],
        int_obj,
    );
    assert!(undecided(
        &ctx,
        &[c_str_int, c_obj_boxed],
        &[err, int_t],
        &g_args,
        &[]
    ));

    // Case 3: Arity filters out differing-return overload: String h(Object) vs Integer h(Object, Object) for h(err).
    // Only h(Object) is invocable and it is certain -> decided (false)!
    let c_one = make_candidate(synthetic_member(d, "Ph", 4), "h", vec![obj_ty], str_ty);
    let c_two = make_candidate(
        synthetic_member(d, "Ph", 5),
        "h",
        vec![obj_ty, obj_ty],
        int_obj,
    );
    assert!(!undecided(
        &ctx,
        &[c_one.clone(), c_two],
        &[err],
        &h_args,
        &[]
    ));

    // Case 4: Fixed certain String h(Object) vs Integer h(String...) for 1-arg h(err):
    // In Phase::Loose, h(String...) is also invocable as fixed-arity String[] (if err is String[]), so undecided (true)!
    // Against 2-param varargs Integer h(String, String...) (not applicable in Strict/Loose for 1 arg),
    // certainty in Loose ends search before Variable -> decided (false)!
    let c_var_str = varargs_candidate(
        synthetic_member(d, "Ph", 6),
        "h",
        vec![array_ty(d, str_ty)],
        int_obj,
    );
    assert!(undecided(
        &ctx,
        &[c_one.clone(), c_var_str.clone()],
        &[err],
        &h_args,
        &[]
    ));
    let c_var_two = varargs_candidate(
        synthetic_member(d, "Ph", 11),
        "h",
        vec![str_ty, array_ty(d, str_ty)],
        int_obj,
    );
    assert!(!undecided(&ctx, &[c_one, c_var_two], &[err], &h_args, &[]));

    // Case 5: Two varargs overloads with differing results: Integer h(String...) vs String h(Integer...).
    let c_var_int = varargs_candidate(
        synthetic_member(d, "Ph", 7),
        "h",
        vec![array_ty(d, int_obj)],
        str_ty,
    );
    assert!(undecided(
        &ctx,
        &[c_var_str, c_var_int],
        &[err],
        &h_args,
        &[]
    ));
}

#[test]
fn undecided_ignores_inapplicable_differing_overloads_and_respects_potential_mask() {
    let body = "package p; public class T { void m(Object x) { f(x); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let dbl_obj = class_ty(d, "java.lang", "Double");
    let err = Type::new_error(d);
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));

    // Only the two 1-arg overloads are invocable and BOTH return String; the 2-arg Double overload is inapplicable.
    let c_s1 = make_candidate(synthetic_member(d, "In", 0), "f", vec![str_ty], str_ty);
    let c_s2 = make_candidate(synthetic_member(d, "In", 1), "f", vec![int_obj], str_ty);
    let c_d2 = make_candidate(
        synthetic_member(d, "In", 2),
        "f",
        vec![str_ty, str_ty],
        dbl_obj,
    );
    assert!(!undecided(
        &ctx,
        &[c_s1.clone(), c_s2, c_d2],
        &[err],
        &args,
        &[]
    ));

    // Potential mask excluding the differing-result overload makes undecided false.
    let c_diff = make_candidate(synthetic_member(d, "In", 3), "f", vec![int_obj], int_obj);
    let lists = vec![c_s1, c_diff];
    assert!(undecided(&ctx, &lists, &[err], &args, &[]));
    let mask = [
        Potential {
            fixed: true,
            variable: true,
        },
        Potential {
            fixed: false,
            variable: false,
        },
    ];
    assert!(!undecided(&ctx, &lists, &[err], &args, &mask));
}

#[test]
fn undecided_handles_generic_candidates_conditionals_and_mixed_form_leaves() {
    let body = "\
package p;
public class T {
    void m(boolean flag, Object x) {
        c1(flag ? x : \"ok\");
        c2(flag ? x : (() -> {}));
        g(x);
    }
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let runnable = class_ty(d, "java.lang", "Runnable");
    let err = Type::new_error(d);

    let (_, c1_args) = call_args(&ctx, "c1");
    let (_, c2_args) = call_args(&ctx, "c2");
    let (_, g_args) = call_args(&ctx, "g");

    // Mark every LocalRef (`x`) as unresolved Error and literal `"ok"` as String.
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::LocalRef(_) => {
                ctx.in_progress.expr_tys.insert(id, InferTy::Resolved(err));
            }
            Expr::Literal(_) => {
                ctx.in_progress
                    .expr_tys
                    .insert(id, InferTy::Resolved(str_ty));
            }
            _ => {}
        }
    }

    // Conditional with unresolved leaf `x` and resolved `"ok"`.
    let c_str = make_candidate(synthetic_member(d, "Cd", 0), "c1", vec![str_ty], str_ty);
    let c_int = make_candidate(synthetic_member(d, "Cd", 1), "c1", vec![int_obj], int_obj);
    assert!(undecided(&ctx, &[c_str, c_int], &[err], &c1_args, &[]));

    // Conditional mixing unresolved leaf `x` and a lambda leaf (sets `unresolved_by_form = true`).
    let c_run_s = make_candidate(synthetic_member(d, "Cd", 2), "c2", vec![runnable], str_ty);
    let c_obj_i = make_candidate(
        synthetic_member(d, "Cd", 3),
        "c2",
        vec![class_ty(d, "java.lang", "Object")],
        int_obj,
    );
    assert!(undecided(&ctx, &[c_run_s, c_obj_i], &[err], &c2_args, &[]));

    // Two unconstrained generic candidates `<T> T g(T)` vs `<U> U g(U)` are both certain in Loose
    // (decided, false), whereas bounded `<T extends CharSequence> T g(T)` vs `<U> U g(U)` leaves
    // the bounded candidate uncertain -> undecided (true)!
    let o1 = synthetic_owner(d, "GenA");
    let t1 = type_param_ty(d, o1, 0);
    let o2 = synthetic_owner(d, "GenB");
    let t2 = type_param_ty(d, o2, 0);
    let cg1 = generic_candidate(
        synthetic_member(d, "Cd", 4),
        "g",
        o1,
        &["T"],
        vec![vec![]],
        vec![t1],
        t1,
    );
    let cg2 = generic_candidate(
        synthetic_member(d, "Cd", 5),
        "g",
        o2,
        &["U"],
        vec![vec![]],
        vec![t2],
        t2,
    );
    assert!(!undecided(&ctx, &[cg1, cg2.clone()], &[err], &g_args, &[]));
    let cg1_bounded = generic_candidate(
        synthetic_member(d, "Cd", 6),
        "g",
        o1,
        &["T"],
        vec![vec![class_ty(d, "java.lang", "CharSequence")]],
        vec![t1],
        t1,
    );
    assert!(undecided(&ctx, &[cg1_bounded, cg2], &[err], &g_args, &[]));
}

#[test]
fn invocation_type_returns_error_when_undecided_and_typed_when_decided() {
    let body = "package p; public class T { void m(Object x) { f(x); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let err = Type::new_error(d);

    let c_str = make_candidate(synthetic_member(d, "IT", 0), "f", vec![str_ty], str_ty);
    let c_int = make_candidate(synthetic_member(d, "IT", 1), "f", vec![int_obj], int_obj);

    // Unresolved arg -> undecided -> invocation_type returns ctx.error_ty().
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));
    let sel_undecided =
        CallSelection::among(&ctx, vec![c_str.clone(), c_int.clone()], &[err], &args);
    assert!(sel_undecided.undecided);
    assert_eq!(
        sel_undecided.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        ctx.error_ty()
    );
    assert_eq!(
        sel_undecided.invocation_type(&ctx, InferTy::IntLiteral),
        ctx.error_ty()
    );

    // Resolved arg -> decided -> invocation_type preserves typed (Resolved, Literal, Var).
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(str_ty));
    let sel_decided = CallSelection::among(&ctx, vec![c_str.clone(), c_int], &[str_ty], &args);
    assert!(!sel_decided.undecided);
    assert_eq!(
        sel_decided.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );
    assert_eq!(
        sel_decided.invocation_type(&ctx, InferTy::IntLiteral),
        InferTy::IntLiteral
    );
    let fresh = ctx.table.fresh_var();
    assert_eq!(sel_decided.invocation_type(&ctx, fresh.clone()), fresh);

    // Single candidate with unresolved arg -> decided -> preserves typed.
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));
    let sel_single = CallSelection::among(&ctx, vec![c_str], &[err], &args);
    assert!(!sel_single.undecided);
    assert_eq!(
        sel_single.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );
}

#[test]
fn invocation_type_computes_undecided_over_accessible_subset_when_accessible_applies() {
    let body = "package p; public class T { void m(Object x) { f(x); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let err = Type::new_error(d);
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));

    // Only 1 accessible candidate (returning String), plus 1 inaccessible candidate (returning Integer).
    // Accessible pool has size 1 -> decided -> invocation_type keeps String!
    let pub_obj = make_candidate(synthetic_member(d, "IA", 0), "f", vec![obj_ty], str_ty);
    let mut priv_int = make_candidate(synthetic_member(d, "IA", 1), "f", vec![int_obj], int_obj);
    priv_int.accessible = false;

    let sel_one_acc =
        CallSelection::among(&ctx, vec![pub_obj.clone(), priv_int.clone()], &[err], &args);
    assert!(sel_one_acc.chose_accessible());
    assert!(!sel_one_acc.undecided);
    assert_eq!(
        sel_one_acc.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );

    // 2 accessible candidates with differing results + 1 inaccessible -> accessible pool IS undecided!
    let pub_str = make_candidate(synthetic_member(d, "IA", 2), "f", vec![str_ty], int_obj);
    let sel_two_acc = CallSelection::among(&ctx, vec![pub_obj, pub_str, priv_int], &[err], &args);
    assert!(sel_two_acc.chose_accessible());
    assert!(sel_two_acc.undecided);
    assert_eq!(
        sel_two_acc.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        ctx.error_ty()
    );
}

#[test]
fn undecided_and_invocation_type_through_of_candidates_and_of_call_end_to_end() {
    let defs = "\
package p;
import java.lang.String;
import java.lang.Integer;
import java.lang.Object;
public class Hub {
    public String pick(String s) { return s; }
    public Integer pick(Integer i) { return i; }
    public String same(String s) { return s; }
    public String same(Integer i) { return null; }
}
";
    let body = "\
package p;
public class Caller {
    void m(Hub hub, Object x) {
        hub.pick(x);
        hub.same(x);
    }
}
";
    let (db, sf) = java_setup(&[defs], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let hub_tid = resolve_class(d, "p", "Hub");
    let hub_ty = class_ty(d, "p", "Hub");
    let str_ty = class_ty(d, "java.lang", "String");
    let err = Type::new_error(d);

    let (_, pick_args) = call_args(&ctx, "pick");
    let (_, same_args) = call_args(&ctx, "same");
    ctx.in_progress
        .expr_tys
        .insert(pick_args[0], InferTy::Resolved(err));
    ctx.in_progress
        .expr_tys
        .insert(same_args[0], InferTy::Resolved(err));

    let pick_names = super::all_member_names(d, hub_tid, "pick");
    let sel_pick = CallSelection::of_call(
        &ctx,
        &pick_names,
        &[InferTy::Resolved(err)],
        &pick_args,
        false,
        Some(hub_ty),
        &[],
    );
    assert!(sel_pick.undecided);
    assert_eq!(
        sel_pick.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        ctx.error_ty()
    );
    assert_eq!(sel_pick.applicable().0, Phase::Strict);
    assert_eq!(sel_pick.applicable().1.len(), 2);

    let same_names = super::all_member_names(d, hub_tid, "same");
    let sel_same = CallSelection::of_call(
        &ctx,
        &same_names,
        &[InferTy::Resolved(err)],
        &same_args,
        false,
        Some(hub_ty),
        &[],
    );
    assert!(!sel_same.undecided);
    assert_eq!(
        sel_same.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );

    // Once `pick`'s argument resolves to String, selection decides String pick(String).
    ctx.in_progress
        .expr_tys
        .insert(pick_args[0], InferTy::Resolved(str_ty));
    let sel_resolved = CallSelection::of_call(
        &ctx,
        &pick_names,
        &[InferTy::Resolved(str_ty)],
        &pick_args,
        false,
        Some(hub_ty),
        &[],
    );
    assert!(!sel_resolved.undecided);
    assert!(sel_resolved.has_unique_most_specific());
    assert_eq!(
        sel_resolved.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );
}

#[test]
fn undecided_with_void_vs_value_overloads_and_multi_argument_partial_errors() {
    let body = "\
package p;
public class T {
    void m(Object a, Object b) {
        pair(a, b);
    }
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "pair");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let err = Type::new_error(d);

    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(str_ty));
    ctx.in_progress
        .expr_tys
        .insert(args[1], InferTy::Resolved(err));

    // void pair(String, String) vs String pair(String, Integer) with pair("ok", err) -> undecided!
    let c_void = make_candidate(
        synthetic_member(d, "MV", 0),
        "pair",
        vec![str_ty, str_ty],
        unit_ty(d),
    );
    let c_str = make_candidate(
        synthetic_member(d, "MV", 1),
        "pair",
        vec![str_ty, int_obj],
        str_ty,
    );
    assert!(undecided(
        &ctx,
        &[c_void.clone(), c_str],
        &[str_ty, err],
        &args,
        &[]
    ));

    // void pair(String, String) vs String pair(Integer, Object) with pair("ok", err):
    // First arg is known String, which rules out pair(Integer, Object)! Only c_void is invocable -> decided (false)!
    let c_ruled_out = make_candidate(
        synthetic_member(d, "MV", 2),
        "pair",
        vec![int_obj, obj_ty],
        str_ty,
    );
    assert!(!undecided(
        &ctx,
        &[c_void, c_ruled_out],
        &[str_ty, err],
        &args,
        &[]
    ));
}

#[test]
fn undecided_handles_primitive_widening_and_boxing_certainty_boundaries() {
    let body = "package p; public class T { void m(Object x) { mix(x, 1); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "mix");

    let int_t = prim_ty(d, PrimitiveType::Int);
    let long_t = prim_ty(d, PrimitiveType::Long);
    let boxed_int = class_ty(d, "java.lang", "Integer");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let str_ty = class_ty(d, "java.lang", "String");
    let err = Type::new_error(d);

    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));
    ctx.in_progress
        .expr_tys
        .insert(args[1], InferTy::Resolved(int_t));

    // String mix(Object, long) [certain in Strict] vs Integer mix(Object, Integer) [only Loose] -> decided!
    let c_obj_long = make_candidate(
        synthetic_member(d, "PB", 0),
        "mix",
        vec![obj_ty, long_t],
        str_ty,
    );
    let c_obj_boxed = make_candidate(
        synthetic_member(d, "PB", 1),
        "mix",
        vec![obj_ty, boxed_int],
        boxed_int,
    );
    assert!(!undecided(
        &ctx,
        &[c_obj_long.clone(), c_obj_boxed.clone()],
        &[err, int_t],
        &args,
        &[]
    ));

    // String mix(Object, long) [certain in Strict] vs Integer mix(Object, int) [also certain in Strict] ->
    // BOTH are certain in Strict, so invocable == certain -> decided (false)!
    let c_obj_int = make_candidate(
        synthetic_member(d, "PB", 2),
        "mix",
        vec![obj_ty, int_t],
        boxed_int,
    );
    assert!(!undecided(
        &ctx,
        &[c_obj_long, c_obj_int],
        &[err, int_t],
        &args,
        &[]
    ));

    // String mix(String, Integer) [not certain in Loose] vs Integer mix(Object, Integer) [certain in Loose] ->
    // Neither applies in Strict; in Loose invocable = {0, 1}, certain = {1} -> undecided (true)!
    let c_str_boxed = make_candidate(
        synthetic_member(d, "PB", 3),
        "mix",
        vec![str_ty, boxed_int],
        str_ty,
    );
    assert!(undecided(
        &ctx,
        &[c_str_boxed, c_obj_boxed],
        &[err, int_t],
        &args,
        &[]
    ));
}

#[test]
fn undecided_with_three_candidates_across_all_three_phases() {
    let body = "package p; public class T { void m(Object x) { tri(x, 1); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "tri");

    let int_t = prim_ty(d, PrimitiveType::Int);
    let long_t = prim_ty(d, PrimitiveType::Long);
    let boxed_int = class_ty(d, "java.lang", "Integer");
    let str_ty = class_ty(d, "java.lang", "String");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let dbl_ty = class_ty(d, "java.lang", "Double");
    let err = Type::new_error(d);

    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));
    ctx.in_progress
        .expr_tys
        .insert(args[1], InferTy::Resolved(int_t));

    // Phase 1: String tri(String, int) [uncertain]
    // Phase 2: Integer tri(Integer, Integer) [uncertain]
    // Phase 3: Double tri(Object...) [certain in Variable]
    // All three become invocable before certainty hits in Variable -> undecided (true)!
    let c1 = make_candidate(
        synthetic_member(d, "T3", 0),
        "tri",
        vec![str_ty, int_t],
        str_ty,
    );
    let c2 = make_candidate(
        synthetic_member(d, "T3", 1),
        "tri",
        vec![boxed_int, boxed_int],
        boxed_int,
    );
    let c3 = varargs_candidate(
        synthetic_member(d, "T3", 2),
        "tri",
        vec![array_ty(d, obj_ty)],
        dbl_ty,
    );
    assert!(undecided(
        &ctx,
        &[c1.clone(), c2.clone(), c3.clone()],
        &[err, int_t],
        &args,
        &[]
    ));

    // If all three return String, fast path returns false immediately.
    let c2_same = make_candidate(
        synthetic_member(d, "T3", 3),
        "tri",
        vec![boxed_int, boxed_int],
        str_ty,
    );
    let c3_same = varargs_candidate(
        synthetic_member(d, "T3", 4),
        "tri",
        vec![array_ty(d, obj_ty)],
        str_ty,
    );
    assert!(!undecided(
        &ctx,
        &[c1, c2_same, c3_same],
        &[err, int_t],
        &args,
        &[]
    ));

    // When certainty hits in Phase::Loose (`String tri(Object, long)` certain, while `c2` is not
    // invocable in Loose and `c3` is only in Variable), search stops in Loose -> decided (false)!
    let c1_cert = make_candidate(
        synthetic_member(d, "T3", 5),
        "tri",
        vec![obj_ty, long_t],
        str_ty,
    );
    let c2_inapp = make_candidate(
        synthetic_member(d, "T3", 6),
        "tri",
        vec![str_ty, str_ty],
        boxed_int,
    );
    assert!(!undecided(
        &ctx,
        &[c1_cert, c2_inapp, c3],
        &[err, int_t],
        &args,
        &[]
    ));
}

#[test]
fn undecided_handles_switch_expression_with_unresolved_arm() {
    let body = "\
package p;
public class T {
    void m(int k, Object x) {
        sw(switch (k) { case 1 -> x; default -> \"ok\"; });
    }
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "sw");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let err = Type::new_error(d);

    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::LocalRef(_) => {
                ctx.in_progress.expr_tys.insert(id, InferTy::Resolved(err));
            }
            Expr::Literal(_) => {
                ctx.in_progress
                    .expr_tys
                    .insert(id, InferTy::Resolved(str_ty));
            }
            _ => {}
        }
    }

    let c_str = make_candidate(synthetic_member(d, "Sw", 0), "sw", vec![str_ty], str_ty);
    let c_int = make_candidate(synthetic_member(d, "Sw", 1), "sw", vec![int_obj], int_obj);
    assert!(undecided(
        &ctx,
        &[c_str.clone(), c_int.clone()],
        &[err],
        &args,
        &[]
    ));

    // Selection's invocation_type reflects undecided on the switch argument.
    let sel = CallSelection::among(&ctx, vec![c_str.clone(), c_int], &[err], &args);
    assert!(sel.undecided);
    assert_eq!(
        sel.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        ctx.error_ty()
    );

    // When every arm resolves to String, undecided becomes false.
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        if matches!(expr, Expr::LocalRef(_)) {
            ctx.in_progress
                .expr_tys
                .insert(id, InferTy::Resolved(str_ty));
        }
    }
    let c_int2 = make_candidate(synthetic_member(d, "Sw", 2), "sw", vec![int_obj], int_obj);
    assert!(!undecided(&ctx, &[c_str, c_int2], &[str_ty], &args, &[]));
}

#[test]
fn undecided_handles_generic_unbounded_certainty_vs_bounded_uncertainty() {
    let body = "package p; public class T { void m(Object x) { gen(x); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "gen");

    let num_ty = class_ty(d, "java.lang", "Number");
    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let err = Type::new_error(d);
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));

    // <T> String gen(T x) [unbounded: certain in Strict!] vs <U extends Number> Integer gen(U x) [uncertain!].
    let o1 = synthetic_owner(d, "GenUnb");
    let t1 = type_param_ty(d, o1, 0);
    let c_unb = generic_candidate(
        synthetic_member(d, "GU", 0),
        "gen",
        o1,
        &["T"],
        vec![vec![]],
        vec![t1],
        str_ty,
    );

    let o2 = synthetic_owner(d, "GenBnd");
    let t2 = type_param_ty(d, o2, 0);
    let c_bnd = generic_candidate(
        synthetic_member(d, "GU", 1),
        "gen",
        o2,
        &["U"],
        vec![vec![num_ty]],
        vec![t2],
        int_obj,
    );

    // Both are invocable in Strict with `err`, only `c_unb` is certain -> undecided (true)!
    assert!(undecided(&ctx, &[c_unb.clone(), c_bnd], &[err], &args, &[]));

    // <T> String gen(T x) [certain in Strict] vs Integer gen(int a, int b) [wrong arity]:
    // Only c_unb is invocable and it is certain -> decided (false)!
    let c_arity2 = make_candidate(
        synthetic_member(d, "GU", 2),
        "gen",
        vec![
            prim_ty(d, PrimitiveType::Int),
            prim_ty(d, PrimitiveType::Int),
        ],
        int_obj,
    );
    assert!(!undecided(&ctx, &[c_unb, c_arity2], &[err], &args, &[]));
}

#[test]
fn undecided_handles_zero_invocable_candidates_and_type_arg_fit_exclusions() {
    let body = "package p; public class T { void m(Object x) { f(x); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let err = Type::new_error(d);
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));

    // When NO candidate is invocable (wrong arity for both), undecided is false!
    let c_a2 = make_candidate(
        synthetic_member(d, "ZI", 0),
        "f",
        vec![str_ty, str_ty],
        str_ty,
    );
    let c_b2 = make_candidate(
        synthetic_member(d, "ZI", 1),
        "f",
        vec![int_obj, int_obj],
        int_obj,
    );
    assert!(!undecided(&ctx, &[c_a2, c_b2], &[err], &args, &[]));

    // When one of two 1-arg candidates fails TypeArgFit, only the fitting one is invocable -> decided (false)!
    let c_fit = make_candidate(synthetic_member(d, "ZI", 2), "f", vec![str_ty], str_ty);
    let mut c_bad_fit = make_candidate(synthetic_member(d, "ZI", 3), "f", vec![int_obj], int_obj);
    c_bad_fit.type_arg_fit = vlie_inference_context::state::TypeArgFit::OutsideBounds;
    assert!(!undecided(
        &ctx,
        &[c_fit.clone(), c_bad_fit.clone()],
        &[err],
        &args,
        &[]
    ));

    let sel = CallSelection::among(&ctx, vec![c_fit, c_bad_fit], &[err], &args);
    assert!(!sel.undecided);
    assert_eq!(
        sel.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );
}

#[test]
fn invocation_type_with_of_candidates_handles_unresolved_var_vs_resolved_error() {
    let body = "package p; public class T { void m(Object x) { f(x); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let err = Type::new_error(d);

    let c_str = make_candidate(synthetic_member(d, "OC", 0), "f", vec![str_ty], str_ty);
    let c_int = make_candidate(synthetic_member(d, "OC", 1), "f", vec![int_obj], int_obj);

    // When arg expr_ty is Resolved(Error), of_candidates marks undecided and masks invocation_type.
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));
    let sel_err = CallSelection::of_candidates(
        &ctx,
        vec![c_str.clone(), c_int.clone()],
        &[InferTy::Resolved(err)],
        &args,
        &[],
    );
    assert!(sel_err.undecided);
    assert_eq!(
        sel_err.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        ctx.error_ty()
    );

    // When arg expr_ty is InferTy::Var (unsolved variable, not an error), undecided stays false.
    let var_ty = ctx.table.fresh_var();
    ctx.in_progress.expr_tys.insert(args[0], var_ty.clone());
    let sel_var = CallSelection::of_candidates(&ctx, vec![c_str, c_int], &[var_ty], &args, &[]);
    assert!(!sel_var.undecided);
    assert_eq!(
        sel_var.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        InferTy::Resolved(str_ty)
    );
}

#[test]
fn undecided_with_inaccessible_only_fallback_computes_over_full_candidate_list() {
    let body = "package p; public class T { void m(Object x) { f(x); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let err = Type::new_error(d);
    ctx.in_progress
        .expr_tys
        .insert(args[0], InferTy::Resolved(err));

    // Two inaccessible 1-arg overloads with differing results + one accessible 2-arg overload (inapplicable).
    // No accessible candidate applies, so CallSelection falls back to full list -> undecided = true!
    let mut priv_str = make_candidate(synthetic_member(d, "FB", 0), "f", vec![str_ty], str_ty);
    priv_str.accessible = false;
    let mut priv_int = make_candidate(synthetic_member(d, "FB", 1), "f", vec![int_obj], int_obj);
    priv_int.accessible = false;
    let pub_two = make_candidate(
        synthetic_member(d, "FB", 2),
        "f",
        vec![str_ty, str_ty],
        unit_ty(d),
    );

    let sel = CallSelection::among(&ctx, vec![priv_str, priv_int, pub_two], &[err], &args);
    assert!(!sel.chose_accessible());
    assert!(sel.undecided);
    assert_eq!(
        sel.invocation_type(&ctx, InferTy::Resolved(str_ty)),
        ctx.error_ty()
    );
}
