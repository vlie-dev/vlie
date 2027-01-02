// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java interop, package-private visibility, mapped collections, and bytecode class reading.

use super::*;

// ── Section 5: Java interop, package-private, mapped collections, erasures ───

#[test]
fn java_superclass_flag_and_java_member_reading_primitives_arrays_and_modifiers() {
    let (db, kt_file) = setup_java_and_kt(
        &[
            "package j;\n\
             public abstract class JBase {\n\
                 public abstract int compute(boolean flag, long n, double d);\n\
                 public abstract void takeArrays(int[] ints, String[] strs);\n\
                 public final String locked() { return \"\"; }\n\
                 public void openByDefault() {}\n\
                 public static void staticIgnored() {}\n\
                 private void privateIgnored() {}\n\
             }",
            "package j;\n\
             public interface JIface {\n\
                 void absMethod();\n\
                 default void defMethod() {}\n\
                 static void staticIfaceIgnored() {}\n\
             }",
        ],
        "package k\n\
         class SubClass : j.JBase(), j.JIface {\n\
             override fun compute(flag: Boolean, n: Long, d: Double): Int = 0\n\
             override fun takeArrays(ints: IntArray, strs: Array<String>) {}\n\
             override fun absMethod() {}\n\
         }\n\
         class OnlyIface : j.JIface {\n\
             override fun absMethod() {}\n\
         }\n\
         class PlainKotlin",
    );
    let db = db.db();

    let (_, _, sub) = table_of(db, kt_file, "k", "SubClass");
    assert!(sub.complete);
    assert!(
        sub.java_superclass,
        "extending j.JBase must set java_superclass"
    );
    assert!(
        sub.inherited.iter().all(|m| {
            !matches!(
                m.name.as_str(),
                "staticIgnored" | "privateIgnored" | "staticIfaceIgnored"
            )
        }),
        "Java static and private methods must be omitted from inherited members"
    );

    let compute_ov = overrides_for(&sub, "compute");
    assert!(!compute_ov.uncertain);
    assert_eq!(compute_ov.overridden.len(), 1);
    let j_compute = &sub.inherited[compute_ov.overridden[0]];
    assert!(j_compute.is_java);
    assert!(!j_compute.in_interface);
    assert!(j_compute.is_abstract);
    assert!(!j_compute.is_final);
    assert!(
        j_compute
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinInt))
    );
    assert_eq!(j_compute.parameters.len(), 3);
    assert!(
        j_compute.parameters[0]
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinBoolean))
    );
    assert!(
        j_compute.parameters[1]
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinLong))
    );
    assert!(
        j_compute.parameters[2]
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinDouble))
    );

    let arrays_ov = overrides_for(&sub, "takeArrays");
    assert_eq!(arrays_ov.overridden.len(), 1);
    let j_arrays = &sub.inherited[arrays_ov.overridden[0]];
    assert!(
        matches!(
            j_arrays.parameters[1].ty.map(|t| t.kind(db)),
            Some(TypeKind::Flexible { .. })
        ),
        "Java String[] parameter must read as TypeKind::Flexible in Kotlin view"
    );

    let locked = sub
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "locked")
        .expect("locked");
    assert!(locked.is_final && !locked.is_abstract && locked.is_java);

    let open_default = sub
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "openByDefault")
        .expect("openByDefault");
    assert!(!open_default.is_final && !open_default.is_abstract);

    let def_method = sub
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "defMethod")
        .expect("defMethod");
    assert!(def_method.is_java && def_method.in_interface && !def_method.is_abstract);

    let (_, _, only_iface) = table_of(db, kt_file, "k", "OnlyIface");
    assert!(
        !only_iface.java_superclass,
        "implementing only a Java interface must keep java_superclass = false"
    );

    let (_, _, plain) = table_of(db, kt_file, "k", "PlainKotlin");
    assert!(!plain.java_superclass);
}

#[test]
fn package_private_java_members_are_accessible_in_same_package_and_inaccessible_across_packages() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java(
        "package pkg.a;\n\
         public abstract class JBase {\n\
             abstract void pkgOnly(String s);\n\
             public abstract void pubMethod(String s);\n\
         }",
    );
    let (_, same_pkg_file) = db.add_kotlin(
        "package pkg.a\n\
         class SamePkgSub : JBase() {\n\
             override fun pkgOnly(s: String) {}\n\
             override fun pubMethod(s: String) {}\n\
         }",
    );
    let (_, other_pkg_file) = db.add_kotlin(
        "package pkg.b\n\
         class OtherPkgSub : pkg.a.JBase() {\n\
             fun pkgOnly(s: String) {}\n\
             override fun pubMethod(s: String) {}\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();

    // Same package: accessible and overridable.
    let (same_view, same_id, same_table) = table_of(db, same_pkg_file, "pkg.a", "SamePkgSub");
    let same_pkg_slot = single_slot(&same_table, "pkgOnly");
    assert!(same_pkg_slot.declared);
    assert!(!same_table.inherited[same_pkg_slot.members[0]].inaccessible);
    assert_eq!(overrides_for(&same_table, "pkgOnly").overridden.len(), 1);
    let same_ov_sigs = overridden_signatures(
        db,
        same_view,
        same_id,
        declared_member(&same_table, "pkgOnly").index,
    );
    assert_eq!(same_ov_sigs.len(), 1);

    // Different package: inaccessible, cannot override, slot stays undeclared,
    // and overridden_signatures skips it.
    let (other_view, other_id, other_table) = table_of(db, other_pkg_file, "pkg.b", "OtherPkgSub");
    let other_pkg_slot = single_slot(&other_table, "pkgOnly");
    assert!(
        other_table.inherited[other_pkg_slot.members[0]].inaccessible,
        "package-private Java method in pkg.a must be inaccessible in pkg.b"
    );
    assert!(
        !other_pkg_slot.declared,
        "Kotlin method in another package must not mark inaccessible slot declared"
    );
    assert!(
        overrides_for(&other_table, "pkgOnly").overridden.is_empty(),
        "Kotlin method in another package must not override package-private Java method"
    );
    assert!(
        overridden_signatures(
            db,
            other_view,
            other_id,
            declared_member(&other_table, "pkgOnly").index
        )
        .is_empty()
    );
    // Public method in pkg.a is still accessible and overridden from pkg.b.
    assert_eq!(overrides_for(&other_table, "pubMethod").overridden.len(), 1);
    assert!(single_slot(&other_table, "pubMethod").declared);
}

#[test]
fn java_getters_and_setters_stay_methods_and_kotlin_jvm_name_preserves_kotlin_name() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public class Bean {\n\
               public String getTitle() { return \"\"; }\n\
               public void setTitle(String t) {}\n\
           }"],
        "open class KBase {\n\
             @JvmName(\"renamedForJvm\")\n\
             open fun kotlinName(x: Int): String = \"\"\n\
         }\n\
         class SubBean : j.Bean(), KBase() {\n\
             val title: String = \"prop\"\n\
             override fun getTitle(): String = title\n\
             override fun setTitle(t: String) {}\n\
             override fun kotlinName(x: Int): String = \"sub\"\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "", "SubBean");

    let title_prop = declared_member(&table, "title");
    assert!(title_prop.property);
    assert!(
        overrides_for(&table, "title").overridden.is_empty(),
        "Kotlin val title must not override Java getTitle() method"
    );

    assert_eq!(overrides_for(&table, "getTitle").overridden.len(), 1);
    assert_eq!(overrides_for(&table, "setTitle").overridden.len(), 1);
    assert_eq!(overrides_for(&table, "kotlinName").overridden.len(), 1);
}

#[test]
fn raw_java_generic_supertype_leaves_type_arg_unknown_and_marks_override_uncertain() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public class RawBox<T> {\n\
               public void accept(T item) {}\n\
           }"],
        "class Sub : j.RawBox() {\n\
             fun accept(item: String) {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "", "Sub");

    let j_accept = table
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "accept")
        .expect("inherited RawBox.accept");
    assert!(
        j_accept.parameters[0].ty.is_none(),
        "raw Java supertype parameter referencing T must resolve to None"
    );

    let ov = overrides_for(&table, "accept");
    assert!(ov.overridden.is_empty());
    assert!(
        ov.uncertain,
        "comparing accept(String) against raw Java accept(<unknown>) must be uncertain"
    );
}

#[test]
fn java_integer_vs_kotlin_int_split_slots_by_erasure_while_java_int_merges() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JNums {\n\
               void boxed(Integer x);\n\
               void prim(int x);\n\
           }"],
        "interface KNums {\n\
             fun boxed(x: Int)\n\
             fun prim(x: Int)\n\
         }\n\
         class Combined : j.JNums, KNums",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "", "Combined");
    assert!(table.complete);

    let boxed_slots = slots_for(&table, "boxed");
    assert_eq!(
        boxed_slots.len(),
        2,
        "Java boxed(Integer) and Kotlin boxed(Int) have different JVM erasures and must occupy two slots: {boxed_slots:?}"
    );

    let prim_slots = slots_for(&table, "prim");
    assert_eq!(
        prim_slots.len(),
        1,
        "Java prim(int) and Kotlin prim(Int) share the JVM erasure `int` and must merge into one slot"
    );
    assert_eq!(prim_slots[0].members.len(), 2);
}

#[test]
fn java_vararg_integer_vs_primitive_int_respects_array_erasure() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JVarargs {\n\
               void boxed(Integer... xs);\n\
               void prim(int... xs);\n\
           }"],
        "class GoodSub : j.JVarargs {\n\
             override fun boxed(xs: Array<out Int>) {}\n\
             override fun prim(xs: IntArray) {}\n\
         }\n\
         class WrongSub : j.JVarargs {\n\
             fun boxed(xs: IntArray) {}\n\
             fun prim(xs: Array<out Int>) {}\n\
         }",
    );
    let db = db.db();

    let (_, _, good) = table_of(db, kt_file, "", "GoodSub");
    assert_eq!(
        overrides_for(&good, "boxed").overridden.len(),
        1,
        "Array<out Int> must override Java Integer..."
    );
    assert_eq!(
        overrides_for(&good, "prim").overridden.len(),
        1,
        "IntArray must override Java int..."
    );

    let (_, _, wrong) = table_of(db, kt_file, "", "WrongSub");
    assert!(
        overrides_for(&wrong, "boxed").overridden.is_empty(),
        "IntArray must NOT override Java Integer..."
    );
    assert!(
        overrides_for(&wrong, "prim").overridden.is_empty(),
        "Array<out Int> must NOT override Java int..."
    );
}

#[test]
fn mapped_java_collections_mark_inherited_members_mapped() {
    let mut db = TestDb::new();
    add_java_collection_stubs(&mut db);
    let (_, kt_file) = db.add_kotlin(
        "abstract class MyJavaList : java.util.List<String> {\n\
             override fun get(index: Int): String = \"\"\n\
             override fun size(): Int = 0\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "", "MyJavaList");

    let get_ov = overrides_for(&table, "get");
    assert_eq!(get_ov.overridden.len(), 1);
    let j_get = &table.inherited[get_ov.overridden[0]];
    assert!(j_get.is_java);
    assert!(j_get.in_interface);
    assert!(
        j_get.mapped,
        "java.util.List member must have mapped == true"
    );
    assert!(
        j_get
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinString))
    );

    let size_ov = overrides_for(&table, "size");
    assert_eq!(size_ov.overridden.len(), 1);
    assert!(table.inherited[size_ov.overridden[0]].mapped);
}

// ── Section 6: REGRESSION TEST 2 — Bytecode class files (`read.rs`) ──────────

#[test]
fn bytecode_superclass_and_interface_read_methods_generics_varargs_and_visibility() {
    let good_base = ClassFileBuilder::build(
        &ClassSpec::new("bc/GoodBase")
            .access(ACC_PUBLIC | ACC_SUPER | ACC_ABSTRACT)
            .methods(&[
                MethodSpec::new("<init>", "()V"),
                MethodSpec::new("compute", "(I)Ljava/lang/String;")
                    .access(ACC_PUBLIC | ACC_ABSTRACT),
                MethodSpec::new("sealedOp", "()V").access(ACC_PUBLIC | ACC_FINAL),
                MethodSpec::new("collect", "([Ljava/lang/String;)V")
                    .access(ACC_PUBLIC | ACC_VARARGS),
                MethodSpec::new("identity", "(Ljava/lang/Number;)Ljava/lang/Number;")
                    .sig("<T:Ljava/lang/Number;>(TT;)TT;"),
                MethodSpec::new("pkgHidden", "()V").access(0),
                MethodSpec::new("privHidden", "()V").access(ACC_PRIVATE),
                MethodSpec::new("staticHidden", "()V").access(ACC_PUBLIC | ACC_STATIC),
                MethodSpec::new("synthHidden", "()V").access(ACC_PUBLIC | ACC_SYNTHETIC),
                MethodSpec::new("bridgeHidden", "()V").access(ACC_PUBLIC | ACC_BRIDGE),
            ]),
    );

    let good_iface = ClassFileBuilder::build(
        &ClassSpec::new("bc/GoodIface")
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .methods(&[
                MethodSpec::new("ping", "(Z)I").access(ACC_PUBLIC | ACC_ABSTRACT),
                MethodSpec::new("defaulted", "()Ljava/lang/String;"),
            ]),
    );

    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[("bc/GoodBase", good_base), ("bc/GoodIface", good_iface)],
    );
    let (_, kt_file) = db.add_kotlin(
        "package consumer\n\
         class Sub : bc.GoodBase(), bc.GoodIface {\n\
             override fun compute(x: Int): String = \"\"\n\
             override fun collect(vararg items: String) {}\n\
             override fun <U : Number> identity(x: U): U = x\n\
             override fun ping(b: Boolean): Int = 1\n\
             fun pkgHidden() {}\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "consumer", "Sub");

    assert!(
        table.complete,
        "valid bytecode supertypes must produce complete table"
    );
    assert!(table.java_superclass);

    // Constructors, private, static, synthetic, and bridge methods are skipped.
    assert!(
        table.inherited.iter().all(|m| {
            !matches!(
                m.name.as_str(),
                "<init>" | "privHidden" | "staticHidden" | "synthHidden" | "bridgeHidden"
            )
        }),
        "non-overridable bytecode artifacts must be filtered out: {:?}",
        table
            .inherited
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>()
    );

    let compute_ov = overrides_for(&table, "compute");
    assert_eq!(compute_ov.overridden.len(), 1);
    let bc_compute = &table.inherited[compute_ov.overridden[0]];
    assert!(bc_compute.is_java && bc_compute.is_abstract && !bc_compute.is_final);
    assert!(
        bc_compute.parameters[0]
            .ty
            .is_some_and(|t| t.is_bare(db, WellKnownType::KotlinInt))
    );
    assert!(
        bc_compute
            .ty
            .is_some_and(|t| t.is_bare(db, WellKnownType::KotlinString))
    );

    let sealed_op = table
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "sealedOp")
        .expect("sealedOp");
    assert!(sealed_op.is_final && !sealed_op.is_abstract);

    let collect_ov = overrides_for(&table, "collect");
    assert_eq!(collect_ov.overridden.len(), 1);
    let bc_collect = &table.inherited[collect_ov.overridden[0]];
    assert_eq!(bc_collect.parameters.len(), 1);
    assert!(bc_collect.parameters[0].vararg);
    assert!(
        bc_collect.parameters[0]
            .ty
            .is_some_and(|t| t.is_bare(db, WellKnownType::KotlinString)),
        "bytecode vararg String[] must unwrap to element type String"
    );

    let id_ov = overrides_for(&table, "identity");
    assert!(!id_ov.uncertain);
    assert_eq!(
        id_ov.overridden.len(),
        1,
        "generic bytecode method <T: Number>(T) -> T must be overridden by <U: Number>(U) -> U"
    );

    let ping_ov = overrides_for(&table, "ping");
    assert_eq!(ping_ov.overridden.len(), 1);
    assert!(table.inherited[ping_ov.overridden[0]].in_interface);
    assert!(table.inherited[ping_ov.overridden[0]].is_abstract);

    let defaulted = table
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "defaulted")
        .expect("defaulted");
    assert!(defaulted.in_interface && !defaulted.is_abstract);

    // Package-private method in `bc` is inaccessible from `consumer`.
    let pkg_slot = single_slot(&table, "pkgHidden");
    assert!(table.inherited[pkg_slot.members[0]].inaccessible);
    assert!(!pkg_slot.declared);
    assert!(overrides_for(&table, "pkgHidden").overridden.is_empty());
}

#[test]
fn bytecode_unparseable_method_descriptor_marks_table_incomplete_without_synthesizing_unit_method()
{
    let bad_base = ClassFileBuilder::build(
        &ClassSpec::new("bc/BadDescBase")
            .access(ACC_PUBLIC | ACC_SUPER | ACC_ABSTRACT)
            .methods(&[
                MethodSpec::new("<init>", "()V"),
                MethodSpec::new("broken", "(INVALID").access(ACC_PUBLIC | ACC_ABSTRACT),
            ]),
    );

    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    install_bytecode(&mut db, &[("bc/BadDescBase", bad_base)]);
    let (_, kt_file) = db.add_kotlin(
        "package consumer\n\
         class Sub : bc.BadDescBase() {\n\
             fun own() {}\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "consumer", "Sub");

    assert!(
        !table.complete,
        "bytecode class file with an unparseable method descriptor must mark table.complete == false"
    );
    assert!(
        table.inherited.iter().all(|m| m.name.as_str() != "broken"),
        "unparseable bytecode method must not synthesize a bogus 0-arg Unit method"
    );
}

#[test]
fn bytecode_unreadable_class_files_and_undecodable_kotlin_metadata_mark_table_incomplete() {
    // 1. Pre-Java-8 (version 51) interface declaring a non-abstract default method.
    let old_iface = ClassFileBuilder::build(
        &ClassSpec::new("bc/OldDefaultIface")
            .major(51)
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .methods(&[MethodSpec::new("badDefault", "()V")]),
    );

    // 2. Class with an invalid ConstantValue attribute on an Object field.
    let bad_const = build_bad_const_value_class();

    // 3. Class carrying an undecodable @kotlin.Metadata annotation.
    let bad_meta = ClassFileBuilder::build(
        &ClassSpec::new("bc/BadMetaBase")
            .methods(&[MethodSpec::new("hello", "()V")])
            .anns(&[AnnSpec::vis_values(
                "Lkotlin/Metadata;",
                &[
                    ("k", AnnValue::Int(1)),
                    ("mv", AnnValue::IntArray(&[2, 0, 0])),
                    ("d1", AnnValue::StrArray(&["INVALID_METADATA_PAYLOAD"])),
                    ("d2", AnnValue::StrArray(&[""])),
                ],
            )]),
    );

    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[
            ("bc/OldDefaultIface", old_iface),
            ("bc/BadConstBase", bad_const),
            ("bc/BadMetaBase", bad_meta),
        ],
    );
    let (_, kt_file) = db.add_kotlin(
        "package consumer\n\
         class SubOld : bc.OldDefaultIface\n\
         class SubBadConst : bc.BadConstBase()\n\
         class SubBadMeta : bc.BadMetaBase()",
    );
    db.seal_workspace();
    let db = db.db();

    let (_, _, sub_old) = table_of(db, kt_file, "consumer", "SubOld");
    assert!(
        !sub_old.complete,
        "rejected version-51 interface with default method must mark table.complete == false"
    );

    let (_, _, sub_const) = table_of(db, kt_file, "consumer", "SubBadConst");
    assert!(
        !sub_const.complete,
        "rejected class with invalid ConstantValue must mark table.complete == false"
    );

    let (_, _, sub_meta) = table_of(db, kt_file, "consumer", "SubBadMeta");
    assert!(
        !sub_meta.complete,
        "class with undecodable @kotlin.Metadata must mark table.complete == false"
    );
}

#[test]
fn bytecode_annotation_supertype_and_generic_class_signature_read_cleanly() {
    let bc_ann = ClassFileBuilder::build(
        &ClassSpec::new("bc/BcAnn")
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT | ACC_ANNOTATION)
            .interfaces(&["java/lang/annotation/Annotation"])
            .methods(&[
                MethodSpec::new("value", "()Ljava/lang/String;").access(ACC_PUBLIC | ACC_ABSTRACT)
            ]),
    );

    let bc_box = ClassFileBuilder::build(
        &ClassSpec::new("bc/BcBox")
            .access(ACC_PUBLIC | ACC_SUPER | ACC_ABSTRACT)
            .sig("<E:Ljava/lang/Object;>Ljava/lang/Object;")
            .methods(&[
                MethodSpec::new("<init>", "()V"),
                MethodSpec::new("put", "(Ljava/lang/Object;)V")
                    .access(ACC_PUBLIC | ACC_ABSTRACT)
                    .sig("(TE;)V"),
                // Malformed generic Signature attribute falls back to the valid descriptor `()V`.
                MethodSpec::new("fallbackSig", "()V").sig("<BROKEN::"),
            ]),
    );

    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    db.add_java("package java.lang.annotation; public interface Annotation {}");
    install_bytecode(&mut db, &[("bc/BcAnn", bc_ann), ("bc/BcBox", bc_box)]);
    let (_, kt_file) = db.add_kotlin(
        "package consumer\n\
         class AnnImpl : bc.BcAnn\n\
         class StrBox : bc.BcBox<String>() {\n\
             override fun put(item: String) {}\n\
             override fun fallbackSig() {}\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();

    let (_, _, ann_table) = table_of(db, kt_file, "consumer", "AnnImpl");
    assert!(ann_table.complete);
    let value_member = ann_table
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "value")
        .expect("BcAnn.value");
    assert!(!value_member.is_abstract && value_member.is_final);

    let (_, _, box_table) = table_of(db, kt_file, "consumer", "StrBox");
    assert!(box_table.complete);
    assert_eq!(overrides_for(&box_table, "put").overridden.len(), 1);
    assert_eq!(overrides_for(&box_table, "fallbackSig").overridden.len(), 1);
}
