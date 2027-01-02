// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `report_intersection_conflict` on Java intersection casts.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_overload_applicability::functional_descriptors::report_intersection_conflict;
use vlie_type_model::{PrimitiveType, Type, TypeArg};

use super::{
    class_ty, diag_args, diag_kinds, first_cast, generic_class_ty, intersection_ty, java_setup,
};
use crate::common::{array_ty, context_for, find_all_exprs_sorted, find_expr, prim_ty, unit_ty};

const INTERFACES: &str = "\
package p;
import java.lang.Object;
import java.lang.String;
import java.lang.Integer;
import java.lang.Number;
import java.lang.Double;
import java.lang.CharSequence;

public interface M1 {}
public interface M2 {}
public interface Alpha { void a(); }
public interface Beta { void b(); }

public interface RetObj { Object get(); }
public interface RetCharSeq { CharSequence get(); }
public interface RetStr { String get(); }
public interface RetInt { Integer get(); }
public interface RetNum { Number get(); }
public interface RetDbl { Double get(); }
public interface RetPrimInt { int num(); }
public interface RetPrimLong { long num(); }
public interface RetPrimDouble { double num(); }
public interface RetPrimIntCopy { int num(); }
public interface RetBoxedInt { Integer num(); }
public interface RetVoid { void work(); }
public interface RetVoidCopy { void work(); }
public interface RetStrWork { String work(); }

public interface SubRetStr extends RetStr {}
public interface SubRetInt extends RetInt {}
public interface SubRetObj extends RetObj {}

public interface DefA { default void act() {} }
public interface DefB { default void act() {} }
public interface DefObj { default Object val() { return null; } }
public interface DefStr { default String val() { return null; } }
public interface SubDefA extends DefA { default void act() {} }
public interface AbsAct { void act(); }
public interface SubAbsAct extends AbsAct {}
public interface SubDefB extends DefB {}

public interface DiamondRoot { default void shared() {} }
public interface DiamondLeft extends DiamondRoot {}
public interface DiamondRight extends DiamondRoot {}

public interface AbsDiamondRoot { String sharedAbs(); }
public interface AbsDiamondLeft extends AbsDiamondRoot {}
public interface AbsDiamondRight extends AbsDiamondRoot {}

public class ConcreteAct implements DefA {
    public void act() {}
}
public class ConcreteGet {
    public String get() { return null; }
}

public interface StaticA { static String helper() { return null; } }
public interface StaticB { static Integer helper() { return null; } }

public interface OverloadA { String take(int x); }
public interface OverloadB { Integer take(String x); }
public interface OverloadC { Integer take(int x); }

public interface BoxA<T> { T value(); }
public interface BoxB<T> { T value(); }
public interface ConsumerA<T> { String accept(T x); }
public interface ConsumerB<U> { Integer accept(U x); }
public interface SubBoxStr extends BoxA<String> {}
public interface SubBoxInt extends BoxB<Integer> {}

public interface DualConflictA {
    default void act() {}
    String ret();
}
public interface DualConflictB {
    default void act() {}
    Integer ret();
}
public interface DefAndRetConflictA {
    default void act() {}
    String ret();
}
public interface DefAndRetConflictB {
    void act();
    Integer ret();
}
";

#[test]
fn non_intersection_types_and_non_intersection_casts_are_ignored() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object a = (RetStr) o;
        Object b = (RetStr & RetInt) o;
        int c = 1;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 2);
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    let single_cast = casts[0];
    let inter_cast = casts[1];
    let conflicting = intersection_ty(d, &[class_ty(d, "p", "RetStr"), class_ty(d, "p", "RetInt")]);

    report_intersection_conflict(&mut ctx, single_cast, conflicting);
    report_intersection_conflict(&mut ctx, lit, conflicting);
    report_intersection_conflict(&mut ctx, inter_cast, class_ty(d, "p", "RetStr"));
    report_intersection_conflict(&mut ctx, inter_cast, prim_ty(d, PrimitiveType::Int));
    report_intersection_conflict(&mut ctx, inter_cast, unit_ty(d));
    report_intersection_conflict(
        &mut ctx,
        inter_cast,
        array_ty(d, class_ty(d, "p", "RetStr")),
    );
    report_intersection_conflict(&mut ctx, inter_cast, Type::new_error(d));

    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn compatible_intersection_casts_emit_no_conflicts() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object c1 = (M1 & M2) o;
        Object c2 = (Alpha & Beta) o;
        Object c3 = (RetObj & RetStr) o;
        Object c4 = (RetObj & RetCharSeq & RetStr) o;
        Object c5 = (DefA & SubDefA) o;
        Object c6 = (DiamondLeft & DiamondRight) o;
        Object c7 = (AbsDiamondLeft & AbsDiamondRight) o;
        Object c8 = (ConcreteAct & AbsAct) o;
        Object c9 = (StaticA & StaticB) o;
        Object c10 = (OverloadA & OverloadB) o;
        Object c11 = (RetPrimInt & RetPrimIntCopy) o;
        Object c12 = (RetVoid & RetVoidCopy) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 12);

    let tys = [
        intersection_ty(d, &[class_ty(d, "p", "M1"), class_ty(d, "p", "M2")]),
        intersection_ty(d, &[class_ty(d, "p", "Alpha"), class_ty(d, "p", "Beta")]),
        intersection_ty(d, &[class_ty(d, "p", "RetObj"), class_ty(d, "p", "RetStr")]),
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "RetObj"),
                class_ty(d, "p", "RetCharSeq"),
                class_ty(d, "p", "RetStr"),
            ],
        ),
        intersection_ty(d, &[class_ty(d, "p", "DefA"), class_ty(d, "p", "SubDefA")]),
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "DiamondLeft"),
                class_ty(d, "p", "DiamondRight"),
            ],
        ),
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "AbsDiamondLeft"),
                class_ty(d, "p", "AbsDiamondRight"),
            ],
        ),
        intersection_ty(
            d,
            &[class_ty(d, "p", "ConcreteAct"), class_ty(d, "p", "AbsAct")],
        ),
        intersection_ty(
            d,
            &[class_ty(d, "p", "StaticA"), class_ty(d, "p", "StaticB")],
        ),
        intersection_ty(
            d,
            &[class_ty(d, "p", "OverloadA"), class_ty(d, "p", "OverloadB")],
        ),
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "RetPrimInt"),
                class_ty(d, "p", "RetPrimIntCopy"),
            ],
        ),
        intersection_ty(
            d,
            &[class_ty(d, "p", "RetVoid"), class_ty(d, "p", "RetVoidCopy")],
        ),
    ];

    for (cast, ty) in casts.into_iter().zip(tys) {
        report_intersection_conflict(&mut ctx, cast, ty);
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn concrete_class_component_settles_interface_conflicts_for_same_signature() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object a = (ConcreteAct & DefA & DefB) o;
        Object b = (ConcreteGet & RetStr & RetObj) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 2);

    report_intersection_conflict(
        &mut ctx,
        casts[0],
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "ConcreteAct"),
                class_ty(d, "p", "DefA"),
                class_ty(d, "p", "DefB"),
            ],
        ),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[1],
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "ConcreteGet"),
                class_ty(d, "p", "RetStr"),
                class_ty(d, "p", "RetObj"),
            ],
        ),
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn incompatible_reference_returns_reports_conflict_with_method_name_and_span() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object x = (RetStr & RetInt) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let cast = first_cast(&ctx);
    let ty = intersection_ty(d, &[class_ty(d, "p", "RetStr"), class_ty(d, "p", "RetInt")]);

    report_intersection_conflict(&mut ctx, cast, ty);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::InheritsIncompatibleReturns]
    );
    assert_eq!(diag_args(&ctx, 0), vec!["get"]);

    let diag = &ctx.in_progress.diagnostics[0];
    let reported_at = diag
        .context
        .as_ref()
        .and_then(|c| c.reported_at)
        .expect("reported_at offset set");
    assert!(diag.range.len() > rowan::TextSize::from(0));
    assert!(
        reported_at <= diag.range.start(),
        "reported_at points at cast opening parenthesis before first component"
    );
}

#[test]
fn incompatible_sibling_reference_returns_and_matching_param_overloads_report_conflict() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object a = (RetInt & RetDbl) o;
        Object b = (RetNum & RetStr) o;
        Object c = (OverloadA & OverloadC) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 3);

    report_intersection_conflict(
        &mut ctx,
        casts[0],
        intersection_ty(d, &[class_ty(d, "p", "RetInt"), class_ty(d, "p", "RetDbl")]),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[1],
        intersection_ty(d, &[class_ty(d, "p", "RetNum"), class_ty(d, "p", "RetStr")]),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[2],
        intersection_ty(
            d,
            &[class_ty(d, "p", "OverloadA"), class_ty(d, "p", "OverloadC")],
        ),
    );

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::InheritsIncompatibleReturns,
        ]
    );
    assert_eq!(diag_args(&ctx, 0), vec!["get"]);
    assert_eq!(diag_args(&ctx, 1), vec!["get"]);
    assert_eq!(diag_args(&ctx, 2), vec!["take"]);
}

#[test]
fn incompatible_primitive_boxed_and_void_returns_report_conflicts() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object a = (RetPrimInt & RetPrimLong) o;
        Object b = (RetPrimLong & RetPrimDouble) o;
        Object c = (RetPrimInt & RetBoxedInt) o;
        Object d = (RetVoid & RetStrWork) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 4);

    let tys = [
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "RetPrimInt"),
                class_ty(d, "p", "RetPrimLong"),
            ],
        ),
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "RetPrimLong"),
                class_ty(d, "p", "RetPrimDouble"),
            ],
        ),
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "RetPrimInt"),
                class_ty(d, "p", "RetBoxedInt"),
            ],
        ),
        intersection_ty(
            d,
            &[class_ty(d, "p", "RetVoid"), class_ty(d, "p", "RetStrWork")],
        ),
    ];

    for (cast, ty) in casts.into_iter().zip(tys) {
        report_intersection_conflict(&mut ctx, cast, ty);
    }
    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::InheritsIncompatibleReturns,
        ]
    );
    assert_eq!(diag_args(&ctx, 0), vec!["num"]);
    assert_eq!(diag_args(&ctx, 1), vec!["num"]);
    assert_eq!(diag_args(&ctx, 2), vec!["num"]);
    assert_eq!(diag_args(&ctx, 3), vec!["work"]);
}

#[test]
fn unrelated_defaults_reports_inherits_unrelated_defaults() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object a = (DefA & DefB) o;
        Object b = (SubDefA & SubDefB) o;
        Object c = (DefObj & DefStr) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 3);

    report_intersection_conflict(
        &mut ctx,
        casts[0],
        intersection_ty(d, &[class_ty(d, "p", "DefA"), class_ty(d, "p", "DefB")]),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[1],
        intersection_ty(
            d,
            &[class_ty(d, "p", "SubDefA"), class_ty(d, "p", "SubDefB")],
        ),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[2],
        intersection_ty(d, &[class_ty(d, "p", "DefObj"), class_ty(d, "p", "DefStr")]),
    );

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InheritsUnrelatedDefaults,
            DiagnosticKind::InheritsUnrelatedDefaults,
            DiagnosticKind::InheritsUnrelatedDefaults,
        ]
    );
    assert_eq!(diag_args(&ctx, 0), vec!["act"]);
    assert_eq!(diag_args(&ctx, 1), vec!["act"]);
    assert_eq!(diag_args(&ctx, 2), vec!["val"]);
}

#[test]
fn default_and_abstract_reports_conflict_in_either_component_order() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object a = (DefA & AbsAct) o;
        Object b = (AbsAct & DefA) o;
        Object c = (SubDefB & SubAbsAct) o;
        Object d = (M1 & DefA & AbsAct) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 4);

    report_intersection_conflict(
        &mut ctx,
        casts[0],
        intersection_ty(d, &[class_ty(d, "p", "DefA"), class_ty(d, "p", "AbsAct")]),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[1],
        intersection_ty(d, &[class_ty(d, "p", "AbsAct"), class_ty(d, "p", "DefA")]),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[2],
        intersection_ty(
            d,
            &[class_ty(d, "p", "SubDefB"), class_ty(d, "p", "SubAbsAct")],
        ),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[3],
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "M1"),
                class_ty(d, "p", "DefA"),
                class_ty(d, "p", "AbsAct"),
            ],
        ),
    );

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InheritsDefaultAndAbstract,
            DiagnosticKind::InheritsDefaultAndAbstract,
            DiagnosticKind::InheritsDefaultAndAbstract,
            DiagnosticKind::InheritsDefaultAndAbstract,
        ]
    );
    for i in 0..4 {
        assert_eq!(diag_args(&ctx, i), vec!["act"]);
    }
}

#[test]
fn incompatible_returns_takes_priority_over_default_conflicts_in_same_intersection() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object a = (DualConflictA & DualConflictB) o;
        Object b = (DefAndRetConflictA & DefAndRetConflictB) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 2);

    report_intersection_conflict(
        &mut ctx,
        casts[0],
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "DualConflictA"),
                class_ty(d, "p", "DualConflictB"),
            ],
        ),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[1],
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "DefAndRetConflictA"),
                class_ty(d, "p", "DefAndRetConflictB"),
            ],
        ),
    );

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::InheritsIncompatibleReturns,
        ]
    );
    assert_eq!(diag_args(&ctx, 0), vec!["ret"]);
    assert_eq!(diag_args(&ctx, 1), vec!["ret"]);
}

#[test]
fn inherited_incompatible_returns_and_three_component_intersection_cover_full_range() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object a = (SubRetStr & SubRetInt) o;
        Object b = (M1 & SubRetStr & SubRetInt) o;
        Object c = (SubRetObj & SubRetStr) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 3);

    report_intersection_conflict(
        &mut ctx,
        casts[0],
        intersection_ty(
            d,
            &[class_ty(d, "p", "SubRetStr"), class_ty(d, "p", "SubRetInt")],
        ),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[1],
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "M1"),
                class_ty(d, "p", "SubRetStr"),
                class_ty(d, "p", "SubRetInt"),
            ],
        ),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[2],
        intersection_ty(
            d,
            &[class_ty(d, "p", "SubRetObj"), class_ty(d, "p", "SubRetStr")],
        ),
    );

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::InheritsIncompatibleReturns,
        ]
    );
    assert!(
        ctx.in_progress.diagnostics[1].range.len() > ctx.in_progress.diagnostics[0].range.len(),
        "three-component intersection range covers first through last component"
    );
}

#[test]
fn parameterized_generic_intersection_components_detect_substituted_return_conflicts() {
    let body = "\
package p;
import java.lang.String;
import java.lang.Integer;
public class T {
    void m(Object o) {
        Object conflict = (BoxA<String> & BoxB<Integer>) o;
        Object same = (BoxA<String> & BoxB<String>) o;
        Object wildcard = (BoxA<?> & BoxB<Integer>) o;
        Object inherited = (SubBoxStr & SubBoxInt) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let str_ty = class_ty(d, "java.lang", "String");
    let int_ty = class_ty(d, "java.lang", "Integer");

    let box_a_str = generic_class_ty(d, "p", "BoxA", &[TypeArg::Invariant(str_ty)]);
    let box_b_int = generic_class_ty(d, "p", "BoxB", &[TypeArg::Invariant(int_ty)]);
    let box_b_str = generic_class_ty(d, "p", "BoxB", &[TypeArg::Invariant(str_ty)]);
    let box_a_star = generic_class_ty(d, "p", "BoxA", &[TypeArg::Star]);

    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 4);

    report_intersection_conflict(
        &mut ctx,
        casts[0],
        intersection_ty(d, &[box_a_str, box_b_int]),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[1],
        intersection_ty(d, &[box_a_str, box_b_str]),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[2],
        intersection_ty(d, &[box_a_star, box_b_int]),
    );
    report_intersection_conflict(
        &mut ctx,
        casts[3],
        intersection_ty(
            d,
            &[class_ty(d, "p", "SubBoxStr"), class_ty(d, "p", "SubBoxInt")],
        ),
    );

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::InheritsIncompatibleReturns,
        ]
    );
    assert_eq!(diag_args(&ctx, 0), vec!["value"]);
    assert_eq!(diag_args(&ctx, 1), vec!["value"]);
}

#[test]
fn parameterized_generic_intersection_parameters_conflict_only_when_erased_params_coincide() {
    let body = "\
package p;
import java.lang.String;
import java.lang.Integer;
public class T {
    void m(Object o) {
        Object sameParam = (ConsumerA<String> & ConsumerB<String>) o;
        Object diffParam = (ConsumerA<String> & ConsumerB<Integer>) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let str_ty = class_ty(d, "java.lang", "String");
    let int_ty = class_ty(d, "java.lang", "Integer");

    let ca_str = generic_class_ty(d, "p", "ConsumerA", &[TypeArg::Invariant(str_ty)]);
    let cb_str = generic_class_ty(d, "p", "ConsumerB", &[TypeArg::Invariant(str_ty)]);
    let cb_int = generic_class_ty(d, "p", "ConsumerB", &[TypeArg::Invariant(int_ty)]);

    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 2);

    report_intersection_conflict(&mut ctx, casts[0], intersection_ty(d, &[ca_str, cb_str]));
    report_intersection_conflict(&mut ctx, casts[1], intersection_ty(d, &[ca_str, cb_int]));

    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::InheritsIncompatibleReturns]
    );
    assert_eq!(diag_args(&ctx, 0), vec!["accept"]);
}

#[test]
fn intersection_with_error_or_non_applied_part_skips_cleanly() {
    let body = "\
package p;
public class T {
    void m(Object o) {
        Object x = (RetStr & RetInt) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let cast = first_cast(&ctx);

    let with_err = intersection_ty(d, &[Type::new_error(d), class_ty(d, "p", "RetInt")]);
    let with_prim = intersection_ty(
        d,
        &[prim_ty(d, PrimitiveType::Int), class_ty(d, "p", "RetInt")],
    );
    let with_arr = intersection_ty(
        d,
        &[
            array_ty(d, class_ty(d, "java.lang", "String")),
            class_ty(d, "p", "RetInt"),
        ],
    );

    report_intersection_conflict(&mut ctx, cast, with_err);
    report_intersection_conflict(&mut ctx, cast, with_prim);
    report_intersection_conflict(&mut ctx, cast, with_arr);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn generic_same_interface_with_conflicting_instantiations_reports_return_conflict() {
    let body = "\
package p;
import java.lang.String;
import java.lang.Integer;
public class T {
    void m(Object o) {
        Object conflict = (BoxA<String> & BoxA<Integer>) o;
        Object identical = (BoxA<String> & BoxA<String>) o;
    }
}
";
    let (db, sf) = java_setup(&[INTERFACES], body);
    let d = db.db();
    let box_str = generic_class_ty(
        d,
        "p",
        "BoxA",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );
    let box_int = generic_class_ty(
        d,
        "p",
        "BoxA",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "Integer"))],
    );

    let mut ctx = context_for(d, sf, 0, 0);
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    assert_eq!(casts.len(), 2);

    report_intersection_conflict(&mut ctx, casts[0], intersection_ty(d, &[box_str, box_int]));
    report_intersection_conflict(&mut ctx, casts[1], intersection_ty(d, &[box_str, box_str]));

    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::InheritsIncompatibleReturns]
    );
    assert_eq!(diag_args(&ctx, 0), vec!["value"]);
}
