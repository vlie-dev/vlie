// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `more_specific`, `has_unique_most_specific`, tie-breaking,
//! `merge_abstracts`, and `CallSelectionOps` query/navigation methods.

use vlie_inference_context::state::{CallSelection, Candidate, Phase};
use vlie_inference_overload_applicability::overload_selection::{
    CallSelectionOps as _, candidate_param_lists, has_unique_most_specific, more_specific,
};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{PrimitiveType, TypeArg};

use super::{
    call_args, class_ty, generic_candidate, generic_class_ty, java_setup, member_name,
    synthetic_member, synthetic_owner, type_param_ty, varargs_candidate,
};
use crate::common::{
    array_ty, context_for, make_candidate, make_own_type_params, prim_ty, resolve_class, unit_ty,
};

const HOST: &str = "package host; public class Host { public void host() {} }";

#[test]
fn more_specific_orders_reference_subtypes_arrays_and_multi_param_signatures() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let obj = class_ty(d, "java.lang", "Object");
    let cs = class_ty(d, "java.lang", "CharSequence");
    let str_ty = class_ty(d, "java.lang", "String");
    let num = class_ty(d, "java.lang", "Number");
    let int_obj = class_ty(d, "java.lang", "Integer");
    let col_s = generic_class_ty(d, "java.util", "Collection", &[TypeArg::Invariant(str_ty)]);
    let list_s = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(str_ty)]);
    let arrlist_s = generic_class_ty(d, "java.util", "ArrayList", &[TypeArg::Invariant(str_ty)]);

    let c1 =
        |id: u32, params| make_candidate(synthetic_member(d, "R", id), "m", params, unit_ty(d));

    // Single-parameter subtyping chain.
    let c_str = c1(0, vec![str_ty]);
    let c_cs = c1(1, vec![cs]);
    let c_obj = c1(2, vec![obj]);
    let c_int = c1(3, vec![int_obj]);
    let c_num = c1(4, vec![num]);

    assert!(more_specific(&ctx, &c_str, &c_cs, Phase::Strict, &[]));
    assert!(more_specific(&ctx, &c_cs, &c_obj, Phase::Strict, &[]));
    assert!(more_specific(&ctx, &c_str, &c_obj, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_obj, &c_str, Phase::Strict, &[]));
    assert!(more_specific(&ctx, &c_int, &c_num, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_str, &c_int, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_int, &c_str, Phase::Strict, &[]));

    // Generic collection hierarchy.
    let c_al = c1(5, vec![arrlist_s]);
    let c_li = c1(6, vec![list_s]);
    let c_co = c1(7, vec![col_s]);
    assert!(more_specific(&ctx, &c_al, &c_li, Phase::Strict, &[]));
    assert!(more_specific(&ctx, &c_li, &c_co, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_co, &c_al, Phase::Strict, &[]));

    // Arrays: String[] < CharSequence[] < Object[] < Object; int[] < Object.
    let c_str_arr = c1(8, vec![array_ty(d, str_ty)]);
    let c_obj_arr = c1(9, vec![array_ty(d, obj)]);
    let c_int_arr = c1(10, vec![array_ty(d, prim_ty(d, PrimitiveType::Int))]);
    let c_lng_arr = c1(11, vec![array_ty(d, prim_ty(d, PrimitiveType::Long))]);
    assert!(more_specific(
        &ctx,
        &c_str_arr,
        &c_obj_arr,
        Phase::Strict,
        &[]
    ));
    assert!(more_specific(&ctx, &c_obj_arr, &c_obj, Phase::Strict, &[]));
    assert!(more_specific(&ctx, &c_int_arr, &c_obj, Phase::Strict, &[]));
    assert!(!more_specific(
        &ctx,
        &c_int_arr,
        &c_lng_arr,
        Phase::Strict,
        &[]
    ));

    // Multi-parameter pairwise dominance vs crossed incomparability.
    let c_si = c1(12, vec![str_ty, int_obj]);
    let c_on = c1(13, vec![obj, num]);
    let c_so = c1(14, vec![str_ty, obj]);
    let c_os = c1(15, vec![obj, str_ty]);
    assert!(more_specific(&ctx, &c_si, &c_on, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_on, &c_si, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_so, &c_os, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_os, &c_so, Phase::Strict, &[]));

    // Different fixed arities are incomparable.
    assert!(!more_specific(&ctx, &c_str, &c_si, Phase::Strict, &[]));
}

#[test]
fn more_specific_follows_java_primitive_widening_chain() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let chain = [
        PrimitiveType::Byte,
        PrimitiveType::Short,
        PrimitiveType::Int,
        PrimitiveType::Long,
        PrimitiveType::Float,
        PrimitiveType::Double,
    ];
    let cands: Vec<Candidate<'_>> = chain
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            make_candidate(
                synthetic_member(d, "P", i as u32),
                "m",
                vec![prim_ty(d, p)],
                unit_ty(d),
            )
        })
        .collect();

    for i in 0..cands.len() {
        for j in (i + 1)..cands.len() {
            assert!(
                more_specific(&ctx, &cands[i], &cands[j], Phase::Strict, &[]),
                "{:?} must be more specific than {:?}",
                chain[i],
                chain[j]
            );
            assert!(
                !more_specific(&ctx, &cands[j], &cands[i], Phase::Strict, &[]),
                "{:?} must not be more specific than {:?}",
                chain[j],
                chain[i]
            );
        }
    }

    let c_char = make_candidate(
        synthetic_member(d, "P", 99),
        "m",
        vec![prim_ty(d, PrimitiveType::Char)],
        unit_ty(d),
    );
    assert!(more_specific(&ctx, &c_char, &cands[2], Phase::Strict, &[]));
    assert!(more_specific(&ctx, &c_char, &cands[5], Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_char, &cands[0], Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &cands[0], &c_char, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_char, &cands[1], Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &cands[1], &c_char, Phase::Strict, &[]));
}

#[test]
fn more_specific_handles_generic_candidates_jls_18_5_4_and_rigid_params() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let obj = class_ty(d, "java.lang", "Object");
    let str_ty = class_ty(d, "java.lang", "String");
    let num = class_ty(d, "java.lang", "Number");

    let o_unb = synthetic_owner(d, "Unbounded");
    let t_unb = type_param_ty(d, o_unb, 0);
    let c_gen_t = generic_candidate(
        synthetic_member(d, "G", 0),
        "of",
        o_unb,
        &["T"],
        vec![vec![]],
        vec![t_unb],
        unit_ty(d),
    );

    let o_bnd = synthetic_owner(d, "Bounded");
    let t_bnd = type_param_ty(d, o_bnd, 0);
    let c_gen_num = generic_candidate(
        synthetic_member(d, "G", 2),
        "of",
        o_bnd,
        &["T"],
        vec![vec![num]],
        vec![t_bnd],
        unit_ty(d),
    );

    let c_str = make_candidate(synthetic_member(d, "G", 3), "of", vec![str_ty], unit_ty(d));
    let c_obj = make_candidate(synthetic_member(d, "G", 4), "of", vec![obj], unit_ty(d));

    // Concrete String beats <T> T; <T> T does NOT beat String.
    assert!(more_specific(&ctx, &c_str, &c_gen_t, Phase::Strict, &[]));
    assert!(!more_specific(&ctx, &c_gen_t, &c_str, Phase::Strict, &[]));

    // <T> T[] beats <T> T; <T> T does NOT beat <T> T[] (rigid unbounded T has only Object as bound).
    let gen_defs = "package p; import java.lang.Number; public class GenHost { public <T> void ofVal(T x) {} public <U> void ofArr(U[] x) {} public <N extends Number> void ofNum(N x) {} }";
    let (db_g, sf_g) = java_setup(&[gen_defs], HOST);
    let dg = db_g.db();
    let ctx_g = context_for(dg, sf_g, 0, 0);
    let gh = resolve_class(dg, "p", "GenHost");
    let c_real_t = candidate_param_lists(&ctx_g, &[member_name(dg, gh, "ofVal")], false, None)
        .pop()
        .expect("ofVal");
    let c_real_arr = candidate_param_lists(&ctx_g, &[member_name(dg, gh, "ofArr")], false, None)
        .pop()
        .expect("ofArr");
    let c_real_num = candidate_param_lists(&ctx_g, &[member_name(dg, gh, "ofNum")], false, None)
        .pop()
        .expect("ofNum");
    assert!(more_specific(
        &ctx_g,
        &c_real_arr,
        &c_real_t,
        Phase::Strict,
        &[]
    ));
    assert!(!more_specific(
        &ctx_g,
        &c_real_t,
        &c_real_arr,
        Phase::Strict,
        &[]
    ));

    // <T extends Number> T beats <U> U and Object; <U> U does NOT beat <T extends Number>.
    assert!(more_specific(
        &ctx_g,
        &c_real_num,
        &c_real_t,
        Phase::Strict,
        &[]
    ));
    assert!(!more_specific(
        &ctx_g,
        &c_real_t,
        &c_real_num,
        Phase::Strict,
        &[]
    ));
    assert!(more_specific(&ctx, &c_gen_num, &c_obj, Phase::Strict, &[]));

    // <T> List<T> beats <U> Collection<U>.
    let o_li = synthetic_owner(d, "GenLi");
    let t_li = type_param_ty(d, o_li, 0);
    let c_list_t = generic_candidate(
        synthetic_member(d, "G", 5),
        "walk",
        o_li,
        &["T"],
        vec![vec![]],
        vec![generic_class_ty(
            d,
            "java.util",
            "List",
            &[TypeArg::Invariant(t_li)],
        )],
        unit_ty(d),
    );
    let o_co = synthetic_owner(d, "GenCo");
    let t_co = type_param_ty(d, o_co, 0);
    let c_col_u = generic_candidate(
        synthetic_member(d, "G", 6),
        "walk",
        o_co,
        &["U"],
        vec![vec![]],
        vec![generic_class_ty(
            d,
            "java.util",
            "Collection",
            &[TypeArg::Invariant(t_co)],
        )],
        unit_ty(d),
    );
    assert!(more_specific(&ctx, &c_list_t, &c_col_u, Phase::Strict, &[]));
    assert!(!more_specific(
        &ctx,
        &c_col_u,
        &c_list_t,
        Phase::Strict,
        &[]
    ));

    // Synthetic combined owner using rigid_params (diamond constructor scenario).
    let defs =
        "package p; import java.lang.CharSequence; public class D<X extends CharSequence> {}";
    let (db2, sf2) = java_setup(&[defs], HOST);
    let d2 = db2.db();
    let ctx2 = context_for(d2, sf2, 0, 0);
    let d_tid = resolve_class(d2, "p", "D");
    let real_x = type_param_ty(d2, d_tid, 0);
    let synth = synthetic_owner(d2, "DiamondCombined");
    let synth_0 = type_param_ty(d2, synth, 0);
    let mut c_diamond = make_candidate(
        synthetic_member(d2, "DM", 0),
        "<init>",
        vec![synth_0],
        unit_ty(d2),
    );
    let mut otp = make_own_type_params(
        synth,
        &["X"],
        vec![vec![class_ty(d2, "java.lang", "CharSequence")]],
    );
    otp.rigid_params = Some(Box::new([real_x]));
    c_diamond.type_params = Some(otp);
    let c_obj2 = make_candidate(
        synthetic_member(d2, "DM", 1),
        "<init>",
        vec![class_ty(d2, "java.lang", "Object")],
        unit_ty(d2),
    );
    assert!(more_specific(
        &ctx2,
        &c_diamond,
        &c_obj2,
        Phase::Strict,
        &[]
    ));
    assert!(!more_specific(
        &ctx2,
        &c_obj2,
        &c_diamond,
        Phase::Strict,
        &[]
    ));
}

#[test]
fn more_specific_compares_varargs_candidates_by_expanded_and_fixed_arity() {
    let body = "package p; public class T { void m() { f(\"a\", \"b\"); f(\"a\"); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);
    let (_, two_args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let int_t = prim_ty(d, PrimitiveType::Int);
    let long_t = prim_ty(d, PrimitiveType::Long);

    let v_str_plus = varargs_candidate(
        synthetic_member(d, "VA", 0),
        "f",
        vec![str_ty, array_ty(d, str_ty)],
        unit_ty(d),
    );
    let v_str_only = varargs_candidate(
        synthetic_member(d, "VA", 1),
        "f",
        vec![array_ty(d, str_ty)],
        unit_ty(d),
    );
    let v_obj_only = varargs_candidate(
        synthetic_member(d, "VA", 2),
        "f",
        vec![array_ty(d, obj_ty)],
        unit_ty(d),
    );
    let v_int = varargs_candidate(
        synthetic_member(d, "VA", 3),
        "n",
        vec![array_ty(d, int_t)],
        unit_ty(d),
    );
    let v_long = varargs_candidate(
        synthetic_member(d, "VA", 4),
        "n",
        vec![array_ty(d, long_t)],
        unit_ty(d),
    );

    // Per JLS 15.12.2.5, f(String, String...) and f(String...) expand to the same [String, String]
    // parameter sequence for 2 args, so both are mutually more specific (ambiguous), whereas
    // f(String, Object...) strictly beats f(Object...).
    assert!(more_specific(
        &ctx,
        &v_str_plus,
        &v_str_only,
        Phase::Variable,
        &two_args
    ));
    assert!(more_specific(
        &ctx,
        &v_str_only,
        &v_str_plus,
        Phase::Variable,
        &two_args
    ));
    let v_str_obj = varargs_candidate(
        synthetic_member(d, "VA", 5),
        "f",
        vec![str_ty, array_ty(d, obj_ty)],
        unit_ty(d),
    );
    assert!(more_specific(
        &ctx,
        &v_str_obj,
        &v_obj_only,
        Phase::Variable,
        &two_args
    ));
    assert!(!more_specific(
        &ctx,
        &v_obj_only,
        &v_str_obj,
        Phase::Variable,
        &two_args
    ));

    // f(String...) beats f(Object...) in both Variable and Strict (fixed array) phases.
    assert!(more_specific(
        &ctx,
        &v_str_only,
        &v_obj_only,
        Phase::Variable,
        &two_args
    ));
    assert!(!more_specific(
        &ctx,
        &v_obj_only,
        &v_str_only,
        Phase::Variable,
        &two_args
    ));
    assert!(more_specific(
        &ctx,
        &v_str_only,
        &v_obj_only,
        Phase::Strict,
        &[]
    ));

    // f(int...) beats f(long...) in Variable phase.
    assert!(more_specific(
        &ctx,
        &v_int,
        &v_long,
        Phase::Variable,
        &two_args
    ));
    assert!(!more_specific(
        &ctx,
        &v_long,
        &v_int,
        Phase::Variable,
        &two_args
    ));
}

#[test]
fn has_unique_most_specific_handles_single_chain_empty_and_ambiguous_sets() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let obj = class_ty(d, "java.lang", "Object");
    let cs = class_ty(d, "java.lang", "CharSequence");
    let str_ty = class_ty(d, "java.lang", "String");
    let c_obj = make_candidate(synthetic_member(d, "U", 0), "m", vec![obj], unit_ty(d));
    let c_cs = make_candidate(synthetic_member(d, "U", 1), "m", vec![cs], unit_ty(d));
    let c_str = make_candidate(synthetic_member(d, "U", 2), "m", vec![str_ty], unit_ty(d));
    let c_so = make_candidate(
        synthetic_member(d, "U", 3),
        "p",
        vec![str_ty, obj],
        unit_ty(d),
    );
    let c_os = make_candidate(
        synthetic_member(d, "U", 4),
        "p",
        vec![obj, str_ty],
        unit_ty(d),
    );

    assert!(!has_unique_most_specific(&ctx, Phase::Strict, &[], &[]));
    assert!(has_unique_most_specific(
        &ctx,
        Phase::Strict,
        &[&c_obj],
        &[]
    ));
    assert!(has_unique_most_specific(
        &ctx,
        Phase::Strict,
        &[&c_obj, &c_cs, &c_str],
        &[]
    ));
    assert!(!has_unique_most_specific(
        &ctx,
        Phase::Strict,
        &[&c_so, &c_os],
        &[]
    ));

    // Same member appearing twice deduplicates via Tie::First.
    assert!(has_unique_most_specific(
        &ctx,
        Phase::Strict,
        &[&c_str, &c_str],
        &[]
    ));
}

#[test]
fn tie_breaking_prefers_override_and_concrete_over_abstract_and_flags_concrete_ties() {
    let defs = "\
package p;
import java.lang.Object;
import java.lang.String;
public interface IfaceA { String run(Object o); }
public interface IfaceB { String run(Object o); }
public class Parent { public String run(Object o) { return null; } }
public class Child extends Parent implements IfaceA {
    public String run(Object o) { return \"child\"; }
}
public class Unrelated { public String run(Object o) { return \"other\"; } }
";
    let (db, sf) = java_setup(&[defs], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let parent_tid = resolve_class(d, "p", "Parent");
    let child_tid = resolve_class(d, "p", "Child");
    let iface_a_tid = resolve_class(d, "p", "IfaceA");
    let unrel_tid = resolve_class(d, "p", "Unrelated");

    let c_parent =
        candidate_param_lists(&ctx, &[member_name(d, parent_tid, "run")], false, None).remove(0);
    let c_child =
        candidate_param_lists(&ctx, &[member_name(d, child_tid, "run")], false, None).remove(0);
    let c_iface =
        candidate_param_lists(&ctx, &[member_name(d, iface_a_tid, "run")], false, None).remove(0);
    let c_unrel =
        candidate_param_lists(&ctx, &[member_name(d, unrel_tid, "run")], false, None).remove(0);

    let obj = class_ty(d, "java.lang", "Object");

    // Override: Child.run wins over Parent.run in either order.
    let sel1 = CallSelection::among(&ctx, vec![c_parent.clone(), c_child.clone()], &[obj], &[]);
    assert!(sel1.has_unique_most_specific());
    assert_eq!(sel1.best().expect("child wins").name, c_child.name);

    let sel2 = CallSelection::among(&ctx, vec![c_child.clone(), c_parent.clone()], &[obj], &[]);
    assert!(sel2.has_unique_most_specific());
    assert_eq!(sel2.best().expect("child wins").name, c_child.name);
    assert!(sel2.settles_on_first());

    // Concrete Parent.run beats abstract IfaceA.run in either order.
    let sel3 = CallSelection::among(&ctx, vec![c_iface.clone(), c_parent.clone()], &[obj], &[]);
    assert!(sel3.has_unique_most_specific());
    assert_eq!(sel3.best().expect("concrete wins").name, c_parent.name);

    let sel4 = CallSelection::among(&ctx, vec![c_parent.clone(), c_iface], &[obj], &[]);
    assert!(sel4.has_unique_most_specific());
    assert_eq!(sel4.best().expect("concrete wins").name, c_parent.name);

    // Two unrelated concrete methods tie ambiguously.
    let sel_amb = CallSelection::among(&ctx, vec![c_parent, c_unrel], &[obj], &[]);
    assert!(!sel_amb.has_unique_most_specific());
    assert!(!sel_amb.settles_on_first());
    assert!(sel_amb.best().is_some(), "fallback picks first on tie");
}

#[test]
fn merge_abstracts_resolves_compatible_abstract_ties_and_rejects_mismatched_erasures_or_returns() {
    let defs = "\
package p;
import java.lang.Object;
import java.lang.String;
import java.lang.Integer;
import java.util.List;

public interface AbsObj { Object get(String s); }
public interface AbsStr { String get(String s); }
public interface AbsInt { Integer get(String s); }

public interface RawListI { Object accept(List xs); }
public interface GenListI { <T> String accept(List<T> xs); }

public interface ParamI<T> { Object take(T x); }
public interface ConcreteI { String take(String x); }
";
    let (db, sf) = java_setup(&[defs], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let list_str = generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(str_ty)]);

    let abs_obj = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "AbsObj"), "get")],
        false,
        None,
    )
    .remove(0);
    let abs_str = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "AbsStr"), "get")],
        false,
        None,
    )
    .remove(0);
    let abs_int = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "AbsInt"), "get")],
        false,
        None,
    )
    .remove(0);

    // Same declared erasure + subtype return -> merge_abstracts chooses AbsStr.
    let sel_merged = CallSelection::among(&ctx, vec![abs_obj, abs_str.clone()], &[str_ty], &[]);
    assert!(sel_merged.has_unique_most_specific());
    assert_eq!(sel_merged.best().expect("AbsStr wins").name, abs_str.name);

    // Same declared erasure + incompatible returns (String vs Integer) -> ambiguous.
    let sel_incompat = CallSelection::among(&ctx, vec![abs_str, abs_int], &[str_ty], &[]);
    assert!(!sel_incompat.has_unique_most_specific());

    // Raw List vs <T> List<T>: same declared erasure List, RawListI is subsignature of GenListI or vice-versa.
    let raw_list = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "RawListI"), "accept")],
        false,
        None,
    )
    .remove(0);
    let gen_list = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "GenListI"), "accept")],
        false,
        None,
    )
    .remove(0);
    assert!(raw_list.is_abstract && gen_list.is_abstract);
    let sel_raw_gen =
        CallSelection::among(&ctx, vec![raw_list, gen_list.clone()], &[list_str], &[]);
    assert!(sel_raw_gen.has_unique_most_specific());
    assert_eq!(
        sel_raw_gen
            .best()
            .expect("GenListI wins via subtype return")
            .name,
        gen_list.name
    );

    // ParamI<String>.take(T) has declared erasure Object, while ConcreteI.take(String) has declared erasure String -> cannot merge!
    let param_i_str = generic_class_ty(d, "p", "ParamI", &[TypeArg::Invariant(str_ty)]);
    let param_take = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "ParamI"), "take")],
        false,
        Some(param_i_str),
    )
    .remove(0);
    let concrete_take = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "ConcreteI"), "take")],
        false,
        None,
    )
    .remove(0);
    let sel_diff_erasure =
        CallSelection::among(&ctx, vec![param_take, concrete_take], &[str_ty], &[]);
    assert!(!sel_diff_erasure.has_unique_most_specific());
}

#[test]
fn accessible_subset_is_preferred_over_more_specific_inaccessible_candidate() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let int_t = prim_ty(d, PrimitiveType::Int);

    let mut priv_str = make_candidate(synthetic_member(d, "Acc", 0), "m", vec![str_ty], str_ty);
    priv_str.accessible = false;
    let pub_obj = make_candidate(synthetic_member(d, "Acc", 1), "m", vec![obj_ty], obj_ty);
    let pub_int = make_candidate(synthetic_member(d, "Acc", 2), "m", vec![int_t], int_t);

    // Private m(String) is more specific than public m(Object), yet public m(Object) wins.
    let sel = CallSelection::among(
        &ctx,
        vec![priv_str.clone(), pub_obj.clone()],
        &[str_ty],
        &[],
    );
    assert!(sel.chose_accessible());
    assert_eq!(sel.candidates().len(), 2);
    assert_eq!(sel.pool().len(), 1);
    assert!(sel.has_unique_most_specific());
    assert_eq!(sel.best().expect("public wins").name, pub_obj.name);
    assert!(
        !sel.settles_on_first(),
        "lists[0] was inaccessible so settles_on_first must be false even though pool[0] won"
    );

    // When public m(Object) is lists[0] and private m(String) is lists[1], settles_on_first is true.
    let sel_first = CallSelection::among(
        &ctx,
        vec![pub_obj.clone(), priv_str.clone()],
        &[str_ty],
        &[],
    );
    assert!(sel_first.chose_accessible());
    assert!(sel_first.settles_on_first());
    assert_eq!(sel_first.best().expect("public wins").name, pub_obj.name);

    // When NO accessible candidate applies (only private m(String) matches "hi", public is m(int)),
    // selection falls back to the full list so the caller can diagnose J04001.
    let sel_fallback = CallSelection::among(&ctx, vec![priv_str.clone(), pub_int], &[str_ty], &[]);
    assert!(!sel_fallback.chose_accessible());
    assert_eq!(sel_fallback.pool().len(), 2);
    assert!(sel_fallback.has_unique_most_specific());
    assert_eq!(
        sel_fallback
            .best()
            .expect("private chosen as fallback")
            .name,
        priv_str.name
    );
    assert!(sel_fallback.settles_on_first());
}

#[test]
fn selection_accessors_recovery_candidate_and_fallback_concrete_preference() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let str_ty = class_ty(d, "java.lang", "String");
    let int_t = prim_ty(d, PrimitiveType::Int);
    let obj_ty = class_ty(d, "java.lang", "Object");

    // No applicable candidate: best & applicable_candidate are None, applicable is (Loose, []),
    // and typed_candidate falls back to recovery_candidate matching arg_count.
    let c_one = make_candidate(synthetic_member(d, "Rec", 0), "m", vec![int_t], int_t);
    let c_two = make_candidate(
        synthetic_member(d, "Rec", 1),
        "m",
        vec![int_t, int_t],
        str_ty,
    );
    let sel_none = CallSelection::among(
        &ctx,
        vec![c_one.clone(), c_two.clone()],
        &[str_ty, str_ty],
        &[],
    );
    assert!(sel_none.best().is_none());
    assert!(sel_none.applicable_candidate().is_none());
    assert!(!sel_none.has_unique_most_specific());
    assert!(!sel_none.settles_on_first());
    assert_eq!(sel_none.applicable().0, Phase::Loose);
    assert!(sel_none.applicable().1.is_empty());
    assert_eq!(
        sel_none.typed_candidate(2).expect("2-arg recovery").name,
        c_two.name
    );
    assert_eq!(
        sel_none.typed_candidate(1).expect("1-arg recovery").name,
        c_one.name
    );

    // Ambiguous symmetric tie between abstract first and concrete second:
    // fallback_most_specific prefers concrete when mutually more specific (identical params).
    let mut abs_first = make_candidate(synthetic_member(d, "Fb", 0), "m", vec![obj_ty], obj_ty);
    abs_first.is_abstract = true;
    let mut abs_second = make_candidate(synthetic_member(d, "Fb", 1), "m", vec![obj_ty], str_ty);
    abs_second.is_abstract = true;
    let sel_two_abs =
        CallSelection::among(&ctx, vec![abs_first.clone(), abs_second], &[obj_ty], &[]);
    assert!(!sel_two_abs.has_unique_most_specific());
    assert_eq!(
        sel_two_abs.best().expect("keeps first on tie").name,
        abs_first.name
    );
    assert_eq!(
        sel_two_abs
            .applicable_candidate()
            .expect("same as best")
            .name,
        abs_first.name
    );
    assert_eq!(
        sel_two_abs.typed_candidate(1).expect("same as best").name,
        abs_first.name
    );
    assert_eq!(sel_two_abs.applicable().1.len(), 2);

    // Crossed ambiguity (String, Object) vs (Object, String): neither is more specific, keeps index 0.
    let c_so = make_candidate(
        synthetic_member(d, "Cr", 0),
        "m",
        vec![str_ty, obj_ty],
        str_ty,
    );
    let c_os = make_candidate(
        synthetic_member(d, "Cr", 1),
        "m",
        vec![obj_ty, str_ty],
        int_t,
    );
    let sel_cross = CallSelection::among(&ctx, vec![c_so.clone(), c_os], &[str_ty, str_ty], &[]);
    assert!(!sel_cross.has_unique_most_specific());
    assert_eq!(sel_cross.best().expect("fallback index 0").name, c_so.name);
}

#[test]
fn record_navigation_candidates_stores_pool_only_when_no_unique_winner_exists() {
    let body = "package p; public class T { void m() { call(1); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let (call_expr, _) = call_args(&ctx, "call");

    let str_ty = class_ty(d, "java.lang", "String");
    let obj_ty = class_ty(d, "java.lang", "Object");
    let int_t = prim_ty(d, PrimitiveType::Int);

    let n0 = synthetic_member(d, "Nav", 0);
    let n1 = synthetic_member(d, "Nav", 1);
    let names = vec![n0.clone(), n1.clone()];

    // Case 1: No candidate applies -> records navigation candidates.
    let sel_none = CallSelection::among(
        &ctx,
        vec![
            make_candidate(n0.clone(), "call", vec![str_ty], unit_ty(d)),
            make_candidate(n1.clone(), "call", vec![str_ty, str_ty], unit_ty(d)),
        ],
        &[int_t],
        &[],
    );
    sel_none.record_navigation_candidates(&mut ctx, call_expr, names.iter().cloned());
    assert_eq!(
        ctx.in_progress.call_candidates.get(&call_expr),
        Some(&names)
    );

    // Case 2: Unique winner -> removes navigation candidates entry.
    let sel_unique = CallSelection::among(
        &ctx,
        vec![
            make_candidate(n0.clone(), "call", vec![int_t], unit_ty(d)),
            make_candidate(n1.clone(), "call", vec![str_ty], unit_ty(d)),
        ],
        &[int_t],
        &[],
    );
    sel_unique.record_navigation_candidates(&mut ctx, call_expr, names.iter().cloned());
    assert!(!ctx.in_progress.call_candidates.contains_key(&call_expr));

    // Case 3: Ambiguous -> records navigation candidates again.
    let sel_ambig = CallSelection::among(
        &ctx,
        vec![
            make_candidate(n0, "call", vec![str_ty, obj_ty], unit_ty(d)),
            make_candidate(n1, "call", vec![obj_ty, str_ty], unit_ty(d)),
        ],
        &[str_ty, str_ty],
        &[],
    );
    sel_ambig.record_navigation_candidates(&mut ctx, call_expr, names.iter().cloned());
    assert_eq!(
        ctx.in_progress.call_candidates.get(&call_expr),
        Some(&names)
    );

    // Case 4: Empty names iterator does not insert an empty vector.
    let mut ctx_empty = context_for(d, sf, 0, 0);
    sel_none.record_navigation_candidates(
        &mut ctx_empty,
        call_expr,
        std::iter::empty::<ResolvedName<'_>>(),
    );
    assert!(
        !ctx_empty
            .in_progress
            .call_candidates
            .contains_key(&call_expr)
    );
}

#[test]
fn more_specific_in_three_candidate_diamond_prefers_unique_subinterface() {
    let defs = "\
package p;
public interface Top {}
public interface Left extends Top {}
public interface Right extends Top {}
public interface Bottom extends Left, Right {}
";
    let (db, sf) = java_setup(&[defs], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let top = class_ty(d, "p", "Top");
    let left = class_ty(d, "p", "Left");
    let right = class_ty(d, "p", "Right");
    let bottom = class_ty(d, "p", "Bottom");

    let c_top = make_candidate(synthetic_member(d, "Di", 0), "m", vec![top], top);
    let c_left = make_candidate(synthetic_member(d, "Di", 1), "m", vec![left], left);
    let c_right = make_candidate(synthetic_member(d, "Di", 2), "m", vec![right], right);
    let c_bottom = make_candidate(synthetic_member(d, "Di", 3), "m", vec![bottom], bottom);

    // Without Bottom, Left vs Right is ambiguous for a Bottom argument.
    let sel_amb = CallSelection::among(
        &ctx,
        vec![c_top.clone(), c_left.clone(), c_right.clone()],
        &[bottom],
        &[],
    );
    assert!(!sel_amb.has_unique_most_specific());
    assert_eq!(sel_amb.applicable().1.len(), 3);

    // With Bottom included, Bottom uniquely dominates Top, Left, and Right.
    let sel_ok = CallSelection::among(
        &ctx,
        vec![c_top, c_left, c_right, c_bottom.clone()],
        &[bottom],
        &[],
    );
    assert!(sel_ok.has_unique_most_specific());
    assert_eq!(sel_ok.best().expect("bottom wins").name, c_bottom.name);
}

#[test]
fn more_specific_distinguishes_multiple_ties_where_later_candidate_beats_prior_ambiguity() {
    let defs = "\
package p;
import java.lang.Object;
public interface A { void m(Object o); }
public interface B { void m(Object o); }
public class Impl implements A, B { public void m(Object o) {} }
";
    let (db, sf) = java_setup(&[defs], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let obj = class_ty(d, "java.lang", "Object");
    let c_a = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "A"), "m")],
        false,
        None,
    )
    .remove(0);
    let c_b = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "B"), "m")],
        false,
        None,
    )
    .remove(0);
    let c_impl = candidate_param_lists(
        &ctx,
        &[member_name(d, resolve_class(d, "p", "Impl"), "m")],
        false,
        None,
    )
    .remove(0);

    // Impl.m overrides both A.m and B.m, collapsing the prior [A, B] ambiguity into [Impl].
    let sel = CallSelection::among(&ctx, vec![c_a, c_b, c_impl.clone()], &[obj], &[]);
    assert!(sel.has_unique_most_specific());
    assert_eq!(sel.best().expect("Impl wins").name, c_impl.name);
    assert_eq!(sel.applicable().1.len(), 3);
}

#[test]
fn more_specific_in_loose_phase_selects_exact_wrapper_over_superclass_and_object() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let int_t = prim_ty(d, PrimitiveType::Int);
    let boxed_int = class_ty(d, "java.lang", "Integer");
    let num = class_ty(d, "java.lang", "Number");
    let obj = class_ty(d, "java.lang", "Object");
    let comp_int = generic_class_ty(
        d,
        "java.lang",
        "Comparable",
        &[TypeArg::Invariant(boxed_int)],
    );

    let c_int = make_candidate(
        synthetic_member(d, "Lo", 0),
        "m",
        vec![boxed_int],
        boxed_int,
    );
    let c_num = make_candidate(synthetic_member(d, "Lo", 1), "m", vec![num], num);
    let c_obj = make_candidate(synthetic_member(d, "Lo", 2), "m", vec![obj], obj);
    let c_comp = make_candidate(synthetic_member(d, "Lo", 3), "m", vec![comp_int], comp_int);

    // Boxing `int` into Loose phase: Integer beats Number, Comparable<Integer>, and Object.
    let sel_box = CallSelection::among(
        &ctx,
        vec![c_obj.clone(), c_num.clone(), c_comp.clone(), c_int.clone()],
        &[int_t],
        &[],
    );
    assert_eq!(sel_box.applicable().0, Phase::Loose);
    assert!(sel_box.has_unique_most_specific());
    assert_eq!(sel_box.best().expect("Integer wins").name, c_int.name);

    // Without Integer, Number vs Comparable<Integer> is ambiguous for `int` in Loose phase.
    let sel_amb = CallSelection::among(&ctx, vec![c_num, c_comp, c_obj], &[int_t], &[]);
    assert_eq!(sel_amb.applicable().0, Phase::Loose);
    assert!(!sel_amb.has_unique_most_specific());
    assert_eq!(sel_amb.applicable().1.len(), 3);
}

#[test]
fn recovery_candidate_prefers_accessible_and_fitting_type_args_over_inaccessible_or_bad_bounds() {
    let (db, sf) = java_setup(&[], HOST);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);

    let int_t = prim_ty(d, PrimitiveType::Int);
    let str_ty = class_ty(d, "java.lang", "String");

    let mut c_inacc = make_candidate(synthetic_member(d, "Rc", 0), "m", vec![int_t], int_t);
    c_inacc.accessible = false;
    let mut c_bad_fit = make_candidate(synthetic_member(d, "Rc", 1), "m", vec![int_t], str_ty);
    c_bad_fit.type_arg_fit = vlie_inference_context::state::TypeArgFit::OutsideBounds;
    let c_good_rec = make_candidate(synthetic_member(d, "Rc", 2), "m", vec![int_t], unit_ty(d));

    // None applies to `String`, so typed_candidate(1) uses recovery_candidate preferring accessible + Fits.
    let sel = CallSelection::among(
        &ctx,
        vec![c_inacc, c_bad_fit, c_good_rec.clone()],
        &[str_ty],
        &[],
    );
    assert!(sel.best().is_none());
    assert_eq!(
        sel.typed_candidate(1).expect("good recovery").name,
        c_good_rec.name
    );
    assert!(
        sel.typed_candidate(3).is_none(),
        "no candidate takes arity 3"
    );
}

#[test]
fn varargs_call_selection_prefers_fixed_arity_over_varargs_and_more_specific_varargs() {
    let body = "package p; public class T { void m() { f(\"a\", \"b\"); f(\"a\"); } }";
    let (db, sf) = java_setup(&[], body);
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);
    let (_, two_args) = call_args(&ctx, "f");

    let str_ty = class_ty(d, "java.lang", "String");
    let obj_ty = class_ty(d, "java.lang", "Object");

    let c_fixed_two = make_candidate(
        synthetic_member(d, "VS", 0),
        "f",
        vec![str_ty, str_ty],
        str_ty,
    );
    let c_var_str_plus = varargs_candidate(
        synthetic_member(d, "VS", 1),
        "f",
        vec![str_ty, array_ty(d, str_ty)],
        str_ty,
    );
    let c_var_str = varargs_candidate(
        synthetic_member(d, "VS", 2),
        "f",
        vec![array_ty(d, str_ty)],
        str_ty,
    );
    let c_var_obj = varargs_candidate(
        synthetic_member(d, "VS", 3),
        "f",
        vec![array_ty(d, obj_ty)],
        obj_ty,
    );

    // Fixed-arity candidate wins in Strict phase over all varargs candidates.
    let sel_fixed = CallSelection::among(
        &ctx,
        vec![
            c_var_obj.clone(),
            c_var_str.clone(),
            c_var_str_plus.clone(),
            c_fixed_two.clone(),
        ],
        &[str_ty, str_ty],
        &two_args,
    );
    assert_eq!(sel_fixed.applicable().0, Phase::Strict);
    assert!(sel_fixed.has_unique_most_specific());
    assert_eq!(sel_fixed.best().expect("fixed wins").name, c_fixed_two.name);

    // Without fixed-arity, `f(String, String...)` and `f(String...)` are mutually equally specific
    // (ambiguous under JLS 15.12.2.5), while `f(String, Object...)` strictly beats `f(Object...)`.
    let sel_var_ambig = CallSelection::among(
        &ctx,
        vec![c_var_obj.clone(), c_var_str.clone(), c_var_str_plus.clone()],
        &[str_ty, str_ty],
        &two_args,
    );
    assert_eq!(sel_var_ambig.applicable().0, Phase::Variable);
    assert!(!sel_var_ambig.has_unique_most_specific());

    let c_var_str_obj = varargs_candidate(
        synthetic_member(d, "VS", 4),
        "f",
        vec![str_ty, array_ty(d, obj_ty)],
        str_ty,
    );
    let sel_var = CallSelection::among(
        &ctx,
        vec![c_var_obj.clone(), c_var_str_obj.clone()],
        &[str_ty, str_ty],
        &two_args,
    );
    assert_eq!(sel_var.applicable().0, Phase::Variable);
    assert!(sel_var.has_unique_most_specific());
    assert_eq!(
        sel_var.best().expect("String, Object... wins").name,
        c_var_str_obj.name
    );

    // Between `f(String...)` and `f(Object...)`, `f(String...)` wins.
    let sel_var2 = CallSelection::among(
        &ctx,
        vec![c_var_obj, c_var_str.clone()],
        &[str_ty, str_ty],
        &two_args,
    );
    assert_eq!(sel_var2.applicable().0, Phase::Variable);
    assert!(sel_var2.has_unique_most_specific());
    assert_eq!(
        sel_var2.best().expect("String... wins").name,
        c_var_str.name
    );
}
