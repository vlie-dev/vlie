// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::fs::File;
use std::path::Path;
use vlie_library_index::{jar_class_index, jdk_release_view, lookup_class_stub, service_providers};
use vlie_salsa::InternedPath;

/// A classpath entry may be a *directory* of `.class` files, not only a
/// JAR — Gradle puts a version catalog's generated accessors in one with
/// no JAR anywhere, which is how mockito's `LibrariesForLibs` import read
/// as "not on the classpath". `a/b/C.class` indexes as the FQN `a.b.C`,
/// exactly as the equivalent ZIP entry name would.
#[test]
fn a_class_directory_indexes_by_fqn() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("org/gradle/accessors/dm")).unwrap();
    std::fs::write(
        root.join("org/gradle/accessors/dm/LibrariesForLibs.class"),
        b"\xca\xfe\xba\xbe",
    )
    .unwrap();
    std::fs::write(root.join("org/gradle/accessors/dm/notes.txt"), b"ignored").unwrap();

    let db = vlie_salsa::VlieDatabase::new();
    let index = jar_class_index(
        &db,
        vlie_salsa::JarEntry::new(root.to_owned(), [0; 16]).jar_id(&db),
    );
    assert_eq!(
        index.class_path_for("org.gradle.accessors.dm.LibrariesForLibs"),
        Some("org/gradle/accessors/dm/LibrariesForLibs.class"),
        "a nested class file must index under its dotted FQN"
    );
    assert_eq!(index.len(), 1, "non-class files must not be indexed");
}

#[test]
fn directory_service_changes_select_a_new_jar_identity() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("A.class"), b"class").unwrap();
    let db = vlie_salsa::VlieDatabase::new();
    let hash = || {
        *vlie_runtime::hash_classpath_entry_cached(root)
            .unwrap()
            .as_bytes()
    };
    let providers = |hash| {
        let jar = vlie_salsa::JarEntry::new(root.to_owned(), hash).jar_id(&db);
        service_providers(&db, jar, "p.Svc")
    };
    let initial = hash();
    assert!(providers(initial).is_empty());
    let services = root.join("META-INF/services");
    std::fs::create_dir_all(&services).unwrap();
    let descriptor = services.join("p.Svc");
    std::fs::write(&descriptor, "p.One\n").unwrap();
    let first = hash();
    assert_ne!(initial, first);
    assert_eq!(providers(first), [SmolStr::new("p.One")]);
    let modified = descriptor.metadata().unwrap().modified().unwrap();
    std::fs::write(&descriptor, "p.Two\n").unwrap();
    File::options()
        .write(true)
        .open(&descriptor)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let second = hash();
    assert_ne!(first, second);
    assert_eq!(providers(second), [SmolStr::new("p.Two")]);
    assert_eq!(
        jar_class_index(
            &db,
            vlie_salsa::JarEntry::new(root.to_owned(), second).jar_id(&db)
        )
        .len(),
        1
    );
    std::fs::remove_file(descriptor).unwrap();
    assert_eq!(initial, hash());
    assert!(providers(hash()).is_empty());
}

/// BUG-1011: synthetic `.sig` entries in `ct.sym` carry the host JDK's
/// class-file major version even for historical releases; loading one must
/// clear `read_notes.major`/`minor` so an older toolchain JDK's
/// `java_compiler` does not reject it as `J06009`.
#[test]
fn ct_sym_stubs_clear_host_class_file_version() {
    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let Some(ct_sym) = jdk_release_view(&image, 8) else {
        vlie_test_support::lacks("a JDK whose ct.sym serves release 8", false);
        return;
    };
    let db = vlie_salsa::VlieDatabase::new();
    let jar = vlie_salsa::JarEntry::at_release(ct_sym.clone(), [0; 16], 8).jar_id(&db);
    let index = jar_class_index(&db, jar);
    let class_path = index
        .class_path_for("java.lang.String")
        .expect("release 8 ct.sym holds java.lang.String");
    let stub = lookup_class_stub(&db, jar, InternedPath::new(&db, SmolStr::from(class_path)))
        .expect("parse java.lang.String from ct.sym");
    assert_eq!((stub.read_notes.major, stub.read_notes.minor), (0, 0));
    let jdk8 = vlie_core::TargetVersions {
        java: vlie_core::JavaVersion(8),
        java_compiler: vlie_core::JavaVersion(8),
        ..vlie_core::TargetVersions::default()
    };
    assert_eq!(stub.rejected_at(&jdk8), None);
}

#[test]
fn release_signatures_preserve_native_handle_methods_only() {
    let Some(ct_sym) = vlie_binary_archives::detect_jdk()
        .path()
        .and_then(|image| jdk_release_view(image, 8))
    else {
        vlie_test_support::lacks("a JDK whose ct.sym serves release 8", false);
        return;
    };
    let db = vlie_salsa::VlieDatabase::new();
    let jar = vlie_salsa::JarEntry::at_release(ct_sym.clone(), [0; 16], 8).jar_id(&db);
    let index = jar_class_index(&db, jar);
    let path = index
        .class_path_for("java.lang.invoke.MethodHandle")
        .unwrap();
    let stub = lookup_class_stub(&db, jar, InternedPath::new(&db, SmolStr::from(path))).unwrap();
    let mut names: Vec<_> = stub
        .members
        .iter()
        .filter(|m| m.polymorphic_signature)
        .map(|m| m.name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["invoke", "invokeExact"]);
}

/// The directory's own mtime only moves when an entry is added or removed,
/// so the fingerprint has to digest the tree — or a cached index survives
/// a rebuild that changed a class in place.
#[test]
fn a_class_directorys_fingerprint_follows_its_contents() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("a")).unwrap();
    let class = root.join("a/B.class");
    std::fs::write(&class, b"\xca\xfe\xba\xbe").unwrap();
    let before = vlie_runtime::hash_classpath_entry_cached(root).unwrap();

    std::fs::write(&class, b"\xca\xfe\xba\xbe\x00\x00\x00\x00").unwrap();
    assert_ne!(
        before,
        vlie_runtime::hash_classpath_entry_cached(root).unwrap(),
        "a changed class file must change the directory's fingerprint"
    );
}

/// REQ-3108: a class directory that has no hash is read again by the next
/// database, because its own times don't move when a class deeper in it
/// comes or goes.
#[test]
fn a_class_directory_without_a_hash_is_not_remembered() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("a/b")).unwrap();
    let classes = || {
        let db = vlie_salsa::VlieDatabase::new();
        let entry = vlie_salsa::JarEntry::new(tmp.path().to_path_buf(), [0; 16]);
        let classpath = vlie_salsa::ClasspathInput::new(&db, std::sync::Arc::from([entry]));
        vlie_library_index::classpath_class_index(&db, classpath).len()
    };
    for (count, class) in ["C", "D"].into_iter().enumerate() {
        assert_eq!(classes(), count);
        let file = tmp.path().join(format!("a/b/{class}.class"));
        std::fs::write(file, b"\xca\xfe\xba\xbe").unwrap();
    }
    assert_eq!(classes(), 2);
}

#[test]
fn default_cache_dir_with_project() {
    let dir = vlie_library_index::default_cache_dir(Some(Path::new("/my/project")));
    assert!(
        dir.as_os_str()
            .to_string_lossy()
            .contains(".vlie/cache/stubs")
    );
}
