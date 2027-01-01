// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit and regression tests for [`super::TypeDecl`] and [`super::DeclProvider`].

mod archives;
mod bytecode;
mod member_lookup;
mod source;

use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use vlie_salsa::{Db, JarEntry};

use crate::decl_queries::{type_decl, workspace_type_index};

use super::TypeDecl;

/// Looks up the `TypeDecl` for the top-level class named `name`
/// via the workspace type index.
pub(super) fn decl_for(db: &dyn Db, name: &str) -> Arc<TypeDecl> {
    decl_for_in(db, "", name)
}

/// Looks up the `TypeDecl` for the top-level class named `name` in
/// `package` via the workspace type index.
pub(super) fn decl_for_in(db: &dyn Db, package: &str, name: &str) -> Arc<TypeDecl> {
    let index = workspace_type_index(db);
    let hits = index.types_in_package(package);
    let (_, type_id) = hits
        .iter()
        .find(|(n, _)| n.as_str() == name)
        .unwrap_or_else(|| panic!("type '{name}' not found in package '{package}'"));
    type_decl(db, *type_id)
}

pub(super) fn fixture_jar_path(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures")
        .join(name)
}

pub(super) fn setup_fixture_jar(jar_name: &str) -> vlie_salsa::VlieDatabase {
    use vlie_salsa::{ClasspathInput, FileId, VlieDatabase, Workspace};

    let jar = fixture_jar_path(jar_name);
    let entry = JarEntry::new(jar, [0u8; 16]);
    let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());
    let mut db = VlieDatabase::new();
    let cp = ClasspathInput::new(&db, jars);
    db.set_classpath(cp);
    let empty_files: Arc<[FileId]> = Arc::from([]);
    let w = Workspace::new(&db, empty_files);
    db.set_workspace_handle(w);
    db
}

pub(super) fn bytecode_decl_for(db: &vlie_salsa::VlieDatabase, class_fqn: &str) -> Arc<TypeDecl> {
    let pkg = class_fqn.rsplit_once('.').map(|(p, _)| p).unwrap_or("");
    let simple = class_fqn
        .rsplit_once('.')
        .map(|(_, n)| n)
        .unwrap_or(class_fqn);
    let type_id = crate::classpath_type_id(db, pkg, simple)
        .unwrap_or_else(|| panic!("{class_fqn} not on classpath"));
    type_decl(db, type_id)
}

/// Minimal JVM classfile specification for hermetic archive tests.
pub(super) struct MinimalClassSpec<'a> {
    pub(super) internal_name: &'a str,
    pub(super) super_internal: &'a str,
    pub(super) access_flags: u16,
    /// Optional `(outer_internal, inner_simple, inner_access_flags)` for `InnerClasses`.
    pub(super) enclosing: Option<(&'a str, &'a str, u16)>,
    /// Optional runtime-visible annotation descriptor (e.g. `"Lorg/jspecify/annotations/NullMarked;"`).
    pub(super) annotation_desc: Option<&'a str>,
    /// Optional class-level generic `Signature`.
    pub(super) signature: Option<&'a str>,
    /// Public methods `(name, descriptor, optional_signature)`.
    pub(super) methods: &'a [(&'a str, &'a str, Option<&'a str>)],
}

struct CpBuilder {
    count: u16,
    bytes: Vec<u8>,
}

impl CpBuilder {
    fn new() -> Self {
        Self {
            count: 1,
            bytes: Vec::new(),
        }
    }

    fn add_utf8(&mut self, s: &str) -> u16 {
        let idx = self.count;
        self.count += 1;
        self.bytes.push(1u8);
        self.bytes
            .extend(u16::try_from(s.len()).expect("utf8 len").to_be_bytes());
        self.bytes.extend_from_slice(s.as_bytes());
        idx
    }

    fn add_class(&mut self, internal: &str) -> u16 {
        let name_idx = self.add_utf8(internal);
        let idx = self.count;
        self.count += 1;
        self.bytes.push(7u8);
        self.bytes.extend(name_idx.to_be_bytes());
        idx
    }
}

pub(super) fn build_minimal_class_bytes(spec: &MinimalClassSpec<'_>) -> Vec<u8> {
    let mut cp = CpBuilder::new();
    let this_class = cp.add_class(spec.internal_name);
    let super_class = cp.add_class(spec.super_internal);

    let sig_attr_name = if spec.signature.is_some() || spec.methods.iter().any(|m| m.2.is_some()) {
        Some(cp.add_utf8("Signature"))
    } else {
        None
    };

    let mut methods_bytes = Vec::new();
    for &(name, desc, m_sig) in spec.methods {
        let name_idx = cp.add_utf8(name);
        let desc_idx = cp.add_utf8(desc);
        // ACC_PUBLIC
        methods_bytes.extend(0x0001u16.to_be_bytes());
        methods_bytes.extend(name_idx.to_be_bytes());
        methods_bytes.extend(desc_idx.to_be_bytes());
        if let Some(sig) = m_sig {
            let sig_val_idx = cp.add_utf8(sig);
            methods_bytes.extend(1u16.to_be_bytes());
            methods_bytes.extend(sig_attr_name.unwrap().to_be_bytes());
            methods_bytes.extend(2u32.to_be_bytes());
            methods_bytes.extend(sig_val_idx.to_be_bytes());
        } else {
            methods_bytes.extend(0u16.to_be_bytes());
        }
    }

    let mut attrs = Vec::new();
    let mut attr_count: u16 = 0;

    if let Some((outer_internal, inner_simple, inner_flags)) = spec.enclosing {
        let outer_class = cp.add_class(outer_internal);
        let inner_name = cp.add_utf8(inner_simple);
        let ic_attr_name = cp.add_utf8("InnerClasses");
        attrs.extend(ic_attr_name.to_be_bytes());
        attrs.extend(10u32.to_be_bytes());
        attrs.extend(1u16.to_be_bytes());
        attrs.extend(this_class.to_be_bytes());
        attrs.extend(outer_class.to_be_bytes());
        attrs.extend(inner_name.to_be_bytes());
        attrs.extend(inner_flags.to_be_bytes());
        attr_count += 1;
    }

    if let Some(ann_desc) = spec.annotation_desc {
        let rva_attr_name = cp.add_utf8("RuntimeVisibleAnnotations");
        let type_idx = cp.add_utf8(ann_desc);
        attrs.extend(rva_attr_name.to_be_bytes());
        attrs.extend(6u32.to_be_bytes());
        attrs.extend(1u16.to_be_bytes());
        attrs.extend(type_idx.to_be_bytes());
        attrs.extend(0u16.to_be_bytes());
        attr_count += 1;
    }

    if let Some(sig) = spec.signature {
        let sig_val_idx = cp.add_utf8(sig);
        attrs.extend(sig_attr_name.unwrap().to_be_bytes());
        attrs.extend(2u32.to_be_bytes());
        attrs.extend(sig_val_idx.to_be_bytes());
        attr_count += 1;
    }

    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    out.extend(cp.count.to_be_bytes());
    out.extend(cp.bytes);
    out.extend(spec.access_flags.to_be_bytes());
    out.extend(this_class.to_be_bytes());
    out.extend(super_class.to_be_bytes());
    // 0 interfaces, 0 fields
    out.extend(0u16.to_be_bytes());
    out.extend(0u16.to_be_bytes());
    out.extend(
        u16::try_from(spec.methods.len())
            .expect("method count")
            .to_be_bytes(),
    );
    out.extend(methods_bytes);
    out.extend(attr_count.to_be_bytes());
    out.extend(attrs);
    out
}

pub(super) fn write_test_jar(dir: &Path, file_name: &str, entries: &[(&str, &[u8])]) -> JarEntry {
    let path = dir.join(file_name);
    let file = std::fs::File::create(&path).expect("create test jar");
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        zip.start_file(*name, options).expect("start jar entry");
        zip.write_all(bytes).expect("write jar entry");
    }
    zip.finish().expect("finish test jar");
    let hash = *vlie_runtime::hash_archive(&path)
        .expect("hash test jar")
        .as_bytes();
    JarEntry::new(path, hash)
}
