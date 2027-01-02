// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod classpath;
mod java;
mod kotlin;

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_salsa::TestDb;

use smol_str::SmolStr;
use vlie_name_resolution::{ImportTarget, file_import_map};
use vlie_salsa::{SourceFile, TypeId};

/// A truncated class file: the magic + version header, then nothing — the
/// bytecode parser rejects it as `Truncated`.
pub(super) const CORRUPT_CLASS: &[u8] = b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34";

/// Build a jar in a temp dir containing one entry `entry_name` with raw
/// `bytes`, and return `(TempDir, PathBuf)`. The `TempDir` must be kept alive.
pub(super) fn jar_with_class(entry_name: &str, bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let cursor = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(cursor);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(entry_name, opts).unwrap();
    zip.write_all(bytes).unwrap();
    let jar_bytes = zip.finish().unwrap().into_inner();

    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("dep.jar");
    std::fs::write(&path, &jar_bytes).unwrap();
    (tmp, path)
}

/// Build a jar in a temp dir containing several class entries, and return
/// `(TempDir, PathBuf)`. The `TempDir` must be kept alive.
pub(super) fn jar_with_classes(entries: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, PathBuf) {
    let cursor = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(cursor);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (entry_name, bytes) in entries {
        zip.start_file(*entry_name, opts).unwrap();
        zip.write_all(bytes).unwrap();
    }
    let jar_bytes = zip.finish().unwrap().into_inner();

    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("dep.jar");
    std::fs::write(&path, &jar_bytes).unwrap();
    (tmp, path)
}

pub(super) fn set_classpath(db: &mut TestDb, jar_path: &Path) {
    set_classpath_jars(db, &[jar_path]);
}

pub(super) fn set_classpath_jars(db: &mut TestDb, jar_paths: &[&Path]) {
    // `vlie-library-index`'s on-disk stub cache is keyed only by `(jar_hash, fqn)`,
    // with no content check — a fixed hash shared across tests would let one
    // test's cached stub for a given FQN leak into another test that reuses
    // the same class path with different bytes (each test's jar lives in its
    // own `TempDir`, so hashing the path is enough to keep them distinct).
    let entries: Vec<vlie_salsa::JarEntry> = jar_paths
        .iter()
        .map(|jar_path| {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            jar_path.hash(&mut hasher);
            let mut hash = [0u8; 16];
            hash[..8].copy_from_slice(&hasher.finish().to_le_bytes());
            vlie_salsa::JarEntry::new(jar_path.to_path_buf(), hash)
        })
        .collect();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(entries);
    let inner = db.db_mut();
    let cp = vlie_salsa::ClasspathInput::new(inner, jars);
    inner.set_classpath(cp);
}

/// The two compilations of `fixtures`, each in its own module, with the
/// archives and the platform each lists, and the class `Gate` each file
/// imports.
pub(super) fn two_compilations(
    jars: &[&Path],
    first: (Vec<PathBuf>, Option<PathBuf>),
    second: (Vec<PathBuf>, Option<PathBuf>),
) -> (TestDb, SourceFile, SourceFile) {
    let mut db = TestDb::new();
    set_classpath_jars(&mut db, jars);
    let (one, one_id) = db.add_java("package p; import com.example.Gate; public class A {}");
    let (two, two_id) = db.add_java("package q; import com.example.Gate; public class B {}");
    db.seal_workspace();
    let id = |module: &str| vlie_salsa::CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let compilation =
        |(archives, platform): (Vec<PathBuf>, Option<PathBuf>)| vlie_salsa::Compilation {
            archives: Some(Arc::from(archives)),
            depends_on: Vec::new(),
            platform: platform.map(|path| vlie_salsa::PlatformArchive {
                path,
                release: None,
            }),
            patches: Default::default(),
            ..Default::default()
        };
    let by_file = BTreeMap::from([(one_id, id(":one")), (two_id, id(":two"))]);
    let compilations = BTreeMap::from([
        (id(":one"), compilation(first)),
        (id(":two"), compilation(second)),
    ]);
    let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(input);
    (db, one, two)
}

/// `Gate`'s class file, from the stub tests' fixture jar.
pub(super) fn gate_class() -> Vec<u8> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(fixtures).unwrap()).unwrap();
    let mut bytes = Vec::new();
    archive
        .by_name("com/example/Gate.class")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

/// The type a file's import of `Gate` names.
pub(super) fn imported_gate<'db>(db: &'db TestDb, file: SourceFile) -> TypeId<'db> {
    match file_import_map(db.db(), file)
        .explicit
        .get("Gate")
        .and_then(|t| t.first())
    {
        Some(ImportTarget::Type(tid)) => *tid,
        other => panic!("Gate didn't resolve: {other:?}"),
    }
}

fn push_utf8(buf: &mut Vec<u8>, s: &str) {
    buf.push(1); // CONSTANT_Utf8
    buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
    buf.extend_from_slice(s.as_bytes());
}

fn push_class(buf: &mut Vec<u8>, name_index: u16) {
    buf.push(7); // CONSTANT_Class
    buf.extend_from_slice(&name_index.to_be_bytes());
}

/// Hand-encode a minimal valid `.class` file (JVM Spec §4.1): `this_name`
/// (internal form, e.g. `com/example/Sub`) with a superclass `super_name`
/// (also internal form) and no fields, methods, interfaces, or attributes.
pub(super) fn minimal_class_bytes(this_name: &str, super_name: &str) -> Vec<u8> {
    class_bytes(this_name, super_name, None)
}

pub(super) fn minimal_member_class_bytes(outer: &str, name: &str) -> Vec<u8> {
    class_bytes(
        &format!("{outer}${name}"),
        "java/lang/Object",
        Some((outer, name)),
    )
}

fn class_bytes(this_name: &str, super_name: &str, member: Option<(&str, &str)>) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&0xCAFEBABEu32.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes()); // minor_version
    buf.extend_from_slice(&52u16.to_be_bytes()); // major_version (Java 8)

    // #1 Utf8(this_name), #2 Class(#1), #3 Utf8(super_name), #4 Class(#3)
    buf.extend_from_slice(&(if member.is_some() { 9u16 } else { 5u16 }).to_be_bytes()); // constant_pool_count
    push_utf8(&mut buf, this_name);
    push_class(&mut buf, 1);
    push_utf8(&mut buf, super_name);
    push_class(&mut buf, 3);
    if let Some((outer, name)) = member {
        push_utf8(&mut buf, "InnerClasses");
        push_utf8(&mut buf, outer);
        push_class(&mut buf, 6);
        push_utf8(&mut buf, name);
    }

    buf.extend_from_slice(&0x0021u16.to_be_bytes()); // ACC_PUBLIC | ACC_SUPER
    buf.extend_from_slice(&2u16.to_be_bytes()); // this_class
    buf.extend_from_slice(&4u16.to_be_bytes()); // super_class
    buf.extend_from_slice(&0u16.to_be_bytes()); // interfaces_count
    buf.extend_from_slice(&0u16.to_be_bytes()); // fields_count
    buf.extend_from_slice(&0u16.to_be_bytes()); // methods_count
    if member.is_some() {
        buf.extend_from_slice(&1u16.to_be_bytes()); // attributes_count
        buf.extend_from_slice(&5u16.to_be_bytes()); // InnerClasses
        buf.extend_from_slice(&10u32.to_be_bytes());
        buf.extend_from_slice(&1u16.to_be_bytes());
        for entry in [2u16, 7, 8, 0x0009] {
            buf.extend_from_slice(&entry.to_be_bytes());
        }
    } else {
        buf.extend_from_slice(&0u16.to_be_bytes()); // attributes_count
    }
    buf
}

#[test]
fn hierarchy_queries_read_bytecode_superclass_and_member_types() {
    let (_tmp, jar) = jar_with_classes(&[
        (
            "hierarchy/Base.class",
            minimal_class_bytes("hierarchy/Base", "java/lang/Object"),
        ),
        (
            "hierarchy/Base$Member.class",
            minimal_member_class_bytes("hierarchy/Base", "Member"),
        ),
        (
            "hierarchy/Sub.class",
            minimal_class_bytes("hierarchy/Sub", "hierarchy/Base"),
        ),
    ]);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    db.add_java("import hierarchy.Sub; class Use extends Sub {}");
    db.seal_workspace();
    let db = db.db();
    let base = vlie_declaration_index::resolve_type_id(db, "hierarchy", "Base").unwrap();
    let sub = vlie_declaration_index::resolve_type_id(db, "hierarchy", "Sub").unwrap();
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Use").unwrap();
    assert_eq!(
        vlie_name_resolution::resolved_superclass(db, owner),
        Some(sub)
    );
    assert_eq!(
        vlie_name_resolution::resolved_superclass(db, sub),
        Some(base)
    );
    assert!(vlie_name_resolution::resolved_interfaces(db, sub).is_empty());
    let name = vlie_salsa::Name::new(db, SmolStr::new_static("Member"));
    let member = vlie_name_resolution::resolved_nested_type(db, base, name).unwrap();
    assert_eq!(
        vlie_name_resolution::resolved_nested_type(db, owner, name),
        Some(member)
    );
}
