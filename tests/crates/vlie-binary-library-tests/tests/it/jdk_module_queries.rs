// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use std::fs::File;
use std::io::{BufReader, Read};
use std::sync::Arc;
use vlie_binary_archives::ModuleDescriptor;
use vlie_binary_archives::module_descriptor::decode_jdk_descriptors;
use vlie_library_index::{
    jdk_module_archive_for_file, jdk_module_descriptors_for_file,
    jdk_module_descriptors_for_release, jdk_release_view,
};
use vlie_salsa::JarEntry;

/// ADR-0410 outcome 2: `java.se` requires `java.sql` transitively, and
/// `java.sql` requires `java.xml` transitively and exports `java.sql`.
#[test]
fn reads_transitive_requires_and_exports_of_jdk_descriptors() {
    let vlie_binary_archives::JdkSource::JImage { path } = vlie_binary_archives::detect_jdk()
    else {
        return;
    };
    let descriptors = decode_jdk_descriptors(&path, None, [0; 16]).descriptors;
    let find = |name: &str| descriptors.iter().find(|d| d.name == name);
    let se = find("java.se").expect("java.se descriptor");
    assert!(
        se.requires
            .iter()
            .any(|r| r.name == "java.sql" && r.transitive)
    );
    let sql = find("java.sql").expect("java.sql descriptor");
    assert!(
        sql.requires
            .iter()
            .any(|r| r.name == "java.xml" && r.transitive)
    );
    assert!(
        sql.exports
            .iter()
            .any(|e| e.package == "java.sql" && e.targets.is_empty())
    );
    assert!(sql.packages.iter().any(|p| p == "java.sql"));
}

/// The run-time image keeps an incubator module out of the default
/// roots through `ModuleResolution`, which `ct.sym` drops for its JDK's
/// own release and keeps for older ones, and `ct.sym` marks
/// `jdk.jsobject` deprecated for removal at release 25.
#[test]
fn descriptors_keep_resolution_flags_and_deprecation() {
    let vlie_binary_archives::JdkSource::JImage { path } = vlie_binary_archives::detect_jdk()
    else {
        return;
    };
    let image = decode_jdk_descriptors(&path, None, [0; 16]).descriptors;
    let find = |all: &[ModuleDescriptor], name: &str| all.iter().find(|d| d.name == name).cloned();
    if let Some(vector) = find(&image, "jdk.incubator.vector") {
        assert!(vector.not_resolved_by_default);
    }
    let base = find(&image, "java.base").expect("java.base descriptor");
    assert!(!base.not_resolved_by_default);
    assert_eq!(
        base.deprecation,
        vlie_binary_declarations::Deprecation::None
    );
    let Some(ct_sym) = jdk_release_view(&path, 25) else {
        return;
    };
    let at_25 = decode_jdk_descriptors(&ct_sym, Some(25), [0; 16]).descriptors;
    if let Some(ct_sym) = jdk_release_view(&path, 27) {
        let at_27 = decode_jdk_descriptors(&ct_sym, Some(27), [0; 16]).descriptors;
        if let Some(vector) = find(&at_27, "jdk.incubator.vector") {
            assert!(!vector.not_resolved_by_default);
        }
        if let Some(vector) = find(&at_25, "jdk.incubator.vector") {
            assert!(vector.not_resolved_by_default);
        }
    }
    let jsobject = find(&at_25, "jdk.jsobject").expect("jdk.jsobject at release 25");
    assert_eq!(
        jsobject.deprecation,
        vlie_binary_declarations::Deprecation::ForRemoval
    );
}

/// A `ct.sym` descriptor carries no `ModulePackages` attribute, so its
/// packages come from the module's class entries at the release.
#[test]
fn ct_sym_descriptors_know_their_packages() {
    let vlie_binary_archives::JdkSource::JImage { path } = vlie_binary_archives::detect_jdk()
    else {
        return;
    };
    let Some(ct_sym) = jdk_release_view(&path, 25) else {
        return;
    };
    let decoded = decode_jdk_descriptors(&ct_sym, Some(25), [0; 16]);
    assert!(decoded.complete);
    assert!(
        decoded
            .descriptors
            .iter()
            .all(|module| vlie_salsa::is_java_name(&module.name))
    );
    assert_eq!(
        decoded
            .identity
            .as_ref()
            .map(|identity| *identity.as_bytes()),
        Some(vlie_binary_archives::archive_version_fingerprint(&ct_sym))
    );
    let descriptors = decoded.descriptors;
    let sql = descriptors
        .iter()
        .find(|d| d.name == "java.sql")
        .expect("java.sql descriptor");
    assert!(sql.packages.iter().any(|p| p == "java.sql"));
    assert!(!sql.packages.iter().any(|p| p == "java.lang"));
}

/// `ct.sym` names the preview annotation
/// `jdk.internal.PreviewFeature+Annotation`; release 25 previews
/// `StructuredTaskScope` (JEP 505).
#[test]
fn ct_sym_class_marked_preview_is_a_preview_api() {
    let vlie_binary_archives::JdkSource::JImage { path } = vlie_binary_archives::detect_jdk()
    else {
        return;
    };
    let Some(ct_sym) = jdk_release_view(&path, 25) else {
        return;
    };
    let file = File::open(&ct_sym).expect("open ct.sym");
    let mut archive = zip::ZipArchive::new(BufReader::new(file)).expect("read ct.sym");
    let mut entry = archive
        .by_name("P/java.base/java/util/concurrent/StructuredTaskScope.sig")
        .expect("StructuredTaskScope at release 25");
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).expect("read entry");
    let stub = vlie_class_file::parse_class_from_bytes(&bytes).expect("parse");
    assert_eq!(stub.preview, vlie_binary_declarations::PreviewApi::Preview);
}

#[test]
fn module_identity_matches_the_unique_release_directory() {
    use std::io::Write;
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("ct.sym");
    for (other, count, complete) in [
        ("P/wrong/module-info.sig", 1, false),
        ("OP/api/module-info.sig", 0, false),
        ("O/api/module-info.sig", 1, true),
    ] {
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for name in ["P/api/module-info.sig", other] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(include_bytes!("../fixtures/modules/api/module-info.class"))
                .unwrap();
        }
        zip.finish().unwrap();
        let decoded = decode_jdk_descriptors(&path, Some(25), [0; 16]);
        assert_eq!(
            (decoded.descriptors.len(), decoded.complete),
            (count, complete),
            "{other}"
        );
    }
}

/// A JDK replaced in place keeps its path, and the classpath pool records
/// it with a new hash, so the descriptor query runs again rather than
/// serving the replaced JDK's descriptors; an unchanged pool reuses them.
#[test]
fn a_jdk_replaced_in_place_reruns_the_descriptor_query() {
    use salsa::Setter;
    use vlie_core::Language;
    use vlie_salsa::ClasspathInput;
    use vlie_test_mocks::TestDb;

    let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (_, file) = db.add_file_at("A.java", "class A {}\n", Language::Java);
    let image = std::path::PathBuf::from("/replaced-jdk/lib/modules");
    let classpath =
        ClasspathInput::new(db.db(), Arc::from([JarEntry::new(image.clone(), [1; 16])]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let executions = |logs: &Mutex<Option<Vec<String>>>| {
        logs.lock()
            .replace(Vec::new())
            .unwrap_or_default()
            .iter()
            .filter(|event| event.contains("jdk_module_descriptors_for_archive"))
            .count()
    };

    *logs.lock() = Some(Vec::new());
    jdk_module_descriptors_for_file(db.db(), file);
    assert_eq!(executions(&logs), 1, "the first read decodes the archive");
    jdk_module_descriptors_for_file(db.db(), file);
    assert_eq!(executions(&logs), 0, "an unchanged pool reuses the memo");

    classpath
        .set_jars(db.db_mut())
        .to(Arc::from([JarEntry::new(image, [2; 16])]));
    jdk_module_descriptors_for_file(db.db(), file);
    assert_eq!(
        executions(&logs),
        1,
        "a new archive hash must read the descriptors again"
    );
}

/// A `ct.sym` replaced in place beside an unchanged runtime image gets a
/// new hash in the pool, and the descriptor key is the `ct.sym`'s own
/// pool entry, so the descriptors of its release are read again.
#[test]
fn a_ct_sym_replaced_beside_an_unchanged_image_reruns_the_descriptor_query() {
    use salsa::Setter;
    use std::collections::BTreeMap;
    use vlie_core::{JavaVersion, Language, TargetVersions};
    use vlie_salsa::{ClasspathInput, LanguageVersions};
    use vlie_test_mocks::TestDb;

    let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (_, file) = db.add_file_at("A.java", "class A {}\n", Language::Java);
    let image = JarEntry::new("/replaced-ct-sym/lib/modules".into(), [1; 16]);
    let ct_sym = |hash| JarEntry::at_release("/replaced-ct-sym/lib/ct.sym".into(), hash, 17);
    let classpath = ClasspathInput::new(db.db(), Arc::from([image.clone(), ct_sym([5; 16])]));
    db.db_mut().set_classpath(classpath);
    let at_17 = TargetVersions {
        java: JavaVersion(17),
        java_release: true,
        ..TargetVersions::default()
    };
    let versions = LanguageVersions::new(
        db.db(),
        BTreeMap::from([(file, at_17)]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(versions);
    db.seal_workspace();
    let executions = |logs: &Mutex<Option<Vec<String>>>| {
        logs.lock()
            .replace(Vec::new())
            .unwrap_or_default()
            .iter()
            .filter(|event| event.contains("jdk_module_descriptors_for_archive"))
            .count()
    };

    *logs.lock() = Some(Vec::new());
    let key = jdk_module_archive_for_file(db.db(), file).expect("ct.sym at 17");
    assert_eq!(
        key.hash(db.db()),
        [5; 16],
        "the key is the ct.sym's own entry"
    );
    jdk_module_descriptors_for_file(db.db(), file);
    assert_eq!(executions(&logs), 1);

    classpath
        .set_jars(db.db_mut())
        .to(Arc::from([image, ct_sym([6; 16])]));
    let key = jdk_module_archive_for_file(db.db(), file).expect("ct.sym at 17");
    assert_eq!(key.hash(db.db()), [6; 16]);
    jdk_module_descriptors_for_file(db.db(), file);
    assert_eq!(
        executions(&logs),
        1,
        "a replaced ct.sym must read its descriptors again"
    );
}

/// Per-file `--release` selection returns the `ct.sym` descriptors for
/// that compilation's release (and empty below Java 9), while mutating the
/// `LanguageVersions` Salsa input invalidates and serves the updated
/// release view.
#[test]
fn selects_jdk_module_descriptors_per_file_release_and_platform() {
    use salsa::Setter;
    use std::collections::BTreeMap;
    use vlie_core::{JavaVersion, Language, TargetVersions};
    use vlie_salsa::{ClasspathInput, JarEntry, LanguageVersions};
    use vlie_test_mocks::TestDb;

    let vlie_binary_archives::JdkSource::JImage { path } = vlie_binary_archives::detect_jdk()
    else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if jdk_release_view(&path, 17).is_none() || jdk_release_view(&path, 25).is_none() {
        vlie_test_support::lacks("ct.sym serving releases 17 and 25", false);
        return;
    }

    let mut db = TestDb::new();
    let (_, f_rel17) = db.add_file_at("rel17/A.java", "class A {}\n", Language::Java);
    let (_, f_rel25) = db.add_file_at("rel25/B.java", "class B {}\n", Language::Java);
    let (_, f_rel8) = db.add_file_at("rel8/C.java", "class C {}\n", Language::Java);
    let (_, f_image) = db.add_file_at("img/D.java", "class D {}\n", Language::Java);

    // The pool holds the runtime image and, as the bootstrap adds it for
    // each release a compilation names, `ct.sym` at 17 and 25.
    let jdk_entry = JarEntry::new(
        path.clone(),
        vlie_binary_archives::archive_version_fingerprint(&path),
    );
    let ct_sym = jdk_release_view(&path, 25).expect("ct.sym at 25");
    let ct_sym_hash = vlie_binary_archives::archive_version_fingerprint(&ct_sym);
    let cp = ClasspathInput::new(
        db.db(),
        Arc::from([
            jdk_entry,
            JarEntry::at_release(ct_sym.clone(), ct_sym_hash, 17),
            JarEntry::at_release(ct_sym, ct_sym_hash, 25),
        ]),
    );
    db.db_mut().set_classpath(cp);

    let rel_ver = |v: u8| TargetVersions {
        java: JavaVersion(v),
        java_release: true,
        ..TargetVersions::default()
    };
    let versions = LanguageVersions::new(
        db.db(),
        BTreeMap::from([
            (f_rel17, rel_ver(17)),
            (f_rel25, rel_ver(25)),
            (f_rel8, rel_ver(8)),
        ]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(versions);
    db.seal_workspace();

    let d17 = jdk_module_descriptors_for_file(db.db(), f_rel17);
    let d25 = jdk_module_descriptors_for_file(db.db(), f_rel25);
    let d8 = jdk_module_descriptors_for_file(db.db(), f_rel8);
    let d_img = jdk_module_descriptors_for_file(db.db(), f_image);
    assert!(Arc::ptr_eq(
        &d17,
        &jdk_module_descriptors_for_release(db.db(), Some(17))
    ));

    let base_exports = |all: &[ModuleDescriptor], pkg: &str| {
        all.iter()
            .find(|m| m.name == "java.base")
            .is_some_and(|m| m.exports.iter().any(|e| e.package == pkg))
    };
    // `java.lang.foreign` became final in Java 22, so release 17 lacks it
    // while release 25 exports it.
    assert!(!base_exports(&d17, "java.lang.foreign"));
    assert!(base_exports(&d25, "java.lang.foreign"));
    assert!(d8.is_empty(), "Java 8 has no JPMS modules");

    // Runtime image retains `DO_NOT_RESOLVE_BY_DEFAULT` on incubator
    // modules, whereas `ct.sym` drops `ModuleResolution` for its own
    // release.
    if let Some(vec_img) = d_img.iter().find(|m| m.name == "jdk.incubator.vector") {
        assert!(vec_img.not_resolved_by_default);
    }

    // Mutating `LanguageVersions` from release 17 to release 25 must
    // invalidate and return the release 25 descriptors.
    versions.set_overrides(db.db_mut()).to(BTreeMap::from([
        (f_rel17, rel_ver(25)),
        (f_rel25, rel_ver(25)),
        (f_rel8, rel_ver(8)),
    ]));
    let d17_updated = jdk_module_descriptors_for_file(db.db(), f_rel17);
    assert!(base_exports(&d17_updated, "java.lang.foreign"));
}
