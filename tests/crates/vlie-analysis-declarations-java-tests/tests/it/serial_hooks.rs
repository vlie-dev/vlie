// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::serial::serial_db;
use crate::support::{assert_kinds, enable_lint, run};
use vlie_analysis_declarations_java::serial::{SerialMemberCheck, SerialVersionUidCheck};
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

#[test]
fn externalizable_and_enum_or_record_forms_report_ineffective_hooks_and_fields() {
    let source = "\
        public class Ext implements java.io.Externalizable { \
            public Ext() {} \
            Object nonSerialField; \
            private void writeObject(java.io.ObjectOutputStream s) {} \
            Object writeReplace() { return this; } \
        } \
        public class ExtWithPersistent implements java.io.Externalizable { \
            public ExtWithPersistent() {} \
            private static final java.io.ObjectStreamField[] serialPersistentFields = {}; \
            Object skippedBecausePersistentFieldsDeclared; \
        } \
        class OrdinaryWithPersistent implements java.io.Serializable { \
            private static final java.io.ObjectStreamField[] serialPersistentFields = {}; \
            Object skippedField; \
        } \
        enum ExtEnum implements java.io.Externalizable { \
            ONE; \
            public void writeExternal(Object out) {} \
            public void readExternal(Object in) {} \
            private void writeObject(java.io.ObjectOutputStream s) {} \
            Object readResolve() { return ONE; } \
            private static final java.io.ObjectStreamField[] serialPersistentFields = {}; \
        } \
        enum PlainEnum { \
            ONE; \
            public void writeExternal(Object out) {} \
        } \
        record ExtRecord(int x) implements java.io.Externalizable { \
            public void writeExternal(Object out) {} \
            public void readExternal(Object in) {} \
        }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[
            K::IneffectiveSerialMemberInExternalizable,
            K::NonSerializableInstanceField,
            K::IneffectiveSerialMemberInExternalizable,
            K::IneffectiveSerialMemberInEnum,
            K::IneffectiveSerialMemberInEnum,
            K::IneffectiveSerialMemberInEnum,
            K::IneffectiveSerialMemberInEnum,
            K::IneffectiveSerialMemberInEnum,
            K::IneffectiveSerialMemberInRecord,
            K::IneffectiveSerialMemberInRecord,
        ],
        source,
    );
}

#[test]
fn read_object_unexpected_exception_lists_both_permitted_checked_types() {
    let source = "\
        interface NonSerialIntf { \
            int serialPersistentFields = 0; \
            default Object readResolve() { return null; } \
            void writeObject(java.io.ObjectOutputStream s); \
        } \
        class C implements java.io.Serializable { \
            private void readObject(java.io.ObjectInputStream in) throws Exception {} \
            private void writeObject(java.io.ObjectOutputStream out, int extra) {} \
        }";
    let (mut db, file) = serial_db(source);
    db.add_java("package java.lang; public class ClassNotFoundException extends Exception {}");
    db.seal_workspace();
    enable_lint(&mut db, "serial");
    let found = run(&db, file, SerialMemberCheck);
    assert_kinds(
        &found,
        &[
            K::SerialMethodUnexpectedException,
            K::SerialMethodParameters,
        ],
        source,
    );
    assert_eq!(found[0].args[0], "readObject");
    assert_eq!(found[0].args[1], "IOException' or 'ClassNotFoundException");
    assert_eq!(found[0].args[2], "Exception");
    assert_eq!(found[1].args[0], "writeObject");
}

#[test]
fn serial_version_uid_respects_individual_code_toggles_and_missing_serializable() {
    let source = "\
        class MissingUid implements java.io.Serializable {} \
        class InvalidUid implements java.io.Serializable { int serialVersionUID = 1; }";
    let (mut db, file) = serial_db(source);
    enable_lint(&mut db, "serial");

    let disable_invalid = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        [K::InvalidSerialVersionUid.code().to_owned()]
            .into_iter()
            .collect(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(disable_invalid);
    assert_kinds(
        &run(&db, file, SerialVersionUidCheck),
        &[K::MissingSerialVersionUid],
        source,
    );

    let disable_missing = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        [K::MissingSerialVersionUid.code().to_owned()]
            .into_iter()
            .collect(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(disable_missing);
    assert_kinds(
        &run(&db, file, SerialVersionUidCheck),
        &[K::InvalidSerialVersionUid; 3],
        source,
    );

    // Without java.io.Serializable in workspace, both checks stay silent.
    let (mut bare_db, bare_file) = TestDb::single_java(source);
    bare_db.seal_workspace();
    enable_lint(&mut bare_db, "serial");
    assert!(run(&bare_db, bare_file, SerialVersionUidCheck).is_empty());
    assert!(run(&bare_db, bare_file, SerialMemberCheck).is_empty());
}
