// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core `first_unimplemented_abstract` invariants.

use super::*;

// ===========================================================================
// 2. first_unimplemented_abstract & UnimplementedAbstract
// ===========================================================================

#[test]
fn first_unimplemented_abstract_returns_none_when_complete_or_unresolved() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package implok;\n\
         public interface I1 { void a(); }\n\
         public interface I2 { void b(String s); }\n\
         public abstract class Base { public abstract int c(); }\n\
         public class Plain { void m() {} }\n\
         public class Complete extends Base implements I1, I2 {\n\
             public void a() {}\n\
             public void b(String s) {}\n\
             public int c() { return 0; }\n\
         }\n\
         public class Incomplete extends MissingSuper implements I1 {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let plain = resolve_type(db, view, "implok", "Plain");
    let complete = resolve_type(db, view, "implok", "Complete");
    let incomplete = resolve_type(db, view, "implok", "Incomplete");

    assert_eq!(first_unimplemented_abstract(db, file, plain), None);
    assert_eq!(first_unimplemented_abstract(db, file, complete), None);
    assert_eq!(
        first_unimplemented_abstract(db, file, incomplete),
        None,
        "unresolved supertype makes answer unknown and must return None",
    );
}

#[test]
fn first_unimplemented_abstract_follows_javac_search_and_reverse_declaration_order() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package order;\n\
         public interface I1 {\n\
             void i1First();\n\
             void i1Second();\n\
         }\n\
         public interface I2 {\n\
             void i2Only();\n\
         }\n\
         public abstract class Base {\n\
             public abstract void baseFirst();\n\
             public abstract void baseSecond();\n\
         }\n\
         public class OwnAbstract extends Base implements I1, I2 {\n\
             abstract void ownFirst();\n\
             abstract void ownSecond();\n\
         }\n\
         public class MissingBase extends Base implements I1, I2 {}\n\
         public class MissingBaseFirst extends Base implements I1, I2 {\n\
             public void baseSecond() {}\n\
         }\n\
         public class MissingI1Second extends Base implements I1, I2 {\n\
             public void baseFirst() {}\n\
             public void baseSecond() {}\n\
         }\n\
         public class MissingI1First extends Base implements I1, I2 {\n\
             public void baseFirst() {}\n\
             public void baseSecond() {}\n\
             public void i1Second() {}\n\
         }\n\
         public class MissingI2 extends Base implements I1, I2 {\n\
             public void baseFirst() {}\n\
             public void baseSecond() {}\n\
             public void i1First() {}\n\
             public void i1Second() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let i1 = resolve_type(db, view, "order", "I1");
    let i2 = resolve_type(db, view, "order", "I2");
    let base = resolve_type(db, view, "order", "Base");
    let own_abs = resolve_type(db, view, "order", "OwnAbstract");
    let missing_base = resolve_type(db, view, "order", "MissingBase");
    let missing_base_first = resolve_type(db, view, "order", "MissingBaseFirst");
    let missing_i1_second = resolve_type(db, view, "order", "MissingI1Second");
    let missing_i1_first = resolve_type(db, view, "order", "MissingI1First");
    let missing_i2 = resolve_type(db, view, "order", "MissingI2");

    assert_eq!(
        first_unimplemented_abstract(db, file, own_abs),
        Some(UnimplementedAbstract {
            owner: own_abs,
            name: Name::new("ownSecond"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, missing_base),
        Some(UnimplementedAbstract {
            owner: base,
            name: Name::new("baseSecond"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, missing_base_first),
        Some(UnimplementedAbstract {
            owner: base,
            name: Name::new("baseFirst"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, missing_i1_second),
        Some(UnimplementedAbstract {
            owner: i1,
            name: Name::new("i1Second"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, missing_i1_first),
        Some(UnimplementedAbstract {
            owner: i1,
            name: Name::new("i1First"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, missing_i2),
        Some(UnimplementedAbstract {
            owner: i2,
            name: Name::new("i2Only"),
        }),
    );
}

#[test]
fn first_unimplemented_abstract_stops_at_concrete_superclass_boundary() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package boundary;\n\
         public abstract class AbsBase {\n\
             public abstract void m();\n\
         }\n\
         public class ConcreteMid extends AbsBase {}\n\
         public class LeafUnderConcrete extends ConcreteMid {}\n\
         public abstract class AbsMid extends AbsBase {}\n\
         public class LeafUnderAbstract extends AbsMid {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let abs_base = resolve_type(db, view, "boundary", "AbsBase");
    let concrete_mid = resolve_type(db, view, "boundary", "ConcreteMid");
    let leaf_under_concrete = resolve_type(db, view, "boundary", "LeafUnderConcrete");
    let leaf_under_abstract = resolve_type(db, view, "boundary", "LeafUnderAbstract");

    assert_eq!(
        first_unimplemented_abstract(db, file, concrete_mid),
        Some(UnimplementedAbstract {
            owner: abs_base,
            name: Name::new("m"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, leaf_under_concrete),
        None,
        "a concrete superclass is taken as complete and nothing above it is searched",
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, leaf_under_abstract),
        Some(UnimplementedAbstract {
            owner: abs_base,
            name: Name::new("m"),
        }),
    );
}

#[test]
fn first_unimplemented_abstract_on_abstract_classes_and_interfaces() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package shapes;\n\
         public interface AllDefault {\n\
             default void d() {}\n\
             static void s() {}\n\
         }\n\
         public interface HasAbstract {\n\
             void m();\n\
         }\n\
         public abstract class AbsComplete implements HasAbstract {\n\
             public void m() {}\n\
         }\n\
         public abstract class AbsEmpty {}\n\
         public abstract class AbsMissing {\n\
             public abstract void pending();\n\
         }\n\
         public abstract class AbsInheritingMissing implements HasAbstract {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let all_default = resolve_type(db, view, "shapes", "AllDefault");
    let has_abstract = resolve_type(db, view, "shapes", "HasAbstract");
    let abs_complete = resolve_type(db, view, "shapes", "AbsComplete");
    let abs_empty = resolve_type(db, view, "shapes", "AbsEmpty");
    let abs_missing = resolve_type(db, view, "shapes", "AbsMissing");
    let abs_inheriting = resolve_type(db, view, "shapes", "AbsInheritingMissing");

    assert_eq!(first_unimplemented_abstract(db, file, all_default), None);
    assert_eq!(first_unimplemented_abstract(db, file, abs_complete), None);
    assert_eq!(first_unimplemented_abstract(db, file, abs_empty), None);

    // Like javac's `Types.firstUnimplementedAbstract`, the function inspects the
    // queried type itself even when it is declared `abstract` or an interface.
    assert_eq!(
        first_unimplemented_abstract(db, file, has_abstract),
        Some(UnimplementedAbstract {
            owner: has_abstract,
            name: Name::new("m"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, abs_missing),
        Some(UnimplementedAbstract {
            owner: abs_missing,
            name: Name::new("pending"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, abs_inheriting),
        Some(UnimplementedAbstract {
            owner: has_abstract,
            name: Name::new("m"),
        }),
    );
}

#[test]
fn first_unimplemented_abstract_reabstracted_method_overrides_grandparent_impl() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package reabs;\n\
         public class Grand {\n\
             public void m() {}\n\
         }\n\
         public abstract class Parent extends Grand {\n\
             public abstract void m();\n\
         }\n\
         public class ChildMissing extends Parent {}\n\
         public class ChildImpl extends Parent {\n\
             public void m() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let parent = resolve_type(db, view, "reabs", "Parent");
    let child_missing = resolve_type(db, view, "reabs", "ChildMissing");
    let child_impl = resolve_type(db, view, "reabs", "ChildImpl");

    assert_eq!(
        first_unimplemented_abstract(db, file, child_missing),
        Some(UnimplementedAbstract {
            owner: parent,
            name: Name::new("m"),
        }),
        "Parent's abstract redeclaration hides Grand's concrete implementation",
    );
    assert_eq!(first_unimplemented_abstract(db, file, child_impl), None);
}

#[test]
fn first_unimplemented_abstract_default_superclass_and_object_implementations() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package satisfy;\n\
         public interface Root {\n\
             void m();\n\
         }\n\
         public interface SubDefault extends Root {\n\
             default void m() {}\n\
         }\n\
         public interface SubRedeclared extends Root {\n\
             void m();\n\
         }\n\
         public interface UnrelatedDefault {\n\
             default void m() {}\n\
         }\n\
         public class ConcreteBase {\n\
             public void m() {}\n\
         }\n\
         public interface ObjectShaped {\n\
             String toString();\n\
             int hashCode();\n\
             boolean equals(Object o);\n\
         }\n\
         public class UsesSubDefault implements SubDefault {}\n\
         public class UsesSubDefaultAndRoot implements Root, SubDefault {}\n\
         public class UsesUnrelatedDefault implements Root, UnrelatedDefault {}\n\
         public class UsesRedeclared implements SubRedeclared {}\n\
         public class UsesSuperclass extends ConcreteBase implements Root {}\n\
         public class UsesObject implements ObjectShaped {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let root = resolve_type(db, view, "satisfy", "Root");
    let sub_redeclared = resolve_type(db, view, "satisfy", "SubRedeclared");

    assert_eq!(
        first_unimplemented_abstract(
            db,
            file,
            resolve_type(db, view, "satisfy", "UsesSubDefault"),
        ),
        None,
    );
    assert_eq!(
        first_unimplemented_abstract(
            db,
            file,
            resolve_type(db, view, "satisfy", "UsesSubDefaultAndRoot"),
        ),
        None,
    );
    // An unrelated interface's default does not implement `Root.m` (JLS 8.4.8.4).
    assert_eq!(
        first_unimplemented_abstract(
            db,
            file,
            resolve_type(db, view, "satisfy", "UsesUnrelatedDefault"),
        ),
        Some(UnimplementedAbstract {
            owner: root,
            name: Name::new("m"),
        }),
    );
    // When `SubRedeclared` extends `Root` and redeclares abstract `m()`, the
    // subinterface is reported as the unimplemented owner rather than `Root`.
    assert_eq!(
        first_unimplemented_abstract(
            db,
            file,
            resolve_type(db, view, "satisfy", "UsesRedeclared"),
        ),
        Some(UnimplementedAbstract {
            owner: sub_redeclared,
            name: Name::new("m"),
        }),
    );
    assert_eq!(
        first_unimplemented_abstract(
            db,
            file,
            resolve_type(db, view, "satisfy", "UsesSuperclass"),
        ),
        None,
    );
    assert_eq!(
        first_unimplemented_abstract(db, file, resolve_type(db, view, "satisfy", "UsesObject"),),
        None,
    );
}

#[test]
fn first_unimplemented_abstract_record_implicitly_implements_java_lang_record() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (sf, file) = db.add_java(
        "package recs;\n\
         public interface RunnableLike { void run(); }\n\
         public interface HasX { int x(); }\n\
         public record Point(int x) {}\n\
         public record PointWithIface(int x) implements RunnableLike {}\n\
         public record PointWithAccessor(int x) implements HasX {}\n\
         public class FakeRecord extends java.lang.Record {}\n\
         public class Holder {\n\
             void host() {\n\
                 record LocalPoint(int x) {}\n\
                 record LocalMissing(int x) implements RunnableLike {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let jl_record = resolve_type(db, view, "java.lang", "Record");
    let runnable = resolve_type(db, view, "recs", "RunnableLike");
    let point = resolve_type(db, view, "recs", "Point");
    let point_iface = resolve_type(db, view, "recs", "PointWithIface");
    let point_accessor = resolve_type(db, view, "recs", "PointWithAccessor");
    let fake_record = resolve_type(db, view, "recs", "FakeRecord");

    assert_eq!(first_unimplemented_abstract(db, file, point), None);
    assert_eq!(first_unimplemented_abstract(db, file, point_accessor), None);
    assert_eq!(
        first_unimplemented_abstract(db, file, point_iface),
        Some(UnimplementedAbstract {
            owner: runnable,
            name: Name::new("run"),
        }),
    );
    // A plain class extending `java.lang.Record` does NOT get implicit record methods.
    assert_eq!(
        first_unimplemented_abstract(db, file, fake_record),
        Some(UnimplementedAbstract {
            owner: jl_record,
            name: Name::new("toString"),
        }),
    );

    let local_point = find_local_class(db, sf, "LocalPoint");
    let local_missing = find_local_class(db, sf, "LocalMissing");
    assert_eq!(first_unimplemented_abstract(db, file, local_point), None);
    assert_eq!(
        first_unimplemented_abstract(db, file, local_missing),
        Some(UnimplementedAbstract {
            owner: runnable,
            name: Name::new("run"),
        }),
    );
}

#[test]
fn first_unimplemented_abstract_enums_with_and_without_constant_bodies() {
    let mut db = TestDb::new();
    add_core_java_stubs(&mut db);
    let (_, file) = db.add_java(
        "package enums;\n\
         public interface Task { void run(); }\n\
         public enum PlainMissing implements Task { A; }\n\
         public enum PlainDone implements Task {\n\
             A;\n\
             public void run() {}\n\
         }\n\
         public enum BodyOwnAbstract {\n\
             A {\n\
                 @Override\n\
                 void act() {}\n\
             };\n\
             abstract void act();\n\
         }\n\
         public enum BodyDone implements Task {\n\
             A {};\n\
             public void run() {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let task = resolve_type(db, view, "enums", "Task");
    let plain_missing = resolve_type(db, view, "enums", "PlainMissing");
    let plain_done = resolve_type(db, view, "enums", "PlainDone");
    let body_own_abs = resolve_type(db, view, "enums", "BodyOwnAbstract");
    let body_done = resolve_type(db, view, "enums", "BodyDone");

    assert_eq!(
        first_unimplemented_abstract(db, file, plain_missing),
        Some(UnimplementedAbstract {
            owner: task,
            name: Name::new("run"),
        }),
    );
    assert_eq!(first_unimplemented_abstract(db, file, plain_done), None);
    assert_eq!(
        first_unimplemented_abstract(db, file, body_own_abs),
        Some(UnimplementedAbstract {
            owner: body_own_abs,
            name: Name::new("act"),
        }),
    );
    assert_eq!(first_unimplemented_abstract(db, file, body_done), None);
}
