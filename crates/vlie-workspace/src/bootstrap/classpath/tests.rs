// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::bootstrap::test_support::{java_module, module_with_roots, project};
use vlie_salsa::VlieDatabase;

#[test]
fn applying_a_replaced_archive_evicts_its_old_classpath_entries() {
    use vlie_store::{Store, Table};
    let root = tempfile::tempdir().unwrap();
    let jar = root.path().join("dependency.jar");
    let shared_cache_dir = root.path().join("shared-cache");
    let apply = |bytes: &[u8]| {
        std::fs::write(&jar, bytes).unwrap();
        let hash = compute_file_hash(&jar);
        let mut db = VlieDatabase::new();
        let warnings = apply_classpath(
            &mut db,
            ClasspathScan::reconciled(
                vec![JarEntry::new(jar.clone(), hash)],
                Vec::new(),
                &[root.path().into()],
                &shared_cache_dir,
            ),
        );
        assert!(warnings.is_empty());
        hash
    };
    // The fixture owns both the archive and its shared cache, so a peer's
    // write lock cannot turn reconciliation into a read-only scan.
    let old = apply(b"archive a");
    let store = Store::shared(&shared_cache_dir).unwrap();
    let key = vlie_store::archive_key(&old, "p/A.class");
    store
        .write(|w| {
            w.put(
                Table::DeclIndex,
                &old,
                &vlie_stubs::JarClassIndex::default(),
            )?;
            w.put(
                Table::Stubs,
                &key,
                &vlie_stubs::ClassStub::new("p.A".into()),
            )
        })
        .unwrap();
    let present = || {
        store.present_masks(
            &[old.to_vec(), key.clone()],
            &[Table::Stubs, Table::DeclIndex],
        )
    };
    assert_eq!(present(), [Table::DeclIndex.bit(), Table::Stubs.bit()]);
    assert_ne!(apply(b"archive b"), old);
    assert_eq!(present(), [0, 0]);
}

/// REQ-9471: a compilation whose toolchain JDK has an image Vlie can't
/// read compiles against the detected JDK's view at its level, never
/// against the unreadable image as an empty platform.
#[test]
fn an_unreadable_toolchain_image_falls_back_to_the_detected_jdk() {
    let detected = platform_view(Some(11));
    if vlie_common::testing::lacks("a JDK (JAVA_HOME)", detected.is_some()) {
        return;
    }
    let (view, view_release) = detected.unwrap();
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Main.java"), "class Main {}").unwrap();
    // A feature version no detected JDK has, so the toolchain's own
    // image is the one its compilation would read.
    let home = tmp.path().join("jdk-99");
    std::fs::create_dir_all(home.join("lib")).unwrap();
    std::fs::write(home.join("release"), "JAVA_VERSION=\"99\"\n").unwrap();
    let image = home.join("lib/modules");
    std::fs::write(&image, b"not a runtime image").unwrap();
    let config = vlie_project::ProjectConfig {
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: Some("maven".to_string()),
        modules: vec![vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![vlie_project::sync::SourceRootConfig {
                path: "src/main/java".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: vec![vlie_project::sync::CompilationConfig {
                name: "main".to_string(),
                source_roots: vec!["src/main/java".to_string()],
                scopes: vec!["main".to_string()],
                depends_on: Vec::new(),
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_module_compilations: Vec::new(),
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release: None,
                java_source: Some(11),
                java_compiler_args: None,
                java_compiler_command_line: false,
                java_home: Some(home.to_string_lossy().into_owned()),
                java_output: None,
                other_outputs: Vec::new(),
                classpath: Vec::new(),
                source_filter: None,
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            }],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };
    vlie_project::write_project_config(tmp.path(), &config).unwrap();

    let check = |reason: &str| {
        let scan = scan_classpath(&[tmp.path().to_path_buf()]);
        assert!(
            scan.0.iter().all(|jar| jar.path != image),
            "the unreadable image joined the classpath"
        );
        assert!(
            scan.0
                .iter()
                .any(|jar| jar.path == view && jar.release == view_release),
            "the detected JDK's view at 11 is missing from the classpath"
        );
        let [ClasspathWarning::UnreadableToolchain(warning)] = scan.1.as_slice() else {
            panic!("one warning for the toolchain JDK, got {:?}", scan.1);
        };
        assert_eq!(warning.home, home);
        assert!(warning.reason.contains(reason), "{warning}");
        assert!(warning.to_string().contains("vlie sync --resync"));

        let modules = resolve_synced_modules(tmp.path()).expect("the synced module");
        assert_eq!(
            modules[0].compilations["main"].platform,
            Some(vlie_salsa::PlatformArchive {
                path: view.clone(),
                release: view_release,
            })
        );
    };
    check("isn't a jimage runtime image");

    // A corrupt image still needs checking without a release file.
    std::fs::remove_file(home.join("release")).unwrap();
    check("isn't a jimage runtime image");

    // An uninstalled toolchain must have the same fallback and a warning.
    std::fs::remove_dir_all(&home).unwrap();
    check("lib/modules");
}

/// Confirms `bootstrap_classpath` adds a `kotlin-stdlib*.jar` entry when one is
/// discoverable on this host. Skips locally, and fails on CI, when no stdlib
/// is found.
#[test]
fn bootstrap_classpath_includes_kotlin_stdlib_when_available() {
    let Some(stdlib_path) = vlie_stubs::detect_kotlin_stdlib() else {
        vlie_common::testing::lacks("the Kotlin standard library jar", false);
        return;
    };

    let tmp = tempfile::TempDir::new().unwrap();
    let mut db = VlieDatabase::new();
    let warnings = bootstrap_classpath(&mut db, tmp.path());
    assert!(warnings.is_empty(), "{warnings:?}");

    let classpath = db.classpath().expect("classpath should be set");
    assert!(
        classpath
            .jars(&db)
            .iter()
            .any(|jar| jar.path == stdlib_path),
        "expected classpath to include the detected kotlin-stdlib jar at {stdlib_path:?}"
    );
    assert_eq!(
        db.availability(),
        vlie_salsa::AvailabilityLevel::FullSemantic
    );
}

#[test]
fn multi_release_dependencies_follow_each_compiler_and_share_plain_jars() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut modules = Vec::new();
    let mut deps = Vec::new();
    for (name, mr) in [("socket.jar", true), ("plain.jar", false)] {
        let path = root.join(name);
        let mut jar = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        jar.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        writeln!(jar, "Manifest-Version: 1.0\nMulti-Release: {mr}\n").unwrap();
        for (prefix, major) in [
            ("", 51),
            ("META-INF/versions/16/", 60),
            ("META-INF/versions/26/", 70),
        ] {
            jar.start_file(format!("{prefix}p/Socket.class"), opts)
                .unwrap();
            jar.write_all(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, major])
                .unwrap();
        }
        jar.finish().unwrap();
        deps.push(vlie_project::sync::DependencyConfig {
            id: name.into(),
            group: "g".into(),
            artifact: name.into(),
            version: "1".into(),
            path: path.to_string_lossy().into_owned(),
            scope: "compile".into(),
            classifier: None,
            source_path: None,
            direct: true,
        });
    }
    for (name, release, feature) in [
        ("legacy", None, 8),
        ("modern", Some(17), 25),
        ("current", None, 25),
        ("shared", Some(17), 17),
    ] {
        let mut module = java_module(name, release, Some(8));
        let home = root.join(name);
        std::fs::create_dir_all(home.join("src/main/java")).unwrap();
        std::fs::write(home.join("release"), format!("JAVA_VERSION=\"{feature}\"")).unwrap();
        module.dependencies.clone_from(&deps);
        module.compilations = module.effective_compilations();
        module.compilations[0].java_home = Some(home.to_string_lossy().into_owned());
        modules.push(module);
    }
    vlie_project::write_project_config(root, &project(modules)).unwrap();
    let scan = scan_classpath(&[root.to_path_buf()]);
    let releases = |name: &str| {
        scan.0
            .iter()
            .filter(|j| j.path == root.join(name))
            .map(|j| j.release)
            .collect::<Vec<_>>()
    };
    assert_eq!(releases("socket.jar"), [Some(8), Some(17), Some(25)]);
    assert_eq!(releases("plain.jar"), [None]);
    let mut db = VlieDatabase::new();
    bootstrap_workspace(&mut db, &mut Vfs::new(), root);
    let fc = db.file_compilations().unwrap();
    assert_eq!(fc.compilations(&db).len(), 4);
    for (id, compilation) in fc.compilations(&db) {
        assert!(
            compilation
                .archives
                .as_ref()
                .unwrap()
                .contains(&root.join("socket.jar"))
        );
        let release = fc.jar_releases(&db)[id];
        let mut reader = vlie_stubs::JarReader::from_path(&root.join("socket.jar")).unwrap();
        let entry = &reader.class_entries(Some(release)).unwrap()[0];
        let bytes = reader.read_class_bytes(&entry.1).unwrap();
        assert_eq!(bytes[7], if id.module == "legacy" { 51 } else { 60 });
    }
}

/// REQ-3121: the classpath lists the JDK's platform archives first, the
/// Kotlin stdlib next and the dependencies after them in a
/// stable order, which is the order the prefetch warms them in.
#[test]
fn scan_classpath_lists_platform_then_stdlib_then_dependencies_in_order() {
    let root = tempfile::TempDir::new().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let dependencies: Vec<PathBuf> = [
        "stdlib-slice.jar",
        "java-fixtures.jar",
        "kotlin-fixtures.jar",
    ]
    .into_iter()
    .map(|name| {
        let copy = root.path().join(format!("dep-{name}"));
        std::fs::copy(fixtures.join(name), &copy).unwrap();
        copy
    })
    .collect();
    let mut module = module_with_roots("a", &[], &[]);
    module.dependencies = dependencies
        .iter()
        .map(|path| vlie_project::sync::DependencyConfig {
            id: path.to_string_lossy().into_owned(),
            group: "g".into(),
            artifact: "a".into(),
            version: "1".into(),
            classifier: None,
            path: path.to_string_lossy().into_owned(),
            source_path: None,
            scope: "compile".into(),
            direct: true,
        })
        .collect();
    vlie_project::write_project_config(root.path(), &project(vec![module])).unwrap();

    let scanned = || scan_classpath(&[root.path().to_path_buf()]).0;
    let jars = scanned();
    let order =
        |jars: &[JarEntry]| -> Vec<PathBuf> { jars.iter().map(|jar| jar.path.clone()).collect() };
    assert_eq!(order(&jars), order(&scanned()), "the order is stable");
    let position = |path: &Path| jars.iter().position(|jar| jar.path == path);
    let first_dependency = dependencies
        .iter()
        .map(|path| position(path).expect("every dependency is listed"))
        .min()
        .unwrap();

    let last_platform = jars.iter().rposition(|jar| jar.jdk_platform);
    if vlie_common::testing::lacks("a JDK", last_platform.is_some()) {
        return;
    }
    let last_platform = last_platform.unwrap();
    assert!(
        jars[..=last_platform].iter().all(|jar| jar.jdk_platform),
        "platform archives come first"
    );
    assert!(last_platform < first_dependency);
    let stdlib = vlie_stubs::detect_kotlin_stdlib();
    if vlie_common::testing::lacks("the Kotlin standard library jar", stdlib.is_some()) {
        return;
    }
    let stdlib = position(&stdlib.unwrap()).expect("the stdlib is listed");
    assert!(last_platform < stdlib && stdlib < first_dependency);
}

#[test]
fn scan_classpath_deduplicates_missing_archives_preserving_first_seen_order() {
    let root_a = tempfile::TempDir::new().unwrap();
    let root_b = tempfile::TempDir::new().unwrap();
    let dep = |path: PathBuf| vlie_project::sync::DependencyConfig {
        id: path.to_string_lossy().into_owned(),
        group: "g".into(),
        artifact: "a".into(),
        version: "1".into(),
        classifier: None,
        path: path.to_string_lossy().into_owned(),
        source_path: None,
        scope: "compile".into(),
        direct: true,
    };
    let shared = root_a.path().join("shared-missing.jar");
    let first = root_a.path().join("first-missing.jar");
    let third = root_b.path().join("third-missing.jar");

    let mod_with_deps =
        |id: &str, deps: Vec<vlie_project::sync::DependencyConfig>| vlie_project::ModuleConfig {
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
            dependency_refs: Vec::new(),
            id: id.to_string(),
            display_name: None,
            path: None,
            source_roots: Vec::new(),
            dependencies: deps,
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
        };
    vlie_project::write_project_config(
        root_a.path(),
        &project(vec![mod_with_deps(
            ":a",
            vec![dep(first.clone()), dep(shared.clone())],
        )]),
    )
    .unwrap();
    vlie_project::write_project_config(
        root_b.path(),
        &project(vec![mod_with_deps(
            ":b",
            vec![dep(shared.clone()), dep(third.clone()), dep(first.clone())],
        )]),
    )
    .unwrap();

    let scan = scan_classpath(&[root_a.path().to_path_buf(), root_b.path().to_path_buf()]);
    let unresolved: Vec<PathBuf> = scan
        .1
        .into_iter()
        .filter_map(|w| match w {
            ClasspathWarning::UnresolvedArchive(vlie_project::UnresolvedArchive::NotFound {
                path,
            }) => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(unresolved, vec![first, shared, third]);
}
