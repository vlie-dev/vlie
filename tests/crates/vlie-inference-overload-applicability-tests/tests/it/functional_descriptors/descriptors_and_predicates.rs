// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `takes_no_lambda`, `takes_no_callable_ref`, `is_non_object_class`,
//! `function_type`, and `target_descriptor`.

use vlie_inference_overload_applicability::functional_descriptors::{
    Descriptor, function_type, is_non_object_class, takes_no_callable_ref, takes_no_lambda,
    target_descriptor,
};
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{
    assert_same_type, class_ty, configure_sam_with_receiver, generic_class_ty, intersection_ty,
    java_setup, kotlin_setup,
};
use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, array_ty, context_for, prim_ty, resolve_class,
    unit_ty,
};

const JAVA_HOST: &str = "package host; public class Host { public void host() {} }";
const KT_HOST: &str = "package host\nclass Host { fun host() {} }\n";

const JAVA_INTERFACES: &str = "\
package p;
import java.lang.*; import java.util.List;
public class CheckedA extends Exception {}
public class CheckedB extends CheckedA {}
public class CheckedC extends Exception {}
public class CheckedD extends CheckedB {}
public interface Marker {}
public interface MarkerTwo {}
public interface OnlyDefaults { default void a() {} static void b() {} }
public interface OnlyObjectMethods { String toString(); boolean equals(Object o); int hashCode(); }
public interface SamSimple { int apply(String s); }
public interface SamWithDefaultsAndObject {
    String compute(int a, long b);
    default void helper() {} default String extra(int x) { return null; } static int util() { return 0; }
    String toString(); boolean equals(Object other); int hashCode();
}
public interface TwoAbstracts { void first(); void second(); }
public interface DefaultOverridesAbstract extends SamSimple { default int apply(String s) { return s.length(); } }
public interface InheritedMarker extends Marker, OnlyDefaults {}
public interface GenFn<T, R> { R apply(T x); }
public interface BiGenFn<A, B, R> { R combine(A a, B b); }
public interface StringToInt extends GenFn<String, Integer> {}
public interface BoundedGen<T extends Number> { T next(T prev); }
public interface GenericSamMethod { <T> T identity(T x); }
public interface GenericClassAndMethod<U> { <T> T pair(U u, T t); }
public interface SamThrows { void run() throws CheckedA; }
public interface SamThrowsMulti { String call(int n) throws CheckedA, CheckedC; }
public interface BaseRetObj { Object get() throws CheckedA; }
public interface BaseRetStr { String get() throws CheckedB; }
public interface BaseRetCharSeq { CharSequence get() throws CheckedA; }
public interface BaseRetInt { Integer get() throws CheckedC; }
public interface MergedCompat extends BaseRetObj, BaseRetStr {}
public interface MergedThreeWay extends BaseRetObj, BaseRetCharSeq, BaseRetStr {}
public interface MergedIncompat extends BaseRetStr, BaseRetInt {}
public interface ThrowSub1 { void op() throws CheckedB, CheckedC; }
public interface ThrowSub2 { void op() throws CheckedA; }
public interface MergedThrows extends ThrowSub1, ThrowSub2 {}
public interface ThrowNone { void op(); }
public interface MergedThrowsEmpty extends ThrowSub1, ThrowNone {}
public interface ThrowDeep1 { void run() throws CheckedD; }
public interface ThrowDeep2 { void run() throws CheckedA; }
public interface MergedDeepThrows extends ThrowDeep1, ThrowDeep2 {}
public interface PrimIntA { int f(); }
public interface PrimIntB { int f(); }
public interface PrimLong { long f(); }
public interface MergedPrimSame extends PrimIntA, PrimIntB {}
public interface MergedPrimDiff extends PrimIntA, PrimLong {}
public interface VoidA { void g(); }
public interface VoidB { void g(); }
public interface ObjG { Object g(); }
public interface MergedVoidSame extends VoidA, VoidB {}
public interface MergedVoidObj extends VoidA, ObjG {}
public interface BoxedInt { Integer f(); }
public interface MergedPrimVsBoxed extends PrimIntA, BoxedInt {}
public class PlainClass {}
public abstract class AbstractClass { public abstract void run(); }
public enum Color { RED, GREEN }
public record Point(int x, int y) {}
public @interface MyAnno {}
public interface ListFn<T> { List<T> wrap(T item); }
public interface VarargsSam { int sum(int... values); }
public interface ArraySam { String[] split(String input); }
";

#[test]
fn takes_no_lambda_classifies_java_interfaces_and_non_interfaces() {
    let (db, sf) = java_setup(&[JAVA_INTERFACES], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    for name in [
        "SamSimple",
        "SamWithDefaultsAndObject",
        "StringToInt",
        "GenFn",
        "GenericSamMethod",
        "VarargsSam",
        "ArraySam",
    ] {
        assert!(
            !takes_no_lambda(class_ty(d, "p", name), &ctx),
            "SAM p.{name}"
        );
    }
    assert!(!takes_no_lambda(class_ty(d, "java.lang", "Runnable"), &ctx));

    for name in [
        "Marker",
        "OnlyDefaults",
        "OnlyObjectMethods",
        "DefaultOverridesAbstract",
        "InheritedMarker",
        "TwoAbstracts",
    ] {
        assert!(
            takes_no_lambda(class_ty(d, "p", name), &ctx),
            "non-SAM p.{name}"
        );
    }

    for (pkg, name) in [
        ("java.lang", "Object"),
        ("java.lang", "String"),
        ("p", "PlainClass"),
        ("p", "AbstractClass"),
        ("p", "Color"),
        ("p", "Point"),
        ("p", "MyAnno"),
    ] {
        assert!(
            !takes_no_lambda(class_ty(d, pkg, name), &ctx),
            "non-interface {pkg}.{name}"
        );
    }

    assert!(!takes_no_lambda(prim_ty(d, PrimitiveType::Int), &ctx));
    assert!(!takes_no_lambda(prim_ty(d, PrimitiveType::Boolean), &ctx));
    assert!(!takes_no_lambda(unit_ty(d), &ctx));
    assert!(!takes_no_lambda(Type::new_error(d), &ctx));
    assert!(!takes_no_lambda(
        array_ty(d, prim_ty(d, PrimitiveType::Int)),
        &ctx
    ));
    let inter = intersection_ty(
        d,
        &[class_ty(d, "p", "Marker"), class_ty(d, "p", "SamSimple")],
    );
    assert!(!takes_no_lambda(inter, &ctx));
}

#[test]
fn takes_no_lambda_and_callable_ref_in_kotlin_context() {
    let kt_defs = "\
package k
fun interface FunIface { fun invoke(x: Int): String }
fun interface SuspendFun { suspend fun run(s: String): Int }
fun interface GenericFun<T, R> { fun map(t: T): R }
interface PlainIface { fun act(x: Int): String }
interface EmptyKtIface
interface TwoKtIface { fun a(); fun b() }
class KtClass
enum class KtEnum { A }
";
    let (db, sf, _) = kotlin_setup(&[JAVA_INTERFACES], &[kt_defs], KT_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    for name in ["FunIface", "SuspendFun", "GenericFun", "KtClass", "KtEnum"] {
        assert!(!takes_no_lambda(class_ty(d, "k", name), &ctx));
    }
    for name in ["PlainIface", "EmptyKtIface", "TwoKtIface"] {
        assert!(takes_no_lambda(class_ty(d, "k", name), &ctx));
        assert!(takes_no_callable_ref(class_ty(d, "k", name), &ctx));
    }
    assert!(!takes_no_lambda(class_ty(d, "p", "SamSimple"), &ctx));
    assert!(takes_no_lambda(class_ty(d, "p", "Marker"), &ctx));
    assert!(takes_no_lambda(class_ty(d, "p", "TwoAbstracts"), &ctx));
    assert!(!takes_no_callable_ref(class_ty(d, "k", "FunIface"), &ctx));
    assert!(!takes_no_callable_ref(class_ty(d, "k", "SuspendFun"), &ctx));
    assert!(takes_no_callable_ref(class_ty(d, "p", "Marker"), &ctx));
    assert!(takes_no_callable_ref(
        class_ty(d, "p", "TwoAbstracts"),
        &ctx
    ));
    assert!(!takes_no_callable_ref(class_ty(d, "p", "SamSimple"), &ctx));

    let str_ty = class_ty(d, "kotlin", "String");
    let int_ty = class_ty(d, "kotlin", "Int");
    let reflective = [
        generic_class_ty(
            d,
            "kotlin.reflect",
            "KFunction0",
            &[TypeArg::Invariant(str_ty)],
        ),
        generic_class_ty(
            d,
            "kotlin.reflect",
            "KFunction1",
            &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
        ),
        generic_class_ty(
            d,
            "kotlin.reflect",
            "KProperty0",
            &[TypeArg::Invariant(str_ty)],
        ),
        generic_class_ty(
            d,
            "kotlin.reflect",
            "KProperty1",
            &[TypeArg::Invariant(int_ty), TypeArg::Invariant(str_ty)],
        ),
        generic_class_ty(
            d,
            "kotlin.reflect",
            "KCallable",
            &[TypeArg::Invariant(str_ty)],
        ),
        generic_class_ty(d, "kotlin", "Function", &[TypeArg::Invariant(str_ty)]),
        generic_class_ty(
            d,
            "kotlin.reflect",
            "KFunction",
            &[TypeArg::Invariant(str_ty)],
        ),
        generic_class_ty(
            d,
            "kotlin.reflect",
            "KProperty",
            &[TypeArg::Invariant(str_ty)],
        ),
    ];
    for rty in reflective {
        assert!(
            !takes_no_callable_ref(rty, &ctx),
            "reflective type accepts callable refs"
        );
    }
    for rty in &reflective[2..] {
        assert!(
            takes_no_lambda(*rty, &ctx),
            "reflective non-FunctionN rejects lambdas"
        );
    }
    assert!(!takes_no_callable_ref(prim_ty(d, PrimitiveType::Int), &ctx));
    assert!(!takes_no_callable_ref(unit_ty(d), &ctx));
    assert!(!takes_no_callable_ref(Type::new_error(d), &ctx));
}

#[test]
fn is_non_object_class_distinguishes_object_any_classes_and_interfaces() {
    let (db, sf) = java_setup(&[JAVA_INTERFACES], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    assert!(!is_non_object_class(
        class_ty(d, "java.lang", "Object"),
        &ctx
    ));
    for (pkg, name) in [
        ("java.lang", "String"),
        ("java.lang", "Integer"),
        ("java.lang", "Number"),
        ("p", "PlainClass"),
        ("p", "AbstractClass"),
        ("p", "Color"),
        ("p", "Point"),
        ("p", "MyAnno"),
    ] {
        assert!(
            is_non_object_class(class_ty(d, pkg, name), &ctx),
            "{pkg}.{name}"
        );
    }
    for (pkg, name) in [
        ("java.lang", "Runnable"),
        ("p", "SamSimple"),
        ("p", "Marker"),
        ("p", "TwoAbstracts"),
        ("java.util", "List"),
    ] {
        assert!(
            !is_non_object_class(class_ty(d, pkg, name), &ctx),
            "{pkg}.{name}"
        );
    }

    assert!(!is_non_object_class(
        prim_ty(d, PrimitiveType::Double),
        &ctx
    ));
    assert!(!is_non_object_class(prim_ty(d, PrimitiveType::Int), &ctx));
    assert!(!is_non_object_class(
        array_ty(d, class_ty(d, "java.lang", "String")),
        &ctx
    ));
    assert!(!is_non_object_class(unit_ty(d), &ctx));
    assert!(!is_non_object_class(Type::new_error(d), &ctx));
    let inter = intersection_ty(
        d,
        &[class_ty(d, "p", "PlainClass"), class_ty(d, "p", "Marker")],
    );
    assert!(!is_non_object_class(inter, &ctx));
}

#[test]
fn is_non_object_class_treats_kotlin_any_as_object_and_value_class_as_class() {
    let kt_defs = "\
package k
class Regular
open class OpenBase
abstract class AbsBase
value class Wrapped(val x: Int)
enum class Kind { ONE }
fun interface Sam { fun go() }
interface Plain { fun go() }
";
    let (db, sf, _) = kotlin_setup(&[], &[kt_defs], KT_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    assert!(!is_non_object_class(class_ty(d, "kotlin", "Any"), &ctx));
    assert!(!is_non_object_class(
        class_ty(d, "java.lang", "Object"),
        &ctx
    ));
    for (pkg, name) in [
        ("k", "Regular"),
        ("k", "OpenBase"),
        ("k", "AbsBase"),
        ("k", "Wrapped"),
        ("k", "Kind"),
        ("kotlin", "String"),
    ] {
        assert!(
            is_non_object_class(class_ty(d, pkg, name), &ctx),
            "{pkg}.{name}"
        );
    }
    assert!(!is_non_object_class(class_ty(d, "k", "Sam"), &ctx));
    assert!(!is_non_object_class(class_ty(d, "k", "Plain"), &ctx));
}

#[test]
fn target_descriptor_extracts_simple_varargs_array_and_default_excluded_java_sams() {
    let (db, sf) = java_setup(&[JAVA_INTERFACES], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    let runnable_ft =
        function_type(class_ty(d, "java.lang", "Runnable"), &ctx).expect("Runnable is functional");
    assert!(runnable_ft.receiver.is_none());
    assert!(runnable_ft.params.is_empty());
    assert_eq!(*runnable_ft.ret.kind(d), TypeKind::Unit);
    assert!(!runnable_ft.suspend && runnable_ft.thrown.is_empty() && !runnable_ft.generic);

    let simple_ft =
        function_type(class_ty(d, "p", "SamSimple"), &ctx).expect("SamSimple is functional");
    assert_eq!(simple_ft.params.len(), 1);
    assert_same_type(d, simple_ft.params[0], class_ty(d, "java.lang", "String"));
    assert_eq!(
        *simple_ft.ret.kind(d),
        TypeKind::Primitive(PrimitiveType::Int)
    );

    let complex_ft = function_type(class_ty(d, "p", "SamWithDefaultsAndObject"), &ctx)
        .expect("defaults, static, and Object methods do not break SAM");
    assert_eq!(complex_ft.params.len(), 2);
    assert_eq!(
        *complex_ft.params[0].kind(d),
        TypeKind::Primitive(PrimitiveType::Int)
    );
    assert_eq!(
        *complex_ft.params[1].kind(d),
        TypeKind::Primitive(PrimitiveType::Long)
    );
    assert_same_type(d, complex_ft.ret, class_ty(d, "java.lang", "String"));

    let throws_ft =
        function_type(class_ty(d, "p", "SamThrows"), &ctx).expect("SamThrows is functional");
    assert_eq!(throws_ft.thrown.len(), 1);
    assert_same_type(d, throws_ft.thrown[0], class_ty(d, "p", "CheckedA"));

    let multi_ft = function_type(class_ty(d, "p", "SamThrowsMulti"), &ctx)
        .expect("SamThrowsMulti is functional");
    assert_eq!(multi_ft.params.len(), 1);
    assert_eq!(multi_ft.thrown.len(), 2);
    assert_same_type(d, multi_ft.thrown[0], class_ty(d, "p", "CheckedA"));
    assert_same_type(d, multi_ft.thrown[1], class_ty(d, "p", "CheckedC"));

    let varargs_ft =
        function_type(class_ty(d, "p", "VarargsSam"), &ctx).expect("VarargsSam is functional");
    assert_eq!(varargs_ft.params.len(), 1);
    assert!(matches!(
        varargs_ft.params[0].kind(d),
        TypeKind::Array(elem) if *elem.kind(d) == TypeKind::Primitive(PrimitiveType::Int)
    ));
    assert_eq!(
        *varargs_ft.ret.kind(d),
        TypeKind::Primitive(PrimitiveType::Int)
    );

    let array_ft =
        function_type(class_ty(d, "p", "ArraySam"), &ctx).expect("ArraySam is functional");
    assert_eq!(array_ft.params.len(), 1);
    assert!(matches!(array_ft.ret.kind(d), TypeKind::Array(_)));
}

#[test]
fn target_descriptor_handles_generic_parameterized_inherited_and_raw_sams() {
    let (db, sf) = java_setup(&[JAVA_INTERFACES], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    let str_ty = class_ty(d, "java.lang", "String");
    let int_ty = class_ty(d, "java.lang", "Integer");
    let num_ty = class_ty(d, "java.lang", "Number");
    let obj_ty = class_ty(d, "java.lang", "Object");

    let param_gen = generic_class_ty(
        d,
        "p",
        "GenFn",
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
    );
    let ft = function_type(param_gen, &ctx).expect("GenFn<String, Integer> is functional");
    assert_eq!(ft.params.len(), 1);
    assert_same_type(d, ft.params[0], str_ty);
    assert_same_type(d, ft.ret, int_ty);
    assert!(!ft.generic);

    let bi_gen = generic_class_ty(
        d,
        "p",
        "BiGenFn",
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(int_ty),
            TypeArg::Invariant(num_ty),
        ],
    );
    let bi_ft = function_type(bi_gen, &ctx).expect("BiGenFn<String, Integer, Number>");
    assert_eq!(bi_ft.params.len(), 2);
    assert_same_type(d, bi_ft.params[0], str_ty);
    assert_same_type(d, bi_ft.params[1], int_ty);
    assert_same_type(d, bi_ft.ret, num_ty);

    let raw_ft = function_type(class_ty(d, "p", "GenFn"), &ctx).expect("raw GenFn");
    assert_same_type(d, raw_ft.params[0], obj_ty);
    assert_same_type(d, raw_ft.ret, obj_ty);

    let raw_bounded = function_type(class_ty(d, "p", "BoundedGen"), &ctx).expect("raw BoundedGen");
    assert_same_type(d, raw_bounded.params[0], num_ty);
    assert_same_type(d, raw_bounded.ret, num_ty);

    let sub_ft = function_type(class_ty(d, "p", "StringToInt"), &ctx).expect("StringToInt");
    assert_same_type(d, sub_ft.params[0], str_ty);
    assert_same_type(d, sub_ft.ret, int_ty);

    let list_ft = function_type(
        generic_class_ty(d, "p", "ListFn", &[TypeArg::Invariant(str_ty)]),
        &ctx,
    )
    .expect("ListFn<String>");
    assert_same_type(
        d,
        list_ft.ret,
        generic_class_ty(d, "java.util", "List", &[TypeArg::Invariant(str_ty)]),
    );

    assert!(
        function_type(class_ty(d, "p", "GenericSamMethod"), &ctx)
            .expect("GenericSamMethod")
            .generic
    );

    let both_ft = function_type(
        generic_class_ty(
            d,
            "p",
            "GenericClassAndMethod",
            &[TypeArg::Invariant(str_ty)],
        ),
        &ctx,
    )
    .expect("parameterized GenericClassAndMethod");
    assert!(both_ft.generic && both_ft.params.len() == 2);
    assert_same_type(d, both_ft.params[0], str_ty);

    let raw_both =
        function_type(class_ty(d, "p", "GenericClassAndMethod"), &ctx).expect("raw both");
    assert!(
        !raw_both.generic,
        "raw functional interface erases generic SAM method"
    );
    assert_same_type(d, raw_both.params[0], obj_ty);
    assert_same_type(d, raw_both.params[1], obj_ty);
    assert_same_type(d, raw_both.ret, obj_ty);
}

#[test]
fn target_descriptor_rejects_non_functional_and_returns_unknown_for_non_nominal() {
    let (db, sf) = java_setup(&[JAVA_INTERFACES], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    for name in [
        "Marker",
        "MarkerTwo",
        "OnlyDefaults",
        "OnlyObjectMethods",
        "InheritedMarker",
        "TwoAbstracts",
        "DefaultOverridesAbstract",
        "PlainClass",
        "AbstractClass",
        "Color",
        "Point",
        "MyAnno",
    ] {
        let ty = class_ty(d, "p", name);
        assert!(matches!(
            target_descriptor(ty, &ctx),
            Descriptor::NotFunctional(())
        ));
        assert!(function_type(ty, &ctx).is_none());
    }

    let tp = Type::new(
        d,
        TypeKind::TypeParam {
            owner: resolve_class(d, "p", "GenFn"),
            index: 0,
        },
        Nullability::NotNull,
    );
    for unknown_ty in [
        prim_ty(d, PrimitiveType::Int),
        prim_ty(d, PrimitiveType::Double),
        unit_ty(d),
        array_ty(d, class_ty(d, "java.lang", "String")),
        Type::new_error(d),
        tp,
    ] {
        assert!(matches!(
            target_descriptor(unknown_ty, &ctx),
            Descriptor::Unknown
        ));
    }
}

#[test]
fn target_descriptor_merges_inherited_override_equivalent_methods_and_intersects_throws() {
    let (db, sf) = java_setup(&[JAVA_INTERFACES], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    let compat_ft =
        function_type(class_ty(d, "p", "MergedCompat"), &ctx).expect("MergedCompat merges");
    assert_same_type(d, compat_ft.ret, class_ty(d, "java.lang", "String"));
    assert_eq!(compat_ft.thrown.len(), 1);
    assert_same_type(d, compat_ft.thrown[0], class_ty(d, "p", "CheckedB"));

    let three_ft =
        function_type(class_ty(d, "p", "MergedThreeWay"), &ctx).expect("MergedThreeWay merges");
    assert_same_type(d, three_ft.ret, class_ty(d, "java.lang", "String"));
    assert_eq!(three_ft.thrown.len(), 1);
    assert_same_type(d, three_ft.thrown[0], class_ty(d, "p", "CheckedB"));

    let merged_throws =
        function_type(class_ty(d, "p", "MergedThrows"), &ctx).expect("MergedThrows merges");
    assert_eq!(merged_throws.thrown.len(), 1);
    assert_same_type(d, merged_throws.thrown[0], class_ty(d, "p", "CheckedB"));

    let deep_throws =
        function_type(class_ty(d, "p", "MergedDeepThrows"), &ctx).expect("MergedDeepThrows");
    assert_eq!(deep_throws.thrown.len(), 1);
    assert_same_type(d, deep_throws.thrown[0], class_ty(d, "p", "CheckedD"));

    let empty_throws =
        function_type(class_ty(d, "p", "MergedThrowsEmpty"), &ctx).expect("MergedThrowsEmpty");
    assert!(empty_throws.thrown.is_empty());

    let prim_same =
        function_type(class_ty(d, "p", "MergedPrimSame"), &ctx).expect("MergedPrimSame");
    assert_eq!(
        *prim_same.ret.kind(d),
        TypeKind::Primitive(PrimitiveType::Int)
    );

    let void_same =
        function_type(class_ty(d, "p", "MergedVoidSame"), &ctx).expect("MergedVoidSame");
    assert_eq!(*void_same.ret.kind(d), TypeKind::Unit);

    for bad in [
        "MergedIncompat",
        "MergedPrimDiff",
        "MergedPrimVsBoxed",
        "MergedVoidObj",
    ] {
        assert!(matches!(
            target_descriptor(class_ty(d, "p", bad), &ctx),
            Descriptor::NotFunctional(())
        ));
    }
}

#[test]
fn target_descriptor_evaluates_intersection_functional_types() {
    let (db, sf) = java_setup(&[JAVA_INTERFACES], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    let marker = class_ty(d, "p", "Marker");
    let marker2 = class_ty(d, "p", "MarkerTwo");
    let only_def = class_ty(d, "p", "OnlyDefaults");
    let runnable = class_ty(d, "java.lang", "Runnable");
    let obj = class_ty(d, "java.lang", "Object");
    let sam = class_ty(d, "p", "SamSimple");
    let ret_obj = class_ty(d, "p", "BaseRetObj");
    let ret_cs = class_ty(d, "p", "BaseRetCharSeq");
    let ret_str = class_ty(d, "p", "BaseRetStr");
    let ret_int = class_ty(d, "p", "BaseRetInt");
    let two = class_ty(d, "p", "TwoAbstracts");
    let plain = class_ty(d, "p", "PlainClass");

    let ft1 =
        function_type(intersection_ty(d, &[marker, runnable]), &ctx).expect("Marker & Runnable");
    assert!(ft1.params.is_empty() && *ft1.ret.kind(d) == TypeKind::Unit);

    let ft2 = function_type(intersection_ty(d, &[obj, sam]), &ctx).expect("Object & SamSimple");
    assert_eq!(ft2.params.len(), 1);
    assert_eq!(*ft2.ret.kind(d), TypeKind::Primitive(PrimitiveType::Int));

    let ft3 =
        function_type(intersection_ty(d, &[ret_obj, ret_str]), &ctx).expect("BaseRetObj & Str");
    assert_same_type(d, ft3.ret, class_ty(d, "java.lang", "String"));
    assert_eq!(ft3.thrown.len(), 1);
    assert_same_type(d, ft3.thrown[0], class_ty(d, "p", "CheckedB"));

    let ft4 = function_type(intersection_ty(d, &[ret_obj, ret_cs, ret_str]), &ctx)
        .expect("three-way intersection");
    assert_same_type(d, ft4.ret, class_ty(d, "java.lang", "String"));

    let ft5 = function_type(
        intersection_ty(d, &[marker, marker2, only_def, runnable]),
        &ctx,
    )
    .expect("multiple markers plus SAM");
    assert!(ft5.params.is_empty());

    let non_functional = [
        intersection_ty(d, &[marker, only_def]),
        intersection_ty(d, &[runnable, sam]),
        intersection_ty(d, &[ret_str, ret_int]),
        intersection_ty(d, &[plain, runnable]),
        intersection_ty(d, &[runnable, plain]),
        intersection_ty(d, &[two, marker]),
        intersection_ty(d, &[class_ty(d, "p", "MergedIncompat"), marker]),
    ];
    for ty in non_functional {
        assert!(matches!(
            target_descriptor(ty, &ctx),
            Descriptor::NotFunctional(())
        ));
    }
    for ty in [
        intersection_ty(d, &[prim_ty(d, PrimitiveType::Int), runnable]),
        intersection_ty(d, &[Type::new_error(d), runnable]),
    ] {
        assert!(matches!(target_descriptor(ty, &ctx), Descriptor::Unknown));
    }
}

#[test]
fn target_descriptor_in_kotlin_respects_fun_interface_suspend_and_extension_receiver() {
    let kt_defs = "\
package k
fun interface SimpleFun { fun run(a: Int, b: String): Boolean }
fun interface SuspendFun { suspend fun exec(x: String): Int }
fun interface ExtFun { fun String.transform(n: Int): Long }
fun interface SuspendExtFun { suspend fun String.process(n: Int): Boolean }
fun interface GenericKtFun<A, B> { fun map(a: A): B }
interface PlainKt { fun run(a: Int): Int }
interface EmptyKt
interface TwoKt { fun a(); fun b() }
";
    let (db, sf, _) = kotlin_setup(&[JAVA_INTERFACES], &[kt_defs], KT_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();
    let kt_str = class_ty(d, "kotlin", "String");
    let kt_int = class_ty(d, "kotlin", "Int");

    let simple = function_type(class_ty(d, "k", "SimpleFun"), &ctx).expect("SimpleFun");
    assert!(simple.receiver.is_none() && simple.params.len() == 2 && !simple.suspend);

    let susp = function_type(class_ty(d, "k", "SuspendFun"), &ctx).expect("SuspendFun");
    assert!(susp.suspend && susp.receiver.is_none() && susp.params.len() == 1);

    let ext = function_type(class_ty(d, "k", "ExtFun"), &ctx).expect("ExtFun");
    assert_same_type(d, ext.receiver.expect("receiver"), kt_str);
    assert_eq!(ext.params.len(), 1);
    assert!(!ext.suspend);

    let susp_ext = function_type(class_ty(d, "k", "SuspendExtFun"), &ctx).expect("SuspendExtFun");
    assert!(susp_ext.suspend);
    assert_same_type(d, susp_ext.receiver.expect("receiver"), kt_str);
    assert_eq!(susp_ext.params.len(), 1);

    let gen_kt = generic_class_ty(
        d,
        "k",
        "GenericKtFun",
        &[TypeArg::Invariant(kt_str), TypeArg::Invariant(kt_int)],
    );
    let gen_kt_ft = function_type(gen_kt, &ctx).expect("GenericKtFun<String, Int>");
    assert_same_type(d, gen_kt_ft.params[0], kt_str);
    assert_same_type(d, gen_kt_ft.ret, kt_int);

    for bad in ["PlainKt", "EmptyKt", "TwoKt"] {
        assert!(matches!(
            target_descriptor(class_ty(d, "k", bad), &ctx),
            Descriptor::NotFunctional(())
        ));
    }

    let java_sam = function_type(class_ty(d, "p", "SamSimple"), &ctx).expect("Java SAM in Kotlin");
    assert_eq!(java_sam.params.len(), 1);
    assert!(!java_sam.suspend && java_sam.receiver.is_none());

    assert!(matches!(
        target_descriptor(
            intersection_ty(
                d,
                &[class_ty(d, "p", "Marker"), class_ty(d, "k", "PlainKt")]
            ),
            &ctx
        ),
        Descriptor::NotFunctional(())
    ));
}

#[test]
fn target_descriptor_in_java_treats_plain_kotlin_single_abstract_interface_as_functional() {
    let kt_src = "\
package k
interface PlainKt { fun compute(x: Int): String }
fun interface SuspendKt { suspend fun work(x: Int): String }
";
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_kotlin(kt_src);
    let (sf, _) = db.add_java(JAVA_HOST);
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    let ft = function_type(class_ty(d, "k", "PlainKt"), &ctx).expect("PlainKt in Java");
    assert_eq!(ft.params.len(), 1);
    assert!(!ft.suspend && ft.receiver.is_none());

    let susp = function_type(class_ty(d, "k", "SuspendKt"), &ctx).expect("SuspendKt in Java");
    assert!(!susp.suspend && susp.receiver.is_none());
}

#[test]
fn sam_with_receiver_plugin_promotes_first_param_on_direct_and_inherited_annotations() {
    let java_sam = "\
package g;
import java.lang.String;
public @interface HasImplicitReceiver {}
public @interface OtherAnno {}
@HasImplicitReceiver public interface Action<T> { void execute(T target); }
@g.HasImplicitReceiver public interface BiAction<T, U> { void run(T self, U arg); }
public interface SubAction<T> extends Action<T> {}
public interface DeepSubAction<T> extends SubAction<T> {}
@HasImplicitReceiver public interface ZeroArgAction { void run(); }
@OtherAnno public interface PlainAction<T> { void execute(T target); }
";
    let (mut db, sf, file_id) = kotlin_setup(&[java_sam], &[], KT_HOST);
    configure_sam_with_receiver(&mut db, file_id, &["g.HasImplicitReceiver"]);

    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();
    let str_ty = class_ty(d, "java.lang", "String");
    let int_ty = class_ty(d, "java.lang", "Integer");

    let ft = function_type(
        generic_class_ty(d, "g", "Action", &[TypeArg::Invariant(str_ty)]),
        &ctx,
    )
    .expect("Action<String>");
    assert_same_type(d, ft.receiver.expect("promoted receiver"), str_ty);
    assert!(ft.params.is_empty());

    let bi_ft = function_type(
        generic_class_ty(
            d,
            "g",
            "BiAction",
            &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        ),
        &ctx,
    )
    .expect("BiAction");
    assert_same_type(
        d,
        bi_ft.receiver.expect("qualified annotation receiver"),
        str_ty,
    );
    assert_eq!(bi_ft.params.len(), 1);
    assert_same_type(d, bi_ft.params[0], int_ty);

    let sub_ft = function_type(
        generic_class_ty(d, "g", "SubAction", &[TypeArg::Invariant(str_ty)]),
        &ctx,
    )
    .expect("SubAction");
    assert_same_type(d, sub_ft.receiver.expect("inherited receiver"), str_ty);
    assert!(sub_ft.params.is_empty());

    let deep_ft = function_type(
        generic_class_ty(d, "g", "DeepSubAction", &[TypeArg::Invariant(int_ty)]),
        &ctx,
    )
    .expect("DeepSubAction");
    assert_same_type(d, deep_ft.receiver.expect("transitive receiver"), int_ty);
    assert!(deep_ft.params.is_empty());

    let zero = function_type(class_ty(d, "g", "ZeroArgAction"), &ctx).expect("ZeroArgAction");
    assert!(zero.receiver.is_none() && zero.params.is_empty());

    let plain = function_type(
        generic_class_ty(d, "g", "PlainAction", &[TypeArg::Invariant(str_ty)]),
        &ctx,
    )
    .expect("PlainAction");
    assert!(plain.receiver.is_none() && plain.params.len() == 1);
}

#[test]
fn sam_with_receiver_ignores_unconfigured_or_java_contexts_and_supports_multiple_annotations() {
    let ann_pkg = "package ann; public @interface FirstRec {} public @interface SecondRec {}";
    let java_sam = "\
package g;
import ann.FirstRec;
import ann.SecondRec;
@FirstRec public interface ActOne<T> { void apply(T t); }
@SecondRec public interface ActTwo<T> { void apply(T t, int count); }
";
    let (db_plain, sf_plain, _) = kotlin_setup(&[ann_pkg, java_sam], &[], KT_HOST);
    let ctx_plain = context_for(db_plain.db(), sf_plain, 0, 0);
    let d0 = db_plain.db();
    let act0 = generic_class_ty(
        d0,
        "g",
        "ActOne",
        &[TypeArg::Invariant(class_ty(d0, "java.lang", "String"))],
    );
    let ft0 = function_type(act0, &ctx_plain).expect("ActOne without plugin");
    assert!(ft0.receiver.is_none() && ft0.params.len() == 1);

    let (mut db_java, sf_java) = java_setup(&[ann_pkg, java_sam], JAVA_HOST);
    let java_fid = sf_java.file_id(db_java.db());
    configure_sam_with_receiver(&mut db_java, java_fid, &["ann.FirstRec"]);
    let ctx_java = context_for(db_java.db(), sf_java, 0, 0);
    let dj = db_java.db();
    let act_j = generic_class_ty(
        dj,
        "g",
        "ActOne",
        &[TypeArg::Invariant(class_ty(dj, "java.lang", "String"))],
    );
    let ft_j = function_type(act_j, &ctx_java).expect("Java ignores sam-with-receiver");
    assert!(ft_j.receiver.is_none() && ft_j.params.len() == 1);

    let (mut db_kt, sf_kt, kt_fid) = kotlin_setup(&[ann_pkg, java_sam], &[], KT_HOST);
    configure_sam_with_receiver(&mut db_kt, kt_fid, &["ann.FirstRec", "ann.SecondRec"]);
    let ctx_kt = context_for(db_kt.db(), sf_kt, 0, 0);
    let dk = db_kt.db();
    let str_k = class_ty(dk, "java.lang", "String");

    let one = function_type(
        generic_class_ty(dk, "g", "ActOne", &[TypeArg::Invariant(str_k)]),
        &ctx_kt,
    )
    .expect("ActOne with plugin");
    assert_same_type(dk, one.receiver.expect("FirstRec receiver"), str_k);
    assert!(one.params.is_empty());

    let two = function_type(
        generic_class_ty(dk, "g", "ActTwo", &[TypeArg::Invariant(str_k)]),
        &ctx_kt,
    )
    .expect("ActTwo with plugin");
    assert_same_type(dk, two.receiver.expect("SecondRec receiver"), str_k);
    assert_eq!(two.params.len(), 1);
    assert_same_type(dk, two.params[0], class_ty(dk, "kotlin", "Int"));
}

#[test]
fn target_descriptor_merges_deep_generic_superinterface_and_diamond_sams() {
    let src = "\
package p;
import java.lang.Object;
import java.lang.CharSequence;
import java.lang.String;
public interface Top { Object make(); }
public interface Mid { CharSequence make(); }
public interface Bot { String make(); }
public interface ThreeWay extends Top, Mid, Bot {}
public interface GenBase<T> { T produce(); }
public interface GenMid extends GenBase<CharSequence> {}
public interface GenLeaf extends GenMid { String produce(); }
public interface DiamondBase<T> { T item(T in); }
public interface DiamondLeft extends DiamondBase<String> {}
public interface DiamondRight extends DiamondBase<String> {}
public interface DiamondMerged extends DiamondLeft, DiamondRight {}
";
    let (db, sf) = java_setup(&[src], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();
    let str_ty = class_ty(d, "java.lang", "String");

    let three = function_type(class_ty(d, "p", "ThreeWay"), &ctx).expect("ThreeWay");
    assert_same_type(d, three.ret, str_ty);

    let inter = function_type(
        intersection_ty(
            d,
            &[
                class_ty(d, "p", "Top"),
                class_ty(d, "p", "Mid"),
                class_ty(d, "p", "Bot"),
            ],
        ),
        &ctx,
    )
    .expect("Top & Mid & Bot");
    assert_same_type(d, inter.ret, str_ty);

    let leaf = function_type(class_ty(d, "p", "GenLeaf"), &ctx).expect("GenLeaf");
    assert_same_type(d, leaf.ret, str_ty);

    let diamond = function_type(class_ty(d, "p", "DiamondMerged"), &ctx).expect("DiamondMerged");
    assert_eq!(diamond.params.len(), 1);
    assert_same_type(d, diamond.params[0], str_ty);
    assert_same_type(d, diamond.ret, str_ty);
}

#[test]
fn merge_descriptors_intersects_throws_across_all_merged_methods() {
    let src = "\
package p;
import java.lang.Object;
import java.lang.String;
import java.lang.Exception;
public class IoEx extends Exception {}
public interface BroadThrows { String run() throws Exception; }
public interface NarrowThrows { Object run() throws IoEx; }
public interface Merged extends BroadThrows, NarrowThrows {}
";
    let (db, sf) = java_setup(&[src], JAVA_HOST);
    let ctx = context_for(db.db(), sf, 0, 0);
    let d = db.db();

    let ft = function_type(class_ty(d, "p", "Merged"), &ctx).expect("Merged functional");
    assert_same_type(d, ft.ret, class_ty(d, "java.lang", "String"));
    assert_eq!(
        ft.thrown.len(),
        1,
        "JLS 9.9 must keep narrower IoEx from second method"
    );
    assert_same_type(d, ft.thrown[0], class_ty(d, "p", "IoEx"));
}
