// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Paired contract, multi-release, JDK module, and Salsa-invalidation tests
//! for [`ClasspathReader`].

use std::path::Path;
use std::sync::Arc;

use vlie_core::ContentHash;
use vlie_salsa::{
    ClasspathInput, ClasspathReader, InternedPath, JarEntry, PlatformArchive, TestDb, VlieDatabase,
};
use vlie_test_mocks::classpath::{
    ACC_PUBLIC, ClassFileBuilder, ClassSpec, MemoryClasspathReader, MethodSpec,
};

/// Minimal valid `module-info.class` with a single `Module` attribute naming `module_name`.
fn module_info_bytes(module_name: &str) -> Vec<u8> {
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 53, 0, 6];
    let utf8 = |buf: &mut Vec<u8>, s: &str| {
        buf.push(1);
        buf.extend((s.len() as u16).to_be_bytes());
        buf.extend(s.as_bytes());
    };
    utf8(&mut bytes, "module-info"); // 1
    bytes.extend([7, 0, 1]); // 2: this_class
    utf8(&mut bytes, "Module"); // 3
    utf8(&mut bytes, module_name); // 4
    bytes.extend([19, 0, 4]); // 5: CONSTANT_Module_info
    // access_flags (ACC_MODULE=0x8000), this_class=2, super=0, ifaces=0, fields=0, methods=0, attrs=1
    for word in [0x8000u16, 2, 0, 0, 0, 0, 1] {
        bytes.extend(word.to_be_bytes());
    }
    let mut module_attr = Vec::new();
    // module_name_index=5, module_flags=0, module_version_index=0,
    // requires=0, exports=0, opens=0, uses=0, provides=0
    for word in [5u16, 0, 0, 0, 0, 0, 0, 0] {
        module_attr.extend(word.to_be_bytes());
    }
    bytes.extend(3u16.to_be_bytes());
    bytes.extend((module_attr.len() as u32).to_be_bytes());
    bytes.extend(&module_attr);
    bytes
}

/// Shared contract for [`ClasspathReader`]: claimed archives list sorted
/// entries and return exact bytes, absent entries and unclaimed archives
/// return `None`, and `vlie-library-index` queries produce identical stubs,
/// class indexes, and service lists through both adapters.
fn assert_classpath_reader_contract(
    reader: Arc<dyn ClasspathReader>,
    archive: &Path,
    unclaimed: &Path,
    class_bytes: &[u8],
) {
    assert!(reader.list_entries(unclaimed).is_none());
    assert!(reader.read_entry(unclaimed, "demo/Sample.class").is_none());

    let entries = reader
        .list_entries(archive)
        .expect("claimed archive must list entries");
    assert_eq!(
        entries,
        vec![
            "META-INF/services/demo.Service".to_owned(),
            "demo/Sample.class".to_owned(),
        ]
    );
    assert_eq!(
        reader.read_entry(archive, "demo/Sample.class").as_deref(),
        Some(class_bytes)
    );
    assert!(reader.read_entry(archive, "demo/Missing.class").is_none());

    let mut db = TestDb::new();
    db.db_mut().set_classpath_reader(Some(reader));
    let jar_entry = JarEntry::new(
        archive.to_path_buf(),
        *ContentHash::of_bytes(class_bytes).as_bytes(),
    );
    let cp = ClasspathInput::new(db.db(), Arc::from([jar_entry.clone()]));
    db.db_mut().set_classpath(cp);

    let jar = jar_entry.jar_id(db.db());
    let index = vlie_library_index::jar_class_index(db.db(), jar);
    assert!(index.contains("demo.Sample"));
    let class_path = InternedPath::new(db.db(), smol_str::SmolStr::new_static("demo/Sample.class"));
    let stub = vlie_library_index::lookup_class_stub(db.db(), jar, class_path)
        .expect("stub decoded via ClasspathReader");
    assert_eq!(stub.fqn.as_str(), "demo.Sample");
    assert!(stub.members.iter().any(|m| m.name.as_str() == "ping"));
    let providers = vlie_library_index::service_providers(db.db(), jar, "demo.Service");
    assert_eq!(providers, vec![smol_str::SmolStr::new("demo.Sample")]);
}

#[test]
fn classpath_reader_contract_holds_for_memory_and_directory_adapter() {
    let methods = [MethodSpec::new("ping", "()I").access(ACC_PUBLIC)];
    let class_bytes = ClassFileBuilder::build(&ClassSpec::new("demo/Sample").methods(&methods));
    let service_bytes = b"# provider\ndemo.Sample\n".to_vec();

    // Pure in-memory substitute (zero disk I/O).
    let mem = Arc::new(MemoryClasspathReader::new());
    let mem_archive = Path::new("/vlie-memory-classpath/contract");
    mem.add_class(mem_archive, "demo/Sample", class_bytes.clone());
    mem.add_entry(
        mem_archive,
        "META-INF/services/demo.Service",
        service_bytes.clone(),
    );
    assert_classpath_reader_contract(
        mem,
        mem_archive,
        Path::new("/vlie-memory-classpath/unclaimed"),
        &class_bytes,
    );

    // Real filesystem directory adapter.
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("demo");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("Sample.class"), &class_bytes).unwrap();
    let svc_dir = dir.path().join("META-INF").join("services");
    std::fs::create_dir_all(&svc_dir).unwrap();
    std::fs::write(svc_dir.join("demo.Service"), &service_bytes).unwrap();
    assert_classpath_reader_contract(
        Arc::new(vlie_library_index::DirectoryClasspathReader),
        dir.path(),
        &dir.path().join("does-not-exist"),
        &class_bytes,
    );
}

#[test]
fn swapping_classpath_reader_invalidates_memoized_library_queries_and_handles_modules() {
    let v1_methods = [MethodSpec::new("v1Method", "()I").access(ACC_PUBLIC)];
    let v1_bytes = ClassFileBuilder::build(&ClassSpec::new("demo/Swap").methods(&v1_methods));
    let v2_methods = [MethodSpec::new("v2Method", "()I").access(ACC_PUBLIC)];
    let v2_bytes = ClassFileBuilder::build(&ClassSpec::new("demo/Swap").methods(&v2_methods));
    let extra_bytes = ClassFileBuilder::build(&ClassSpec::new("demo/Added"));

    let archive = Path::new("/vlie-memory-classpath/demo-lib-1.2.jar");
    let reader_v1 = Arc::new(MemoryClasspathReader::new());
    reader_v1.add_class(archive, "demo/Swap", v1_bytes);

    let mut db = TestDb::new();
    db.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader_v1) as Arc<dyn ClasspathReader>));
    // Keep the exact same JarEntry path and hash to prove Salsa invalidation
    // comes from `classpath_reader_epoch`, not from a JarId change.
    let jar_entry = JarEntry::new(archive.to_path_buf(), [7u8; 16]);
    let cp = ClasspathInput::new(db.db(), Arc::from([jar_entry.clone()]));
    db.db_mut().set_classpath(cp);

    {
        let jar = jar_entry.jar_id(db.db());
        let index1 = vlie_library_index::jar_class_index(db.db(), jar);
        assert!(index1.contains("demo.Swap"));
        assert!(!index1.contains("demo.Added"));

        let class_path =
            InternedPath::new(db.db(), smol_str::SmolStr::new_static("demo/Swap.class"));
        let stub1 = vlie_library_index::lookup_class_stub(db.db(), jar, class_path)
            .expect("v1 stub decoded");
        assert!(stub1.members.iter().any(|m| m.name.as_str() == "v1Method"));
        assert!(!stub1.members.iter().any(|m| m.name.as_str() == "v2Method"));

        // Automatic module name derives from the archive filename when no
        // `module-info.class` is present.
        let module = vlie_library_index::jar_module(db.db(), jar)
            .expect("automatic module name derived from archive filename");
        assert_eq!(module.name.as_str(), "demo.lib");
        assert!(module.descriptor.is_none());
    }

    // Swap in a second reader for the same JarId without changing ClasspathInput.
    let reader_v2 = Arc::new(MemoryClasspathReader::new());
    reader_v2.add_class(archive, "demo/Swap", v2_bytes);
    reader_v2.add_class(archive, "demo/Added", extra_bytes);
    db.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader_v2) as Arc<dyn ClasspathReader>));

    {
        let jar = jar_entry.jar_id(db.db());
        let index2 = vlie_library_index::jar_class_index(db.db(), jar);
        assert!(index2.contains("demo.Swap"));
        assert!(index2.contains("demo.Added"));
        let class_path =
            InternedPath::new(db.db(), smol_str::SmolStr::new_static("demo/Swap.class"));
        let stub2 = vlie_library_index::lookup_class_stub(db.db(), jar, class_path)
            .expect("v2 stub decoded after reader swap");
        assert!(stub2.members.iter().any(|m| m.name.as_str() == "v2Method"));
        assert!(!stub2.members.iter().any(|m| m.name.as_str() == "v1Method"));
    }

    // Rebuilding the database preserves the installed ClasspathReader and its epoch.
    let rebuilt = db.db().rebuild_into(VlieDatabase::new());
    {
        let jar = jar_entry.jar_id(&rebuilt);
        let rebuilt_index = vlie_library_index::jar_class_index(&rebuilt, jar);
        assert!(rebuilt_index.contains("demo.Swap"));
        assert!(rebuilt_index.contains("demo.Added"));
    }

    // Clearing the reader (`None`) invalidates memoized queries so virtual
    // archives no longer resolve.
    db.db_mut().set_classpath_reader(None);
    let jar = jar_entry.jar_id(db.db());
    let index3 = vlie_library_index::jar_class_index(db.db(), jar);
    assert!(!index3.contains("demo.Swap"));
    assert!(!index3.contains("demo.Added"));
}

#[test]
fn classpath_reader_supports_multi_release_archives_and_jdk_module_descriptors() {
    let base_methods = [MethodSpec::new("java17Api", "()I").access(ACC_PUBLIC)];
    let base_bytes = ClassFileBuilder::build(&ClassSpec::new("demo/Api").methods(&base_methods));
    let mr21_methods = [MethodSpec::new("java21Api", "()I").access(ACC_PUBLIC)];
    let mr21_bytes = ClassFileBuilder::build(&ClassSpec::new("demo/Api").methods(&mr21_methods));

    let mr_archive = Path::new("/vlie-memory-classpath/multi-release.jar");
    let jdk_modules_archive = Path::new("/vlie-memory-classpath/jdk/lib/modules");

    let reader_v1 = Arc::new(MemoryClasspathReader::new());
    reader_v1.add_entry(
        mr_archive,
        "META-INF/MANIFEST.MF",
        b"Manifest-Version: 1.0\nMulti-Release: true\nAutomatic-Module-Name: demo.mr\n".to_vec(),
    );
    reader_v1.add_class(mr_archive, "demo/Api", base_bytes);
    reader_v1.add_class(mr_archive, "META-INF/versions/21/demo/Api", mr21_bytes);
    reader_v1.add_entry(
        mr_archive,
        "META-INF/versions/21/module-info.class",
        module_info_bytes("demo.mr.v21"),
    );

    reader_v1.add_entry(
        jdk_modules_archive,
        "java.base/module-info.class",
        module_info_bytes("java.base"),
    );
    reader_v1.add_entry(
        jdk_modules_archive,
        "java.sql/module-info.class",
        module_info_bytes("java.sql"),
    );

    let mut db = TestDb::new();
    db.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader_v1) as Arc<dyn ClasspathReader>));

    let mr_hash = reader_v1.archive_hash(mr_archive);
    let mr_17 = JarEntry::at_release(mr_archive.to_path_buf(), mr_hash, 17);
    let mr_21 = JarEntry::at_release(mr_archive.to_path_buf(), mr_hash, 21);
    let jdk_entry = JarEntry::new(
        jdk_modules_archive.to_path_buf(),
        reader_v1.archive_hash(jdk_modules_archive),
    );
    let cp = ClasspathInput::new(
        db.db(),
        Arc::from([mr_17.clone(), mr_21.clone(), jdk_entry.clone()]),
    );
    db.db_mut().set_classpath(cp);

    {
        // Same-path multi-release class & module resolution: release 17 reads
        // base `demo/Api.class` and manifest `Automatic-Module-Name`, while
        // release 21 reads `META-INF/versions/21/demo/Api.class` and explicit
        // `META-INF/versions/21/module-info.class`.
        let j17 = mr_17.jar_id(db.db());
        let idx17 = vlie_library_index::jar_class_index(db.db(), j17);
        let entry17 = idx17
            .class_path_for("demo.Api")
            .expect("demo.Api in release 17");
        assert_eq!(entry17, "demo/Api.class");
        let stub17 = vlie_library_index::lookup_class_stub(
            db.db(),
            j17,
            InternedPath::new(db.db(), smol_str::SmolStr::new(entry17)),
        )
        .expect("stub 17");
        assert!(
            stub17
                .members
                .iter()
                .any(|m| m.name.as_str() == "java17Api")
        );
        assert!(
            !stub17
                .members
                .iter()
                .any(|m| m.name.as_str() == "java21Api")
        );
        let mod17 = vlie_library_index::jar_module(db.db(), j17).expect("mod 17");
        assert_eq!(mod17.name.as_str(), "demo.mr");
        assert!(mod17.descriptor.is_none());

        let j21 = mr_21.jar_id(db.db());
        let idx21 = vlie_library_index::jar_class_index(db.db(), j21);
        let entry21 = idx21
            .class_path_for("demo.Api")
            .expect("demo.Api in release 21");
        assert_eq!(entry21, "META-INF/versions/21/demo/Api.class");
        let stub21 = vlie_library_index::lookup_class_stub(
            db.db(),
            j21,
            InternedPath::new(db.db(), smol_str::SmolStr::new(entry21)),
        )
        .expect("stub 21");
        assert!(
            stub21
                .members
                .iter()
                .any(|m| m.name.as_str() == "java21Api")
        );
        assert!(
            !stub21
                .members
                .iter()
                .any(|m| m.name.as_str() == "java17Api")
        );
        let mod21 = vlie_library_index::jar_module(db.db(), j21).expect("mod 21");
        assert_eq!(mod21.name.as_str(), "demo.mr.v21");
        assert!(mod21.descriptor.is_some());

        // JDK module descriptors resolve through ClasspathReader and via platform selection.
        let platform = PlatformArchive {
            path: jdk_modules_archive.to_path_buf(),
            release: None,
        };
        let jdk_jar = vlie_library_index::jdk_module_archive_for_platform(db.db(), &platform, None)
            .expect("jdk module archive");
        let mods = vlie_library_index::jdk_module_descriptors_for_archive(db.db(), jdk_jar);
        let names: Vec<&str> = mods.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["java.base", "java.sql"]);
    }

    // Swapping the reader invalidates `jdk_module_descriptors_for_archive` without changing `JarId`.
    let reader_v2 = Arc::new(MemoryClasspathReader::new());
    reader_v2.add_entry(
        jdk_modules_archive,
        "java.base/module-info.class",
        module_info_bytes("java.base"),
    );
    reader_v2.add_entry(
        jdk_modules_archive,
        "java.net.http/module-info.class",
        module_info_bytes("java.net.http"),
    );
    db.db_mut()
        .set_classpath_reader(Some(Arc::clone(&reader_v2) as Arc<dyn ClasspathReader>));

    let jdk_jar = jdk_entry.jar_id(db.db());
    let mods2 = vlie_library_index::jdk_module_descriptors_for_archive(db.db(), jdk_jar);
    let names2: Vec<&str> = mods2.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names2, vec!["java.base", "java.net.http"]);
}
