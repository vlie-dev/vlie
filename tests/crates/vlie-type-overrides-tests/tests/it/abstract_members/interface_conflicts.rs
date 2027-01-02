// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `inherited_interface_conflicts` and `intersection_conflict`.

use super::*;

// ===========================================================================
// 6. inherited_interface_conflicts, InheritedConflict, InheritedConflictReason
// ===========================================================================

#[test]
fn inherited_conflict_reason_kind_maps_all_three_variants_uniquely() {
    let unrelated = InheritedConflictReason::UnrelatedDefaults.kind();
    let def_abs = InheritedConflictReason::DefaultAndAbstract.kind();
    let incompat = InheritedConflictReason::IncompatibleReturns.kind();

    assert_eq!(format!("{unrelated:?}"), "InheritsUnrelatedDefaults");
    assert_eq!(format!("{def_abs:?}"), "InheritsDefaultAndAbstract");
    assert_eq!(format!("{incompat:?}"), "InheritsIncompatibleReturns");
    assert_ne!(unrelated, def_abs);
    assert_ne!(unrelated, incompat);
    assert_ne!(def_abs, incompat);
}

#[test]
fn inherited_interface_conflicts_unrelated_defaults_across_all_type_shapes() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package confdef;\n\
         public interface A { default void m() {} }\n\
         public interface B { default void m() {} }\n\
         public class ConcreteClass implements A, B {}\n\
         public abstract class AbsClass implements A, B {}\n\
         public interface SubIface extends A, B {}\n\
         public enum EnumCls implements A, B { X; }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let expected = vec![InheritedConflict {
        name: Name::new("m"),
        reason: InheritedConflictReason::UnrelatedDefaults,
    }];
    for name in ["ConcreteClass", "AbsClass", "SubIface", "EnumCls"] {
        let tid = resolve_type(db, view, "confdef", name);
        assert_eq!(
            inherited_interface_conflicts(db, file, tid),
            expected,
            "{name} must report UnrelatedDefaults",
        );
    }
}

#[test]
fn inherited_interface_conflicts_default_and_abstract_respects_may_stay_abstract() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package confda;\n\
         public interface DefI { default void m() {} }\n\
         public interface AbsI { void m(); }\n\
         public class ConcreteClass implements DefI, AbsI {}\n\
         public abstract class AbsClass implements DefI, AbsI {}\n\
         public interface SubIface extends DefI, AbsI {}\n\
         public enum EnumCls implements DefI, AbsI { X; }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    // Concrete class has `may_stay_abstract == false` -> no `DefaultAndAbstract` conflict.
    assert!(
        inherited_interface_conflicts(db, file, resolve_type(db, view, "confda", "ConcreteClass"),)
            .is_empty(),
    );

    let expected = vec![InheritedConflict {
        name: Name::new("m"),
        reason: InheritedConflictReason::DefaultAndAbstract,
    }];
    for name in ["AbsClass", "SubIface", "EnumCls"] {
        let tid = resolve_type(db, view, "confda", name);
        assert_eq!(
            inherited_interface_conflicts(db, file, tid),
            expected,
            "{name} may stay abstract and must report DefaultAndAbstract",
        );
    }
}

#[test]
fn inherited_interface_conflicts_incompatible_vs_compatible_returns() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package confret;\n\
         public interface RetStr { String m(); }\n\
         public interface RetInt { Integer m(); }\n\
         public interface RetObj { Object m(); }\n\
         public interface RetVoid { void v(); }\n\
         public interface RetPrimInt { int v(); }\n\
         public interface RetPrimLong { long p(); }\n\
         public interface RetPrimInt2 { int p(); }\n\
         public interface RetPrimIntCopy { int p(); }\n\
         public class ConcreteIncompat implements RetStr, RetInt {}\n\
         public abstract class AbsIncompat implements RetStr, RetInt {}\n\
         public interface IfaceIncompat extends RetStr, RetInt {}\n\
         public interface IfaceVoidVsInt extends RetVoid, RetPrimInt {}\n\
         public interface IfaceLongVsInt extends RetPrimLong, RetPrimInt2 {}\n\
         public interface IfaceCompatSubtype extends RetObj, RetStr {}\n\
         public interface IfaceCompatSamePrim extends RetPrimInt2, RetPrimIntCopy {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    // Concrete class has `may_stay_abstract == false`.
    assert!(
        inherited_interface_conflicts(
            db,
            file,
            resolve_type(db, view, "confret", "ConcreteIncompat"),
        )
        .is_empty(),
    );

    assert_eq!(
        inherited_interface_conflicts(db, file, resolve_type(db, view, "confret", "AbsIncompat"),),
        vec![InheritedConflict {
            name: Name::new("m"),
            reason: InheritedConflictReason::IncompatibleReturns,
        }],
    );
    assert_eq!(
        inherited_interface_conflicts(db, file, resolve_type(db, view, "confret", "IfaceIncompat"),),
        vec![InheritedConflict {
            name: Name::new("m"),
            reason: InheritedConflictReason::IncompatibleReturns,
        }],
    );
    assert_eq!(
        inherited_interface_conflicts(
            db,
            file,
            resolve_type(db, view, "confret", "IfaceVoidVsInt"),
        ),
        vec![InheritedConflict {
            name: Name::new("v"),
            reason: InheritedConflictReason::IncompatibleReturns,
        }],
    );
    assert_eq!(
        inherited_interface_conflicts(
            db,
            file,
            resolve_type(db, view, "confret", "IfaceLongVsInt"),
        ),
        vec![InheritedConflict {
            name: Name::new("p"),
            reason: InheritedConflictReason::IncompatibleReturns,
        }],
    );

    // Compatible returns (`Object` vs `String`, and `int` vs `int`) produce no conflicts.
    assert!(
        inherited_interface_conflicts(
            db,
            file,
            resolve_type(db, view, "confret", "IfaceCompatSubtype"),
        )
        .is_empty(),
    );
    assert!(
        inherited_interface_conflicts(
            db,
            file,
            resolve_type(db, view, "confret", "IfaceCompatSamePrim"),
        )
        .is_empty(),
    );
}

#[test]
fn inherited_interface_conflicts_pruned_by_subinterface_diamond_superclass_and_own_method() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package confdom;\n\
         public interface Top { default void m() {} }\n\
         public interface SubDef extends Top { default void m() {} }\n\
         public interface SubAbs extends Top { void m(); }\n\
         public interface Left extends Top {}\n\
         public interface Right extends Top {}\n\
         public interface Unrelated1 { default void m() {} }\n\
         public interface Unrelated2 { default void m() {} }\n\
         public interface ObjDef1 { default String toString() { return \"1\"; } }\n\
         public interface ObjAbs2 { String toString(); }\n\
         public class BaseImpl { public void m() {} }\n\
         public class SubDominatesDef implements Top, SubDef {}\n\
         public abstract class SubDominatesAbs implements Top, SubAbs {}\n\
         public class DiamondShared implements Left, Right {}\n\
         public class SuperclassWins extends BaseImpl implements Unrelated1, Unrelated2 {}\n\
         public abstract class ObjectWins implements ObjDef1, ObjAbs2 {}\n\
         public class OwnMethodWins implements Unrelated1, Unrelated2 {\n\
             public void m() {}\n\
         }\n\
         public class IncompleteConflict extends MissingBase implements Unrelated1, Unrelated2 {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    for name in [
        "SubDominatesDef",
        "SubDominatesAbs",
        "DiamondShared",
        "SuperclassWins",
        "ObjectWins",
        "OwnMethodWins",
        "IncompleteConflict",
    ] {
        let tid = resolve_type(db, view, "confdom", name);
        assert!(
            inherited_interface_conflicts(db, file, tid).is_empty(),
            "{name} must not report an inherited interface conflict",
        );
    }
}

#[test]
fn private_and_static_own_methods_suppress_inherited_interface_conflicts_matching_javac() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package confreg;\n\
         public interface Def1 {\n\
             default void m() {}\n\
             default void n(String s) {}\n\
         }\n\
         public interface Def2 {\n\
             default void m() {}\n\
             default void n(String s) {}\n\
         }\n\
         public interface AbsOther {\n\
             void m();\n\
             void n(String s);\n\
         }\n\
         public interface RetStr {\n\
             String r();\n\
             String s();\n\
         }\n\
         public interface RetInt {\n\
             Integer r();\n\
             Integer s();\n\
         }\n\
         public class NoOwnDefaults implements Def1, Def2 {}\n\
         public abstract class NoOwnDefAbs implements Def1, AbsOther {}\n\
         public abstract class NoOwnReturns implements RetStr, RetInt {}\n\
         public class PrivateSuppressesDefaults implements Def1, Def2 {\n\
             private void m() {}\n\
             private void n(String s) {}\n\
         }\n\
         public class StaticSuppressesDefaults implements Def1, Def2 {\n\
             static void m() {}\n\
             static void n(String s) {}\n\
         }\n\
         public abstract class PrivateAndStaticSuppressDefAbs implements Def1, AbsOther {\n\
             private void m() {}\n\
             static void n(String s) {}\n\
         }\n\
         public abstract class PrivateAndStaticSuppressReturns implements RetStr, RetInt {\n\
             private String r() { return \"\"; }\n\
             static String s() { return \"\"; }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    // Without an own declaration, each inherited conflict is reported.
    assert_eq!(
        inherited_interface_conflicts(db, file, resolve_type(db, view, "confreg", "NoOwnDefaults"),),
        vec![
            InheritedConflict {
                name: Name::new("m"),
                reason: InheritedConflictReason::UnrelatedDefaults,
            },
            InheritedConflict {
                name: Name::new("n"),
                reason: InheritedConflictReason::UnrelatedDefaults,
            },
        ],
    );
    assert_eq!(
        inherited_interface_conflicts(db, file, resolve_type(db, view, "confreg", "NoOwnDefAbs"),),
        vec![
            InheritedConflict {
                name: Name::new("m"),
                reason: InheritedConflictReason::DefaultAndAbstract,
            },
            InheritedConflict {
                name: Name::new("n"),
                reason: InheritedConflictReason::DefaultAndAbstract,
            },
        ],
    );
    assert_eq!(
        inherited_interface_conflicts(db, file, resolve_type(db, view, "confreg", "NoOwnReturns"),),
        vec![
            InheritedConflict {
                name: Name::new("r"),
                reason: InheritedConflictReason::IncompatibleReturns,
            },
            InheritedConflict {
                name: Name::new("s"),
                reason: InheritedConflictReason::IncompatibleReturns,
            },
        ],
    );

    // Matching javac: declaring an own `private` or `static` method with the
    // same erasure suppresses inherited interface conflicts so javac's
    // weaker-access / static-override diagnostics own the error instead.
    for name in [
        "PrivateSuppressesDefaults",
        "StaticSuppressesDefaults",
        "PrivateAndStaticSuppressDefAbs",
        "PrivateAndStaticSuppressReturns",
    ] {
        assert!(
            inherited_interface_conflicts(db, file, resolve_type(db, view, "confreg", name))
                .is_empty(),
            "{name} must suppress inherited interface conflicts matching javac",
        );
    }
}

#[test]
fn inherited_interface_conflicts_single_generic_interface_and_deterministic_sort_order() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package confgen;\n\
         public interface GenDefaults<T> {\n\
             default void zeta(T x) {}\n\
             default void zeta(String x) {}\n\
             default void alpha(T x) {}\n\
             default void alpha(String x) {}\n\
         }\n\
         public interface GenDefAndAbs<T> {\n\
             default void m(T x) {}\n\
             void m(String x);\n\
         }\n\
         public class ConcreteGenDefaults implements GenDefaults<String> {}\n\
         public class NoCollisionGenDefaults implements GenDefaults<Integer> {}\n\
         public abstract class AbsGenDefAndAbs implements GenDefAndAbs<String> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    // Two distinct methods of one generic interface that coincide after substitution
    // conflict with each other and are returned in deterministic name-sorted order.
    assert_eq!(
        inherited_interface_conflicts(
            db,
            file,
            resolve_type(db, view, "confgen", "ConcreteGenDefaults"),
        ),
        vec![
            InheritedConflict {
                name: Name::new("alpha"),
                reason: InheritedConflictReason::UnrelatedDefaults,
            },
            InheritedConflict {
                name: Name::new("zeta"),
                reason: InheritedConflictReason::UnrelatedDefaults,
            },
        ],
    );
    assert!(
        inherited_interface_conflicts(
            db,
            file,
            resolve_type(db, view, "confgen", "NoCollisionGenDefaults"),
        )
        .is_empty(),
    );
    assert_eq!(
        inherited_interface_conflicts(
            db,
            file,
            resolve_type(db, view, "confgen", "AbsGenDefAndAbs"),
        ),
        vec![InheritedConflict {
            name: Name::new("m"),
            reason: InheritedConflictReason::DefaultAndAbstract,
        }],
    );
}

// ===========================================================================
// 7. intersection_conflict
// ===========================================================================

/// Migrated from `tests/crates/vlie-inference-tests/tests/it/type_overrides.rs`.
#[test]
fn intersection_conflict_ignores_nullability_difference_on_shared_interface() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public class Integer {}");
    let (_, file) = db.add_java(
        "interface I<E> { default void m() {} }\n\
         interface B extends I<String> {}\n\
         interface C extends I<Integer> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let i_id = resolve_type(db, view, "", "I");
    let b_id = resolve_type(db, view, "", "B");
    let c_id = resolve_type(db, view, "", "C");
    let string_not_null = plain_type(db, resolve_type(db, view, "java.lang", "String"));
    let i_string = applied_type(
        db,
        i_id,
        &[TypeArg::Invariant(string_not_null)],
        Nullability::NotNull,
    );
    let b_ty = plain_type(db, b_id);
    let c_ty = plain_type(db, c_id);

    assert_eq!(
        intersection_conflict(db, file, &[i_string, b_ty]),
        None,
        "I<String> (NotNull) & B (extending I<String> with Unknown nullability) share one declaration",
    );
    assert_eq!(
        intersection_conflict(db, file, &[i_string, c_ty]),
        Some(InheritedConflict {
            name: Name::new("m"),
            reason: InheritedConflictReason::UnrelatedDefaults,
        }),
        "I<String> & C (extending I<Integer>) must still report a conflict",
    );
}

#[test]
fn intersection_conflict_detects_defaults_default_abstract_and_incompatible_returns() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package inter;\n\
         public interface DefA { default void m() {} }\n\
         public interface DefB { default void m() {} }\n\
         public interface AbsB { void m(); }\n\
         public interface RetStr { String r(); }\n\
         public interface RetInt { Integer r(); }\n\
         public interface BothA {\n\
             default void alpha() {}\n\
             String zeta();\n\
         }\n\
         public interface BothB {\n\
             default void alpha() {}\n\
             Integer zeta();\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let def_a = plain_type(db, resolve_type(db, view, "inter", "DefA"));
    let def_b = plain_type(db, resolve_type(db, view, "inter", "DefB"));
    let abs_b = plain_type(db, resolve_type(db, view, "inter", "AbsB"));
    let ret_str = plain_type(db, resolve_type(db, view, "inter", "RetStr"));
    let ret_int = plain_type(db, resolve_type(db, view, "inter", "RetInt"));
    let both_a = plain_type(db, resolve_type(db, view, "inter", "BothA"));
    let both_b = plain_type(db, resolve_type(db, view, "inter", "BothB"));

    assert_eq!(
        intersection_conflict(db, file, &[def_a, def_b]),
        Some(InheritedConflict {
            name: Name::new("m"),
            reason: InheritedConflictReason::UnrelatedDefaults,
        }),
    );
    assert_eq!(
        intersection_conflict(db, file, &[def_a, abs_b]),
        Some(InheritedConflict {
            name: Name::new("m"),
            reason: InheritedConflictReason::DefaultAndAbstract,
        }),
    );
    assert_eq!(
        intersection_conflict(db, file, &[ret_str, ret_int]),
        Some(InheritedConflict {
            name: Name::new("r"),
            reason: InheritedConflictReason::IncompatibleReturns,
        }),
    );
    // Return incompatibility is prioritized over default clashes even when the
    // default clash sorts earlier alphabetically (`alpha` < `zeta`).
    assert_eq!(
        intersection_conflict(db, file, &[both_a, both_b]),
        Some(InheritedConflict {
            name: Name::new("zeta"),
            reason: InheritedConflictReason::IncompatibleReturns,
        }),
    );
}

#[test]
fn intersection_conflict_returns_none_for_compatible_single_empty_error_or_settled_parts() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package interok;\n\
         public interface Top { default void m() {} }\n\
         public interface Sub extends Top { default void m() {} }\n\
         public interface Def1 { default void m() {} }\n\
         public interface Def2 { default void m() {} }\n\
         public class ConcreteImpl { public void m() {} }\n\
         public interface RetObj { Object get(); }\n\
         public interface RetStr { String get(); }\n\
         public interface Broken extends MissingBase { default void m() {} }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let top = plain_type(db, resolve_type(db, view, "interok", "Top"));
    let sub = plain_type(db, resolve_type(db, view, "interok", "Sub"));
    let def1 = plain_type(db, resolve_type(db, view, "interok", "Def1"));
    let def2 = plain_type(db, resolve_type(db, view, "interok", "Def2"));
    let concrete = plain_type(db, resolve_type(db, view, "interok", "ConcreteImpl"));
    let ret_obj = plain_type(db, resolve_type(db, view, "interok", "RetObj"));
    let ret_str = plain_type(db, resolve_type(db, view, "interok", "RetStr"));
    let broken = plain_type(db, resolve_type(db, view, "interok", "Broken"));

    // Empty and single-component intersections have no conflict.
    assert_eq!(intersection_conflict(db, file, &[]), None);
    assert_eq!(intersection_conflict(db, file, &[def1]), None);

    // Non-applied component (error or primitive) returns `None`.
    let err_ty = Type::new_error(db);
    assert_eq!(intersection_conflict(db, file, &[err_ty, def1]), None);
    let int_ty = Type::new(
        db,
        TypeKind::Primitive(vlie_type_model::PrimitiveType::Int),
        Nullability::NotNull,
    );
    assert_eq!(intersection_conflict(db, file, &[int_ty, def1]), None);

    // Component with incomplete closure returns `None`.
    assert_eq!(intersection_conflict(db, file, &[broken, def1]), None);

    // Subinterface dominance prunes `Top.m`.
    assert_eq!(intersection_conflict(db, file, &[top, sub]), None);

    // Class component settles interface default conflict.
    assert_eq!(
        intersection_conflict(db, file, &[concrete, def1, def2]),
        None,
    );

    // Compatible return types (`Object` and `String`).
    assert_eq!(intersection_conflict(db, file, &[ret_obj, ret_str]), None);
}

#[test]
fn intersection_conflict_handles_generic_substitution_and_wildcards() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package intergen;\n\
         public interface Producer<T> { T get(); }\n\
         public interface Consumer<T> { default void accept(T x) {} }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let obj = plain_type(db, resolve_type(db, view, "java.lang", "Object"));
    let str_ty = plain_type(db, resolve_type(db, view, "java.lang", "String"));
    let int_ty = plain_type(db, resolve_type(db, view, "java.lang", "Integer"));
    let producer = resolve_type(db, view, "intergen", "Producer");
    let consumer = resolve_type(db, view, "intergen", "Consumer");

    let prod_str = applied_type(
        db,
        producer,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let prod_str_unknown = applied_type(
        db,
        producer,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    let prod_int = applied_type(
        db,
        producer,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let prod_obj = applied_type(
        db,
        producer,
        &[TypeArg::Invariant(obj)],
        Nullability::NotNull,
    );
    let prod_star = applied_type(db, producer, &[TypeArg::Star], Nullability::NotNull);
    let prod_cov = applied_type(
        db,
        producer,
        &[TypeArg::Covariant(str_ty)],
        Nullability::NotNull,
    );

    assert_eq!(
        intersection_conflict(db, file, &[prod_str, prod_int]),
        Some(InheritedConflict {
            name: Name::new("get"),
            reason: InheritedConflictReason::IncompatibleReturns,
        }),
    );
    assert_eq!(
        intersection_conflict(db, file, &[prod_str, prod_str_unknown]),
        None,
        "identical type arguments share one reach",
    );
    assert_eq!(
        intersection_conflict(db, file, &[prod_obj, prod_str]),
        None,
        "Object and String returns are compatible",
    );

    // Wildcard arguments become error types during intersection substitution, so
    // methods depending on them are omitted rather than producing false conflicts.
    assert_eq!(
        intersection_conflict(db, file, &[prod_star, prod_int]),
        None
    );
    assert_eq!(intersection_conflict(db, file, &[prod_cov, prod_int]), None);

    // Distinct substituted parameter erasures (`[String]` vs `[Integer]`) do not collide.
    let cons_str = applied_type(
        db,
        consumer,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let cons_int = applied_type(
        db,
        consumer,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    assert_eq!(intersection_conflict(db, file, &[cons_str, cons_int]), None);
}

#[test]
fn intersection_conflict_with_bytecode_and_multi_level_generic_interfaces() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[
            ClassSpec::new("bininter/BinDef1")
                .major(65)
                .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                .methods(&[MethodSpec::new("ping", "()V")]),
            ClassSpec::new("bininter/BinDef2")
                .major(65)
                .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                .methods(&[MethodSpec::new("ping", "()V")]),
        ],
    );
    let (_, file) = db.add_java(
        "package multiinter;\n\
         public interface Root<T> { T value(); }\n\
         public interface Mid<U> extends Root<U> {}\n\
         public interface StrLeaf extends Mid<String> {}\n\
         public interface IntLeaf extends Mid<Integer> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let bin1 = plain_type(db, resolve_type(db, view, "bininter", "BinDef1"));
    let bin2 = plain_type(db, resolve_type(db, view, "bininter", "BinDef2"));
    assert_eq!(
        intersection_conflict(db, file, &[bin1, bin2]),
        Some(InheritedConflict {
            name: Name::new("ping"),
            reason: InheritedConflictReason::UnrelatedDefaults,
        }),
    );

    let str_leaf = plain_type(db, resolve_type(db, view, "multiinter", "StrLeaf"));
    let int_leaf = plain_type(db, resolve_type(db, view, "multiinter", "IntLeaf"));
    assert_eq!(
        intersection_conflict(db, file, &[str_leaf, int_leaf]),
        Some(InheritedConflict {
            name: Name::new("value"),
            reason: InheritedConflictReason::IncompatibleReturns,
        }),
    );
}
