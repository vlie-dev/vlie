// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checked::exception_db;
use crate::support::{assert_kinds, enable_lint, run};
use vlie_analysis_declarations_java::serial::{
    SerialMemberCheck, SerialVersionUidCheck, constructor_owner,
};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

pub(crate) fn serial_db(source: &str) -> (TestDb, vlie_salsa::SourceFile) {
    let (mut db, file) = exception_db(source);
    db.add_java("package java.io; public interface Serializable {}");
    db.add_java("package java.io; public interface Externalizable extends Serializable {}");
    db.add_java("package java.io; public class ObjectOutputStream {}");
    db.add_java("package java.io; public class ObjectInputStream {}");
    db.add_java("package java.io; public class ObjectStreamField {}");
    db.add_java("package java.io; public class IOException extends Exception {}");
    db.add_java("package java.io; public class ObjectStreamException extends IOException {}");
    db.seal_workspace();
    (db, file)
}

#[test]
fn serial_version_uid_requires_static_final_constant_long() {
    for (field, expected) in [
        ("", &[K::MissingSerialVersionUid][..]),
        ("private static final long serialVersionUID = 1L;", &[][..]),
        (
            "private static final int serialVersionUID = 1;",
            &[K::InvalidSerialVersionUid][..],
        ),
        (
            "private static long serialVersionUID = 1L;",
            &[K::InvalidSerialVersionUid, K::InvalidSerialVersionUid][..],
        ),
        (
            "private int serialVersionUID;",
            &[
                K::InvalidSerialVersionUid,
                K::InvalidSerialVersionUid,
                K::InvalidSerialVersionUid,
            ][..],
        ),
    ] {
        let source = format!("class A implements java.io.Serializable {{ {field} }}");
        let (mut db, file) = serial_db(&source);
        assert!(run(&db, file, SerialVersionUidCheck).is_empty());
        enable_lint(&mut db, "serial");
        assert_kinds(&run(&db, file, SerialVersionUidCheck), expected, &source);
    }
}

#[test]
fn serial_version_uid_is_only_checked_on_serializable_classes() {
    for source in [
        "class A {}",
        "enum A { X }",
        "record A(int x) implements java.io.Serializable {}",
        "interface A extends java.io.Serializable {}",
    ] {
        let (mut db, file) = serial_db(source);
        enable_lint(&mut db, "serial");
        assert!(run(&db, file, SerialVersionUidCheck).is_empty(), "{source}");
    }
}

#[test]
fn enum_serialization_ignores_serial_version_uid_and_plain_fields() {
    for (field, expected) in [
        (
            "private static final long serialVersionUID = 1L;",
            &[K::IneffectiveSerialMemberInEnum][..],
        ),
        ("private static final long value = 1L;", &[][..]),
    ] {
        let source = format!("enum E {{ A; {field} }}");
        let (mut db, file) = serial_db(&source);
        enable_lint(&mut db, "serial");
        assert_kinds(&run(&db, file, SerialMemberCheck), expected, &source);
    }
}

#[test]
fn serial_constructor_owner_stops_at_missing_edge_or_first_nonserializable_parent() {
    assert_eq!(
        constructor_owner(
            0,
            |_| None,
            |_| panic!("a missing superclass cannot be tested")
        ),
        None
    );
    let mut read = Vec::new();
    assert_eq!(
        constructor_owner(
            0,
            |owner| {
                read.push(owner);
                Some(owner + 1)
            },
            |owner| owner < 2
        ),
        Some(2)
    );
    assert_eq!(read, [0, 1]);
    assert_eq!(constructor_owner(0, Some, |_| true), None);
}

#[test]
fn externalizable_requires_public_no_argument_constructor() {
    for (constructors, expected) in [
        (
            "A(int x) {}",
            &[K::ExternalizableWithoutPublicNoArgConstructor][..],
        ),
        (
            "private A() {}",
            &[K::ExternalizableWithoutPublicNoArgConstructor][..],
        ),
        ("public A() {} A(int x) {}", &[][..]),
        ("", &[][..]),
    ] {
        let source =
            format!("public class A implements java.io.Externalizable {{ {constructors} }}");
        let (mut db, file) = serial_db(&source);
        enable_lint(&mut db, "serial");
        assert_kinds(&run(&db, file, SerialMemberCheck), expected, &source);
    }
}

#[test]
fn serialization_methods_must_match_stream_and_replacement_signatures() {
    for (member, expected) in [
        (
            "private void writeObject(java.io.ObjectOutputStream s) {}",
            &[][..],
        ),
        (
            "private void readObject(java.io.ObjectInputStream s) {}",
            &[][..],
        ),
        (
            "void writeObject(java.io.ObjectOutputStream s) {}",
            &[K::SerialMethodNotPrivate][..],
        ),
        (
            "private static void writeObject(java.io.ObjectOutputStream s) {}",
            &[K::SerialMethodNotInstance][..],
        ),
        (
            "private int writeObject(java.io.ObjectOutputStream s) { return 0; }",
            &[K::SerialMethodReturnType][..],
        ),
        (
            "private void writeObject() {}",
            &[K::SerialMethodParameters][..],
        ),
        (
            "private void writeObject(java.io.ObjectInputStream s) {}",
            &[K::SerialMethodParameters][..],
        ),
        ("Object readResolve() { return this; }", &[][..]),
        (
            "static Object readResolve() { return null; }",
            &[K::SerialMethodNotInstance][..],
        ),
        (
            "int readResolve() { return 0; }",
            &[K::SerialMethodReturnType][..],
        ),
        (
            "Object readResolve(int n) { return this; }",
            &[K::SerialMethodParameters][..],
        ),
    ] {
        let source = format!("class A implements java.io.Serializable {{ {member} }}");
        let (mut db, file) = serial_db(&source);
        enable_lint(&mut db, "serial");
        assert_kinds(&run(&db, file, SerialMemberCheck), expected, &source);
    }
}

#[test]
fn nonserializable_fields_are_checked_only_when_serialization_writes_them() {
    for (field, expected) in [
        ("int value;", &[][..]),
        ("Object value;", &[K::NonSerializableInstanceField][..]),
        ("Object[] value;", &[K::NonSerializableInstanceField][..]),
        (
            "Object first, second;",
            &[
                K::NonSerializableInstanceField,
                K::NonSerializableInstanceField,
            ][..],
        ),
        ("static Object value;", &[][..]),
        ("transient Object value;", &[][..]),
        ("A value;", &[][..]),
        ("Missing value;", &[][..]),
    ] {
        let source = format!("class A implements java.io.Serializable {{ {field} }}");
        let (mut db, file) = serial_db(&source);
        enable_lint(&mut db, "serial");
        assert_kinds(&run(&db, file, SerialMemberCheck), expected, &source);
    }
}

#[test]
fn serial_persistent_fields_require_correct_type_modifiers_and_nonnull_value() {
    for (member, expected) in [
        (
            "private static final java.io.ObjectStreamField[] serialPersistentFields = {};",
            &[][..],
        ),
        (
            "static final java.io.ObjectStreamField[] serialPersistentFields = {};",
            &[K::IneffectiveSerialPersistentFields][..],
        ),
        (
            "private static final int[] serialPersistentFields = {};",
            &[K::IneffectiveSerialPersistentFields][..],
        ),
        (
            "private static final java.io.ObjectStreamField[] serialPersistentFields = null;",
            &[K::IneffectiveSerialPersistentFields][..],
        ),
        (
            "int serialPersistentFields;",
            &[
                K::IneffectiveSerialPersistentFields,
                K::IneffectiveSerialPersistentFields,
            ][..],
        ),
    ] {
        let source = format!("class A implements java.io.Serializable {{ {member} }}");
        let (mut db, file) = serial_db(&source);
        enable_lint(&mut db, "serial");
        assert_kinds(&run(&db, file, SerialMemberCheck), expected, &source);
    }
}

#[test]
fn serialization_field_shapes_include_dimensions_written_after_each_name() {
    let source = "class A implements java.io.Serializable { private static final long other = 1, serialVersionUID[] = {}; private static final java.io.ObjectStreamField serialPersistentFields[] = {}; } class B implements java.io.Serializable { private static final java.io.ObjectStreamField[] serialPersistentFields[] = {}; }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let uid = run(&db, file, SerialVersionUidCheck);
    assert_kinds(
        &uid,
        &[
            K::InvalidSerialVersionUid,
            K::InvalidSerialVersionUid,
            K::MissingSerialVersionUid,
        ],
        source,
    );
    assert_eq!(
        crate::support::diagnostic_text(source, &uid[0]),
        "serialVersionUID"
    );
    assert_eq!(uid[0].range, uid[1].range);
    let fields = run(&db, file, SerialMemberCheck);
    assert_kinds(&fields, &[K::IneffectiveSerialPersistentFields], source);
    assert_eq!(
        crate::support::diagnostic_text(source, &fields[0]),
        "serialPersistentFields"
    );
    assert!(usize::from(fields[0].range.start()) > source.find("class B").unwrap());
}

#[test]
fn serialization_method_types_include_varargs_and_trailing_array_dimensions() {
    let source = "class A implements java.io.Serializable { private void writeObject(java.io.ObjectOutputStream stream[]) {} private void readObject(java.io.ObjectInputStream... stream) {} private Object readResolve()[] { return null; } private Object writeReplace() { return this; } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[
            K::SerialMethodParameters,
            K::SerialMethodParameters,
            K::SerialMethodReturnType,
        ],
        source,
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["writeObject", "readObject", "readResolve"]
    );
}

#[test]
fn serialization_methods_allow_only_their_documented_checked_exceptions() {
    let source = "class C implements java.io.Serializable { private void writeObject(java.io.ObjectOutputStream out) throws Exception, InterruptedException {} private void readObject(java.io.ObjectInputStream in) throws java.io.IOException, ClassNotFoundException {} private void readObjectNoData() throws java.io.IOException {} Object readResolve() throws RuntimeException { return this; } Object writeReplace() throws java.io.ObjectStreamException { return this; } }";
    let (mut db, file) = serial_db(source);
    db.add_java("package java.lang; public class ClassNotFoundException extends Exception {}");
    db.seal_workspace();
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(&found, &[K::SerialMethodUnexpectedException; 2], source);
    assert_eq!(found[0].args[0], "writeObject");
    assert_eq!(found[0].args[1], "IOException");
    assert_eq!(found[0].args[2], "Exception");
    assert_eq!(found[1].args[0], "readObjectNoData");
    assert_eq!(found[1].args[2], "IOException");
}

#[test]
fn serializable_interfaces_and_record_stream_methods_have_distinct_warnings() {
    let source = "interface I extends java.io.Serializable { int serialPersistentFields = 0; void writeObject(java.io.ObjectOutputStream s); private void readObject(java.io.ObjectInputStream s) {} default Object readResolve() { return this; } Object writeReplace(); } record R(int n) implements java.io.Serializable { private static final java.io.ObjectStreamField[] serialPersistentFields = {}; private void readObjectNoData() {} Object readResolve() { return this; } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[
            K::IneffectiveSerialMemberInInterface,
            K::NonPrivateSerialMethodInInterface,
            K::IneffectiveSerialDefaultMethod,
            K::IneffectiveSerialMemberInRecord,
            K::IneffectiveSerialMemberInRecord,
        ],
        source,
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        [
            "serialPersistentFields",
            "writeObject",
            "readResolve",
            "serialPersistentFields",
            "readObjectNoData"
        ]
    );
}

#[test]
fn serializable_superclass_chain_revalidates_the_first_nonserializable_constructor() {
    let source = "class Middle extends Base implements java.io.Serializable { Middle() { super(0); } } class Leaf extends Middle {}";
    let (mut db, file) = serial_db(source);
    let (base, _) = db.add_java("class Base { private Base() {} Base(int n) {} }");
    db.seal_workspace();
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[K::SerializableWithInaccessibleSuperConstructor; 2],
        source,
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["Middle", "Leaf"]
    );
    assert!(found.iter().all(|d| d.args[1] == "Base"));
    db.set_file_text(base, "class Base { Base() {} Base(int n) {} }");
    assert!(run(&db, file, SerialMemberCheck).is_empty());
    db.set_file_text(base, "class Base { private Base() {} Base(int n) {} }");
    assert_eq!(run(&db, file, SerialMemberCheck), found);
}

#[test]
fn serializable_superclass_constructor_reads_bytecode_members_and_visibility() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let source = "class A extends lib.Base implements java.io.Serializable { A() { super(1); } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let class = |access_flags| {
        class_file_bytes(&ClassFileSpec {
            internal_name: "lib/Base",
            methods: &[
                ClassMemberSpec {
                    name: "<init>",
                    descriptor: "()V",
                    access_flags,
                    ..Default::default()
                },
                ClassMemberSpec {
                    name: "<init>",
                    descriptor: "(I)V",
                    ..Default::default()
                },
            ],
            ..Default::default()
        })
    };
    let bytes = class(0x0002);
    install_class_archive(&mut db, "serial-base.jar", &[("lib/Base.class", &bytes)]);
    let first = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &first,
        &[K::SerializableWithInaccessibleSuperConstructor],
        source,
    );
    assert_eq!(first[0].args[1], "Base");
    let bytes = class(0x0001);
    install_class_archive(&mut db, "serial-base.jar", &[("lib/Base.class", &bytes)]);
    assert!(run(&db, file, SerialMemberCheck).is_empty());
}

#[test]
fn serial_replacement_methods_require_object_even_when_return_is_bare_void() {
    let source = "abstract class A implements java.io.Serializable { abstract Object readResolve(); void writeReplace() {} } class B implements java.io.Serializable { Object readResolve() { return this; } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[K::SerialMethodNotInstance, K::SerialMethodReturnType],
        source,
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["readResolve", "writeReplace"]
    );
}

#[test]
fn serialization_signatures_exclude_explicit_receiver_parameters() {
    let source = "class A implements java.io.Serializable { private void writeObject(A this, java.io.ObjectOutputStream s) {} private void readObject(A this, java.io.ObjectInputStream s) {} private void readObjectNoData(A this) {} Object readResolve(A this) { return this; } Object writeReplace(A this, int n) { return this; } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(&found, &[K::SerialMethodParameters], source);
    assert_eq!(found[0].args[0], "writeReplace");
    assert_eq!(crate::support::diagnostic_text(source, &found[0]), "n");
}

#[test]
fn local_serial_version_uid_reads_its_own_constant_and_revalidates_after_edit() {
    let source = "class A { static long next() { return 1; } void f() { class Local implements java.io.Serializable { private static final long serialVersionUID = next(); } } void g() { class Local implements java.io.Serializable { private static final long serialVersionUID = 1; } } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialVersionUidCheck);
    assert_kinds(&found, &[K::InvalidSerialVersionUid], source);
    assert_eq!(found[0].args[0], "Local");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("serialVersionUID").unwrap()
    );
    db.set_file_text(file, &source.replace("= next();", "= 2;"));
    assert!(run(&db, file, SerialVersionUidCheck).is_empty());
    db.set_file_text(file, source);
    assert_eq!(run(&db, file, SerialVersionUidCheck), found);
}

#[test]
fn serial_field_type_resolves_local_class_identities_and_nested_members() {
    let source = "class A { void f() { class Plain { class Nested {} } class Serializable implements java.io.Serializable { private static final long serialVersionUID = 1; } class Holder implements java.io.Serializable { private static final long serialVersionUID = 1; Plain plain; Plain.Nested nested; Serializable safe; Plain[] array; } } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(&found, &[K::NonSerializableInstanceField; 3], source);
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d))
            .collect::<Vec<_>>(),
        ["plain", "nested", "array"]
    );
}

#[test]
fn serialization_hook_types_respect_locally_shadowed_platform_names() {
    let source = "class A { void f() { class Object {} class ObjectOutputStream {} class Local implements java.io.Serializable { private static final long serialVersionUID = 1; Object readResolve() { return null; } private void writeObject(ObjectOutputStream stream) {} java.lang.Object writeReplace() { return this; } } } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[K::SerialMethodReturnType, K::SerialMethodParameters],
        source,
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["readResolve", "writeObject"]
    );
}

#[test]
fn serialization_exact_method_types_reject_type_variables_even_with_expected_bounds() {
    let source = "class A<T extends Object> implements java.io.Serializable { T readResolve() { return null; } private <S extends java.io.ObjectOutputStream> void writeObject(S stream) {} }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[K::SerialMethodReturnType, K::SerialMethodParameters],
        source,
    );
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["readResolve", "writeObject"]
    );
}

#[test]
fn serial_fields_consider_all_bounds_and_transitive_type_variables() {
    let source = "class A<T extends Object & java.io.Serializable, U extends T, V extends Object, W> implements java.io.Serializable { T intersection; U inherited; V plain; W unbounded; U[] array; }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(&found, &[K::NonSerializableInstanceField; 2], source);
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d))
            .collect::<Vec<_>>(),
        ["plain", "unbounded"]
    );
}

#[test]
fn serial_fields_respect_method_type_parameters_and_local_shadowing() {
    let source = "class A<T extends java.io.Serializable> { <M extends java.io.Serializable, N> void f() { class T {} class Local implements java.io.Serializable { T plain; M safe; N unknown; } } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(&found, &[K::NonSerializableInstanceField; 2], source);
    assert_eq!(
        found
            .iter()
            .map(|d| crate::support::diagnostic_text(source, d))
            .collect::<Vec<_>>(),
        ["plain", "unknown"]
    );
}

#[test]
fn serialization_throws_type_variables_use_bounds_and_keep_the_written_names() {
    let source = "class A<E extends Exception> implements java.io.Serializable { private void writeObject(java.io.ObjectOutputStream out) throws E {} private <F extends java.io.IOException> void readObject(java.io.ObjectInputStream in) throws F {} private <G extends ObjectStreamProblem> Object writeReplace() throws G { return this; } private <H extends E> Object readResolve() throws H { return this; } private <I extends RuntimeException> void readObjectNoData() throws I {} } class ObjectStreamProblem extends java.io.ObjectStreamException {}";
    let (mut db, file) = serial_db(source);
    db.add_java("package java.lang; public class ClassNotFoundException extends Exception {}");
    db.seal_workspace();
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(&found, &[K::SerialMethodUnexpectedException; 2], source);
    assert_eq!(
        found
            .iter()
            .map(|d| (d.args[0].as_str(), d.args[2].as_str()))
            .collect::<Vec<_>>(),
        [("writeObject", "E"), ("readResolve", "H")]
    );
}

#[test]
fn serial_field_bounds_cycles_and_missing_classes_recover_without_warnings() {
    let source = "class A<T extends U, U extends T, V extends Missing> implements java.io.Serializable { T cyclic; U alsoCyclic; V unresolved; }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    assert!(run(&db, file, SerialMemberCheck).is_empty());
}

#[test]
fn externalizable_public_constructor_receiver_is_not_a_value_parameter() {
    let source = "class A { public class Inner implements java.io.Externalizable { public Inner(A A.this) {} } public class Invalid implements java.io.Externalizable { public Invalid(A A.this, int n) {} } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[K::ExternalizableWithoutPublicNoArgConstructor],
        source,
    );
    assert_eq!(found[0].args[0], "Invalid");
}

#[test]
fn serializable_local_superclasses_use_the_first_nonserializable_constructor() {
    let source = "class Host { void f() { class Base { private Base() {} Base(int n) {} } class Local extends Base implements java.io.Serializable { Local() { super(1); } } class Leaf extends Local {} } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[K::SerializableWithInaccessibleSuperConstructor; 2],
        source,
    );
    assert_eq!(
        found
            .iter()
            .map(|d| (d.args[0].as_str(), d.args[1].as_str()))
            .collect::<Vec<_>>(),
        [("Local", "Base"), ("Leaf", "Base")]
    );
    let edited = source.replace("private Base()", "Base()");
    db.set_file_text(file, &edited);
    assert!(run(&db, file, SerialMemberCheck).is_empty());
    db.set_file_text(file, source);
    assert_eq!(run(&db, file, SerialMemberCheck), found);
}

#[test]
fn serializable_local_superclass_members_distinguish_inner_and_static_constructors() {
    let source = "class Host { void f() { class Outer { class Inner {} static class Nested {} } class A extends Outer.Inner implements java.io.Serializable { A(Outer outer) { outer.super(); } } class B extends Outer.Nested implements java.io.Serializable {} class Plain {} class C extends Plain implements java.io.Serializable {} } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[K::SerializableWithInaccessibleSuperConstructor],
        source,
    );
    assert_eq!(found[0].args[0], "A");
    assert_eq!(found[0].args[1], "Inner");
}

#[test]
fn serializable_local_subclass_reports_private_constructor_of_indexed_base() {
    let source = "class Host { static class Base { private Base() {} Base(int n) {} } void f() { class Local extends Base implements java.io.Serializable { Local() { super(1); } } } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[K::SerializableWithInaccessibleSuperConstructor],
        source,
    );
    assert_eq!(found[0].args[0], "Local");
    assert_eq!(found[0].args[1], "Base");
}

#[test]
fn serializable_superclass_with_no_zero_parameter_constructor_is_exempt() {
    let source = "class Base { Base(int n) {} } class A extends Base implements java.io.Serializable { A() { super(1); } } class Host { void f() { class LocalBase { LocalBase(int n) {} } class Local extends LocalBase implements java.io.Serializable { Local() { super(1); } } } }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    assert!(run(&db, file, SerialMemberCheck).is_empty());
}

#[test]
fn serial_version_uid_revalidates_when_a_cross_file_constant_becomes_mutable() {
    let source = "class C implements java.io.Serializable { private static final long serialVersionUID = Values.ID; }";
    let (mut db, file) = serial_db(source);
    let (values, _) = db.add_java("class Values { static final long ID = 1L; }");
    db.seal_workspace();
    enable_lint(&mut db, "serial");
    assert!(run(&db, file, SerialVersionUidCheck).is_empty());
    db.set_file_text(values, "class Values { static long ID = 1L; }");
    let found = run(&db, file, SerialVersionUidCheck);
    assert_kinds(&found, &[K::InvalidSerialVersionUid], source);
    db.set_file_text(values, "class Values { static final long ID = 1L; }");
    assert!(run(&db, file, SerialVersionUidCheck).is_empty());
}
