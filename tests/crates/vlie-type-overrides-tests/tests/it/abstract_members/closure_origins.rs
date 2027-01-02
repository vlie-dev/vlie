// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inherited method closures for local, anonymous, wrong-clause, and bytecode types.

use super::*;

#[test]
fn closure_for_local_and_anonymous_classes_tracks_enclosing_package_and_kinds() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    db.add_java(
        "package p1;\n\
         public class A {\n\
             void pkgA() {}\n\
             protected void protA() {}\n\
         }\n",
    );
    db.add_java(
        "package p2;\n\
         public class B extends p1.A {}\n",
    );
    let (sf_p1, file_p1) = db.add_java(
        "package p1;\n\
         public class Host {\n\
             void host() {\n\
                 class LocalDirect extends A {\n\
                     void localOwn() {}\n\
                 }\n\
                 class LocalAcrossForeign extends p2.B {}\n\
                 interface LocalIface { void m(); }\n\
                 record LocalRec(int v) {}\n\
                 Object a1 = new A() {\n\
                     void anonOwn() {}\n\
                 };\n\
                 Object a2 = new p2.B() {};\n\
             }\n\
         }\n",
    );
    let (sf_default, file_default) = db.add_java(
        "class DefaultBase { void defaultPkgMethod() {} }\n\
         class DefaultHost {\n\
             void host() {\n\
                 class DefaultLocal extends DefaultBase {}\n\
             }\n\
         }\n",
    );
    db.add_kotlin("package kotlin\nopen class Any\n");
    let (sf_kt, file_kt) = db.add_kotlin(
        "interface KtBase { fun ping() }\n\
         class KtHost {\n\
             fun host() {\n\
                 val x = object : KtBase {\n\
                     override fun ping() {}\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();

    let view_p1 = ClassViewKey::of_file(db, file_p1);
    let a = resolve_type(db, view_p1, "p1", "A");

    let local_direct = find_local_class(db, sf_p1, "LocalDirect");
    let local_direct_cl = inherited_method_closure(db, view_p1, local_direct);
    assert!(local_direct_cl.complete);
    assert!(!local_direct_cl.is_interface(local_direct));
    assert!(closure_method(&local_direct_cl, a, "pkgA").is_some());
    assert!(closure_method(&local_direct_cl, local_direct, "localOwn").is_some());

    let local_foreign = find_local_class(db, sf_p1, "LocalAcrossForeign");
    let local_foreign_cl = inherited_method_closure(db, view_p1, local_foreign);
    assert!(local_foreign_cl.complete);
    assert!(
        closure_method(&local_foreign_cl, a, "pkgA").is_some(),
        "local class in p1 extending p2.B inherits p1.A.pkgA within p1 (matching javac)",
    );
    assert!(closure_method(&local_foreign_cl, a, "protA").is_some());

    let local_iface = find_local_class(db, sf_p1, "LocalIface");
    let local_iface_cl = inherited_method_closure(db, view_p1, local_iface);
    assert!(local_iface_cl.complete);
    assert!(local_iface_cl.is_interface(local_iface));
    assert!(closure_method(&local_iface_cl, local_iface, "m").is_some_and(|m| m.is_abstract));

    let local_rec = find_local_class(db, sf_p1, "LocalRec");
    let local_rec_cl = inherited_method_closure(db, view_p1, local_rec);
    assert!(local_rec_cl.complete);
    assert!(!local_rec_cl.is_interface(local_rec));
    assert!(closure_method(&local_rec_cl, local_rec, "v").is_some());

    let anons = find_anonymous_classes(db, sf_p1);
    assert_eq!(anons.len(), 2);
    let anon_direct_cl = inherited_method_closure(db, view_p1, anons[0]);
    assert!(anon_direct_cl.complete);
    assert!(!anon_direct_cl.is_interface(anons[0]));
    assert!(closure_method(&anon_direct_cl, a, "pkgA").is_some());
    assert!(closure_method(&anon_direct_cl, anons[0], "anonOwn").is_some());

    let anon_foreign_cl = inherited_method_closure(db, view_p1, anons[1]);
    assert!(anon_foreign_cl.complete);
    assert!(
        closure_method(&anon_foreign_cl, a, "pkgA").is_some(),
        "anonymous class in p1 extending p2.B inherits p1.A.pkgA within p1 (matching javac)",
    );
    assert!(closure_method(&anon_foreign_cl, a, "protA").is_some());

    // Unnamed (default) package local class inherits default-package superclass method.
    let view_def = ClassViewKey::of_file(db, file_default);
    let def_base = resolve_type(db, view_def, "", "DefaultBase");
    let def_local = find_local_class(db, sf_default, "DefaultLocal");
    let def_local_cl = inherited_method_closure(db, view_def, def_local);
    assert!(def_local_cl.complete);
    assert!(closure_method(&def_local_cl, def_base, "defaultPkgMethod").is_some());

    // Kotlin anonymous object literal closure.
    let view_kt = ClassViewKey::of_file(db, file_kt);
    let kt_base = resolve_type(db, view_kt, "", "KtBase");
    let kt_anons = find_anonymous_classes(db, sf_kt);
    assert_eq!(kt_anons.len(), 1);
    let kt_anon_cl = inherited_method_closure(db, view_kt, kt_anons[0]);
    assert!(kt_anon_cl.complete);
    assert!(kt_anon_cl.order.contains(&kt_base));
    assert!(closure_method(&kt_anon_cl, kt_anons[0], "ping").is_some());
}

#[test]
fn closure_drops_java_wrong_clause_supertypes_but_preserves_kotlin_supertypes() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, java_file) = db.add_java(
        "package clauses;\n\
         public interface SomeIface { void fromIface(); }\n\
         public class SomeClass { public void fromClass() {} }\n\
         public class BadExtends extends SomeIface {}\n\
         public class BadImplements implements SomeClass {}\n",
    );
    db.add_kotlin("package kotlin\nopen class Any\n");
    let (_, kt_file) = db.add_kotlin(
        "package clauses\n\
         open class KtClass { open fun fromKtClass() {} }\n\
         interface KtIface { fun fromKtIface() }\n\
         class KtNormal : KtClass(), KtIface { override fun fromKtIface() {} }\n\
         class KtReversed : KtIface, KtClass() { override fun fromKtIface() {} }\n",
    );
    db.seal_workspace();
    let db = db.db();

    let java_view = ClassViewKey::of_file(db, java_file);
    let some_iface = resolve_type(db, java_view, "clauses", "SomeIface");
    let some_class = resolve_type(db, java_view, "clauses", "SomeClass");
    let bad_extends = resolve_type(db, java_view, "clauses", "BadExtends");
    let bad_implements = resolve_type(db, java_view, "clauses", "BadImplements");

    let bad_ext_cl = inherited_method_closure(db, java_view, bad_extends);
    assert!(bad_ext_cl.complete);
    assert!(
        !bad_ext_cl.order.contains(&some_iface),
        "Java class extending an interface must drop that interface from its closure",
    );
    assert!(closure_method(&bad_ext_cl, some_iface, "fromIface").is_none());

    let bad_imp_cl = inherited_method_closure(db, java_view, bad_implements);
    assert!(bad_imp_cl.complete);
    assert!(
        !bad_imp_cl.order.contains(&some_class),
        "Java class implementing a class must drop that class from its closure",
    );
    assert!(closure_method(&bad_imp_cl, some_class, "fromClass").is_none());

    // Kotlin writes superclass and interfaces in one list in any order.
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let kt_class = resolve_type(db, kt_view, "clauses", "KtClass");
    let kt_iface = resolve_type(db, kt_view, "clauses", "KtIface");
    let kt_normal = resolve_type(db, kt_view, "clauses", "KtNormal");
    let kt_reversed = resolve_type(db, kt_view, "clauses", "KtReversed");

    for sub in [kt_normal, kt_reversed] {
        let cl = inherited_method_closure(db, kt_view, sub);
        assert!(cl.complete);
        assert!(cl.order.contains(&kt_class));
        assert!(cl.order.contains(&kt_iface));
        assert!(closure_method(&cl, kt_class, "fromKtClass").is_some());
        assert!(closure_method(&cl, kt_iface, "fromKtIface").is_some());
    }
}

#[test]
fn closure_reads_bytecode_superclasses_interfaces_and_package_private_chains() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[
            ClassSpec::new("bin/BinIface")
                .major(65)
                .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
                .methods(&[
                    MethodSpec::new("work", "()V").access(ACC_PUBLIC | ACC_ABSTRACT),
                    MethodSpec::new("defMethod", "()V").access(ACC_PUBLIC),
                    MethodSpec::new("ifaceStat", "()V").access(ACC_PUBLIC | ACC_STATIC),
                    MethodSpec::new("ifacePriv", "()V").access(ACC_PRIVATE),
                ]),
            ClassSpec::new("bin/BinBase")
                .major(65)
                .access(ACC_PUBLIC | ACC_SUPER | ACC_ABSTRACT)
                .methods(&[
                    MethodSpec::new("run", "(Ljava/lang/String;)V")
                        .access(ACC_PUBLIC | ACC_ABSTRACT),
                    MethodSpec::new("helper", "(I)V").access(ACC_PROTECTED),
                    MethodSpec::new("secret", "()V").access(ACC_PRIVATE),
                    MethodSpec::new("util", "()V").access(ACC_PUBLIC | ACC_STATIC),
                    MethodSpec::new("log", "([Ljava/lang/String;)V")
                        .access(ACC_PUBLIC | ACC_VARARGS),
                    MethodSpec::new("id", "(Ljava/lang/Object;)Ljava/lang/Object;")
                        .sig("<T:Ljava/lang/Object;>(TT;)TT;"),
                ]),
            ClassSpec::new("bin/BinConcrete")
                .major(65)
                .super_class("bin/BinBase")
                .interfaces(&["bin/BinIface"])
                .methods(&[
                    MethodSpec::new("run", "(Ljava/lang/String;)V"),
                    MethodSpec::new("work", "()V"),
                ]),
            ClassSpec::new("bp1/BinA")
                .major(65)
                .methods(&[MethodSpec::new("binPkg", "()V").access(0)]),
            ClassSpec::new("bp2/BinB").major(65).super_class("bp1/BinA"),
        ],
    );
    let (_, src_file) = db.add_java(
        "package bp1;\n\
         public class SrcOverBin extends bin.BinBase implements bin.BinIface {\n\
             public void run(String s) {}\n\
             public void work() {}\n\
         }\n\
         public class SrcDirectBinA extends BinA {}\n\
         public class SrcBrokenBinA extends bp2.BinB {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, src_file);

    let bin_iface = resolve_type(db, view, "bin", "BinIface");
    let bin_base = resolve_type(db, view, "bin", "BinBase");
    let bin_concrete = resolve_type(db, view, "bin", "BinConcrete");
    let bin_a = resolve_type(db, view, "bp1", "BinA");
    let src_over_bin = resolve_type(db, view, "bp1", "SrcOverBin");
    let src_direct = resolve_type(db, view, "bp1", "SrcDirectBinA");
    let src_broken = resolve_type(db, view, "bp1", "SrcBrokenBinA");

    let concrete_cl = inherited_method_closure(db, view, bin_concrete);
    assert!(concrete_cl.complete);
    assert!(concrete_cl.is_interface(bin_iface));
    assert!(!concrete_cl.is_interface(bin_base));
    assert!(!concrete_cl.is_interface(bin_concrete));

    assert!(closure_method(&concrete_cl, bin_base, "run").is_some_and(|m| m.is_abstract));
    assert!(
        closure_method(&concrete_cl, bin_base, "helper")
            .is_some_and(|m| m.visibility == Visibility::Protected && !m.is_abstract)
    );
    assert!(closure_method(&concrete_cl, bin_base, "secret").is_none());
    assert!(closure_method(&concrete_cl, bin_base, "util").is_some_and(|m| m.is_static));
    assert!(closure_method(&concrete_cl, bin_base, "log").is_some_and(|m| m.varargs));
    assert!(closure_method(&concrete_cl, bin_base, "id").is_some_and(|m| m.is_generic));

    assert!(closure_method(&concrete_cl, bin_iface, "work").is_some_and(|m| m.is_abstract));
    assert!(closure_method(&concrete_cl, bin_iface, "defMethod").is_some_and(|m| !m.is_abstract));
    assert!(closure_method(&concrete_cl, bin_iface, "ifaceStat").is_none());
    assert!(closure_method(&concrete_cl, bin_iface, "ifacePriv").is_none());

    // Source class extending bytecode abstract class and implementing bytecode interface.
    let src_cl = inherited_method_closure(db, view, src_over_bin);
    assert!(src_cl.complete);
    assert!(src_cl.order.contains(&bin_base));
    assert!(src_cl.order.contains(&bin_iface));
    assert!(closure_method(&src_cl, bin_base, "helper").is_some());
    assert!(closure_method(&src_cl, bin_iface, "defMethod").is_some());

    // Package-private inheritance through bytecode supertypes respects JLS 8.4.8.
    let direct_cl = inherited_method_closure(db, view, src_direct);
    assert!(direct_cl.complete);
    assert!(closure_method(&direct_cl, bin_a, "binPkg").is_some());

    let broken_cl = inherited_method_closure(db, view, src_broken);
    assert!(broken_cl.complete);
    assert!(
        closure_method(&broken_cl, bin_a, "binPkg").is_some(),
        "bp1.SrcBrokenBinA inherits package-private bp1.BinA.binPkg across bp2.BinB (matching javac)",
    );
}

#[test]
fn closure_handles_annotations_enums_records_and_memo_capacity_updates() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package kinds;\n\
         public @interface Marker {\n\
             String value();\n\
         }\n\
         public enum Color { RED; }\n\
         public record Point(int x) {}\n",
    );
    db.seal_workspace();

    // Exercise every `MemoBudget` variant on `hierarchy::set_memo_capacity`.
    hierarchy::set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    hierarchy::set_memo_capacity(
        db.db_mut(),
        MemoBudget::Pool {
            threads: 4,
            scale: 1,
        },
    );
    hierarchy::set_memo_capacity(
        db.db_mut(),
        MemoBudget::Pool {
            threads: 8,
            scale: 2,
        },
    );
    hierarchy::set_memo_capacity(
        db.db_mut(),
        MemoBudget::Restore {
            threads: 4,
            scale: 1,
        },
    );

    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let marker = resolve_type(db, view, "kinds", "Marker");
    let color = resolve_type(db, view, "kinds", "Color");
    let point = resolve_type(db, view, "kinds", "Point");

    let marker_cl = inherited_method_closure(db, view, marker);
    assert!(marker_cl.complete);
    assert!(marker_cl.is_interface(marker));
    let val = closure_method(&marker_cl, marker, "value").expect("Marker.value");
    assert!(val.is_abstract);
    assert_eq!(val.visibility, Visibility::Public);

    let color_cl = inherited_method_closure(db, view, color);
    assert!(color_cl.complete);
    assert!(!color_cl.is_interface(color));

    let point_cl = inherited_method_closure(db, view, point);
    assert!(point_cl.complete);
    assert!(!point_cl.is_interface(point));
    let accessor = closure_method(&point_cl, point, "x").expect("Point.x");
    assert!(!accessor.is_abstract);
    assert_eq!(accessor.visibility, Visibility::Public);
}
