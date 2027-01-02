// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `check_java_functional_exprs` on Java lambda expressions.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_overload_applicability::functional_descriptors::check_java_functional_exprs;
use vlie_type_model::{
    InferTy, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

use super::{
    assert_same_type, class_ty, diag_args, diag_kinds, first_cast, first_lambda, generic_class_ty,
    intersection_ty, java_setup, set_assignment_target, set_assignment_targets, set_cast_target,
};
use crate::common::{array_ty, context_for, find_all_exprs_sorted, prim_ty, resolve_class};

const DEFS: &str = "\
package p;
import java.lang.*; import java.util.List; import java.util.Set;
public interface Marker {}
public interface OnlyDefaults { default void m() {} static void s() {} }
public interface OnlyObj { String toString(); int hashCode(); boolean equals(Object o); }
public interface TwoAbstracts { void a(); void b(); }
public interface RetStr { String f(); }
public interface RetInt { Integer f(); }
public interface RetObj { Object f(); }
public interface Incompat extends RetStr, RetInt {}
public interface GenSam { <T> T apply(T x); }
public interface GenClassAndMethod<U> { <T> T pair(U u, T t); }
public interface Consumer<T> { void accept(T t); }
public interface BiConsumer<A, B> { void accept(A a, B b); }
public interface TriConsumer<A, B, C> { void accept(A a, B b, C c); }
public interface Function<T, R> { R apply(T t); }
public interface IntConsumer { void accept(int x); }
public interface LongConsumer { void accept(long x); }
public interface DoubleConsumer { void accept(double x); }
public interface NumConsumer<T extends Number> { void accept(T t); }
public interface CharSeqConsumer<T extends CharSequence> { void accept(T t); }
public interface FixedAndVar<T> { void accept(int n, T t); }
public interface PairFn<T> { void accept(T a, T b); }
public interface ListConsumer<T> { void accept(List<T> xs); }
public interface WildListConsumer<T> { void accept(List<? extends T> xs); }
public interface ContraListConsumer<T> { void accept(List<? super T> xs); }
public interface StarListConsumer<T> { void accept(List<?> xs, T extra); }
public interface ArrConsumer<T> { void accept(T[] xs); }
public interface NestedArrConsumer<T> { void accept(T[][] xs); }
public class PlainClass {}
public abstract class AbsClass { public abstract void run(); }
public enum Kind { A }
public record Pair(int x, int y) {}
public @interface Tag {}
";

#[test]
fn body_without_functional_expressions_is_a_noop() {
    let body = "package p; public class T { void m() { int x = 1 + 2; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let mut ctx = context_for(db.db(), sf, 0, 0);
    ctx.record_lowering_facts = true;

    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(ctx.sam_conversions.is_empty());
}

#[test]
fn lambda_without_target_or_with_unresolved_cast_is_skipped() {
    let body = "package p; public class T { void m() { Object o = (Object) (() -> {}); } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let cast = first_cast(&ctx);
    let lambda = first_lambda(&ctx);

    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());

    let var_ty = ctx.table.fresh_var();
    ctx.in_progress.expr_tys.insert(cast, var_ty);
    set_assignment_target(&mut ctx, lambda, class_ty(db.db(), "p", "PlainClass"));
    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());

    ctx.in_progress.expr_tys.insert(cast, InferTy::IntLiteral);
    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn lambda_with_undecidable_targets_is_skipped() {
    let body = "package p; public class T<E> { void m() { Object a = () -> {}; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let owner = resolve_class(d, "p", "T");
    let tp = Type::new(
        d,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let iv = Type::new(
        d,
        TypeKind::InferVar {
            id: InferVarId(0),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let err = Type::new_error(d);
    let targets = [
        err,
        tp,
        iv,
        generic_class_ty(d, "p", "Consumer", &[TypeArg::Invariant(tp)]),
        generic_class_ty(d, "p", "Consumer", &[TypeArg::Invariant(err)]),
        generic_class_ty(d, "p", "Consumer", &[TypeArg::Invariant(iv)]),
        generic_class_ty(d, "p", "Consumer", &[TypeArg::Covariant(tp)]),
        intersection_ty(d, &[class_ty(d, "p", "Marker"), tp]),
        array_ty(d, tp),
        Type::new(
            d,
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret: prim_ty(d, PrimitiveType::Int),
                suspend: false,
            },
            Nullability::NotNull,
        ),
    ];

    for target in targets {
        let mut ctx = context_for(d, sf, 0, 0);
        let lambda = first_lambda(&ctx);
        set_assignment_target(&mut ctx, lambda, target);
        check_java_functional_exprs(&mut ctx);
        assert!(ctx.in_progress.diagnostics.is_empty(), "target {target:?}");
    }
}

#[test]
fn lambda_against_non_functional_targets_reports_each_specific_reason() {
    let body = "package p; public class T { void m() { Object x = () -> {}; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();

    let cases = [
        (
            class_ty(d, "p", "PlainClass"),
            DiagnosticKind::NotAFunctionalInterface,
        ),
        (
            class_ty(d, "p", "AbsClass"),
            DiagnosticKind::NotAFunctionalInterface,
        ),
        (
            class_ty(d, "java.lang", "String"),
            DiagnosticKind::NotAFunctionalInterface,
        ),
        (
            class_ty(d, "p", "Kind"),
            DiagnosticKind::NotAFunctionalInterface,
        ),
        (
            class_ty(d, "p", "Pair"),
            DiagnosticKind::NotAFunctionalInterface,
        ),
        (
            class_ty(d, "p", "Tag"),
            DiagnosticKind::NotAFunctionalInterface,
        ),
        (
            class_ty(d, "p", "Marker"),
            DiagnosticKind::FunctionalInterfaceWithoutAbstractMethod,
        ),
        (
            class_ty(d, "p", "OnlyDefaults"),
            DiagnosticKind::FunctionalInterfaceWithoutAbstractMethod,
        ),
        (
            class_ty(d, "p", "OnlyObj"),
            DiagnosticKind::FunctionalInterfaceWithoutAbstractMethod,
        ),
        (
            class_ty(d, "p", "TwoAbstracts"),
            DiagnosticKind::FunctionalInterfaceWithSeveralAbstractMethods,
        ),
        (
            class_ty(d, "p", "Incompat"),
            DiagnosticKind::IncompatibleFunctionDescriptors,
        ),
        (
            intersection_ty(
                d,
                &[
                    class_ty(d, "p", "PlainClass"),
                    class_ty(d, "java.lang", "Runnable"),
                ],
            ),
            DiagnosticKind::IntersectionTargetComponentNotInterface,
        ),
        (
            intersection_ty(
                d,
                &[class_ty(d, "p", "Marker"), class_ty(d, "p", "OnlyDefaults")],
            ),
            DiagnosticKind::FunctionalInterfaceWithoutAbstractMethod,
        ),
        (
            intersection_ty(
                d,
                &[
                    class_ty(d, "p", "RetStr"),
                    class_ty(d, "java.lang", "Runnable"),
                ],
            ),
            DiagnosticKind::FunctionalInterfaceWithSeveralAbstractMethods,
        ),
        (
            intersection_ty(
                d,
                &[class_ty(d, "p", "TwoAbstracts"), class_ty(d, "p", "Marker")],
            ),
            DiagnosticKind::FunctionalInterfaceWithSeveralAbstractMethods,
        ),
        (
            intersection_ty(d, &[class_ty(d, "p", "RetStr"), class_ty(d, "p", "RetInt")]),
            DiagnosticKind::IncompatibleFunctionDescriptors,
        ),
    ];

    for (target, expected_kind) in cases {
        let mut ctx = context_for(d, sf, 0, 0);
        ctx.record_lowering_facts = true;
        let lambda = first_lambda(&ctx);
        set_assignment_target(&mut ctx, lambda, target);
        check_java_functional_exprs(&mut ctx);
        assert_eq!(diag_kinds(&ctx), vec![expected_kind]);
        assert!(ctx.sam_conversions.is_empty());
    }
}

#[test]
fn intersection_component_not_interface_names_the_offending_component() {
    let body =
        "package p; public class T { void m() { Object x = (PlainClass & Runnable) () -> {}; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    let cast = first_cast(&ctx);
    let target = intersection_ty(
        d,
        &[
            class_ty(d, "p", "PlainClass"),
            class_ty(d, "java.lang", "Runnable"),
        ],
    );
    set_cast_target(&mut ctx, cast, target);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::IntersectionTargetComponentNotInterface]
    );
    let args = diag_args(&ctx, 0);
    assert_eq!(args.len(), 1);
    assert!(args[0].contains("PlainClass"));
}

#[test]
fn valid_intersection_cast_targets_accept_lambda_and_record_sam_conversions() {
    let body = "\
package p;
public class T {
    void m() {
        Object a = (Marker & Runnable) () -> {};
        Object b = (Object & Runnable) () -> {};
        Object c = (RetObj & RetStr) () -> null;
    }
}
";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let casts = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Cast { .. }));
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));

    let t0 = intersection_ty(
        d,
        &[
            class_ty(d, "p", "Marker"),
            class_ty(d, "java.lang", "Runnable"),
        ],
    );
    let t1 = intersection_ty(
        d,
        &[
            class_ty(d, "java.lang", "Object"),
            class_ty(d, "java.lang", "Runnable"),
        ],
    );
    let t2 = intersection_ty(d, &[class_ty(d, "p", "RetObj"), class_ty(d, "p", "RetStr")]);
    set_cast_target(&mut ctx, casts[0], t0);
    set_cast_target(&mut ctx, casts[1], t1);
    set_cast_target(&mut ctx, casts[2], t2);

    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert_eq!(ctx.sam_conversions.len(), 3);

    let (fn0, rec0) = ctx.sam_conversions[&lambdas[0]];
    assert_eq!(rec0, t0);
    assert!(matches!(
        fn0.kind(d),
        TypeKind::Function { receiver: None, params, ret, suspend: false }
            if params.is_empty() && *ret.kind(d) == TypeKind::Unit
    ));

    let (fn2, rec2) = ctx.sam_conversions[&lambdas[2]];
    assert_eq!(rec2, t2);
    let TypeKind::Function { ret, .. } = fn2.kind(d) else {
        panic!("expected Function type for merged intersection");
    };
    assert_same_type(d, *ret, class_ty(d, "java.lang", "String"));
}

#[test]
fn lambda_targeting_generic_sam_method_reports_generic_lambda_target_unless_raw() {
    let body =
        "package p; public class T { void m() { Object a = x -> x; Object b = (u, t) -> t; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(
        &mut ctx,
        &lambdas,
        &[
            class_ty(d, "p", "GenSam"),
            class_ty(d, "p", "GenClassAndMethod"),
        ],
    );

    check_java_functional_exprs(&mut ctx);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::GenericLambdaTarget]);
    assert!(!ctx.sam_conversions.contains_key(&lambdas[0]));
    assert!(ctx.sam_conversions.contains_key(&lambdas[1]));

    let mut ctx2 = context_for(d, sf, 0, 0);
    let lambdas2 = find_all_exprs_sorted(&ctx2, |e| matches!(e, Expr::Lambda { .. }));
    let parameterized = generic_class_ty(
        d,
        "p",
        "GenClassAndMethod",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );
    set_assignment_target(&mut ctx2, lambdas2[1], parameterized);
    check_java_functional_exprs(&mut ctx2);
    assert_eq!(diag_kinds(&ctx2), vec![DiagnosticKind::GenericLambdaTarget]);
}

#[test]
fn lambda_arity_mismatch_reports_parameter_types_mismatch() {
    let body = "package p; public class T { void m() { Object a = () -> {}; Object b = x -> {}; Object c = (x, y) -> {}; Object d = (x, y, z) -> {}; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let runnable = class_ty(d, "java.lang", "Runnable");
    let str_ty = class_ty(d, "java.lang", "String");
    let int_ty = class_ty(d, "java.lang", "Integer");
    let str_c = generic_class_ty(d, "p", "Consumer", &[TypeArg::Invariant(str_ty)]);
    let bi_c = generic_class_ty(
        d,
        "p",
        "BiConsumer",
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
    );
    let tri_c = generic_class_ty(
        d,
        "p",
        "TriConsumer",
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(int_ty),
            TypeArg::Invariant(str_ty),
        ],
    );

    let mut ctx = context_for(d, sf, 0, 0);
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(&mut ctx, &lambdas, &[str_c, runnable, str_c, bi_c]);
    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::LambdaParameterTypesMismatch; 4]
    );

    let mut ctx_ok = context_for(d, sf, 0, 0);
    let lambdas_ok = find_all_exprs_sorted(&ctx_ok, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(&mut ctx_ok, &lambdas_ok, &[runnable, str_c, bi_c, tri_c]);
    check_java_functional_exprs(&mut ctx_ok);
    assert!(ctx_ok.in_progress.diagnostics.is_empty());
}

#[test]
fn explicit_lambda_parameter_types_require_exact_match_not_subtyping_or_boxing() {
    let body = "\
package p;
import java.lang.Object;
import java.lang.String;
import java.lang.Integer;
public class T {
    void m() {
        Object exactRef = (String s) -> {};
        Object subRef = (String s) -> {};
        Object superRef = (Object o) -> {};
        Object exactPrim = (int x) -> {};
        Object widePrim = (long x) -> {};
        Object narrowPrim = (int x) -> {};
        Object boxedForPrim = (Integer x) -> {};
        Object primForBoxed = (int x) -> {};
        Object exactDouble = (double d) -> {};
    }
}
";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let str_c = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );
    let obj_c = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "Object"))],
    );
    let int_obj_c = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "Integer"))],
    );
    let int_prim_c = class_ty(d, "p", "IntConsumer");
    let long_prim_c = class_ty(d, "p", "LongConsumer");
    let double_prim_c = class_ty(d, "p", "DoubleConsumer");

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(
        &mut ctx,
        &lambdas,
        &[
            str_c,
            obj_c,
            str_c,
            int_prim_c,
            int_prim_c,
            long_prim_c,
            int_prim_c,
            int_obj_c,
            double_prim_c,
        ],
    );

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::LambdaParameterTypesMismatch; 6]
    );
    for ok in [0, 3, 8] {
        assert!(ctx.sam_conversions.contains_key(&lambdas[ok]));
    }
    for bad in [1, 2, 4, 5, 6, 7] {
        assert!(!ctx.sam_conversions.contains_key(&lambdas[bad]));
    }
}

#[test]
fn var_lambda_parameters_are_skipped_by_type_check() {
    let body = "package p; public class T { void m() { Object one = (var x) -> {}; Object two = (var a, var b) -> {}; Object three = (var a, var b, var c) -> {}; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let str_ty = class_ty(d, "java.lang", "String");
    let int_ty = class_ty(d, "java.lang", "Integer");
    let str_c = generic_class_ty(d, "p", "Consumer", &[TypeArg::Invariant(str_ty)]);
    let bi_c = generic_class_ty(
        d,
        "p",
        "BiConsumer",
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
    );
    let tri_c = generic_class_ty(
        d,
        "p",
        "TriConsumer",
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(int_ty),
            TypeArg::Invariant(str_ty),
        ],
    );

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(&mut ctx, &lambdas, &[str_c, bi_c, tri_c]);
    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert_eq!(ctx.sam_conversions.len(), 3);

    let mut ctx_bad = context_for(d, sf, 0, 0);
    let lambdas2 = find_all_exprs_sorted(&ctx_bad, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_target(&mut ctx_bad, lambdas2[0], bi_c);
    check_java_functional_exprs(&mut ctx_bad);
    assert_eq!(
        diag_kinds(&ctx_bad),
        vec![DiagnosticKind::LambdaParameterTypesMismatch]
    );
}

#[test]
fn wildcard_target_contravariant_and_covariant_explicit_lambda_checks() {
    let body = "\
package p;
import java.lang.Object;
import java.lang.String;
import java.lang.Number;
import java.lang.Integer;
import java.lang.CharSequence;
public class T {
    void m() {
        Object okSuperObj = (Object o) -> {};
        Object okSuperCharSeq = (CharSequence cs) -> {};
        Object okSuperExact = (String s) -> {};
        Object badSuperInt = (Integer i) -> {};
        Object okExtendsInt = (Integer i) -> {};
        Object okExtendsNum = (Number n) -> {};
        Object badExtendsStr = (String s) -> {};
    }
}
";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let super_str = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Contravariant(class_ty(d, "java.lang", "String"))],
    );
    let extends_num = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Covariant(class_ty(d, "java.lang", "Number"))],
    );

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(
        &mut ctx,
        &lambdas,
        &[
            super_str,
            super_str,
            super_str,
            super_str,
            extends_num,
            extends_num,
            extends_num,
        ],
    );

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::TypeMismatch, DiagnosticKind::TypeMismatch]
    );
    assert_eq!(diag_args(&ctx, 0).len(), 2);
    for ok in [0, 1, 2, 4, 5] {
        assert!(ctx.sam_conversions.contains_key(&lambdas[ok]));
    }
    for bad in [3, 6] {
        assert!(!ctx.sam_conversions.contains_key(&lambdas[bad]));
    }
}

#[test]
fn wildcard_target_bound_violation_and_fixed_param_mismatch_report_no_instance() {
    let body = "\
package p;
import java.lang.Object;
import java.lang.String;
import java.lang.Integer;
public class T {
    void m() {
        Object okBound = (Integer i) -> {};
        Object badBound = (String s) -> {};
        Object okCharSeqBound = (String s) -> {};
        Object badCharSeqBound = (Integer i) -> {};
        Object okFixed = (int n, String s) -> {};
        Object badFixed = (String n, Object o) -> {};
    }
}
";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let num_star = generic_class_ty(d, "p", "NumConsumer", &[TypeArg::Star]);
    let cs_star = generic_class_ty(d, "p", "CharSeqConsumer", &[TypeArg::Star]);
    let fixed_star = generic_class_ty(d, "p", "FixedAndVar", &[TypeArg::Star]);

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(
        &mut ctx,
        &lambdas,
        &[num_star, num_star, cs_star, cs_star, fixed_star, fixed_star],
    );

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::NoFunctionalInterfaceInstance; 3]
    );
    for ok in [0, 2, 4] {
        assert!(ctx.sam_conversions.contains_key(&lambdas[ok]));
    }
    for bad in [1, 3, 5] {
        assert!(!ctx.sam_conversions.contains_key(&lambdas[bad]));
    }
}

#[test]
fn wildcard_target_disagreeing_repeated_type_param_reports_param_mismatch() {
    let body = "\
package p;
import java.lang.String;
import java.lang.Integer;
import java.lang.Object;
public class T {
    void m() {
        Object ok = (String a, String b) -> {};
        Object disagree = (String a, Integer b) -> {};
        Object disagreeSuper = (String a, Object b) -> {};
    }
}
";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let pair_star = generic_class_ty(d, "p", "PairFn", &[TypeArg::Star]);

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(&mut ctx, &lambdas, &[pair_star, pair_star, pair_star]);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::LambdaParameterTypesMismatch; 2]
    );
    assert!(ctx.sam_conversions.contains_key(&lambdas[0]));
    assert!(!ctx.sam_conversions.contains_key(&lambdas[1]));
    assert!(!ctx.sam_conversions.contains_key(&lambdas[2]));
}

#[test]
fn wildcard_target_nested_generic_wildcard_and_array_parameter_equating() {
    let body = "\
package p;
import java.lang.String;
import java.util.List;
import java.util.Set;
public class T {
    void m() {
        Object okList = (List<String> xs) -> {};
        Object badSet = (Set<String> xs) -> {};
        Object okWild = (List<? extends String> xs) -> {};
        Object badWild = (List<? super String> xs) -> {};
        Object okContra = (List<? super String> xs) -> {};
        Object okStar = (List<?> xs, String s) -> {};
        Object okArr = (String[] xs) -> {};
        Object badArr = (String xs) -> {};
        Object okNestedArr = (String[][] xs) -> {};
    }
}
";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let list_c = generic_class_ty(d, "p", "ListConsumer", &[TypeArg::Star]);
    let wild_c = generic_class_ty(d, "p", "WildListConsumer", &[TypeArg::Star]);
    let contra_c = generic_class_ty(d, "p", "ContraListConsumer", &[TypeArg::Star]);
    let star_c = generic_class_ty(d, "p", "StarListConsumer", &[TypeArg::Star]);
    let arr_c = generic_class_ty(d, "p", "ArrConsumer", &[TypeArg::Star]);
    let nested_c = generic_class_ty(d, "p", "NestedArrConsumer", &[TypeArg::Star]);

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(
        &mut ctx,
        &lambdas,
        &[
            list_c, list_c, wild_c, wild_c, contra_c, star_c, arr_c, arr_c, nested_c,
        ],
    );

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::NoFunctionalInterfaceInstance; 3]
    );
    for ok in [0, 2, 4, 5, 6, 8] {
        assert!(ctx.sam_conversions.contains_key(&lambdas[ok]));
    }
    for bad in [1, 3, 7] {
        assert!(!ctx.sam_conversions.contains_key(&lambdas[bad]));
    }
}

#[test]
fn wildcard_target_with_uninstantiated_return_wildcard_and_implicit_lambda() {
    let body = "\
package p;
import java.lang.String;
public class T {
    void m() {
        Object explicitStar = (String s) -> s;
        Object implicitStar = s -> s;
        Object wrongArityStar = (String a, String b) -> a;
        Object varStar = (var s) -> s;
    }
}
";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let fn_star = generic_class_ty(d, "p", "Function", &[TypeArg::Star, TypeArg::Star]);

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(&mut ctx, &lambdas, &[fn_star, fn_star, fn_star, fn_star]);

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::LambdaParameterTypesMismatch]
    );
    for ok in [0, 1, 3] {
        assert!(ctx.sam_conversions.contains_key(&lambdas[ok]));
    }
    assert!(!ctx.sam_conversions.contains_key(&lambdas[2]));
}

#[test]
fn record_lowering_facts_flag_controls_sam_conversion_recording_for_lambdas() {
    let body = "package p; import java.lang.String; public class T { void m() { Object a = (String s) -> {}; Object b = (int x) -> {}; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let str_c = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );
    let int_c = class_ty(d, "p", "IntConsumer");

    let mut ctx_off = context_for(d, sf, 0, 0);
    assert!(!ctx_off.record_lowering_facts);
    let lambdas_off = find_all_exprs_sorted(&ctx_off, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(&mut ctx_off, &lambdas_off, &[str_c, int_c]);
    check_java_functional_exprs(&mut ctx_off);
    assert!(ctx_off.in_progress.diagnostics.is_empty() && ctx_off.sam_conversions.is_empty());

    let mut ctx_on = context_for(d, sf, 0, 0);
    ctx_on.record_lowering_facts = true;
    let lambdas_on = find_all_exprs_sorted(&ctx_on, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(&mut ctx_on, &lambdas_on, &[str_c, int_c]);
    check_java_functional_exprs(&mut ctx_on);
    assert!(ctx_on.in_progress.diagnostics.is_empty() && ctx_on.sam_conversions.len() == 2);

    let (fn0, tgt0) = ctx_on.sam_conversions[&lambdas_on[0]];
    assert_eq!(tgt0, str_c);
    let TypeKind::Function { params, ret, .. } = fn0.kind(d) else {
        panic!("expected Function type in sam_conversions");
    };
    assert_eq!(params.len(), 1);
    assert_same_type(d, params[0], class_ty(d, "java.lang", "String"));
    assert_eq!(*ret.kind(d), TypeKind::Unit);

    let (fn1, tgt1) = ctx_on.sam_conversions[&lambdas_on[1]];
    assert_eq!(tgt1, int_c);
    let TypeKind::Function { params: p1, .. } = fn1.kind(d) else {
        panic!("expected Function type in sam_conversions");
    };
    assert_eq!(*p1[0].kind(d), TypeKind::Primitive(PrimitiveType::Int));
}

#[test]
fn cast_target_overrides_assignment_target_on_lambda() {
    let body = "package p; public class T { void m() { Object o = (Runnable) (() -> {}); } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let runnable = class_ty(d, "java.lang", "Runnable");
    let plain = class_ty(d, "p", "PlainClass");

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let cast = first_cast(&ctx);
    let lambda = first_lambda(&ctx);
    set_cast_target(&mut ctx, cast, runnable);
    set_assignment_target(&mut ctx, lambda, plain);
    check_java_functional_exprs(&mut ctx);
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert_eq!(ctx.sam_conversions[&lambda].1, runnable);

    let mut ctx2 = context_for(d, sf, 0, 0);
    let cast2 = first_cast(&ctx2);
    let lambda2 = first_lambda(&ctx2);
    set_cast_target(&mut ctx2, cast2, plain);
    set_assignment_target(&mut ctx2, lambda2, runnable);
    check_java_functional_exprs(&mut ctx2);
    assert_eq!(
        diag_kinds(&ctx2),
        vec![DiagnosticKind::NotAFunctionalInterface]
    );
}

#[test]
fn explicit_lambda_with_unresolvable_param_type_is_silent_for_wildcard_and_concrete_targets() {
    let body = "package p; public class T { void m() { Object o = (UnknownType x) -> {}; } }";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    for target in [
        generic_class_ty(d, "p", "Consumer", &[TypeArg::Star]),
        generic_class_ty(
            d,
            "p",
            "Consumer",
            &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
        ),
    ] {
        let mut ctx = context_for(d, sf, 0, 0);
        let lambda = first_lambda(&ctx);
        set_assignment_target(&mut ctx, lambda, target);
        check_java_functional_exprs(&mut ctx);
        assert!(ctx.in_progress.diagnostics.is_empty());
    }
}

#[test]
fn explicit_lambda_with_array_parameterized_and_raw_target_checks() {
    let body = "\
package p;
import java.lang.Object;
import java.lang.String;
import java.lang.Integer;
import java.util.List;
public class T {
    void m() {
        Object okList = (List<String> xs) -> {};
        Object badList = (List<Integer> xs) -> {};
        Object okArr = (int[] xs) -> {};
        Object badArr = (long[] xs) -> {};
        Object okRaw = (Object o) -> {};
        Object badRaw = (String s) -> {};
    }
}
";
    let (db, sf) = java_setup(&[DEFS], body);
    let d = db.db();
    let list_str = generic_class_ty(
        d,
        "java.util",
        "List",
        &[TypeArg::Invariant(class_ty(d, "java.lang", "String"))],
    );
    let list_c = generic_class_ty(d, "p", "Consumer", &[TypeArg::Invariant(list_str)]);
    let int_arr_c = generic_class_ty(
        d,
        "p",
        "Consumer",
        &[TypeArg::Invariant(array_ty(
            d,
            prim_ty(d, PrimitiveType::Int),
        ))],
    );
    let raw_c = class_ty(d, "p", "Consumer");

    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    set_assignment_targets(
        &mut ctx,
        &lambdas,
        &[list_c, list_c, int_arr_c, int_arr_c, raw_c, raw_c],
    );

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::LambdaParameterTypesMismatch; 3]
    );
    for ok in [0, 2, 4] {
        assert!(ctx.sam_conversions.contains_key(&lambdas[ok]));
    }
    for bad in [1, 3, 5] {
        assert!(!ctx.sam_conversions.contains_key(&lambdas[bad]));
    }
}
