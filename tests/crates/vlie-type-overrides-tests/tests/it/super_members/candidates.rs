// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `kotlin_super_candidates` and `SuperAccess`.

use super::*;

// ============================================================================
// Migrated tests from vlie-inference-tests/tests/it/type_overrides.rs
// ============================================================================

#[test]
fn call_scope_prefers_abstract_method_over_concrete_property_of_same_name() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface Base {\n\
             fun f()\n\
             val f: () -> Unit get() = {}\n\
         }\n\
         interface Other {\n\
             fun f() {}\n\
             val f: () -> Unit\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let base_id = resolve_type_id_in_view(db, view, "", "Base").expect("Base");
    let other_id = resolve_type_id_in_view(db, view, "", "Other").expect("Other");
    let direct = [base_id, other_id];
    let name = Name::new("f");

    assert_eq!(
        kotlin_super_candidates(db, view, &direct, &name, SuperAccess::Call { arguments: 0 }),
        [other_id],
        "concrete callable property must not hide abstract method of the same name"
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &direct, &name, SuperAccess::Property),
        [base_id]
    );
}

#[test]
fn property_may_be_callable_distinguishes_callable_and_plain_properties() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Plain\n\
         class Invokable { operator fun invoke() {} }\n\
         class Holder {\n\
             val plain: Plain = Plain()\n\
             val num: Int = 0\n\
             val fn: () -> Unit = {}\n\
             val inv: Invokable = Invokable()\n\
         }\n\
         interface Empty",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let holder = resolve_type_id_in_view(db, view, "", "Holder").expect("Holder");
    let empty = resolve_type_id_in_view(db, view, "", "Empty").expect("Empty");
    let check = |prop: &str| {
        let candidates = kotlin_super_candidates(
            db,
            view,
            &[holder, empty],
            &Name::new(prop),
            SuperAccess::Call { arguments: 0 },
        );
        assert!(candidates.is_empty() || candidates == [holder]);
        !candidates.is_empty()
    };

    assert!(!check("plain"));
    assert!(!check("num"));
    assert!(check("fn"));
    assert!(check("inv"));
}

// ============================================================================
// kotlin_super_candidates — core selection, precedence, pruning, ambiguity
// ============================================================================

#[test]
fn empty_and_single_direct_supertypes_pass_through_for_non_any_members() {
    let (tdb, file) =
        kotlin_workspace("open class Base { open fun present() {} }\ninterface Empty\n");
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let base = class_id(db, view, "", "Base");
    let empty = class_id(db, view, "", "Empty");
    let cands = |direct: &[_], name: &str, access| {
        kotlin_super_candidates(db, view, direct, &Name::new(name), access)
    };

    assert!(cands(&[], "present", SuperAccess::Call { arguments: 0 }).is_empty());
    assert!(cands(&[], "prop", SuperAccess::Property).is_empty());
    assert_eq!(
        cands(&[base], "present", SuperAccess::Call { arguments: 0 }),
        vec![base]
    );
    assert_eq!(
        cands(&[empty], "missing", SuperAccess::Call { arguments: 2 }),
        vec![empty]
    );
    assert_eq!(
        cands(&[empty], "missing", SuperAccess::Property),
        vec![empty]
    );
}

#[test]
fn concrete_superclass_or_interface_default_beats_abstract_sibling() {
    let (tdb, file) = kotlin_workspace(
        "open class ConcreteClass { open fun foo() {} }\n\
         abstract class AbstractClass { abstract fun foo() }\n\
         interface DefaultIface { fun foo() {} }\n\
         interface AbstractIface { fun foo() }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let concrete_cls = class_id(db, view, "", "ConcreteClass");
    let abstract_cls = class_id(db, view, "", "AbstractClass");
    let default_iface = class_id(db, view, "", "DefaultIface");
    let abstract_iface = class_id(db, view, "", "AbstractIface");
    let foo = Name::new("foo");
    let call = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        kotlin_super_candidates(db, view, &[concrete_cls, abstract_iface], &foo, call),
        vec![concrete_cls]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[abstract_iface, concrete_cls], &foo, call),
        vec![concrete_cls]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[abstract_cls, default_iface], &foo, call),
        vec![default_iface]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[default_iface, abstract_cls], &foo, call),
        vec![default_iface]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[abstract_iface, default_iface], &foo, call),
        vec![default_iface]
    );
}

#[test]
fn multiple_concrete_supertypes_are_ambiguous_and_preserve_direct_order() {
    let (tdb, file) = kotlin_workspace(
        "open class Base { open fun act() {} }\n\
         interface I1 { fun act() {} }\n\
         interface I2 { fun act() {} }\n\
         interface AbstractI { fun act() }\n\
         interface Unrelated\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let base = class_id(db, view, "", "Base");
    let i1 = class_id(db, view, "", "I1");
    let i2 = class_id(db, view, "", "I2");
    let abs_i = class_id(db, view, "", "AbstractI");
    let unrelated = class_id(db, view, "", "Unrelated");
    let act = Name::new("act");
    let call = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        kotlin_super_candidates(db, view, &[base, i1], &act, call),
        vec![base, i1]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[i1, base], &act, call),
        vec![i1, base]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[unrelated, i1, abs_i, i2], &act, call),
        vec![i1, i2]
    );
}

#[test]
fn abstract_only_and_unrelated_supertypes_return_only_declaring_abstracts() {
    let (tdb, file) = kotlin_workspace(
        "interface A1 { fun go() }\n\
         interface A2 { fun go() }\n\
         interface Empty1\n\
         interface Empty2\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let a1 = class_id(db, view, "", "A1");
    let a2 = class_id(db, view, "", "A2");
    let e1 = class_id(db, view, "", "Empty1");
    let e2 = class_id(db, view, "", "Empty2");
    let go = Name::new("go");
    let call = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        kotlin_super_candidates(db, view, &[e1, a1, e2, a2], &go, call),
        vec![a1, a2]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[e1, a1], &go, call),
        vec![a1]
    );
    assert!(kotlin_super_candidates(db, view, &[e1, e2], &go, call).is_empty());
}

#[test]
fn subsupertype_prunes_extended_ancestor_across_concrete_abstract_and_diamond_hierarchies() {
    let (tdb, file) = kotlin_workspace(
        "interface Root { fun m() {} }\n\
         interface SubConcrete : Root { override fun m() {} }\n\
         abstract class SubAbstract : Root { abstract override fun m() }\n\
         interface Left : Root\n\
         interface Right : Root { override fun m() {} }\n\
         interface GrandChild : SubConcrete\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let root = class_id(db, view, "", "Root");
    let sub_conc = class_id(db, view, "", "SubConcrete");
    let sub_abs = class_id(db, view, "", "SubAbstract");
    let left = class_id(db, view, "", "Left");
    let right = class_id(db, view, "", "Right");
    let grand = class_id(db, view, "", "GrandChild");
    let m = Name::new("m");
    let call = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        kotlin_super_candidates(db, view, &[root, sub_conc], &m, call),
        vec![sub_conc]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[sub_conc, root], &m, call),
        vec![sub_conc]
    );
    // SubAbstract redeclares m() abstract, yet still extends Root so Root is pruned.
    assert_eq!(
        kotlin_super_candidates(db, view, &[root, sub_abs], &m, call),
        vec![sub_abs]
    );
    // Multi-hop pruning: GrandChild extends SubConcrete extends Root.
    assert_eq!(
        kotlin_super_candidates(db, view, &[root, sub_conc, grand], &m, call),
        vec![grand]
    );
    // Unrelated diamond branches are both concrete; listing Root alongside Right prunes Root.
    assert_eq!(
        kotlin_super_candidates(db, view, &[left, right], &m, call),
        vec![left, right]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[root, right], &m, call),
        vec![right]
    );
}

#[test]
fn static_methods_and_companion_members_are_ignored_in_super_candidates() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java("package j; public class StaticOnly { public static void ping() {} }");
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         open class CompanionOnly { companion object { fun ping() {} } }\n\
         interface Real { fun ping() }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let static_only = class_id(db, view, "j", "StaticOnly");
    let companion_only = class_id(db, view, "k", "CompanionOnly");
    let real = class_id(db, view, "k", "Real");
    let ping = Name::new("ping");
    let call = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        kotlin_super_candidates(db, view, &[static_only, real], &ping, call),
        vec![real]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[companion_only, real], &ping, call),
        vec![real]
    );
    assert!(
        kotlin_super_candidates(db, view, &[static_only, companion_only], &ping, call).is_empty()
    );
}

#[test]
fn private_members_are_considered_in_scope_and_do_not_override_superclass_members() {
    let (tdb, file) = kotlin_workspace(
        "open class Base {\n\
             private fun secret() {}\n\
             open fun shared() {}\n\
         }\n\
         open class SubWithPrivate : Base() { private fun shared() {} }\n\
         interface AbsShared { fun shared() }\n\
         interface Empty\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let base = class_id(db, view, "", "Base");
    let sub_priv = class_id(db, view, "", "SubWithPrivate");
    let abs_shared = class_id(db, view, "", "AbsShared");
    let empty = class_id(db, view, "", "Empty");
    let call = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        kotlin_super_candidates(db, view, &[base, empty], &Name::new("secret"), call),
        vec![base]
    );
    assert_eq!(
        kotlin_super_candidates(
            db,
            view,
            &[sub_priv, abs_shared],
            &Name::new("shared"),
            call
        ),
        vec![sub_priv]
    );
}

#[test]
fn any_methods_fallback_to_object_for_interfaces_but_retain_concrete_or_abstract_classes() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java(
        "package j;\n\
         public abstract class JavaAbsAny {\n\
             public abstract String toString();\n\
         }\n",
    );
    let (_, file) = tdb.add_kotlin(
        "interface PlainIface\n\
         interface AbsAnyIface {\n\
             override fun toString(): String\n\
             override fun hashCode(): Int\n\
             override fun equals(other: Any?): Boolean\n\
             fun toString(arg: Int): String\n\
             fun equals(): Boolean\n\
             val toString: Int\n\
         }\n\
         interface ConcreteAnyIface {\n\
             override fun toString(): String = \"iface\"\n\
             override fun hashCode(): Int = 1\n\
             override fun equals(other: Any?): Boolean = true\n\
         }\n\
         open class PlainClass\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let object = class_id(db, view, "java.lang", "Object");
    let java_abs_any = class_id(db, view, "j", "JavaAbsAny");
    let plain_i = class_id(db, view, "", "PlainIface");
    let abs_i = class_id(db, view, "", "AbsAnyIface");
    let conc_i = class_id(db, view, "", "ConcreteAnyIface");
    let plain_c = class_id(db, view, "", "PlainClass");
    let call0 = SuperAccess::Call { arguments: 0 };
    let call1 = SuperAccess::Call { arguments: 1 };
    let cands = |direct: &[_], name: &str, access| {
        kotlin_super_candidates(db, view, direct, &Name::new(name), access)
    };

    // Empty direct list and interface-only hierarchies without concrete Any methods fall back to Object.
    assert_eq!(cands(&[], "toString", call0), vec![object]);
    assert_eq!(cands(&[], "hashCode", call0), vec![object]);
    assert_eq!(cands(&[], "equals", call1), vec![object]);
    assert_eq!(cands(&[plain_i], "toString", call0), vec![object]);
    assert_eq!(cands(&[abs_i], "toString", call0), vec![object]);
    assert_eq!(cands(&[abs_i], "hashCode", call0), vec![object]);
    assert_eq!(cands(&[abs_i], "equals", call1), vec![object]);
    assert_eq!(cands(&[plain_i, abs_i], "toString", call0), vec![object]);

    // Concrete interface defaults and classes beat Object fallback.
    assert_eq!(cands(&[conc_i], "toString", call0), vec![conc_i]);
    assert_eq!(cands(&[abs_i, conc_i], "equals", call1), vec![conc_i]);
    assert_eq!(cands(&[plain_c], "toString", call0), vec![plain_c]);
    assert_eq!(cands(&[plain_c, abs_i], "toString", call0), vec![plain_c]);

    // Abstract class overriding Object.toString() as abstract is retained while abstract interface is dropped.
    assert_eq!(
        cands(&[java_abs_any], "toString", call0),
        vec![java_abs_any]
    );
    assert_eq!(
        cands(&[java_abs_any, abs_i], "toString", call0),
        vec![java_abs_any]
    );

    // Wrong arities and Property access are not Any-method calls -> lone interface passes through.
    assert_eq!(cands(&[abs_i], "toString", call1), vec![abs_i]);
    assert_eq!(cands(&[abs_i], "equals", call0), vec![abs_i]);
    assert_eq!(
        cands(&[abs_i], "equals", SuperAccess::Call { arguments: 2 }),
        vec![abs_i]
    );
    assert_eq!(
        cands(&[abs_i], "toString", SuperAccess::Property),
        vec![abs_i]
    );

    // Non-Any methods of java.lang.Object are excluded in Kotlin super lookup.
    for hidden in ["notify", "wait", "clone", "finalize", "getClass"] {
        assert!(
            cands(&[plain_c, plain_i], hidden, call0).is_empty(),
            "{hidden}"
        );
    }
}

#[test]
fn properties_val_var_custom_accessors_and_java_fields_in_super_candidates() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java("package j; public class FieldBase { public int count = 1; }");
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         interface AbsPropIface { val count: Int; var label: String }\n\
         interface CustomGetterIface { val count: Int get() = 42 }\n\
         interface CustomSetterIface { var label: String get() = \"x\"; set(v) {} }\n\
         interface MethodSameName { fun count(): Int = 7 }\n\
         abstract class AbsClassProp { abstract val count: Int }\n\
         open class ConcreteClassProp { open val count: Int = 9 }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);

    let field_base = class_id(db, view, "j", "FieldBase");
    let abs_iface = class_id(db, view, "k", "AbsPropIface");
    let getter_iface = class_id(db, view, "k", "CustomGetterIface");
    let setter_iface = class_id(db, view, "k", "CustomSetterIface");
    let method_iface = class_id(db, view, "k", "MethodSameName");
    let abs_cls = class_id(db, view, "k", "AbsClassProp");
    let conc_cls = class_id(db, view, "k", "ConcreteClassProp");
    let prop = |direct: &[_], name: &str| {
        kotlin_super_candidates(db, view, direct, &Name::new(name), SuperAccess::Property)
    };

    assert_eq!(
        prop(&[abs_iface, getter_iface], "count"),
        vec![getter_iface]
    );
    assert_eq!(
        prop(&[abs_iface, setter_iface], "label"),
        vec![setter_iface]
    );
    assert_eq!(
        prop(&[abs_cls, abs_iface, conc_cls], "count"),
        vec![conc_cls]
    );
    assert_eq!(prop(&[abs_iface, field_base], "count"), vec![field_base]);
    // SuperAccess::Property ignores methods of the same name.
    assert_eq!(prop(&[method_iface, abs_iface], "count"), vec![abs_iface]);
}

#[test]
fn property_may_be_callable_covers_all_type_shapes_and_java_fields() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_kotlin("package kotlin\ninterface Function0<out R>");
    tdb.add_kotlin("package kotlin.coroutines\ninterface SuspendFunction0<out R>");
    tdb.add_kotlin("package kotlin.jvm.functions\ninterface Function1<in P1, out R>");
    tdb.add_kotlin(
        "package kotlin.reflect\n\
         interface KFunction0<out R>\n\
         interface KSuspendFunction1<in P1, out R>\n\
         interface KClass<T>\n",
    );
    tdb.add_java(
        "package j;\n\
         public class InvJava { public void invoke() {} }\n\
         public class PlainJava {}\n\
         public class JavaFieldHolder {\n\
             public int primField;\n\
             public int[] arrField;\n\
             public String[] strArrField;\n\
             public PlainJava plainField;\n\
             public InvJava invField;\n\
         }\n",
    );
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         interface BaseInv { operator fun invoke() }\n\
         class SubInv : BaseInv { override fun invoke() {} }\n\
         class Plain\n\
         open class Holder<T> {\n\
             val fnType: (Int) -> String = { \"\" }\n\
             val suspendFn: suspend () -> Unit = {}\n\
             val typeParamVal: T = null!!\n\
             val omittedType = { 1 }\n\
             val unresolvedType: MissingCallable = null!!\n\
             val inheritedInv: SubInv = SubInv()\n\
             val ktFn0: kotlin.Function0<Unit> = null!!\n\
             val ktSuspend0: kotlin.coroutines.SuspendFunction0<Unit> = null!!\n\
             val jvmFn1: kotlin.jvm.functions.Function1<Int, Unit> = null!!\n\
             val reflKFn0: kotlin.reflect.KFunction0<Unit> = null!!\n\
             val reflKSuspend1: kotlin.reflect.KSuspendFunction1<Int, Unit> = null!!\n\
             val reflKClass: kotlin.reflect.KClass<Plain> = null!!\n\
             val plainVal: Plain = Plain()\n\
             val boolVal: Boolean = false\n\
             val intArrVal: IntArray = null!!\n\
         }\n\
         interface Empty\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let holder = class_id(db, view, "k", "Holder");
    let jholder = class_id(db, view, "j", "JavaFieldHolder");
    let empty = class_id(db, view, "k", "Empty");
    let call = SuperAccess::Call { arguments: 0 };

    let is_callable = |owner: TypeId<'_>, name: &str| {
        !kotlin_super_candidates(db, view, &[owner, empty], &Name::new(name), call).is_empty()
    };

    for prop in [
        "fnType",
        "suspendFn",
        "typeParamVal",
        "omittedType",
        "unresolvedType",
        "inheritedInv",
        "ktFn0",
        "ktSuspend0",
        "jvmFn1",
        "reflKFn0",
        "reflKSuspend1",
    ] {
        assert!(is_callable(holder, prop), "{prop} must be callable");
    }
    for prop in ["reflKClass", "plainVal", "boolVal", "intArrVal"] {
        assert!(!is_callable(holder, prop), "{prop} must not be callable");
    }

    assert!(is_callable(jholder, "invField"));
    for field in ["primField", "arrField", "strArrField", "plainField"] {
        assert!(!is_callable(jholder, field), "{field} must not be callable");
    }
}

#[test]
fn kotlin_by_delegation_makes_delegating_supertype_concrete_but_not_delegated_interface() {
    let (tdb, file) = kotlin_workspace(
        "interface Work { fun run(); val label: String }\n\
         interface Other { fun run(); val label: String }\n\
         open class DelegatingMid(w: Work) : Work by w\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let work = class_id(db, view, "", "Work");
    let other = class_id(db, view, "", "Other");
    let mid = class_id(db, view, "", "DelegatingMid");

    assert_eq!(
        kotlin_super_candidates(
            db,
            view,
            &[mid, other],
            &Name::new("run"),
            SuperAccess::Call { arguments: 0 }
        ),
        vec![mid]
    );
    assert_eq!(
        kotlin_super_candidates(
            db,
            view,
            &[other, mid],
            &Name::new("label"),
            SuperAccess::Property
        ),
        vec![mid]
    );
    // Inside DelegatingMid itself, Work is not delegated by Work -> both remain abstract.
    assert_eq!(
        kotlin_super_candidates(
            db,
            view,
            &[work, other],
            &Name::new("run"),
            SuperAccess::Call { arguments: 0 }
        ),
        vec![work, other]
    );
}

#[test]
fn incomplete_hierarchy_drops_abstract_only_supertype_but_retains_concrete_one() {
    let (tdb, file) = kotlin_workspace(
        "interface BrokenAbs : MissingParent { fun step() }\n\
         interface BrokenConcrete : MissingParent { fun step() {} }\n\
         interface CleanAbs { fun step() }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let broken_abs = class_id(db, view, "", "BrokenAbs");
    let broken_conc = class_id(db, view, "", "BrokenConcrete");
    let clean_abs = class_id(db, view, "", "CleanAbs");
    let step = Name::new("step");
    let call = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        kotlin_super_candidates(db, view, &[broken_abs, clean_abs], &step, call),
        vec![clean_abs]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[broken_conc, clean_abs], &step, call),
        vec![broken_conc]
    );
}

#[test]
fn java_superclasses_default_interface_methods_and_generic_supertypes_in_candidates() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java(
        "package j;\n\
         public interface JavaDefault { default void compute(String s) {} }\n\
         public interface JavaAbstract { void compute(String s); }\n\
         public abstract class JavaAbsClass { public abstract void compute(String s); }\n\
         public class JavaConcreteClass { public void compute(String s) {} }\n\
         public interface GenBase<T> { void handle(T item); }\n\
         public class StrGenImpl implements GenBase<String> { public void handle(String item) {} }\n",
    );
    let (_, kt_file) =
        tdb.add_kotlin("package k\ninterface KtAbsGen { fun handle(item: String) }\n");
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);

    let j_def = class_id(db, view, "j", "JavaDefault");
    let j_abs = class_id(db, view, "j", "JavaAbstract");
    let j_abs_cls = class_id(db, view, "j", "JavaAbsClass");
    let j_conc_cls = class_id(db, view, "j", "JavaConcreteClass");
    let str_gen = class_id(db, view, "j", "StrGenImpl");
    let kt_abs_gen = class_id(db, view, "k", "KtAbsGen");
    let compute = Name::new("compute");
    let call1 = SuperAccess::Call { arguments: 1 };

    assert_eq!(
        kotlin_super_candidates(db, view, &[j_abs, j_def], &compute, call1),
        vec![j_def]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[j_abs_cls, j_def], &compute, call1),
        vec![j_def]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[j_conc_cls, j_def], &compute, call1),
        vec![j_conc_cls, j_def]
    );
    assert_eq!(
        kotlin_super_candidates(
            db,
            view,
            &[kt_abs_gen, str_gen],
            &Name::new("handle"),
            call1
        ),
        vec![str_gen]
    );
}

#[test]
fn nested_and_inner_class_supertypes_support_outer_and_inner_super_candidates() {
    let (tdb, file) = kotlin_workspace(
        "interface OuterA { fun tag() {} }\n\
         interface OuterB { fun tag() }\n\
         interface InnerA { fun tag() }\n\
         interface InnerB { fun tag() {} }\n\
         open class Outer : OuterA, OuterB {\n\
             open inner class Inner : InnerA, InnerB\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let outer_a = class_id(db, view, "", "OuterA");
    let outer_b = class_id(db, view, "", "OuterB");
    let inner_a = class_id(db, view, "", "InnerA");
    let inner_b = class_id(db, view, "", "InnerB");
    let outer = class_id(db, view, "", "Outer");
    let inner = declared_nested_type_id_in(db, view, outer, "Inner").expect("Outer.Inner");
    assert_ne!(outer, inner);

    let tag = Name::new("tag");
    let call = SuperAccess::Call { arguments: 0 };
    assert_eq!(
        kotlin_super_candidates(db, view, &[outer_a, outer_b], &tag, call),
        vec![outer_a]
    );
    assert_eq!(
        kotlin_super_candidates(db, view, &[inner_a, inner_b], &tag, call),
        vec![inner_b]
    );
}

#[test]
fn mapped_java_super_members_participate_in_kotlin_super_candidates() {
    let obj_cls = ClassFileBuilder::build(&ClassSpec::new("java/lang/Object").major(52).no_super());
    let map_cls = ClassFileBuilder::build(
        &ClassSpec::new("java/util/Map")
            .major(52)
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .sig("<K:Ljava/lang/Object;V:Ljava/lang/Object;>Ljava/lang/Object;")
            .methods(&[
                MethodSpec::new(
                    "getOrDefault",
                    "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                )
                .sig("(Ljava/lang/Object;TV;)TV;"),
                MethodSpec::new("extraAbstract", "(Ljava/lang/Object;)V")
                    .access(ACC_PUBLIC | ACC_ABSTRACT),
            ]),
    );

    let mut tdb = TestDb::new();
    let (_, kt_file) = tdb.add_kotlin("package kotlin.collections\ninterface Map<K, out V>\n");
    tdb.add_kotlin("package app\ninterface CustomMap { fun getOrDefault(k: Any, d: Any): Any }\n");
    install_classes(
        &mut tdb,
        &[("java/lang/Object", obj_cls), ("java/util/Map", map_cls)],
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let kt_map = class_id(db, view, "kotlin.collections", "Map");
    let custom_map = class_id(db, view, "app", "CustomMap");

    assert_eq!(
        kotlin_super_candidates(
            db,
            view,
            &[custom_map, kt_map],
            &Name::new("getOrDefault"),
            SuperAccess::Call { arguments: 2 },
        ),
        vec![kt_map]
    );
}
