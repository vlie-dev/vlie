// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `is_applicable`, `applicable_by_phase`, `candidate_param_lists`,
//! and `CallSelectionOps::{of_call, of_candidates, among}`.

use vlie_hir_queries::Expr;
use vlie_inference_context::state::{CallSelection, Phase, TypeArgFit};
use vlie_inference_overload_applicability::overload_selection::{
    CallSelectionOps as _, applicable_by_phase, candidate_param_lists, is_applicable,
};
use vlie_inference_receiver_lookup::overload_inputs::Potential;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg};

use super::{
    all_member_names, call_args, class_ty, generic_candidate, generic_class_ty, java_setup,
    member_name, synthetic_member, synthetic_owner, type_param_ty, varargs_candidate,
};
use crate::common::{
    array_ty, context_for, find_expr, make_candidate, prim_ty, resolve_class, unit_ty,
};

const HOST: &str = "package host; public class Host { public void host() {} }";

#[test]
fn strict_phase_accepts_subtyping_and_primitive_widening_but_forbids_boxing_and_narrowing() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let obj = class_ty(d, "java.lang", "Object");
    let cs = class_ty(d, "java.lang", "CharSequence");
    let str_ty = class_ty(d, "java.lang", "String");
    let num = class_ty(d, "java.lang", "Number");
    let boxed_int = class_ty(d, "java.lang", "Integer");
    let boxed_long = class_ty(d, "java.lang", "Long");

    let byte_t = prim_ty(d, PrimitiveType::Byte);
    let short_t = prim_ty(d, PrimitiveType::Short);
    let char_t = prim_ty(d, PrimitiveType::Char);
    let int_t = prim_ty(d, PrimitiveType::Int);
    let long_t = prim_ty(d, PrimitiveType::Long);
    let float_t = prim_ty(d, PrimitiveType::Float);
    let double_t = prim_ty(d, PrimitiveType::Double);
    let bool_t = prim_ty(d, PrimitiveType::Boolean);

    let cand = |param| make_candidate(synthetic_member(d, "S", 0), "m", vec![param], unit_ty(d));

    // Reference exact and subtype matches.
    assert!(is_applicable(
        &ctx,
        &cand(str_ty),
        &[str_ty],
        &[],
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &cand(cs),
        &[str_ty],
        &[],
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &cand(obj),
        &[str_ty],
        &[],
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &cand(num),
        &[boxed_int],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &cand(str_ty),
        &[obj],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &cand(boxed_long),
        &[boxed_int],
        &[],
        Phase::Strict
    ));

    // Nullability is ignored in Java applicability.
    let nullable_str = str_ty.with_top_nullability(d, Nullability::Nullable);
    let notnull_str = str_ty.with_top_nullability(d, Nullability::NotNull);
    assert!(is_applicable(
        &ctx,
        &cand(notnull_str),
        &[nullable_str],
        &[],
        Phase::Strict
    ));

    // Primitive widening chain: byte -> short -> int -> long -> float -> double; char -> int -> ...
    for (from, to) in [
        (byte_t, byte_t),
        (byte_t, short_t),
        (byte_t, int_t),
        (byte_t, long_t),
        (byte_t, float_t),
        (byte_t, double_t),
        (short_t, int_t),
        (short_t, long_t),
        (short_t, double_t),
        (char_t, int_t),
        (char_t, long_t),
        (char_t, float_t),
        (char_t, double_t),
        (int_t, long_t),
        (int_t, float_t),
        (int_t, double_t),
        (long_t, float_t),
        (long_t, double_t),
        (float_t, double_t),
        (bool_t, bool_t),
    ] {
        assert!(
            is_applicable(&ctx, &cand(to), &[from], &[], Phase::Strict),
            "strict widening {from:?} -> {to:?}"
        );
    }

    // Primitive narrowing and invalid byte/short/char conversions fail strict.
    for (from, to) in [
        (double_t, float_t),
        (float_t, long_t),
        (long_t, int_t),
        (int_t, short_t),
        (short_t, byte_t),
        (byte_t, char_t),
        (short_t, char_t),
        (char_t, short_t),
        (char_t, byte_t),
        (bool_t, int_t),
        (int_t, bool_t),
    ] {
        assert!(
            !is_applicable(&ctx, &cand(to), &[from], &[], Phase::Strict),
            "strict must reject {from:?} -> {to:?}"
        );
    }

    // Boxing and unboxing are strictly forbidden in Phase 1.
    for (from, to) in [
        (int_t, boxed_int),
        (int_t, num),
        (int_t, obj),
        (boxed_int, int_t),
        (boxed_int, long_t),
        (boxed_int, double_t),
        (bool_t, class_ty(d, "java.lang", "Boolean")),
        (class_ty(d, "java.lang", "Boolean"), bool_t),
    ] {
        assert!(
            !is_applicable(&ctx, &cand(to), &[from], &[], Phase::Strict),
            "strict must forbid boxing/unboxing {from:?} -> {to:?}"
        );
    }

    // Wrong arity is rejected.
    assert!(!is_applicable(&ctx, &cand(int_t), &[], &[], Phase::Strict));
    assert!(!is_applicable(
        &ctx,
        &cand(int_t),
        &[int_t, int_t],
        &[],
        Phase::Strict
    ));
}

#[test]
fn loose_phase_allows_boxing_and_unboxing_while_rejecting_mismatched_conversions() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let obj = class_ty(d, "java.lang", "Object");
    let num = class_ty(d, "java.lang", "Number");
    let boxed_int = class_ty(d, "java.lang", "Integer");
    let boxed_long = class_ty(d, "java.lang", "Long");
    let boxed_byte = class_ty(d, "java.lang", "Byte");
    let boxed_char = class_ty(d, "java.lang", "Character");
    let boxed_bool = class_ty(d, "java.lang", "Boolean");
    let int_t = prim_ty(d, PrimitiveType::Int);
    let long_t = prim_ty(d, PrimitiveType::Long);
    let double_t = prim_ty(d, PrimitiveType::Double);
    let short_t = prim_ty(d, PrimitiveType::Short);
    let bool_t = prim_ty(d, PrimitiveType::Boolean);

    let cand = |param| make_candidate(synthetic_member(d, "L", 0), "m", vec![param], unit_ty(d));

    for (from, to) in [
        (int_t, boxed_int),
        (int_t, num),
        (int_t, obj),
        (bool_t, boxed_bool),
        (bool_t, obj),
        (boxed_int, int_t),
        (boxed_int, long_t),
        (boxed_int, double_t),
        (boxed_byte, int_t),
        (boxed_char, int_t),
        (boxed_bool, bool_t),
    ] {
        assert!(
            is_applicable(&ctx, &cand(to), &[from], &[], Phase::Loose),
            "loose accepts {from:?} -> {to:?}"
        );
    }

    for (from, to) in [
        (int_t, boxed_long),
        (short_t, boxed_int),
        (boxed_long, int_t),
        (boxed_int, short_t),
        (boxed_bool, int_t),
        (class_ty(d, "java.lang", "String"), int_t),
    ] {
        assert!(
            !is_applicable(&ctx, &cand(to), &[from], &[], Phase::Loose),
            "loose rejects {from:?} -> {to:?}"
        );
    }
}

#[test]
fn variable_phase_handles_varargs_fixed_and_expanded_invocations() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let int_t = prim_ty(d, PrimitiveType::Int);
    let byte_t = prim_ty(d, PrimitiveType::Byte);
    let boxed_int = class_ty(d, "java.lang", "Integer");

    let str_varargs = varargs_candidate(
        synthetic_member(d, "V", 0),
        "v",
        vec![int_t, array_ty(d, str_ty)],
        unit_ty(d),
    );
    let int_varargs = varargs_candidate(
        synthetic_member(d, "V", 1),
        "nums",
        vec![array_ty(d, int_t)],
        unit_ty(d),
    );
    let obj_varargs = varargs_candidate(
        synthetic_member(d, "V", 2),
        "any",
        vec![array_ty(d, obj_ty)],
        unit_ty(d),
    );

    // Fixed-arity passing an array works in Strict and Loose.
    assert!(is_applicable(
        &ctx,
        &str_varargs,
        &[int_t, array_ty(d, str_ty)],
        &[],
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &str_varargs,
        &[boxed_int, array_ty(d, str_ty)],
        &[],
        Phase::Loose
    ));
    assert!(!is_applicable(
        &ctx,
        &str_varargs,
        &[boxed_int, array_ty(d, str_ty)],
        &[],
        Phase::Strict
    ));

    // Expanded varargs does NOT apply in Strict or Loose, only in Variable.
    assert!(!is_applicable(
        &ctx,
        &str_varargs,
        &[int_t],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &str_varargs,
        &[int_t],
        &[],
        Phase::Loose
    ));
    assert!(is_applicable(
        &ctx,
        &str_varargs,
        &[int_t],
        &[],
        Phase::Variable
    ));
    assert!(is_applicable(
        &ctx,
        &str_varargs,
        &[int_t, str_ty],
        &[],
        Phase::Variable
    ));
    assert!(is_applicable(
        &ctx,
        &str_varargs,
        &[int_t, str_ty, str_ty, str_ty],
        &[],
        Phase::Variable
    ));
    assert!(is_applicable(
        &ctx,
        &str_varargs,
        &[boxed_int, str_ty],
        &[],
        Phase::Variable
    ));
    assert!(!is_applicable(
        &ctx,
        &str_varargs,
        &[],
        &[],
        Phase::Variable
    ));
    assert!(!is_applicable(
        &ctx,
        &str_varargs,
        &[int_t, str_ty, int_t],
        &[],
        Phase::Variable
    ));

    // Primitive varargs widens bytes and unboxes Integer in Variable phase.
    assert!(is_applicable(&ctx, &int_varargs, &[], &[], Phase::Variable));
    assert!(is_applicable(
        &ctx,
        &int_varargs,
        &[byte_t, int_t, boxed_int],
        &[],
        Phase::Variable
    ));
    assert!(!is_applicable(
        &ctx,
        &int_varargs,
        &[str_ty],
        &[],
        Phase::Variable
    ));

    // Object... boxes primitives in Variable phase.
    assert!(is_applicable(
        &ctx,
        &obj_varargs,
        &[int_t, str_ty, byte_t],
        &[],
        Phase::Variable
    ));
}

#[test]
fn type_arg_fit_failures_reject_candidate_in_every_phase() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);
    let str_ty = class_ty(d, "java.lang", "String");

    let mut outside = make_candidate(synthetic_member(d, "F", 0), "m", vec![str_ty], unit_ty(d));
    outside.type_arg_fit = TypeArgFit::OutsideBounds;

    let mut wrong_count =
        make_candidate(synthetic_member(d, "F", 1), "m", vec![str_ty], unit_ty(d));
    wrong_count.type_arg_fit = TypeArgFit::WrongCount;

    for phase in [Phase::Strict, Phase::Loose, Phase::Variable] {
        assert!(!is_applicable(&ctx, &outside, &[str_ty], &[], phase));
        assert!(!is_applicable(&ctx, &wrong_count, &[str_ty], &[], phase));
    }
}

#[test]
fn signature_polymorphic_varargs_checks_strict_phase_void_and_callbacks() {
    let body = "\
package p;
public class Caller {
    void m() {
        invoke(1, \"a\");
        invoke(() -> {});
        invoke(Caller::helper);
    }
    static void helper() {}
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let obj_arr = array_ty(d, class_ty(d, "java.lang", "Object"));
    let mut sig_poly = varargs_candidate(
        synthetic_member(d, "MH", 0),
        "invoke",
        vec![obj_arr],
        class_ty(d, "java.lang", "Object"),
    );
    sig_poly.polymorphic_signature = true;

    let int_t = prim_ty(d, PrimitiveType::Int);
    let str_ty = class_ty(d, "java.lang", "String");
    let void_t = unit_ty(d);

    // Arbitrary standalone args apply ONLY in Strict.
    assert!(is_applicable(&ctx, &sig_poly, &[], &[], Phase::Strict));
    assert!(is_applicable(
        &ctx,
        &sig_poly,
        &[int_t, str_ty],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &sig_poly,
        &[int_t, str_ty],
        &[],
        Phase::Loose
    ));
    assert!(!is_applicable(
        &ctx,
        &sig_poly,
        &[int_t, str_ty],
        &[],
        Phase::Variable
    ));

    // Void argument is rejected even in Strict.
    assert!(!is_applicable(
        &ctx,
        &sig_poly,
        &[void_t],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &sig_poly,
        &[int_t, void_t],
        &[],
        Phase::Strict
    ));

    // Lambda and method reference arguments are rejected.
    let lambda_expr = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let mref_expr = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert!(!is_applicable(
        &ctx,
        &sig_poly,
        &[Type::new_error(d)],
        &[lambda_expr],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &sig_poly,
        &[Type::new_error(d)],
        &[mref_expr],
        Phase::Strict
    ));

    // Non-varargs polymorphic_signature falls through to normal Object[] matching.
    let mut non_varargs_poly = make_candidate(
        synthetic_member(d, "MH", 1),
        "invokeExact",
        vec![obj_arr],
        class_ty(d, "java.lang", "Object"),
    );
    non_varargs_poly.polymorphic_signature = true;
    assert!(is_applicable(
        &ctx,
        &non_varargs_poly,
        &[obj_arr],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &non_varargs_poly,
        &[int_t, str_ty],
        &[],
        Phase::Strict
    ));
}

#[test]
fn generic_candidates_solve_bounds_and_reject_contradictory_or_out_of_bound_args() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let num_ty = class_ty(d, "java.lang", "Number");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let dbl_obj = class_ty(d, "java.lang", "Double");
    let int_t = prim_ty(d, PrimitiveType::Int);

    // <T> T id(T x)
    let o1 = synthetic_owner(d, "GenId");
    let t1 = type_param_ty(d, o1, 0);
    let id_cand = generic_candidate(
        synthetic_member(d, "G", 0),
        "id",
        o1,
        &["T"],
        vec![vec![]],
        vec![t1],
        t1,
    );
    assert!(is_applicable(&ctx, &id_cand, &[str_ty], &[], Phase::Strict));
    assert!(!is_applicable(&ctx, &id_cand, &[int_t], &[], Phase::Strict));
    assert!(is_applicable(&ctx, &id_cand, &[int_t], &[], Phase::Loose));

    // <T extends Number> T bounded(T x)
    let o2 = synthetic_owner(d, "GenBound");
    let t2 = type_param_ty(d, o2, 0);
    let bounded = generic_candidate(
        synthetic_member(d, "G", 1),
        "bounded",
        o2,
        &["T"],
        vec![vec![num_ty]],
        vec![t2],
        t2,
    );
    assert!(is_applicable(
        &ctx,
        &bounded,
        &[int_obj],
        &[],
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &bounded,
        &[dbl_obj],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &bounded,
        &[str_ty],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(&ctx, &bounded, &[str_ty], &[], Phase::Loose));

    // <T> void sameList(List<T> a, List<T> b)
    let o3 = synthetic_owner(d, "GenList");
    let t3 = type_param_ty(d, o3, 0);
    let list_t = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(t3)]);
    let same_list = generic_candidate(
        synthetic_member(d, "G", 2),
        "sameList",
        o3,
        &["T"],
        vec![vec![]],
        vec![list_t, list_t],
        unit_ty(d),
    );
    let list_str = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(str_ty)]);
    let list_int = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(int_obj)]);
    assert!(is_applicable(
        &ctx,
        &same_list,
        &[list_str, list_str],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &same_list,
        &[list_str, list_int],
        &[],
        Phase::Strict
    ));

    // <T extends Number> void readCov(List<? extends T> xs)
    let o4 = synthetic_owner(d, "GenCov");
    let t4 = type_param_ty(d, o4, 0);
    let list_ext_t = generic_class_ty(d, "java.util", "List", &[TypeArg::Covariant(t4)]);
    let read_cov = generic_candidate(
        synthetic_member(d, "G", 3),
        "readCov",
        o4,
        &["T"],
        vec![vec![num_ty]],
        vec![list_ext_t],
        unit_ty(d),
    );
    assert!(is_applicable(
        &ctx,
        &read_cov,
        &[list_int],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &read_cov,
        &[list_str],
        &[],
        Phase::Strict
    ));
}

#[test]
fn rigid_enclosing_type_variable_rejects_unrelated_concrete_args_while_accepting_itself() {
    let body = "\
package p;
import java.lang.String;
public class Box<E> {
    public void take(E e) {}
    public void takeArr(E... es) {}
    public void test(E val) {
        take(val);
    }
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let box_tid = resolve_class(d, "p", "Box");
    let ctx = context_for(
        d,
        sf,
        0,
        crate::common::member_index_named(d, box_tid, "test"),
    );

    let e_tp = type_param_ty(d, box_tid, 0);
    let str_ty = class_ty(d, "java.lang", "String");
    let int_t = prim_ty(d, PrimitiveType::Int);

    let take_cand = make_candidate(
        member_name(d, box_tid, "take"),
        "take",
        vec![e_tp],
        unit_ty(d),
    );
    let take_arr = varargs_candidate(
        member_name(d, box_tid, "takeArr"),
        "takeArr",
        vec![array_ty(d, e_tp)],
        unit_ty(d),
    );

    assert!(is_applicable(&ctx, &take_cand, &[e_tp], &[], Phase::Strict));
    assert!(!is_applicable(
        &ctx,
        &take_cand,
        &[str_ty],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &take_cand,
        &[str_ty],
        &[],
        Phase::Loose
    ));
    assert!(!is_applicable(
        &ctx,
        &take_cand,
        &[int_t],
        &[],
        Phase::Loose
    ));

    assert!(is_applicable(
        &ctx,
        &take_arr,
        &[e_tp, e_tp],
        &[],
        Phase::Variable
    ));
    assert!(!is_applicable(
        &ctx,
        &take_arr,
        &[int_t],
        &[],
        Phase::Variable
    ));
    assert!(!is_applicable(
        &ctx,
        &take_arr,
        &[str_ty],
        &[],
        Phase::Variable
    ));
}

#[test]
fn captured_arguments_keep_wildcard_captures_distinct_and_constructors_stay_uncaptured() {
    let defs = "\
package p;
import java.util.List;
public class Holder<T> {
    public Holder(List<T> items) {}
    public void acceptList(List<?> xs) {}
    public void acceptStrList(List<String> xs) {}
}
";
    let (db, sf) = java_setup(&[defs], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let list_star = generic_class_ty(d, "java.util", "List", &[TypeArg::Star]);
    let list_str = generic_class_ty(
        d,
        "java.util",
        "List",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );

    // List<?> fits List<?>, does NOT fit List<String>.
    let c_wild = make_candidate(
        synthetic_member(d, "C", 0),
        "w",
        vec![list_star],
        unit_ty(d),
    );
    let c_str = make_candidate(synthetic_member(d, "C", 1), "s", vec![list_str], unit_ty(d));
    assert!(is_applicable(
        &ctx,
        &c_wild,
        &[list_star],
        &[],
        Phase::Strict
    ));
    assert!(!is_applicable(
        &ctx,
        &c_str,
        &[list_star],
        &[],
        Phase::Strict
    ));

    // Two distinct List<?> arguments capture to distinct capture variables, so <T> m(List<T>, List<T>) fails.
    let o = synthetic_owner(d, "SameWild");
    let t = type_param_ty(d, o, 0);
    let list_t = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(t)]);
    let same = generic_candidate(
        synthetic_member(d, "C", 2),
        "same",
        o,
        &["T"],
        vec![vec![]],
        vec![list_t, list_t],
        unit_ty(d),
    );
    assert!(!is_applicable(
        &ctx,
        &same,
        &[list_star, list_star],
        &[],
        Phase::Strict
    ));

    // Constructor of a generic class keeps arguments uncaptured (ADR-0537).
    let holder_tid = resolve_class(d, "p", "Holder");
    let ctor_name = member_name(d, holder_tid, "<init>");
    let list_obj = generic_class_ty(
        d,
        "java.util",
        "List",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "Object"))],
    );
    let list_ext_obj = generic_class_ty(
        d,
        "java.util",
        "List",
        &[TypeArg::Covariant(class_ty(d, "java.lang", "Object"))],
    );
    let ctor_cand = make_candidate(
        ctor_name,
        "<init>",
        vec![list_ext_obj],
        class_ty(d, "p", "Holder"),
    );
    assert!(is_applicable(
        &ctx,
        &ctor_cand,
        &[list_star],
        &[],
        Phase::Strict
    ));
    assert!(is_applicable(
        &ctx,
        &ctor_cand,
        &[list_obj],
        &[],
        Phase::Strict
    ));
}

#[test]
fn applicable_by_phase_picks_earliest_winning_phase_and_respects_potential_mask() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let int_t = prim_ty(d, PrimitiveType::Int);
    let long_t = prim_ty(d, PrimitiveType::Long);
    let boxed_int = class_ty(d, "java.lang", "Integer");
    let obj_t = class_ty(d, "java.lang", "Object");

    let c_strict = make_candidate(
        synthetic_member(d, "P", 0),
        "strictLong",
        vec![long_t],
        unit_ty(d),
    );
    let c_loose = make_candidate(
        synthetic_member(d, "P", 1),
        "looseBoxed",
        vec![boxed_int],
        unit_ty(d),
    );
    let c_var = varargs_candidate(
        synthetic_member(d, "P", 2),
        "varObj",
        vec![array_ty(d, obj_t)],
        unit_ty(d),
    );

    // Strict wins over Loose and Variable.
    let all = vec![c_strict.clone(), c_loose.clone(), c_var.clone()];
    let (phase, winners) =
        applicable_by_phase(&ctx, &all, &[int_t], &[], &[]).expect("strict wins");
    assert_eq!(phase, Phase::Strict);
    assert_eq!(winners.len(), 1);
    assert_eq!(winners[0].method_name, "strictLong");

    // Without strict candidate, Loose wins over Variable.
    let loose_and_var = vec![c_loose.clone(), c_var.clone()];
    let (phase, winners) =
        applicable_by_phase(&ctx, &loose_and_var, &[int_t], &[], &[]).expect("loose wins");
    assert_eq!(phase, Phase::Loose);
    assert_eq!(winners.len(), 1);
    assert_eq!(winners[0].method_name, "looseBoxed");

    // With only varargs, Variable wins.
    let only_var = vec![c_var];
    let (phase, winners) =
        applicable_by_phase(&ctx, &only_var, &[int_t, int_t], &[], &[]).expect("var wins");
    assert_eq!(phase, Phase::Variable);
    assert_eq!(winners.len(), 1);

    // Mask excluding c_strict in fixed phases pushes selection to Loose.
    let mask = [
        Potential {
            fixed: false,
            variable: false,
        },
        Potential {
            fixed: true,
            variable: true,
        },
        Potential {
            fixed: false,
            variable: true,
        },
    ];
    let (phase, winners) =
        applicable_by_phase(&ctx, &all, &[int_t], &[], &mask).expect("masked loose");
    assert_eq!(phase, Phase::Loose);
    assert_eq!(winners[0].method_name, "looseBoxed");

    // Mask excluding everything in fixed phases pushes selection to Variable.
    let var_mask = [
        Potential {
            fixed: false,
            variable: false,
        },
        Potential {
            fixed: false,
            variable: false,
        },
        Potential {
            fixed: false,
            variable: true,
        },
    ];
    let (phase, winners) =
        applicable_by_phase(&ctx, &all, &[int_t], &[], &var_mask).expect("masked var");
    assert_eq!(phase, Phase::Variable);
    assert_eq!(winners[0].method_name, "varObj");

    // Incompatible arg returns None.
    let no_match = vec![c_strict, c_loose];
    assert!(
        applicable_by_phase(
            &ctx,
            &no_match,
            &[class_ty(d, "java.lang", "String")],
            &[],
            &[]
        )
        .is_none()
    );
}

#[test]
fn candidate_param_lists_substitutes_receiver_implicit_self_and_filters_non_callables() {
    let defs = "\
package p;
import java.lang.String;
public class Base<T> {
    public int field;
    public void put(T item) {}
    public T get() { return null; }
}
public class Sub extends Base<String> {
    public void work() { put(\"a\"); }
}
";
    let (db, sf) = java_setup(&[], defs);
    let d = db.db();
    let base_tid = resolve_class(d, "p", "Base");
    let sub_tid = resolve_class(d, "p", "Sub");
    let ctx = context_for(
        d,
        sf,
        1,
        crate::common::member_index_named(d, sub_tid, "work"),
    );

    let put_name = member_name(d, base_tid, "put");
    let field_name = member_name(d, base_tid, "field");
    let type_name = ResolvedName::Type(base_tid);
    let str_ty = class_ty(d, "java.lang", "String");
    let base_str = generic_class_ty(d, "p", "Base", &[TypeArg::Invariant(str_ty)]);

    // Implicit self substitutes Base<String>'s T -> String.
    let implicit =
        candidate_param_lists(&ctx, &[put_name.clone(), field_name, type_name], true, None);
    assert_eq!(
        implicit.len(),
        1,
        "non-callable field and type are filtered out"
    );
    assert_eq!(
        implicit[0].params[0].with_nullability_stripped(d),
        str_ty.with_nullability_stripped(d)
    );

    // Explicit receiver Base<String> substitutes T -> String.
    let via_recv =
        candidate_param_lists(&ctx, std::slice::from_ref(&put_name), false, Some(base_str));
    assert_eq!(via_recv.len(), 1);
    assert_eq!(
        via_recv[0].params[0].with_nullability_stripped(d),
        str_ty.with_nullability_stripped(d)
    );

    // Declared site (no implicit self, no receiver) preserves Base's type parameter T.
    let declared = candidate_param_lists(&ctx, &[put_name], false, None);
    assert_eq!(declared.len(), 1);
    assert_eq!(
        declared[0].params[0].with_nullability_stripped(d),
        type_param_ty(d, base_tid, 0).with_nullability_stripped(d)
    );
}

#[test]
fn call_selection_of_call_applies_explicit_type_args_and_literal_defaults() {
    let defs = "\
package p;
import java.lang.CharSequence;
import java.lang.String;
import java.lang.Integer;
import java.lang.Object;
public class Api {
    public <T extends CharSequence> T echo(T x) { return x; }
    public void over(int x) {}
    public void over(long x) {}
    public void over(double x) {}
    public void over(boolean... xs) {}
    public void plain(String s) {}
}
";
    let body = "\
package p;
public class Caller {
    void m(Api api) {
        api.over(1);
        api.over(1.0);
    }
}
";
    let (db, sf) = java_setup(&[defs], body);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);
    let api_tid = resolve_class(d, "p", "Api");
    let api_ty = class_ty(d, "p", "Api");
    let str_ty = class_ty(d, "java.lang", "String");
    let int_obj = class_ty(d, "java.lang", "Integer");

    // Explicit type arg <String> satisfies <T extends CharSequence>.
    let echo = all_member_names(d, api_tid, "echo");
    let sel_ok = CallSelection::of_call(
        &ctx,
        &echo,
        &[InferTy::Resolved(str_ty)],
        &[],
        false,
        Some(api_ty),
        &[str_ty],
    );
    assert!(sel_ok.best().is_some());
    assert!(sel_ok.has_unique_most_specific());

    // Explicit type arg <Integer> violates <T extends CharSequence> -> OutsideBounds -> None applies.
    let sel_bad_bound = CallSelection::of_call(
        &ctx,
        &echo,
        &[InferTy::Resolved(int_obj)],
        &[],
        false,
        Some(api_ty),
        &[int_obj],
    );
    assert!(sel_bad_bound.best().is_none());

    // Wrong explicit type arg count (<String, String> for <T>) -> WrongCount -> None applies.
    let sel_wrong_cnt = CallSelection::of_call(
        &ctx,
        &echo,
        &[InferTy::Resolved(str_ty)],
        &[],
        false,
        Some(api_ty),
        &[str_ty, str_ty],
    );
    assert!(sel_wrong_cnt.best().is_none());

    // Non-generic method ignores explicit type args (JLS 15.12.2.1).
    let plain = all_member_names(d, api_tid, "plain");
    let sel_ignored = CallSelection::of_call(
        &ctx,
        &plain,
        &[InferTy::Resolved(str_ty)],
        &[],
        false,
        Some(api_ty),
        &[int_obj],
    );
    assert!(sel_ignored.best().is_some());

    // Literal InferTy defaults select exact primitive overloads, not varargs or widening siblings.
    let over = all_member_names(d, api_tid, "over");
    let lists = candidate_param_lists(&ctx, &over, false, Some(api_ty));
    let sel_int_lit =
        CallSelection::of_candidates(&ctx, lists.clone(), &[InferTy::IntLiteral], &[], &[]);
    assert_eq!(
        sel_int_lit.best().expect("int wins").params[0],
        prim_ty(d, PrimitiveType::Int)
    );

    let sel_long_lit =
        CallSelection::of_candidates(&ctx, lists.clone(), &[InferTy::LongLiteral], &[], &[]);
    assert_eq!(
        sel_long_lit.best().expect("long wins").params[0],
        prim_ty(d, PrimitiveType::Long)
    );

    let sel_dbl_lit =
        CallSelection::of_candidates(&ctx, lists.clone(), &[InferTy::DoubleLiteral], &[], &[]);
    assert_eq!(
        sel_dbl_lit.best().expect("double wins").params[0],
        prim_ty(d, PrimitiveType::Double)
    );

    let sel_flt_lit = CallSelection::of_candidates(&ctx, lists, &[InferTy::FloatLiteral], &[], &[]);
    assert_eq!(
        sel_flt_lit.best().expect("float widens to double").params[0],
        prim_ty(d, PrimitiveType::Double)
    );
}

#[test]
fn call_selection_among_selects_strict_loose_and_variable_phases_cleanly() {
    let body = "\
package p;
public class Caller {
    void m() {
        f(1);
    }
}
";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);
    let (_, args) = call_args(&ctx, "f");

    let int_t = prim_ty(d, PrimitiveType::Int);
    let long_t = prim_ty(d, PrimitiveType::Long);
    let boxed_int = class_ty(d, "java.lang", "Integer");
    let obj_t = class_ty(d, "java.lang", "Object");

    let c_long = make_candidate(synthetic_member(d, "A", 0), "f", vec![long_t], long_t);
    let c_boxed = make_candidate(synthetic_member(d, "A", 1), "f", vec![boxed_int], boxed_int);
    let c_var = varargs_candidate(
        synthetic_member(d, "A", 2),
        "f",
        vec![array_ty(d, obj_t)],
        obj_t,
    );

    let sel1 = CallSelection::among(
        &ctx,
        vec![c_boxed.clone(), c_var.clone(), c_long],
        &[int_t],
        &args,
    );
    assert_eq!(sel1.applicable().0, Phase::Strict);
    assert_eq!(sel1.best().expect("strict").params[0], long_t);

    let sel2 = CallSelection::among(&ctx, vec![c_var.clone(), c_boxed], &[int_t], &args);
    assert_eq!(sel2.applicable().0, Phase::Loose);
    assert_eq!(sel2.best().expect("loose").params[0], boxed_int);

    let sel3 = CallSelection::among(&ctx, vec![c_var], &[int_t, int_t], &[]);
    assert_eq!(sel3.applicable().0, Phase::Variable);
    assert!(sel3.best().is_some());
}
