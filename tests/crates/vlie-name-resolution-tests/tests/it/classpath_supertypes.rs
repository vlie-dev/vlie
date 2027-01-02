// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The supertypes of class files, and of source classes whose clauses name
//! them, as each compilation reads its class path (REQ-6216).

use std::io::Write;
use std::sync::Arc;

use crate::common::ty;
use vlie_declaration_index::workspace_type_index;
use vlie_name_resolution::{resolved_interfaces, resolved_superclass, resolved_superclass_in};
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};
use vlie_test_mocks::TestDb;

/// The superclass of `class` as `file` reads it.
fn superclass_from<'db>(db: &'db dyn Db, file: FileId, class: TypeId<'db>) -> Option<TypeId<'db>> {
    resolved_superclass_in(
        db,
        vlie_declaration_index::ClassViewKey::of_file(db, file),
        class,
    )
}

fn fixture_jar_path(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(name)
}

#[test]
fn implicit_java_lang_import_sees_only_the_files_own_release() {
    // JLS 7.3, 6.4.1: in a workspace that reads one JDK
    // view, the latest, a release-21 file has no `java.lang.IO` beside
    // `lib.IO`, so its `extends IO` names `lib.IO`, while a release-25
    // file sees both and its `extends IO` names neither.
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    db.add_java("package lib; public class IO {}");
    let (_, old) = db.add_java("package app; import lib.*; class Old extends IO {}");
    db.add_java("package app; import lib.*; class New extends IO {}");
    db.seal_workspace();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([jdk.clone()].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let release = |java| vlie_core::TargetVersions {
        java: vlie_core::JavaVersion(java),
        java_release: true,
        ..vlie_core::TargetVersions::default()
    };
    let versions = vlie_salsa::LanguageVersions::new(
        db.db(),
        std::collections::BTreeMap::from([(old, release(21))]),
        release(25),
    );
    db.db_mut().set_language_versions(versions);
    let db = db.db();
    if vlie_test_support::lacks(
        "a JDK 25 or newer, which declares java.lang.IO",
        vlie_declaration_index::resolve_type_id(db, "java.lang", "IO").is_some(),
    ) {
        return;
    }
    let lib_io = workspace_type_index(db).lookup("lib", "IO")[0];
    assert_eq!(resolved_superclass(db, ty(db, "app", "Old")), Some(lib_io));
    assert_eq!(resolved_superclass(db, ty(db, "app", "New")), None);
}

#[test]
fn a_class_files_supertype_is_the_classpaths_class_not_a_same_named_source() {
    // A workspace source class with the name of a JDK class doesn't
    // become a JDK class's supertype: `ArrayList extends AbstractList`
    // names the JDK's `AbstractList`, as javac reads the class file.
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    db.add_java("package java.util; public abstract class AbstractList {}");
    db.seal_workspace();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([jdk.clone()].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let db = db.db();
    let array_list =
        vlie_declaration_index::classpath_type_id(db, "java.util", "ArrayList").expect("ArrayList");
    let superclass = resolved_superclass(db, array_list).expect("ArrayList has a superclass");
    assert!(
        matches!(superclass.origin(db), DeclOrigin::Bytecode),
        "the superclass resolved to {:?}",
        superclass.origin(db)
    );
}

#[test]
fn a_non_platform_class_files_supertype_resolves_to_workspace_source() {
    // A non-platform dependency jar that shades a workspace
    // source class must resolve supertypes to the same workspace `TypeId`
    // that source expressions and `named_type_ref` signatures use, rather
    // than splitting identity into a second `DeclOrigin::Bytecode` type.
    let mut db = TestDb::new();
    let jar = fixture_jar_path("java-fixtures.jar");
    let entry = vlie_salsa::JarEntry::new(jar, [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([entry].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.add_java("package com.example; public interface Swimmer {}");
    db.seal_workspace();
    let db = db.db();

    let dog = vlie_declaration_index::classpath_type_id(db, "com.example", "Dog").expect("Dog");
    let source_swimmer = vlie_declaration_index::resolve_type_id(db, "com.example", "Swimmer")
        .expect("source Swimmer");
    assert!(
        matches!(source_swimmer.origin(db), DeclOrigin::Source(_)),
        "expected workspace source Swimmer, got {:?}",
        source_swimmer.origin(db)
    );
    let ifaces = resolved_interfaces(db, dog);
    assert_eq!(
        ifaces.as_ref(),
        &[source_swimmer],
        "Dog's interface must match workspace source Swimmer, not a split bytecode TypeId"
    );
}

#[test]
fn a_library_class_supertype_of_a_jdk_class_stays_on_the_classpath() {
    // A non-platform library class extending a JDK class (`Animal extends
    // Object`) must keep resolving the JDK supertype on the classpath even
    // when workspace super-source declares a same-named `java.lang.Object`.
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let jar = fixture_jar_path("java-fixtures.jar");
    let lib = vlie_salsa::JarEntry::new(jar, [0u8; 16]);
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from([jdk.clone(), lib].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.add_java("package java.lang; public class Object {}");
    db.seal_workspace();
    let db = db.db();

    let animal =
        vlie_declaration_index::classpath_type_id(db, "com.example", "Animal").expect("Animal");
    let superclass = resolved_superclass(db, animal).expect("Animal has a superclass");
    assert!(
        matches!(superclass.origin(db), DeclOrigin::Bytecode),
        "expected JDK Object on classpath, got {:?}",
        superclass.origin(db)
    );
}

/// Regression test: `resolve_type_ref_to_id` (the tree-local resolver
/// `superclass()`/`interfaces()` use, since this layer cannot depend on
/// `vlie-name-resolution`'s full `FileImportMap`) only checked same-package,
/// explicit named imports, and the implicit `java.lang.*` fallback — an
/// `implements` name reachable only via an on-demand (star) import
/// (`import com.example.*;`, a common style for JDK packages like
/// `java.util.concurrent.*`) resolved to nothing, so the implementing
/// class read as declaring *no* interfaces at all, breaking every
/// subtype check against it.
#[test]
fn interfaces_resolve_through_a_star_import() {
    use vlie_salsa::{ClasspathInput, JarEntry};
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    let jar = fixture_jar_path("java-fixtures.jar");
    let entry = JarEntry::new(jar, [0u8; 16]);
    let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);
    db.add_java(
        r#"package util;
        import com.example.*;

        public class Otter implements Swimmer {}"#,
    );
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let (_, otter_id) = index
        .types_in_package("util")
        .iter()
        .find(|(n, _)| n.as_str() == "Otter")
        .expect("Otter must be indexed");
    assert_eq!(
        resolved_interfaces(db.db(), *otter_id).len(),
        1,
        "Otter must resolve Swimmer via the star import, not read as declaring no interfaces"
    );
}

/// A class file's superclass resolves through the viewing
/// compilation's `ClassViewKey`, so an unrelated sibling workspace module
/// never hijacks a library jar's superclass.
#[test]
fn bytecode_supertype_resolves_in_viewing_compilation() {
    use vlie_salsa::{ClasspathInput, CompilationId, FileCompilations, JarEntry};
    use vlie_test_mocks::TestDb;

    let mut db = TestDb::new();
    let jar = fixture_jar_path("java-fixtures.jar");
    let entry = JarEntry::new(jar, [0u8; 16]);
    let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());
    let cp = ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(cp);

    // Unrelated module `:other` declares a source `com.example.Animal`,
    // while `:consumer` depends only on the fixture jar (containing `Dog extends Animal`).
    let (_, other_fid) = db.add_file_at(
        "other/com/example/Animal.java",
        "package com.example;\npublic class Animal {}\n",
        vlie_core::Language::Java,
    );
    let (_, consumer_fid) = db.add_file_at(
        "consumer/Use.java",
        "public class Use {}\n",
        vlie_core::Language::Java,
    );
    db.seal_workspace();

    let other_comp = CompilationId {
        module: "other".into(),
        name: "main".into(),
    };
    let consumer_comp = CompilationId {
        module: "consumer".into(),
        name: "main".into(),
    };
    let mut fc_map = std::collections::BTreeMap::new();
    fc_map.insert(other_fid, other_comp.clone());
    fc_map.insert(consumer_fid, consumer_comp.clone());
    let mut edges = std::collections::BTreeMap::new();
    let empty_comp = || vlie_salsa::Compilation {
        archives: None,
        depends_on: Vec::new(),
        platform: None,
        patches: Arc::from([]),
        ..Default::default()
    };
    edges.insert(other_comp.clone(), empty_comp());
    edges.insert(consumer_comp.clone(), empty_comp());
    let fc = FileCompilations::new(db.db_mut(), fc_map, edges);
    db.db_mut().set_file_compilations(fc);
    let mut ma_files = std::collections::BTreeMap::new();
    ma_files.insert(other_fid, other_comp.module.clone());
    ma_files.insert(consumer_fid, consumer_comp.module.clone());
    let mut ma_edges = std::collections::BTreeMap::new();
    ma_edges.insert(other_comp.module, Vec::new());
    ma_edges.insert(consumer_comp.module, Vec::new());
    let ma = vlie_salsa::ModuleAssignments::new(db.db_mut(), ma_files, ma_edges);
    db.db_mut().set_module_assignments(ma);

    let dog_tid = vlie_declaration_index::classpath_type_id(db.db(), "com.example", "Dog")
        .expect("Dog must exist in fixture jar");
    assert!(
        vlie_declaration_index::copies_differ(db.db(), dog_tid),
        "Dog's superclass Animal exists in workspace source, so copies_differ must keep per-compilation views"
    );
    assert_eq!(
        vlie_declaration_index::own_view_dependence(db.db(), dog_tid),
        vlie_declaration_index::ViewDependence::Compilation,
        "a walk from Dog resolves Animal by each compilation's own modules"
    );
    let super_in_consumer =
        superclass_from(db.db(), consumer_fid, dog_tid).expect("Dog must have superclass Animal");
    assert_eq!(
        super_in_consumer.origin(db.db()),
        DeclOrigin::Bytecode,
        "consumer compilation must resolve Dog's superclass Animal to Bytecode, not unrelated :other source"
    );

    let super_in_other =
        superclass_from(db.db(), other_fid, dog_tid).expect("Dog must have superclass Animal");
    assert_eq!(
        super_in_other.origin(db.db()),
        DeclOrigin::Source(other_fid),
        ":other compilation must unify Dog's superclass Animal with its own source Animal"
    );
}

/// A public class file named `internal_name` without members, which is an
/// interface when `interface` holds.
fn class_file(internal_name: &str, interface: bool) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut entry = vec![1, 0, s.len() as u8];
        entry.extend(s.as_bytes());
        entry
    };
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 5];
    out.extend(utf8(internal_name)); // #1
    out.extend([7, 0, 1]); // #2
    out.extend(utf8("java/lang/Object")); // #3
    out.extend([7, 0, 3]); // #4
    // ACC_PUBLIC with ACC_INTERFACE | ACC_ABSTRACT or ACC_SUPER.
    out.extend(if interface {
        [0x06, 0x01]
    } else {
        [0x00, 0x21]
    });
    // this_class #2, super_class #4, no interfaces, fields, methods or
    // attributes.
    out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
    out
}

fn jar_of(path: &std::path::Path, entry: &str, bytes: &[u8]) -> vlie_salsa::JarEntry {
    let mut jar = zip::ZipWriter::new(std::fs::File::create(path).expect("a new archive"));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    jar.start_file(entry, options).expect("a new entry");
    jar.write_all(bytes).expect("written bytes");
    jar.finish().expect("a finished archive");
    let hash = *vlie_runtime::hash_classpath_entry_cached(path)
        .expect("a readable archive")
        .as_bytes();
    vlie_salsa::JarEntry::new(path.to_path_buf(), hash)
}

#[test]
fn a_kotlin_supertype_is_a_class_or_an_interface_as_its_own_compilation_reads_it() {
    // `lib.T` is an interface in the archive the pool reads first and a
    // class in the one the compilation of `Reads` has. Only its kind tells
    // which clause of a Kotlin class names the superclass.
    let dir = tempfile::tempdir().unwrap();
    let interface = jar_of(
        &dir.path().join("interface.jar"),
        "lib/T.class",
        &class_file("lib/T", true),
    );
    let class = jar_of(
        &dir.path().join("class.jar"),
        "lib/T.class",
        &class_file("lib/T", false),
    );
    let mut db = TestDb::new();
    let classpath =
        vlie_salsa::ClasspathInput::new(db.db(), Arc::from([interface.clone(), class.clone()]));
    db.db_mut().set_classpath(classpath);
    let source =
        |name| format!("package app\ninterface {name}Marker\nclass {name} : {name}Marker, lib.T");
    let (_, reads) = db.add_kotlin(&source("Reads"));
    let (_, pool) = db.add_kotlin(&source("Pool"));
    db.seal_workspace();
    let id = |module: &str| vlie_salsa::CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let over = |jar: &vlie_salsa::JarEntry| vlie_salsa::Compilation {
        archives: Some(Arc::from([jar.path.clone()])),
        ..Default::default()
    };
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        [(reads, id("reads")), (pool, id("pool"))].into(),
        [(id("reads"), over(&class)), (id("pool"), over(&interface))].into(),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();
    let t = vlie_declaration_index::classpath_type_id(db, "lib", "T").unwrap();
    let (reads, pool) = (ty(db, "app", "Reads"), ty(db, "app", "Pool"));
    assert_eq!(resolved_superclass(db, reads), Some(t));
    assert_eq!(
        resolved_interfaces(db, reads).as_ref(),
        [ty(db, "app", "ReadsMarker")]
    );
    assert_ne!(resolved_superclass(db, pool), Some(t));
    assert_eq!(
        resolved_interfaces(db, pool).as_ref(),
        [ty(db, "app", "PoolMarker"), t]
    );
}

#[test]
fn a_kotlin_root_is_declared_for_a_compilation_without_the_standard_library() {
    // An archive the compilation does not read declares `kotlin.Any`.
    // A class whose root is the memberless model has members nobody can
    // list, so a missing one isn't reported as such.
    let dir = tempfile::tempdir().unwrap();
    let library = jar_of(
        &dir.path().join("library.jar"),
        "kotlin/Any.class",
        &class_file("kotlin/Any", false),
    );
    let mut db = TestDb::new();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([library]));
    db.db_mut().set_classpath(classpath);
    let (_, file) = db.add_kotlin("package app\nclass C");
    db.seal_workspace();
    let id = vlie_salsa::CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let without_archives = vlie_salsa::Compilation {
        archives: Some(Arc::from([])),
        ..Default::default()
    };
    let compilations = vlie_salsa::FileCompilations::new(
        db.db(),
        [(file, id.clone())].into(),
        [(id, without_archives)].into(),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();
    assert_eq!(
        vlie_declaration_index::resolve_type_id_from(db, file, "kotlin", "Any"),
        None
    );
    let root = resolved_superclass(db, ty(db, "app", "C")).unwrap();
    assert_eq!(root.origin(db), DeclOrigin::Bytecode);
    assert_eq!(root.fqn(db).display(), "kotlin.Any");
}
