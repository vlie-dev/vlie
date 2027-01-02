// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `deprecation_checked_overrides`, `overridden_methods`, and `inherited_interface_implementations`.

use super::*;

// ===========================================================================
// 4. deprecation_checked_overrides & overridden_methods
// ===========================================================================

#[test]
fn deprecation_checked_overrides_handles_superclass_chains_and_direct_vs_indirect_interfaces() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package depov;\n\
         public interface IndirectTop { void m(); void onlyIndirect(); }\n\
         public interface IndirectSub extends IndirectTop { void onlyIndirect(); }\n\
         public interface DirectIface { void m(); void onlyDirect(); }\n\
         public class Grand {\n\
             public void m() {}\n\
             public void chainOnly() {}\n\
         }\n\
         public class Parent extends Grand implements IndirectTop {\n\
             public void m() {}\n\
             public void chainOnly() {}\n\
             public void onlyIndirect() {}\n\
         }\n\
         public class ChildWithSuperAndDirect extends Parent implements DirectIface {\n\
             public void m() {}\n\
             public void chainOnly() {}\n\
             public void onlyDirect() {}\n\
             public void onlyIndirect() {}\n\
             public void fresh() {}\n\
         }\n\
         public class ChildInterfaceOnly implements IndirectSub {\n\
             public void m() {}\n\
             public void onlyIndirect() {}\n\
         }\n\
         public class IncompleteChild extends MissingBase implements DirectIface {\n\
             public void m() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let indirect_top = resolve_type(db, view, "depov", "IndirectTop");
    let indirect_sub = resolve_type(db, view, "depov", "IndirectSub");
    let direct_iface = resolve_type(db, view, "depov", "DirectIface");
    let parent = resolve_type(db, view, "depov", "Parent");
    let child = resolve_type(db, view, "depov", "ChildWithSuperAndDirect");
    let child_iface_only = resolve_type(db, view, "depov", "ChildInterfaceOnly");
    let incomplete = resolve_type(db, view, "depov", "IncompleteChild");

    let parent_m = method_index(db, view, parent, "m", 0);
    let parent_chain = method_index(db, view, parent, "chainOnly", 0);
    let parent_only_ind = method_index(db, view, parent, "onlyIndirect", 0);
    let direct_m = method_index(db, view, direct_iface, "m", 0);
    let direct_only = method_index(db, view, direct_iface, "onlyDirect", 0);
    let indirect_top_m = method_index(db, view, indirect_top, "m", 0);
    let indirect_top_only = method_index(db, view, indirect_top, "onlyIndirect", 0);
    let indirect_sub_only = method_index(db, view, indirect_sub, "onlyIndirect", 0);

    let child_m = method_index(db, view, child, "m", 0);
    let child_chain = method_index(db, view, child, "chainOnly", 0);
    let child_only_direct = method_index(db, view, child, "onlyDirect", 0);
    let child_only_ind = method_index(db, view, child, "onlyIndirect", 0);
    let child_fresh = method_index(db, view, child, "fresh", 0);

    let dep_map = deprecation_checked_overrides(db, file, child);
    let mut expected: FxHashMap<u32, Vec<(TypeId<'_>, u32)>> = FxHashMap::default();
    // `m`: superclass implementation is `Parent.m` (not `Grand.m`), plus direct interface
    // `DirectIface.m`; indirect `IndirectTop.m` is skipped because a superclass implements it.
    expected.insert(child_m, vec![(parent, parent_m), (direct_iface, direct_m)]);
    // `chainOnly`: lowest superclass `Parent.chainOnly`, not `Grand.chainOnly`.
    expected.insert(child_chain, vec![(parent, parent_chain)]);
    // `onlyDirect`: no superclass implementation, direct interface `DirectIface.onlyDirect`.
    expected.insert(child_only_direct, vec![(direct_iface, direct_only)]);
    // `onlyIndirect`: implemented by `Parent`, so indirect `IndirectTop.onlyIndirect` is ignored.
    expected.insert(child_only_ind, vec![(parent, parent_only_ind)]);
    // `fresh`: overrides nothing, still keyed in the map with an empty list.
    expected.insert(child_fresh, Vec::new());
    assert_eq!(dep_map, expected);

    // Without a superclass implementation, both direct and indirect interface methods are checked.
    let iface_only_map = deprecation_checked_overrides(db, file, child_iface_only);
    let cio_m = method_index(db, view, child_iface_only, "m", 0);
    let cio_only_ind = method_index(db, view, child_iface_only, "onlyIndirect", 0);
    assert_eq!(
        iface_only_map.get(&cio_m),
        Some(&vec![(indirect_top, indirect_top_m)]),
    );
    assert_eq!(
        iface_only_map.get(&cio_only_ind),
        Some(&vec![
            (indirect_sub, indirect_sub_only),
            (indirect_top, indirect_top_only),
        ]),
    );

    // Incomplete closure returns an empty map.
    assert!(deprecation_checked_overrides(db, file, incomplete).is_empty());
}

#[test]
fn overridden_methods_collects_full_closure_matches_overloads_and_generics() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package ovall;\n\
         public interface I1 { void m(); }\n\
         public interface I2 { void m(); }\n\
         public class Grand {\n\
             public void m() {}\n\
             public void over(String s) {}\n\
             public void over(Integer i) {}\n\
         }\n\
         public class Parent extends Grand implements I1 {\n\
             public void m() {}\n\
         }\n\
         public class Child extends Parent implements I2 {\n\
             public void m() {}\n\
             public void over(String s) {}\n\
             public void over(Integer i) {}\n\
             public void fresh() {}\n\
         }\n\
         public class GenBase<T> {\n\
             public void put(T item) {}\n\
         }\n\
         public class GenSub extends GenBase<String> {\n\
             public void put(String item) {}\n\
         }\n\
         public class Incomplete extends MissingSuper {\n\
             public void m() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let i1 = resolve_type(db, view, "ovall", "I1");
    let i2 = resolve_type(db, view, "ovall", "I2");
    let grand = resolve_type(db, view, "ovall", "Grand");
    let parent = resolve_type(db, view, "ovall", "Parent");
    let child = resolve_type(db, view, "ovall", "Child");
    let gen_base = resolve_type(db, view, "ovall", "GenBase");
    let gen_sub = resolve_type(db, view, "ovall", "GenSub");
    let incomplete = resolve_type(db, view, "ovall", "Incomplete");

    let child_ov = overridden_methods(db, file, child).expect("complete closure");
    let child_m = method_index(db, view, child, "m", 0);
    let parent_m = method_index(db, view, parent, "m", 0);
    let grand_m = method_index(db, view, grand, "m", 0);
    let i1_m = method_index(db, view, i1, "m", 0);
    let i2_m = method_index(db, view, i2, "m", 0);

    // Unlike `deprecation_checked_overrides`, `overridden_methods` includes every
    // matching supertype declaration in closure order.
    assert_eq!(
        child_ov.get(&child_m),
        Some(&vec![
            (parent, parent_m),
            (grand, grand_m),
            (i1, i1_m),
            (i2, i2_m),
        ]),
    );

    let child_over_str = method_index_by_erasures(db, view, child, "over", &["java.lang.String"]);
    let child_over_int = method_index_by_erasures(db, view, child, "over", &["java.lang.Integer"]);
    let grand_over_str = method_index_by_erasures(db, view, grand, "over", &["java.lang.String"]);
    let grand_over_int = method_index_by_erasures(db, view, grand, "over", &["java.lang.Integer"]);
    assert_eq!(
        child_ov.get(&child_over_str),
        Some(&vec![(grand, grand_over_str)]),
    );
    assert_eq!(
        child_ov.get(&child_over_int),
        Some(&vec![(grand, grand_over_int)]),
    );

    let child_fresh = method_index(db, view, child, "fresh", 0);
    assert_eq!(child_ov.get(&child_fresh), Some(&Vec::new()));

    // Generic parameter substitution.
    let gen_ov = overridden_methods(db, file, gen_sub).expect("complete generic closure");
    let sub_put = method_index(db, view, gen_sub, "put", 1);
    let base_put = method_index(db, view, gen_base, "put", 1);
    assert_eq!(gen_ov.get(&sub_put), Some(&vec![(gen_base, base_put)]));

    let gen_dep = deprecation_checked_overrides(db, file, gen_sub);
    assert_eq!(gen_dep.get(&sub_put), Some(&vec![(gen_base, base_put)]));

    // Incomplete closure returns `None`.
    assert_eq!(overridden_methods(db, file, incomplete), None);
}

#[test]
fn private_own_methods_participate_in_override_checks_while_static_methods_do_not() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package privov;\n\
         public interface I {\n\
             void ifaceMethod();\n\
             void shared(String s);\n\
         }\n\
         public class Base {\n\
             public void superMethod() {}\n\
             protected void protMethod() {}\n\
             public void shared(String s) {}\n\
         }\n\
         public class SubWithPrivateAndStatic extends Base implements I {\n\
             private void superMethod() {}\n\
             private void protMethod() {}\n\
             private void ifaceMethod() {}\n\
             static void shared(String s) {}\n\
             public void genuineOwn() {}\n\
         }\n\
         public class IfaceOnlyWithPrivate implements I {\n\
             private void ifaceMethod() {}\n\
             private void shared(String s) {}\n\
             public void validMethod() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let iface = resolve_type(db, view, "privov", "I");
    let base = resolve_type(db, view, "privov", "Base");
    let iface_method = method_index(db, view, iface, "ifaceMethod", 0);
    let iface_shared = method_index(db, view, iface, "shared", 1);
    let base_super = method_index(db, view, base, "superMethod", 0);
    let base_prot = method_index(db, view, base, "protMethod", 0);

    let sub = resolve_type(db, view, "privov", "SubWithPrivateAndStatic");
    let sub_priv_super = method_index_by_name(db, view, sub, "superMethod");
    let sub_priv_prot = method_index_by_name(db, view, sub, "protMethod");
    let sub_priv_iface = method_index_by_name(db, view, sub, "ifaceMethod");
    let sub_stat_shared = method_index_by_name(db, view, sub, "shared");
    let sub_own = method_index_by_name(db, view, sub, "genuineOwn");

    // Matching javac (JLS 8.4.8.1 / 8.4.8.3), private subclass methods participate in
    // override checks so weaker-access diagnostics fire, while static methods do not.
    let dep = deprecation_checked_overrides(db, file, sub);
    assert_eq!(
        dep.get(&sub_priv_super),
        Some(&vec![(base, base_super)]),
        "private method must appear in deprecation_checked_overrides against superclass",
    );
    assert_eq!(
        dep.get(&sub_priv_prot),
        Some(&vec![(base, base_prot)]),
        "private method must appear in deprecation_checked_overrides against protected method",
    );
    assert_eq!(
        dep.get(&sub_priv_iface),
        Some(&vec![(iface, iface_method)]),
        "private method must appear in deprecation_checked_overrides against interface",
    );
    assert!(
        !dep.contains_key(&sub_stat_shared),
        "static method must not appear in deprecation_checked_overrides",
    );
    assert_eq!(dep.get(&sub_own), Some(&Vec::new()));
    assert_eq!(dep.len(), 4);

    let ov = overridden_methods(db, file, sub).expect("complete closure");
    assert_eq!(
        ov.get(&sub_priv_super),
        Some(&vec![(base, base_super)]),
        "private method must appear in overridden_methods against superclass",
    );
    assert_eq!(
        ov.get(&sub_priv_prot),
        Some(&vec![(base, base_prot)]),
        "private method must appear in overridden_methods against protected method",
    );
    assert_eq!(
        ov.get(&sub_priv_iface),
        Some(&vec![(iface, iface_method)]),
        "private method must appear in overridden_methods against interface",
    );
    assert!(
        !ov.contains_key(&sub_stat_shared),
        "static method must not appear in overridden_methods",
    );
    assert_eq!(ov.get(&sub_own), Some(&Vec::new()));
    assert_eq!(ov.len(), 4);

    // Interface-only subclass with private methods matching interface methods.
    let iface_only = resolve_type(db, view, "privov", "IfaceOnlyWithPrivate");
    let io_priv_iface = method_index_by_name(db, view, iface_only, "ifaceMethod");
    let io_priv_shared = method_index_by_name(db, view, iface_only, "shared");
    let io_valid = method_index_by_name(db, view, iface_only, "validMethod");

    let io_dep = deprecation_checked_overrides(db, file, iface_only);
    assert_eq!(
        io_dep.get(&io_priv_iface),
        Some(&vec![(iface, iface_method)])
    );
    assert_eq!(
        io_dep.get(&io_priv_shared),
        Some(&vec![(iface, iface_shared)])
    );
    assert_eq!(io_dep.get(&io_valid), Some(&Vec::new()));
    assert_eq!(io_dep.len(), 3);

    let io_ov = overridden_methods(db, file, iface_only).expect("complete closure");
    assert_eq!(
        io_ov.get(&io_priv_iface),
        Some(&vec![(iface, iface_method)])
    );
    assert_eq!(
        io_ov.get(&io_priv_shared),
        Some(&vec![(iface, iface_shared)])
    );
    assert_eq!(io_ov.get(&io_valid), Some(&Vec::new()));
    assert_eq!(io_ov.len(), 3);
}

#[test]
fn overridden_methods_omits_unresolved_parameters_and_respects_package_private_breaks() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    db.add_java(
        "package p1;\n\
         public class PkgBase {\n\
             void pkgOnly() {}\n\
         }\n",
    );
    db.add_java(
        "package p2;\n\
         public class ForeignMid extends p1.PkgBase {}\n",
    );
    let (_, file) = db.add_java(
        "package p1;\n\
         public class BadParamBase {\n\
             public void poisoned(UnknownType x) {}\n\
             public void clean(String s) {}\n\
         }\n\
         public class BadParamSub extends BadParamBase {\n\
             public void ownUnresolved(MissingParam p) {}\n\
             public void poisoned(String s) {}\n\
             public void clean(String s) {}\n\
         }\n\
         public class BrokenPkgSub extends p2.ForeignMid {\n\
             void pkgOnly() {}\n\
         }\n\
         public class SamePkgSub extends PkgBase {\n\
             void pkgOnly() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let bad_base = resolve_type(db, view, "p1", "BadParamBase");
    let bad_sub = resolve_type(db, view, "p1", "BadParamSub");
    let own_unresolved = method_index_by_name(db, view, bad_sub, "ownUnresolved");
    let poisoned_sub = method_index_by_name(db, view, bad_sub, "poisoned");
    let clean_sub = method_index_by_name(db, view, bad_sub, "clean");
    let clean_base = method_index_by_name(db, view, bad_base, "clean");

    let ov = overridden_methods(db, file, bad_sub).expect("closure is complete");
    assert!(
        !ov.contains_key(&own_unresolved),
        "method with unresolved own parameter must be omitted from overridden_methods",
    );
    assert!(
        !ov.contains_key(&poisoned_sub),
        "method sharing a name with an unreadable supertype signature must be omitted",
    );
    assert_eq!(ov.get(&clean_sub), Some(&vec![(bad_base, clean_base)]));

    let dep = deprecation_checked_overrides(db, file, bad_sub);
    assert!(!dep.contains_key(&own_unresolved));
    assert_eq!(dep.get(&clean_sub), Some(&vec![(bad_base, clean_base)]));

    // Same-package package-private method is overridden even across an intermediate foreign package (matching javac).
    let pkg_base = resolve_type(db, view, "p1", "PkgBase");
    let pkg_base_m = method_index(db, view, pkg_base, "pkgOnly", 0);
    let broken_sub = resolve_type(db, view, "p1", "BrokenPkgSub");
    let broken_m = method_index(db, view, broken_sub, "pkgOnly", 0);
    let same_sub = resolve_type(db, view, "p1", "SamePkgSub");
    let same_m = method_index(db, view, same_sub, "pkgOnly", 0);

    assert_eq!(
        overridden_methods(db, file, broken_sub)
            .expect("complete")
            .get(&broken_m),
        Some(&vec![(pkg_base, pkg_base_m)]),
        "p1.BrokenPkgSub.pkgOnly must override p1.PkgBase.pkgOnly across p2.ForeignMid (matching javac)",
    );
    assert_eq!(
        overridden_methods(db, file, same_sub)
            .expect("complete")
            .get(&same_m),
        Some(&vec![(pkg_base, pkg_base_m)]),
    );
}

// ===========================================================================
// 5. inherited_interface_implementations & InheritedImplementation
// ===========================================================================

#[test]
fn inherited_interface_implementations_pairs_direct_abstracts_with_superclass_impl() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package ihimpl;\n\
         public interface I {\n\
             void absMethod();\n\
             default void defMethod() {}\n\
             static void statMethod() {}\n\
         }\n\
         public class Base {\n\
             public void absMethod() {}\n\
             public void defMethod() {}\n\
         }\n\
         public class SubInherited extends Base implements I {}\n\
         public class SubOwnOverride extends Base implements I {\n\
             public void absMethod() {}\n\
         }\n\
         public class SubOwnPrivate extends Base implements I {\n\
             private void absMethod() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let iface = resolve_type(db, view, "ihimpl", "I");
    let base = resolve_type(db, view, "ihimpl", "Base");
    let sub_inherited = resolve_type(db, view, "ihimpl", "SubInherited");
    let sub_own = resolve_type(db, view, "ihimpl", "SubOwnOverride");
    let sub_priv = resolve_type(db, view, "ihimpl", "SubOwnPrivate");

    let base_abs = method_index(db, view, base, "absMethod", 0);
    let iface_abs = method_index(db, view, iface, "absMethod", 0);

    // Pairs abstract `I.absMethod` with inherited `Base.absMethod`, skipping default and static.
    assert_eq!(
        inherited_interface_implementations(db, file, sub_inherited),
        vec![InheritedImplementation {
            owner: base,
            index: base_abs,
            abstract_owner: iface,
            abstract_index: iface_abs,
        }],
    );

    // Own public override belongs to `SubOwnOverride`, not an inherited superclass impl.
    assert!(inherited_interface_implementations(db, file, sub_own).is_empty());

    // Own private method does not count as an implementation, so `Base.absMethod` is still paired.
    assert_eq!(
        inherited_interface_implementations(db, file, sub_priv),
        vec![InheritedImplementation {
            owner: base,
            index: base_abs,
            abstract_owner: iface,
            abstract_index: iface_abs,
        }],
    );
}

#[test]
fn inherited_interface_implementations_respects_direct_interfaces_chain_object_and_generics() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package ihimpl2;\n\
         public interface TopI { void m(); }\n\
         public interface MidI extends TopI {}\n\
         public interface DirectI { void m(); }\n\
         public interface GenI<T> { void accept(T x); }\n\
         public interface ObjI { String toString(); }\n\
         public class Grand { public void m() {} }\n\
         public class Parent extends Grand { public void m() {} }\n\
         public class ChildIndirect extends Parent implements MidI {}\n\
         public class ChildDirect extends Parent implements DirectI {}\n\
         public class GenBase { public void accept(String s) {} }\n\
         public class GenChild extends GenBase implements GenI<String> {}\n\
         public class ObjChild implements ObjI {}\n\
         public class IncompleteChild extends MissingBase implements DirectI {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let obj = resolve_type(db, view, "java.lang", "Object");
    let direct_i = resolve_type(db, view, "ihimpl2", "DirectI");
    let gen_i = resolve_type(db, view, "ihimpl2", "GenI");
    let obj_i = resolve_type(db, view, "ihimpl2", "ObjI");
    let parent = resolve_type(db, view, "ihimpl2", "Parent");
    let gen_base = resolve_type(db, view, "ihimpl2", "GenBase");

    // Empty on an interface itself.
    assert!(inherited_interface_implementations(db, file, direct_i).is_empty());

    // Indirect interface `TopI` (reached via `MidI`) is not named directly by `ChildIndirect`.
    assert!(
        inherited_interface_implementations(
            db,
            file,
            resolve_type(db, view, "ihimpl2", "ChildIndirect"),
        )
        .is_empty(),
    );

    // Multi-level superclass picks lowest `Parent` over `Grand`.
    assert_eq!(
        inherited_interface_implementations(
            db,
            file,
            resolve_type(db, view, "ihimpl2", "ChildDirect"),
        ),
        vec![InheritedImplementation {
            owner: parent,
            index: method_index(db, view, parent, "m", 0),
            abstract_owner: direct_i,
            abstract_index: method_index(db, view, direct_i, "m", 0),
        }],
    );

    // Generic type argument substitution matches `GenBase.accept(String)` to `GenI<String>.accept(T)`.
    assert_eq!(
        inherited_interface_implementations(
            db,
            file,
            resolve_type(db, view, "ihimpl2", "GenChild"),
        ),
        vec![InheritedImplementation {
            owner: gen_base,
            index: method_index(db, view, gen_base, "accept", 1),
            abstract_owner: gen_i,
            abstract_index: method_index(db, view, gen_i, "accept", 1),
        }],
    );

    // `java.lang.Object.toString()` implements direct interface abstract `ObjI.toString()`.
    assert_eq!(
        inherited_interface_implementations(
            db,
            file,
            resolve_type(db, view, "ihimpl2", "ObjChild"),
        ),
        vec![InheritedImplementation {
            owner: obj,
            index: method_index(db, view, obj, "toString", 0),
            abstract_owner: obj_i,
            abstract_index: method_index(db, view, obj_i, "toString", 0),
        }],
    );

    // Incomplete closure returns empty.
    assert!(
        inherited_interface_implementations(
            db,
            file,
            resolve_type(db, view, "ihimpl2", "IncompleteChild"),
        )
        .is_empty(),
    );
}
