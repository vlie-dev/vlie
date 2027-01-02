// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `vlie_type_hierarchy::subtypes` and
//! `vlie_type_hierarchy::subtypes::workspace`.

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_core::{FileId, JavaVersion, TargetVersions};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::DeclKind;
use vlie_item_tree::Modifiers;
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FqName, Language,
    LanguageVersions, TestDb, TypeId,
};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_ANNOTATION, ACC_ENUM, ACC_FINAL, ACC_INTERFACE, ACC_PUBLIC, ACC_SUPER,
    AnnSpec, AnnValue, ClassFileBuilder, ClassSpec, install_memory_classpath,
};
use vlie_type_hierarchy::subtypes::workspace::{
    spellings_through_aliases, workspace_spelled_subtypes,
};
use vlie_type_hierarchy::{
    direct_supertypes, file_named_types, known_subtypes, kotlin_sealed_subtypes, warm_subtypes,
    workspace_subtypes,
};

mod closed_and_known;
mod sealed_and_spellings;
mod workspace;

const PUBLIC: u16 = ACC_PUBLIC | ACC_SUPER;
const FINAL: u16 = ACC_PUBLIC | ACC_FINAL | ACC_SUPER;
const ABSTRACT: u16 = ACC_PUBLIC | ACC_ABSTRACT | ACC_SUPER;
const INTERFACE: u16 = ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT;
const ANNOTATION: u16 = ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT | ACC_ANNOTATION;
const ENUM_FINAL: u16 = ACC_PUBLIC | ACC_FINAL | ACC_SUPER | ACC_ENUM;
const ENUM_NON_FINAL: u16 = ACC_PUBLIC | ACC_SUPER | ACC_ENUM;
const ENUM_ABSTRACT: u16 = ACC_PUBLIC | ACC_ABSTRACT | ACC_SUPER | ACC_ENUM;

fn source<'db>(db: &'db dyn Db, file: FileId, name: &str) -> TypeId<'db> {
    source_in(db, file, "p", &[name])
}

fn source_in<'db>(db: &'db dyn Db, file: FileId, package: &str, path: &[&str]) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments(package, path),
    )
}

fn library<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    library_in(db, "lib", &[name])
}

fn library_in<'db>(db: &'db dyn Db, package: &str, path: &[&str]) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments(package, path),
    )
}

fn names<'db>(db: &'db dyn Db, types: &[TypeId<'db>]) -> Vec<String> {
    let mut out: Vec<String> = types
        .iter()
        .map(|tid| tid.fqn(db).class_path.join("."))
        .collect();
    out.sort_unstable();
    out
}

fn fqns<'db>(db: &'db dyn Db, types: &[TypeId<'db>]) -> Vec<String> {
    let mut out: Vec<String> = types.iter().map(|tid| tid.fqn(db).display()).collect();
    out.sort_unstable();
    out
}

/// The closed flag of each type `text` declares, by name.
fn closed_flags(language: Language, text: &str, expected: &[(&str, bool)]) {
    let mut db = TestDb::new();
    let path = if language.is_kotlin() {
        "p/A.kt"
    } else {
        "p/A.java"
    };
    let (_, file) = db.add_file_at(path, text, language);
    db.seal_workspace();
    for &(name, closed) in expected {
        let found = known_subtypes(db.db(), source(db.db(), file, name));
        assert_eq!(found.closed, closed, "{language:?} {name}");
    }
}

/// A class file `name` extending `superclass` and implementing `interfaces`,
/// at version 61, with `access` flags, no members, and a `PermittedSubclasses`
/// attribute when `permitted` lists any.
fn class_file_with_interfaces(
    name: &str,
    superclass: &str,
    interfaces: &[&str],
    access: u16,
    permitted: &[&str],
) -> Vec<u8> {
    ClassFileBuilder::build(
        &ClassSpec::new(name)
            .super_class(superclass)
            .interfaces(interfaces)
            .access(access)
            .permitted(permitted),
    )
}

fn class_file(name: &str, superclass: &str, access: u16, permitted: &[&str]) -> Vec<u8> {
    class_file_with_interfaces(name, superclass, &[], access, permitted)
}

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

/// Re-encode `0x00` bytes inside `CONSTANT_Utf8` entries as Modified UTF-8
/// (`0xC0 0x80`, JVMS 4.4.7) so UTF-8-mode `@kotlin.Metadata` payloads pass
/// strict class-file validation.
fn mutf8_escape_nuls_in_constant_pool(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 16);
    out.extend_from_slice(&bytes[..10]);
    let cp_count = u16::from_be_bytes([bytes[8], bytes[9]]);
    let mut pos = 10usize;
    let mut index = 1u16;
    while index < cp_count {
        let tag = bytes[pos];
        pos += 1;
        if tag == 1 {
            let len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
            pos += 2;
            let raw = &bytes[pos..pos + len];
            pos += len;
            let mut escaped = Vec::with_capacity(len);
            for &b in raw {
                if b == 0 {
                    escaped.extend_from_slice(&[0xC0, 0x80]);
                } else {
                    escaped.push(b);
                }
            }
            out.push(1);
            out.extend_from_slice(&(escaped.len() as u16).to_be_bytes());
            out.extend_from_slice(&escaped);
            index += 1;
        } else {
            let (len, slots) = match tag {
                3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => (4usize, 1u16),
                5 | 6 => (8, 2),
                7 | 8 | 16 | 19 | 20 => (2, 1),
                15 => (3, 1),
                other => panic!("unexpected constant pool tag {other}"),
            };
            out.push(tag);
            out.extend_from_slice(&bytes[pos..pos + len]);
            pos += len;
            index += slots;
        }
    }
    out.extend_from_slice(&bytes[pos..]);
    out
}

/// Build an abstract JVM class file carrying a decodable UTF-8-mode
/// `@kotlin.Metadata` annotation (`k = 1`, `mv = [2, 0, 0]`) for a `public
/// sealed class` with `sealed_subclasses` and no JVM `PermittedSubclasses`
/// attribute.
fn kotlin_sealed_class_file(internal_name: &str, sealed_subclasses: &[&str]) -> Vec<u8> {
    let mut d2: Vec<&str> = Vec::with_capacity(1 + sealed_subclasses.len());
    d2.push(internal_name);
    d2.extend_from_slice(sealed_subclasses);

    let mut proto = Vec::new();
    // Empty length-delimited JvmProtoBuf.StringTableTypes so indices read `d2` directly.
    proto.push(0x00);
    // ProtoBuf.Class.flags (field 1, wire 0): Public (3 << 1) | Sealed (3 << 4) | Class (0 << 6).
    encode_varint(1 << 3, &mut proto);
    encode_varint((3 << 1) | (3 << 4), &mut proto);
    // ProtoBuf.Class.fq_name (field 3, wire 0): index 0 -> `internal_name`.
    encode_varint(3 << 3, &mut proto);
    encode_varint(0, &mut proto);
    // ProtoBuf.Class.sealed_subclass_fq_name (field 16, wire 0): indices 1..=len.
    for idx in 1..=sealed_subclasses.len() {
        encode_varint(16 << 3, &mut proto);
        encode_varint(idx as u64, &mut proto);
    }

    let mut d1 = String::with_capacity(1 + proto.len());
    d1.push('\0');
    for &b in &proto {
        d1.push(char::from(b));
    }

    let d1_slice = [d1.as_str()];
    let values = [
        ("k", AnnValue::Int(1)),
        ("mv", AnnValue::IntArray(&[2, 0, 0])),
        ("d1", AnnValue::StrArray(&d1_slice)),
        ("d2", AnnValue::StrArray(&d2)),
    ];
    let anns = [AnnSpec::vis_values("Lkotlin/Metadata;", &values)];
    let raw = ClassFileBuilder::build(&ClassSpec::new(internal_name).access(ABSTRACT).anns(&anns));
    mutf8_escape_nuls_in_constant_pool(&raw)
}

/// A database whose classpath is an in-memory archive holding `classes`.
fn with_library(classes: &[(&str, Vec<u8>)]) -> TestDb {
    let mut db = TestDb::new();
    install_memory_classpath(db.db_mut(), classes);
    db
}
