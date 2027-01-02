// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extended `first_unimplemented_abstract` and `enum_marked_abstract` tests.

use super::*;

#[test]
fn first_unimplemented_abstract_package_private_abstract_across_packages() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    db.add_java(
        "package p1;\n\
         public abstract class Base {\n\
             abstract void pkgAbstract();\n\
         }\n",
    );
    let (_, p2_file) = db.add_java(
        "package p2;\n\
         public class ForeignConcrete extends p1.Base {}\n\
         public abstract class ForeignAbstract extends p1.Base {}\n",
    );
    let (_, p1_file) = db.add_java(
        "package p1;\n\
         public class SamePkgMissing extends Base {}\n\
         public class SamePkgImpl extends Base {\n\
             void pkgAbstract() {}\n\
         }\n\
         public class BackThroughForeignAbs extends p2.ForeignAbstract {}\n",
    );
    db.seal_workspace();
    let db = db.db();

    let view_p1 = ClassViewKey::of_file(db, p1_file);
    let view_p2 = ClassViewKey::of_file(db, p2_file);
    let base = resolve_type(db, view_p1, "p1", "Base");
    let same_missing = resolve_type(db, view_p1, "p1", "SamePkgMissing");
    let same_impl = resolve_type(db, view_p1, "p1", "SamePkgImpl");
    let back_through_foreign = resolve_type(db, view_p1, "p1", "BackThroughForeignAbs");
    let foreign_concrete = resolve_type(db, view_p2, "p2", "ForeignConcrete");

    assert_eq!(
        first_unimplemented_abstract(db, p1_file, same_missing),
        Some(UnimplementedAbstract {
            owner: base,
            name: Name::new("pkgAbstract"),
        }),
    );
    assert_eq!(first_unimplemented_abstract(db, p1_file, same_impl), None);
    assert_eq!(
        first_unimplemented_abstract(db, p2_file, foreign_concrete),
        None,
        "package-private abstract method is not inherited in another package",
    );
    assert_eq!(
        first_unimplemented_abstract(db, p1_file, back_through_foreign),
        Some(UnimplementedAbstract {
            owner: base,
            name: Name::new("pkgAbstract"),
        }),
        "same-package subclass inherits package-private abstract method across foreign-package superclass (matching javac)",
    );
}

#[test]
fn first_unimplemented_abstract_for_local_and_anonymous_classes() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (sf, file) = db.add_java(
        "package bodycls;\n\
         public interface Action { void run(); }\n\
         public abstract class Abs { abstract void work(); }\n\
         public class Host {\n\
             void host() {\n\
                 class LocalMissing implements Action {}\n\
                 class LocalDone implements Action {\n\
                     public void run() {}\n\
                 }\n\
                 Action a1 = new Action() {};\n\
                 Action a2 = new Action() {\n\
                     public void run() {}\n\
                 };\n\
                 Abs a3 = new Abs() {};\n\
                 Abs a4 = new Abs() {\n\
                     void work() {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let action = resolve_type(db, view, "bodycls", "Action");
    let abs = resolve_type(db, view, "bodycls", "Abs");
    let local_missing = find_local_class(db, sf, "LocalMissing");
    let local_done = find_local_class(db, sf, "LocalDone");
    let anons = find_anonymous_classes(db, sf);
    assert_eq!(anons.len(), 4);

    assert_eq!(
        first_unimplemented_abstract(db, file, local_missing),
        Some(UnimplementedAbstract {
            owner: action,
            name: Name::new("run"),
        }),
    );
    assert_eq!(first_unimplemented_abstract(db, file, local_done), None);
    assert_eq!(
        first_unimplemented_abstract(db, file, anons[0]),
        Some(UnimplementedAbstract {
            owner: action,
            name: Name::new("run"),
        }),
    );
    assert_eq!(first_unimplemented_abstract(db, file, anons[1]), None);
    assert_eq!(
        first_unimplemented_abstract(db, file, anons[2]),
        Some(UnimplementedAbstract {
            owner: abs,
            name: Name::new("work"),
        }),
    );
    assert_eq!(first_unimplemented_abstract(db, file, anons[3]), None);
}

#[test]
fn first_unimplemented_abstract_generic_substitution_raw_subclasses_and_sibling_overloads() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package gensub;\n\
         import java.util.List;\n\
         public interface Sink<T> {\n\
             void accept(T value);\n\
         }\n\
         public class StrSink implements Sink<String> {\n\
             public void accept(String value) {}\n\
         }\n\
         public class WrongSink implements Sink<String> {\n\
             public void accept(Integer value) {}\n\
         }\n\
         public abstract class MyEnum<E extends MyEnum<E>> implements Comparable<E> {\n\
             public int compareTo(E other) { return 0; }\n\
         }\n\
         public class RawMyEnum extends MyEnum {}\n\
         public abstract class SiblingBox<T> {\n\
             public abstract void put(T item);\n\
             public void put(String item) {}\n\
         }\n\
         public class SiblingStr extends SiblingBox<String> {}\n\
         public class SiblingInt extends SiblingBox<Integer> {}\n\
         public abstract class SiblingGenericMethod<T> {\n\
             public abstract void handle(T item);\n\
             public <U> void handle(String item) {}\n\
         }\n\
         public class SiblingGenericMethodStr extends SiblingGenericMethod<String> {}\n\
         public abstract class SiblingList<T> {\n\
             public abstract void take(List<T> items);\n\
             public void take(List<Integer> items) {}\n\
         }\n\
         public class SiblingListStr extends SiblingList<String> {}\n\
         public abstract class SiblingRawList<T> {\n\
             public abstract void take(List<T> items);\n\
             public void take(List items) {}\n\
         }\n\
         public class SiblingRawListStr extends SiblingRawList<String> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let sink = resolve_type(db, view, "gensub", "Sink");
    let sib_box = resolve_type(db, view, "gensub", "SiblingBox");
    let sib_gen = resolve_type(db, view, "gensub", "SiblingGenericMethod");
    let sib_list = resolve_type(db, view, "gensub", "SiblingList");

    assert_eq!(
        first_unimplemented_abstract(db, file, resolve_type(db, view, "gensub", "StrSink")),
        None,
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, resolve_type(db, view, "gensub", "WrongSink")),
        Some(UnimplementedAbstract {
            owner: sink,
            name: Name::new("accept"),
        }),
    );
    // Raw subclass of `MyEnum` still inherits `compareTo` as implementing `Comparable.compareTo`.
    assert_eq!(
        first_unimplemented_abstract(db, file, resolve_type(db, view, "gensub", "RawMyEnum")),
        None,
    );
    // Concrete sibling overload implements abstract overload when type arguments match.
    assert_eq!(
        first_unimplemented_abstract(db, file, resolve_type(db, view, "gensub", "SiblingStr")),
        None,
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, resolve_type(db, view, "gensub", "SiblingInt")),
        Some(UnimplementedAbstract {
            owner: sib_box,
            name: Name::new("put"),
        }),
    );
    // A generic concrete sibling `<U> void handle(String)` is not a subsignature of
    // non-generic `void handle(String)` (JLS 8.4.2).
    assert_eq!(
        first_unimplemented_abstract(
            db,
            file,
            resolve_type(db, view, "gensub", "SiblingGenericMethodStr"),
        ),
        Some(UnimplementedAbstract {
            owner: sib_gen,
            name: Name::new("handle"),
        }),
    );
    // Equal erasure `List` alone does not make `take(List<Integer>)` a subsignature of
    // `take(List<String>)`, whereas raw `take(List)` IS a subsignature of `take(List<String>)`.
    assert_eq!(
        first_unimplemented_abstract(db, file, resolve_type(db, view, "gensub", "SiblingListStr"),),
        Some(UnimplementedAbstract {
            owner: sib_list,
            name: Name::new("take"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(
            db,
            file,
            resolve_type(db, view, "gensub", "SiblingRawListStr"),
        ),
        None,
    );
}

#[test]
fn first_unimplemented_abstract_kotlin_delegation_and_bytecode_supertypes() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[ClassSpec::new("binabs/BinAbs")
            .major(65)
            .access(ACC_PUBLIC | ACC_SUPER | ACC_ABSTRACT)
            .methods(&[MethodSpec::new("compute", "(Ljava/lang/String;)I")
                .access(ACC_PUBLIC | ACC_ABSTRACT)])],
    );
    let (_, java_file) = db.add_java(
        "package usebin;\n\
         public class MissingBin extends binabs.BinAbs {}\n\
         public class ImplBin extends binabs.BinAbs {\n\
             public int compute(String s) { return 1; }\n\
         }\n",
    );
    db.add_kotlin("package kotlin\nopen class Any\n");
    let (_, kt_file) = db.add_kotlin(
        "package ktdeleg\n\
         interface A { fun a() }\n\
         interface B : A { fun b() }\n\
         interface C { fun c() }\n\
         class DelegateAll(b: B) : B by b\n\
         class DelegatePartial(a: A) : A by a, C\n",
    );
    db.seal_workspace();
    let db = db.db();

    let java_view = ClassViewKey::of_file(db, java_file);
    let bin_abs = resolve_type(db, java_view, "binabs", "BinAbs");
    assert_eq!(
        first_unimplemented_abstract(
            db,
            java_file,
            resolve_type(db, java_view, "usebin", "MissingBin"),
        ),
        Some(UnimplementedAbstract {
            owner: bin_abs,
            name: Name::new("compute"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(
            db,
            java_file,
            resolve_type(db, java_view, "usebin", "ImplBin"),
        ),
        None,
    );

    let kt_view = ClassViewKey::of_file(db, kt_file);
    let c_iface = resolve_type(db, kt_view, "ktdeleg", "C");
    assert_eq!(
        first_unimplemented_abstract(
            db,
            kt_file,
            resolve_type(db, kt_view, "ktdeleg", "DelegateAll"),
        ),
        None,
    );
    assert_eq!(
        first_unimplemented_abstract(
            db,
            kt_file,
            resolve_type(db, kt_view, "ktdeleg", "DelegatePartial"),
        ),
        Some(UnimplementedAbstract {
            owner: c_iface,
            name: Name::new("c"),
        }),
    );
}

// ===========================================================================
// 3. enum_marked_abstract
// ===========================================================================

#[test]
fn enum_marked_abstract_covers_constant_bodies_plain_enums_and_non_enums() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[ClassSpec::new("enumbin/BinCls")
            .major(65)
            .access(ACC_PUBLIC | ACC_SUPER | ACC_ABSTRACT)
            .methods(&[MethodSpec::new("m", "()V").access(ACC_PUBLIC | ACC_ABSTRACT)])],
    );
    let (sf, file) = db.add_java(
        "package enumabs;\n\
         public interface Job { void run(); }\n\
         public enum BodyWithOwnAbstract {\n\
             A { void step() {} };\n\
             abstract void step();\n\
         }\n\
         public enum BodyWithIfaceAbstract implements Job {\n\
             A { public void run() {} };\n\
         }\n\
         public enum MixedConstantsWithBody implements Job {\n\
             PLAIN,\n\
             CUSTOM { public void run() {} };\n\
         }\n\
         public enum BodyWithImplementedAbstract implements Job {\n\
             A {};\n\
             public void run() {}\n\
         }\n\
         public enum BodyWithNoAbstracts {\n\
             A { void extra() {} };\n\
         }\n\
         public enum PlainWithOwnAbstract {\n\
             A;\n\
             abstract void step();\n\
         }\n\
         public enum PlainWithIfaceAbstract implements Job {\n\
             A;\n\
         }\n\
         public enum PlainEmpty {\n\
             A;\n\
         }\n\
         public enum BodyWithUnresolvedIface implements MissingJob {\n\
             A { public void run() {} };\n\
         }\n\
         public class ConcreteMissing implements Job {}\n\
         public abstract class AbstractClass { abstract void step(); }\n\
         public interface PlainIface { void step(); }\n\
         public record PlainRecord(int x) implements Job {}\n\
         public class Outer {\n\
             public enum NestedBodyAbstract {\n\
                 X { void go() {} };\n\
                 abstract void go();\n\
             }\n\
             void host() {\n\
                 class LocalClass implements Job {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    // Enums with a constant body and an unimplemented abstract method -> true.
    assert!(enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "BodyWithOwnAbstract"),
    ));
    assert!(enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "BodyWithIfaceAbstract"),
    ));
    assert!(enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "MixedConstantsWithBody"),
    ));
    let outer = resolve_type(db, view, "enumabs", "Outer");
    let nested_enum = nested_type(db, view, outer, "NestedBodyAbstract");
    assert!(enum_marked_abstract(db, file, nested_enum));

    // Enums with a constant body but no unimplemented abstract -> false.
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "BodyWithImplementedAbstract"),
    ));
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "BodyWithNoAbstracts"),
    ));

    // Plain enums without any constant body -> false, even with unimplemented abstracts.
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "PlainWithOwnAbstract"),
    ));
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "PlainWithIfaceAbstract"),
    ));
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "PlainEmpty"),
    ));

    // Enum with unresolved superinterface -> incomplete closure -> false.
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "BodyWithUnresolvedIface"),
    ));

    // Non-enum declarations -> false.
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "ConcreteMissing"),
    ));
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "AbstractClass"),
    ));
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "PlainIface"),
    ));
    assert!(!enum_marked_abstract(
        db,
        file,
        resolve_type(db, view, "enumabs", "PlainRecord"),
    ));
    let local_cls = find_local_class(db, sf, "LocalClass");
    assert!(!enum_marked_abstract(db, file, local_cls));
    let bin_cls = resolve_type(db, view, "enumbin", "BinCls");
    assert!(!enum_marked_abstract(db, file, bin_cls));
}
