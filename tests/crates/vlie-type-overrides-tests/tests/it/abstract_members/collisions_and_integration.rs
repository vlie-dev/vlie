// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `parameterized_collisions` and cross-cutting local, anonymous, and bytecode paths.

use super::*;

// ===========================================================================
// 8. parameterized_collisions, ParameterizedCollision, ParameterizedCollisionKind
// ===========================================================================

#[test]
fn parameterized_collisions_generic_superclass_concrete_and_return_types() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package parcls;\n\
         public class ConcreteBase<T> {\n\
             public void m(T x) {}\n\
             public void m(String x) {}\n\
         }\n\
         public class SubConcreteHit extends ConcreteBase<String> {}\n\
         public class SubConcreteMiss extends ConcreteBase<Integer> {}\n\
         public abstract class AbsReturnBase<T> {\n\
             public abstract String m(T x);\n\
             public abstract Integer m(String x);\n\
         }\n\
         public abstract class SubAbsReturnHit extends AbsReturnBase<String> {}\n\
         public abstract class SubAbsReturnMiss extends AbsReturnBase<Integer> {}\n\
         public abstract class MixedReturnBase<T> {\n\
             public abstract String m(T x);\n\
             public Integer m(String x) { return 0; }\n\
         }\n\
         public abstract class SubMixedReturnHit extends MixedReturnBase<String> {}\n\
         public class BothConcreteIncompatRet<T> {\n\
             public String m(T x) { return \"\"; }\n\
             public Integer m(String x) { return 0; }\n\
         }\n\
         public class SubBothConcrete extends BothConcreteIncompatRet<String> {}\n\
         public abstract class CompatReturnBase<T> {\n\
             public abstract Object m(T x);\n\
             public abstract String m(String x);\n\
         }\n\
         public abstract class SubCompatReturn extends CompatReturnBase<String> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let concrete_base = resolve_type(db, view, "parcls", "ConcreteBase");
    let abs_return_base = resolve_type(db, view, "parcls", "AbsReturnBase");
    let mixed_return_base = resolve_type(db, view, "parcls", "MixedReturnBase");
    let both_concrete_base = resolve_type(db, view, "parcls", "BothConcreteIncompatRet");

    assert_eq!(
        parameterized_collisions(db, file, resolve_type(db, view, "parcls", "SubConcreteHit")),
        vec![ParameterizedCollision {
            supertype: concrete_base,
            name: Name::new("m"),
            kind: ParameterizedCollisionKind::ConcreteMethods,
        }],
    );
    assert!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "parcls", "SubConcreteMiss"),
        )
        .is_empty(),
    );

    assert_eq!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "parcls", "SubAbsReturnHit"),
        ),
        vec![ParameterizedCollision {
            supertype: abs_return_base,
            name: Name::new("m"),
            kind: ParameterizedCollisionKind::ReturnTypes,
        }],
    );
    assert!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "parcls", "SubAbsReturnMiss"),
        )
        .is_empty(),
    );

    // One abstract + one concrete with incompatible returns collides on `ReturnTypes`.
    assert_eq!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "parcls", "SubMixedReturnHit"),
        ),
        vec![ParameterizedCollision {
            supertype: mixed_return_base,
            name: Name::new("m"),
            kind: ParameterizedCollisionKind::ReturnTypes,
        }],
    );

    // Two concrete methods in a class collide as `ConcreteMethods` even if returns also differ.
    assert_eq!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "parcls", "SubBothConcrete"),
        ),
        vec![ParameterizedCollision {
            supertype: both_concrete_base,
            name: Name::new("m"),
            kind: ParameterizedCollisionKind::ConcreteMethods,
        }],
    );

    // Two abstract methods with compatible returns (`Object` vs `String`) do not collide.
    assert!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "parcls", "SubCompatReturn"),
        )
        .is_empty(),
    );
}

#[test]
fn parameterized_collisions_generic_superinterface_and_default_exclusion() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package pariface;\n\
         public interface IncompatI<T> {\n\
             String m(T x);\n\
             Integer m(String x);\n\
         }\n\
         public interface CompatI<T> {\n\
             Object m(T x);\n\
             String m(String x);\n\
         }\n\
         public interface DefaultI<T> {\n\
             default void m(T x) {}\n\
             default void m(String x) {}\n\
         }\n\
         public interface MixedI<T> {\n\
             default String m(T x) { return \"\"; }\n\
             Integer m(String x);\n\
         }\n\
         public interface SubIfaceIncompat extends IncompatI<String> {}\n\
         public class SubClassIncompat implements IncompatI<String> {}\n\
         public interface SubIfaceCompat extends CompatI<String> {}\n\
         public class SubClassDefault implements DefaultI<String> {}\n\
         public abstract class SubClassMixed implements MixedI<String> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let incompat_i = resolve_type(db, view, "pariface", "IncompatI");
    let expected = vec![ParameterizedCollision {
        supertype: incompat_i,
        name: Name::new("m"),
        kind: ParameterizedCollisionKind::ReturnTypes,
    }];
    assert_eq!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "pariface", "SubIfaceIncompat"),
        ),
        expected,
    );
    assert_eq!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "pariface", "SubClassIncompat"),
        ),
        expected,
    );

    assert!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "pariface", "SubIfaceCompat"),
        )
        .is_empty(),
    );
    // Interface defaults (and default + abstract pairs) belong to
    // `inherited_interface_conflicts`, not `parameterized_collisions`.
    assert!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "pariface", "SubClassDefault"),
        )
        .is_empty(),
    );
    assert!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "pariface", "SubClassMixed"),
        )
        .is_empty(),
    );
}

#[test]
fn private_and_static_own_methods_suppress_parameterized_collisions_matching_javac() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package parreg;\n\
         public class GenBase<T> {\n\
             public void m(T x) {}\n\
             public void m(String x) {}\n\
         }\n\
         public interface GenI<T> {\n\
             String f(T x);\n\
             Integer f(String x);\n\
         }\n\
         public class NoOwnConcrete extends GenBase<String> {}\n\
         public class SuppressedByPublic extends GenBase<String> {\n\
             public void m(String x) {}\n\
         }\n\
         public class SuppressedByPrivate extends GenBase<String> {\n\
             private void m(String x) {}\n\
         }\n\
         public class SuppressedByStatic extends GenBase<String> {\n\
             static void m(String x) {}\n\
         }\n\
         public class IfaceNoOwnReturn implements GenI<String> {}\n\
         public class IfaceSuppressedByPublic implements GenI<String> {\n\
             public String f(String x) { return \"\"; }\n\
         }\n\
         public class IfaceSuppressedByPrivate implements GenI<String> {\n\
             private String f(String x) { return \"\"; }\n\
         }\n\
         public class IfaceSuppressedByStatic implements GenI<String> {\n\
             static String f(String x) { return \"\"; }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let gen_base = resolve_type(db, view, "parreg", "GenBase");
    let gen_i = resolve_type(db, view, "parreg", "GenI");

    // Without an own declaration, both ConcreteMethods and ReturnTypes collisions report.
    assert_eq!(
        parameterized_collisions(db, file, resolve_type(db, view, "parreg", "NoOwnConcrete")),
        vec![ParameterizedCollision {
            supertype: gen_base,
            name: Name::new("m"),
            kind: ParameterizedCollisionKind::ConcreteMethods,
        }],
    );
    assert_eq!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "parreg", "IfaceNoOwnReturn"),
        ),
        vec![ParameterizedCollision {
            supertype: gen_i,
            name: Name::new("f"),
            kind: ParameterizedCollisionKind::ReturnTypes,
        }],
    );

    // Matching javac: declaring an own `public`, `private`, or `static` method
    // with the matching erasure suppresses parameterized collisions so javac's
    // own override/access/static checks handle the declared method instead.
    for name in [
        "SuppressedByPublic",
        "SuppressedByPrivate",
        "SuppressedByStatic",
        "IfaceSuppressedByPublic",
        "IfaceSuppressedByPrivate",
        "IfaceSuppressedByStatic",
    ] {
        assert!(
            parameterized_collisions(db, file, resolve_type(db, view, "parreg", name)).is_empty(),
            "{name} must suppress parameterized collisions matching javac",
        );
    }
}

#[test]
fn parameterized_collisions_direct_only_visibility_dedup_multi_super_and_incomplete() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package paredge;\n\
         public class NonGeneric {\n\
             public void m(String x) {}\n\
         }\n\
         public class SubNonGeneric extends NonGeneric {}\n\
         public class Grand<T> {\n\
             public void m(T x) {}\n\
             public void m(String x) {}\n\
         }\n\
         public class Mid extends Grand<String> {}\n\
         public class Leaf extends Mid {}\n\
         public class SuperPrivStat<T> {\n\
             private void p(T x) {}\n\
             public void p(String x) {}\n\
             static void s(T x) {}\n\
             public void s(String x) {}\n\
         }\n\
         public class SubSuperPrivStat extends SuperPrivStat<String> {}\n\
         public class Triple<T, U> {\n\
             public void first(T x) {}\n\
             public void first(U x) {}\n\
             public void first(String x) {}\n\
             public void second(T x) {}\n\
             public void second(String x) {}\n\
         }\n\
         public class SubTriple extends Triple<String, String> {}\n\
         public interface GenI<T> {\n\
             String ifaceM(T x);\n\
             Integer ifaceM(String x);\n\
         }\n\
         public class SubBothSupertypes extends Grand<String> implements GenI<String> {}\n\
         public class IncompleteSub extends Grand<String> implements MissingIface {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let grand = resolve_type(db, view, "paredge", "Grand");
    let triple = resolve_type(db, view, "paredge", "Triple");
    let gen_i = resolve_type(db, view, "paredge", "GenI");

    // Non-generic supertype is skipped.
    assert!(
        parameterized_collisions(db, file, resolve_type(db, view, "paredge", "SubNonGeneric"))
            .is_empty(),
    );

    // Direct supertype `Mid` reports collision; indirect `Leaf` does not.
    assert_eq!(
        parameterized_collisions(db, file, resolve_type(db, view, "paredge", "Mid")),
        vec![ParameterizedCollision {
            supertype: grand,
            name: Name::new("m"),
            kind: ParameterizedCollisionKind::ConcreteMethods,
        }],
    );
    assert!(
        parameterized_collisions(db, file, resolve_type(db, view, "paredge", "Leaf")).is_empty(),
        "parameterized_collisions only inspects direct supertypes",
    );

    // Private and static methods in the generic supertype do not collide with instance methods.
    assert!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "paredge", "SubSuperPrivStat"),
        )
        .is_empty(),
    );

    // Three coinciding methods for `first` report only one collision, followed by `second`
    // in member-index order.
    assert_eq!(
        parameterized_collisions(db, file, resolve_type(db, view, "paredge", "SubTriple")),
        vec![
            ParameterizedCollision {
                supertype: triple,
                name: Name::new("first"),
                kind: ParameterizedCollisionKind::ConcreteMethods,
            },
            ParameterizedCollision {
                supertype: triple,
                name: Name::new("second"),
                kind: ParameterizedCollisionKind::ConcreteMethods,
            },
        ],
    );

    // Both direct generic superclass and direct generic superinterface report their collisions.
    assert_eq!(
        parameterized_collisions(
            db,
            file,
            resolve_type(db, view, "paredge", "SubBothSupertypes"),
        ),
        vec![
            ParameterizedCollision {
                supertype: grand,
                name: Name::new("m"),
                kind: ParameterizedCollisionKind::ConcreteMethods,
            },
            ParameterizedCollision {
                supertype: gen_i,
                name: Name::new("ifaceM"),
                kind: ParameterizedCollisionKind::ReturnTypes,
            },
        ],
    );

    // Incomplete closure returns empty.
    assert!(
        parameterized_collisions(db, file, resolve_type(db, view, "paredge", "IncompleteSub"),)
            .is_empty(),
    );
}

#[test]
fn parameterized_collisions_with_bytecode_generic_superclass_and_local_subclass() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[ClassSpec::new("binpar/BinGenBase")
            .major(65)
            .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .methods(&[
                MethodSpec::new("handle", "(Ljava/lang/Object;)V").sig("(TT;)V"),
                MethodSpec::new("handle", "(Ljava/lang/String;)V"),
            ])],
    );
    let (sf, file) = db.add_java(
        "package usebinpar;\n\
         public class SubBinGen extends binpar.BinGenBase<String> {}\n\
         public class SubBinGenOk extends binpar.BinGenBase<Integer> {}\n\
         public class Host {\n\
             void host() {\n\
                 class LocalSub extends binpar.BinGenBase<String> {}\n\
                 class LocalSubOk extends binpar.BinGenBase<Integer> {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let bin_gen = resolve_type(db, view, "binpar", "BinGenBase");
    let expected = vec![ParameterizedCollision {
        supertype: bin_gen,
        name: Name::new("handle"),
        kind: ParameterizedCollisionKind::ConcreteMethods,
    }];

    assert_eq!(
        parameterized_collisions(db, file, resolve_type(db, view, "usebinpar", "SubBinGen")),
        expected,
    );
    assert!(
        parameterized_collisions(db, file, resolve_type(db, view, "usebinpar", "SubBinGenOk"))
            .is_empty(),
    );

    let local_sub = find_local_class(db, sf, "LocalSub");
    let local_sub_ok = find_local_class(db, sf, "LocalSubOk");
    assert_eq!(parameterized_collisions(db, file, local_sub), expected);
    assert!(parameterized_collisions(db, file, local_sub_ok).is_empty());
}

// ===========================================================================
// 9. Cross-cutting integration: local, anonymous, nested, and bytecode paths
// ===========================================================================

#[test]
fn local_and_anonymous_classes_across_overrides_implementations_and_conflicts() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (sf, file) = db.add_java(
        "package bodyall;\n\
         public interface Def1 { default void clash() {} }\n\
         public interface Def2 { default void clash() {} }\n\
         public interface AbsI { void work(); }\n\
         public class BaseImpl {\n\
             public void work() {}\n\
             public void greet() {}\n\
         }\n\
         public class Host {\n\
             void host() {\n\
                 class LocalClash implements Def1, Def2 {}\n\
                 class LocalInheritedImpl extends BaseImpl implements AbsI {\n\
                     public void greet() {}\n\
                     private void work() {}\n\
                 }\n\
                 BaseImpl anon = new BaseImpl() {\n\
                     public void greet() {}\n\
                     private void work() {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let abs_i = resolve_type(db, view, "bodyall", "AbsI");
    let base_impl = resolve_type(db, view, "bodyall", "BaseImpl");
    let base_work = method_index(db, view, base_impl, "work", 0);
    let base_greet = method_index(db, view, base_impl, "greet", 0);
    let abs_i_work = method_index(db, view, abs_i, "work", 0);

    let local_clash = find_local_class(db, sf, "LocalClash");
    assert_eq!(
        inherited_interface_conflicts(db, file, local_clash),
        vec![InheritedConflict {
            name: Name::new("clash"),
            reason: InheritedConflictReason::UnrelatedDefaults,
        }],
    );

    let local_impl = find_local_class(db, sf, "LocalInheritedImpl");
    let local_greet = method_index(db, view, local_impl, "greet", 0);
    let local_priv_work = method_index_by_name(db, view, local_impl, "work");

    assert_eq!(first_unimplemented_abstract(db, file, local_impl), None);
    assert_eq!(
        inherited_interface_implementations(db, file, local_impl),
        vec![InheritedImplementation {
            owner: base_impl,
            index: base_work,
            abstract_owner: abs_i,
            abstract_index: abs_i_work,
        }],
    );

    let local_dep = deprecation_checked_overrides(db, file, local_impl);
    assert_eq!(
        local_dep.get(&local_greet),
        Some(&vec![(base_impl, base_greet)]),
    );
    assert_eq!(
        local_dep.get(&local_priv_work),
        Some(&vec![(base_impl, base_work), (abs_i, abs_i_work)]),
    );

    let local_ov = overridden_methods(db, file, local_impl).expect("complete local closure");
    assert_eq!(
        local_ov.get(&local_greet),
        Some(&vec![(base_impl, base_greet)]),
    );
    assert_eq!(
        local_ov.get(&local_priv_work),
        Some(&vec![(base_impl, base_work), (abs_i, abs_i_work)]),
    );

    let anons = find_anonymous_classes(db, sf);
    assert_eq!(anons.len(), 1);
    let anon = anons[0];
    let anon_greet = method_index(db, view, anon, "greet", 0);
    let anon_priv_work = method_index_by_name(db, view, anon, "work");

    let anon_ov = overridden_methods(db, file, anon).expect("complete anonymous closure");
    assert_eq!(
        anon_ov.get(&anon_greet),
        Some(&vec![(base_impl, base_greet)]),
    );
    assert_eq!(
        anon_ov.get(&anon_priv_work),
        Some(&vec![(base_impl, base_work)]),
    );
}

#[test]
fn bytecode_supertypes_across_overrides_implementations_and_interface_conflicts() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[
            ClassSpec::new("binall/BinDefA")
                .major(65)
                .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                .methods(&[MethodSpec::new("clash", "()V")]),
            ClassSpec::new("binall/BinDefB")
                .major(65)
                .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                .methods(&[MethodSpec::new("clash", "()V")]),
            ClassSpec::new("binall/BinAbsI")
                .major(65)
                .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                .methods(&[MethodSpec::new("step", "(Ljava/lang/String;)V")
                    .access(ACC_PUBLIC | ACC_ABSTRACT)]),
            ClassSpec::new("binall/BinSuper").major(65).methods(&[
                MethodSpec::new("step", "(Ljava/lang/String;)V"),
                MethodSpec::new("hook", "()V").access(ACC_PROTECTED),
            ]),
        ],
    );
    let (_, file) = db.add_java(
        "package usebinall;\n\
         public class SubClash implements binall.BinDefA, binall.BinDefB {}\n\
         public class SubImpl extends binall.BinSuper implements binall.BinAbsI {\n\
             protected void hook() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let bin_abs_i = resolve_type(db, view, "binall", "BinAbsI");
    let bin_super = resolve_type(db, view, "binall", "BinSuper");
    let sub_clash = resolve_type(db, view, "usebinall", "SubClash");
    let sub_impl = resolve_type(db, view, "usebinall", "SubImpl");

    assert_eq!(
        inherited_interface_conflicts(db, file, sub_clash),
        vec![InheritedConflict {
            name: Name::new("clash"),
            reason: InheritedConflictReason::UnrelatedDefaults,
        }],
    );

    assert_eq!(first_unimplemented_abstract(db, file, sub_impl), None);
    assert_eq!(
        inherited_interface_implementations(db, file, sub_impl),
        vec![InheritedImplementation {
            owner: bin_super,
            index: method_index(db, view, bin_super, "step", 1),
            abstract_owner: bin_abs_i,
            abstract_index: method_index(db, view, bin_abs_i, "step", 1),
        }],
    );

    let sub_hook = method_index(db, view, sub_impl, "hook", 0);
    let super_hook = method_index(db, view, bin_super, "hook", 0);
    assert_eq!(
        deprecation_checked_overrides(db, file, sub_impl).get(&sub_hook),
        Some(&vec![(bin_super, super_hook)]),
    );
    assert_eq!(
        overridden_methods(db, file, sub_impl)
            .expect("complete bytecode-backed closure")
            .get(&sub_hook),
        Some(&vec![(bin_super, super_hook)]),
    );
}
