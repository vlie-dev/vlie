// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_sync_core::resolve_classpath;
use vlie_sync_core::{DependencyConfig, DependencyRef};

fn jar(dir: &std::path::Path, name: &str) -> DependencyConfig {
    let path = dir.join(name);
    std::fs::write(&path, b"not really a jar").unwrap();
    DependencyConfig {
        id: name.to_string(),
        group: "g".into(),
        artifact: name.into(),
        version: "1".into(),
        classifier: None,
        path: path.to_string_lossy().into_owned(),
        source_path: None,
        scope: "compile".into(),
        direct: true,
    }
}

fn module_with(
    id: &str,
    dependencies: Vec<DependencyConfig>,
    dependency_refs: Vec<DependencyRef>,
) -> vlie_sync_core::ModuleConfig {
    vlie_sync_core::ModuleConfig {
        id: id.into(),
        display_name: None,
        path: Some(".".into()),
        source_roots: Vec::new(),
        dependencies,
        dependency_refs,
        module_deps: Vec::new(),
        compiler: None,
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    }
}

/// The whole point of pooling: a model that references `jar_pool` by index
/// must resolve to exactly the classpath an inline model does. If these ever
/// diverge, every project synced after the change silently loses jars.
#[test]
fn pooled_and_inline_models_resolve_to_the_same_classpath() {
    let dir = tempfile::tempdir().unwrap();
    let a = jar(dir.path(), "a.jar");
    let b = jar(dir.path(), "b.jar");

    let inline = vlie_sync_core::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        version: 1,
        synced_at: None,
        build_system: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        modules: vec![
            module_with(":one", vec![a.clone(), b.clone()], Vec::new()),
            module_with(":two", vec![a.clone()], Vec::new()),
        ],
    };
    let pooled = vlie_sync_core::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        version: 1,
        synced_at: None,
        build_system: None,
        jar_pool: vec![a, b],
        working_set: Vec::new(),
        modules: vec![
            module_with(
                ":one",
                Vec::new(),
                vec![
                    DependencyRef {
                        index: 0,
                        scope: "compile".into(),
                    },
                    DependencyRef {
                        index: 1,
                        scope: "compile".into(),
                    },
                ],
            ),
            module_with(
                ":two",
                Vec::new(),
                vec![DependencyRef {
                    index: 0,
                    scope: "compile".into(),
                }],
            ),
        ],
    };

    let paths = |c: &vlie_sync_core::ProjectConfig| -> Vec<String> {
        resolve_classpath(c)
            .jars
            .into_iter()
            .map(|j| j.path.to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(paths(&inline), paths(&pooled));
    assert_eq!(
        paths(&pooled).len(),
        2,
        "both jars, deduplicated across modules"
    );
}

/// A reference past the end of the pool must be reported and skipped, not
/// panic: a truncated or hand-edited model should degrade, not crash the
/// sync.
#[test]
fn an_out_of_range_pool_reference_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let a = jar(dir.path(), "only.jar");
    let config = vlie_sync_core::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        version: 1,
        synced_at: None,
        build_system: None,
        jar_pool: vec![a],
        working_set: Vec::new(),
        modules: vec![module_with(
            ":one",
            Vec::new(),
            vec![
                DependencyRef {
                    index: 0,
                    scope: "compile".into(),
                },
                DependencyRef {
                    index: 99,
                    scope: "compile".into(),
                },
            ],
        )],
    };
    let resolved = resolve_classpath(&config);
    assert_eq!(resolved.jars.len(), 1);
    assert_eq!(
        resolved.unresolved,
        [vlie_sync_core::UnresolvedArchive::MissingPoolEntry {
            module: ":one".into(),
            index: 99,
        }]
    );
}

/// An archive the model names that isn't on disk is left off the
/// classpath and reported with its path, so the check that reads the
/// model can say why its classes don't resolve.
#[test]
fn a_missing_archive_is_reported_with_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let present = jar(dir.path(), "present.jar");
    let missing = jar(dir.path(), "missing.jar");
    std::fs::remove_file(&missing.path).unwrap();
    let config = vlie_sync_core::ProjectConfig {
        model_features: 0,
        build_files: None,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        modules: vec![module_with(
            ":one",
            vec![present.clone(), missing.clone()],
            Vec::new(),
        )],
    };
    let resolved = resolve_classpath(&config);
    assert_eq!(resolved.jars.len(), 1);
    assert_eq!(resolved.jars[0].path, PathBuf::from(&present.path));
    let not_found = vlie_sync_core::UnresolvedArchive::NotFound {
        path: PathBuf::from(&missing.path),
    };
    assert_eq!(resolved.unresolved, std::slice::from_ref(&not_found));
    assert_eq!(
        not_found.to_string(),
        format!("JAR not found: {}", missing.path)
    );
}

use std::path::PathBuf;

use vlie_sync_core::resolve::{ResolveError, ResolvedJar, compute_jar_hash};

/// REQ-3126: a JAR's key is its central directory, which names each
/// entry's size and CRC-32, never a timestamp: a rewrite of the same
/// entries at another time keeps the key, and an entry of the same length
/// with other bytes changes it.
#[test]
fn jar_hash_follows_content_and_not_timestamps() {
    use std::io::Write;
    let tmp = tempfile::TempDir::new().unwrap();
    let jar = tmp.path().join("lib.jar");
    let write = |content: &[u8], secs: u64| {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        zip.start_file("p/A.class", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content).unwrap();
        zip.finish().unwrap();
        std::fs::File::options()
            .write(true)
            .open(&jar)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    };
    write(b"first archive", 1_000_000);
    let first = compute_jar_hash(&jar).unwrap();
    write(b"first archive", 2_000_000);
    assert_eq!(compute_jar_hash(&jar).unwrap(), first);
    write(b"other archive", 1_000_000);
    assert_ne!(compute_jar_hash(&jar).unwrap(), first);
}

/// REQ-3126: a class directory's key is the relative path and content of
/// each class file, whatever its timestamps.
#[test]
fn class_directory_hash_follows_class_content() {
    let tmp = tempfile::TempDir::new().unwrap();
    let class = tmp.path().join("p/A.class");
    std::fs::create_dir_all(class.parent().unwrap()).unwrap();
    std::fs::write(&class, b"one").unwrap();
    let first = compute_jar_hash(tmp.path()).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&class)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    assert_eq!(compute_jar_hash(tmp.path()).unwrap(), first);
    std::fs::write(&class, b"two").unwrap();
    assert_ne!(compute_jar_hash(tmp.path()).unwrap(), first);
}

#[test]
fn compute_jar_hash_nonexistent() {
    let path = PathBuf::from("/nonexistent/path/to/jar.jar");
    let result = compute_jar_hash(&path);
    assert!(result.is_err());
}

/// Regression test: two modules can declare the same `group:artifact:
/// version` id but resolve to genuinely different jar files — a
/// classifier/platform variant one module depends on (a `-gwt`-style
/// emulation jar, missing classes the plain jar has) is not
/// interchangeable with the plain jar another module depends on, even
/// though the reported coordinate is identical. Deduping by id alone let
/// whichever module's dependency was processed first silently shadow
/// every other module's jar for that id, permanently hiding classes only
/// the second jar provides (the real-world case: guava-gwt's Truth
/// GWT-emulation jar has no `Truth` class at all, so every
/// `Truth.assertThat` reference from guava-testlib/guava-tests — which
/// depend on the real `truth` jar under the same coordinate — resolved
/// as permanently unresolved).
#[test]
fn find_all_jars_keeps_distinct_jars_sharing_the_same_dependency_id() {
    let tmp = tempfile::TempDir::new().unwrap();
    let gwt_jar = tmp.path().join("truth-gwt.jar");
    let real_jar = tmp.path().join("truth-real.jar");
    std::fs::write(&gwt_jar, b"gwt-variant").unwrap();
    std::fs::write(&real_jar, b"real-variant").unwrap();

    let dep = |path: &std::path::Path| vlie_sync_core::DependencyConfig {
        id: "com.google.truth:truth:1.4.5".to_string(),
        group: "com.google.truth".to_string(),
        artifact: "truth".to_string(),
        version: "1.4.5".to_string(),
        classifier: None,
        path: path.to_string_lossy().to_string(),
        source_path: None,
        scope: "compile".to_string(),
        direct: true,
    };
    let config = vlie_sync_core::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: None,
        modules: vec![
            vlie_sync_core::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":guava-gwt".to_string(),
                display_name: None,
                path: None,
                source_roots: Vec::new(),
                dependencies: vec![dep(&gwt_jar)],
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            },
            vlie_sync_core::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":guava-tests".to_string(),
                display_name: None,
                path: None,
                source_roots: Vec::new(),
                dependencies: vec![dep(&real_jar)],
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            },
        ],
    };

    let jars = resolve_classpath(&config).jars;
    let paths: Vec<_> = jars.iter().map(|j| j.path.clone()).collect();
    assert!(
        paths.contains(&gwt_jar) && paths.contains(&real_jar),
        "both jars sharing the same dependency id must be kept, got {paths:?}"
    );
}

#[test]
fn resolve_error_display() {
    let err = ResolveError::IoError(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "denied",
    ));
    assert!(err.to_string().contains("denied"));
}

#[test]
fn resolved_jar_clone() {
    let jar = ResolvedJar {
        path: PathBuf::from("/test.jar"),
        hash: [2u8; 16],
        source_path: Some(PathBuf::from("/test-sources.jar")),
    };
    let cloned = jar.clone();
    assert_eq!(jar.path, cloned.path);
    assert_eq!(jar.hash, cloned.hash);
    assert_eq!(jar.source_path, cloned.source_path);
}

#[test]
fn resolved_jar_without_source() {
    let jar = ResolvedJar {
        path: PathBuf::from("/test.jar"),
        hash: [3u8; 16],
        source_path: None,
    };
    assert!(jar.source_path.is_none());
}

fn archive_at(path: &str, source: Option<&str>) -> DependencyConfig {
    DependencyConfig {
        id: "sample:artifact:1".into(),
        group: "sample".into(),
        artifact: "artifact".into(),
        version: "1".into(),
        classifier: None,
        path: path.into(),
        source_path: source.map(str::to_owned),
        scope: "compile".into(),
        direct: true,
    }
}

fn classpath_model(
    modules: Vec<vlie_sync_core::ModuleConfig>,
    pool: Vec<DependencyConfig>,
) -> vlie_sync_core::ProjectConfig {
    let mut model: vlie_sync_core::ProjectConfig =
        serde_json::from_str(r#"{"version":4,"modules":[]}"#).unwrap();
    model.modules = modules;
    model.jar_pool = pool;
    model
}

/// The exported API classpath is a reference shape in its own right. An
/// archive present only there is resolved, and a duplicate path can still
/// supply a source archive missing from its first occurrence.
#[test]
fn archive_resolution_includes_export_only_entries_and_merges_source_metadata() {
    use vlie_sync_core::ClasspathItem;
    use vlie_sync_core::resolve::resolve_classpath_from;
    use vlie_test_mocks::classpath::MemoryClasspathSource;

    let mut source = MemoryClasspathSource::default();
    source.archive("/virtual/z.jar", [1; 16]);
    source.archive("/virtual/a.jar", [2; 16]);
    source.archive("/virtual/c.jar", [3; 16]);
    let mut producer = module_with(
        ":producer",
        vec![archive_at("/virtual/z.jar", None)],
        Vec::new(),
    );
    producer.exported_classpath = vec![ClasspathItem::Archive { index: 0 }];
    producer.compilations = vec![vlie_sync_core::CompilationConfig {
        name: "main".into(),
        classpath: vec![ClasspathItem::Archive { index: 1 }],
        ..Default::default()
    }];
    let consumer = module_with(
        ":consumer",
        vec![archive_at("/virtual/z.jar", Some("/virtual/z-sources.jar"))],
        vec![DependencyRef {
            index: 1,
            scope: "compile".into(),
        }],
    );
    let model = classpath_model(
        vec![producer, consumer],
        vec![
            archive_at("/virtual/a.jar", None),
            archive_at("/virtual/c.jar", None),
        ],
    );
    let resolved = resolve_classpath_from(&model, &source);
    assert!(resolved.unresolved.is_empty());
    assert_eq!(
        resolved.jars,
        [
            ResolvedJar {
                path: "/virtual/a.jar".into(),
                hash: [2; 16],
                source_path: None
            },
            ResolvedJar {
                path: "/virtual/c.jar".into(),
                hash: [3; 16],
                source_path: None
            },
            ResolvedJar {
                path: "/virtual/z.jar".into(),
                hash: [1; 16],
                source_path: Some("/virtual/z-sources.jar".into())
            },
        ]
    );
    let mut hashed = source.hashed_paths();
    hashed.sort();
    assert_eq!(
        hashed,
        [
            PathBuf::from("/virtual/a.jar"),
            PathBuf::from("/virtual/c.jar"),
            PathBuf::from("/virtual/z.jar")
        ]
    );
}

/// Missing pool entries are attributed once per consuming module, while
/// missing and unreadable physical archives are distinct diagnostics and
/// fingerprinted only once regardless of how many modules name them.
#[test]
fn archive_resolution_reports_every_distinct_missing_or_unreadable_input() {
    use std::io::ErrorKind;
    use vlie_sync_core::ClasspathItem;
    use vlie_sync_core::resolve::{UnresolvedArchive, resolve_classpath_from};
    use vlie_test_mocks::classpath::MemoryClasspathSource;

    let mut source = MemoryClasspathSource::default();
    source.fail_hash("/unreadable.jar", ErrorKind::PermissionDenied);
    let deps = vec![
        archive_at("/missing.jar", None),
        archive_at("/unreadable.jar", None),
    ];
    let mut a = module_with(
        ":a",
        deps.clone(),
        vec![DependencyRef {
            index: 9,
            scope: "compile".into(),
        }],
    );
    a.exported_classpath = vec![
        ClasspathItem::Archive { index: 9 },
        ClasspathItem::Archive { index: 0 },
    ];
    let mut b = module_with(":b", deps, Vec::new());
    b.compilations = vec![vlie_sync_core::CompilationConfig {
        name: "main".into(),
        classpath: vec![ClasspathItem::Archive { index: 9 }],
        ..Default::default()
    }];
    let resolved = resolve_classpath_from(
        &classpath_model(vec![a, b], vec![archive_at("/unreadable.jar", None)]),
        &source,
    );
    assert!(resolved.jars.is_empty());
    assert_eq!(resolved.unresolved.len(), 4);
    assert_eq!(
        resolved.unresolved[0],
        UnresolvedArchive::MissingPoolEntry {
            module: ":a".into(),
            index: 9
        }
    );
    assert_eq!(
        resolved.unresolved[1],
        UnresolvedArchive::NotFound {
            path: "/missing.jar".into()
        }
    );
    assert!(
        matches!(&resolved.unresolved[2], UnresolvedArchive::Unreadable { path, reason } if path == std::path::Path::new("/unreadable.jar") && reason == &ResolveError::IoError(ErrorKind::PermissionDenied.into()).to_string())
    );
    assert_eq!(
        resolved.unresolved[3],
        UnresolvedArchive::MissingPoolEntry {
            module: ":b".into(),
            index: 9
        }
    );
    assert_eq!(
        source.hashed_paths(),
        [
            PathBuf::from("/missing.jar"),
            PathBuf::from("/unreadable.jar")
        ]
    );
}

/// Class directories of unanalyzed compilers enter the classpath once;
/// ordinary compiler outputs, unavailable directories and regular files
/// declared as compiler output do not.
#[test]
fn archive_resolution_reads_only_existing_unanalyzed_compiler_directories() {
    use vlie_sync_core::resolve::resolve_classpath_from;
    use vlie_sync_core::{CompilationConfig, CompilerOutput};
    use vlie_test_mocks::classpath::MemoryClasspathSource;

    let mut source = MemoryClasspathSource::default();
    for (path, hash) in [
        ("/aspect", [1; 16]),
        ("/duplicate", [2; 16]),
        ("/kotlin", [3; 16]),
        ("/kapt", [4; 16]),
        ("/java", [5; 16]),
    ] {
        source.directory(path, hash);
    }
    source.archive("/not-a-dir", [6; 16]);
    let mut module = module_with(":app", vec![archive_at("/duplicate", None)], Vec::new());
    let output = |compiler: &str, path: &str| CompilerOutput {
        compiler: compiler.into(),
        path: path.into(),
    };
    module.compilations = vec![CompilationConfig {
        name: "main".into(),
        other_outputs: vec![
            output("ajc", "/aspect"),
            output("ajc", "/aspect"),
            output("groovyc", "/duplicate"),
            output("ajc", "/missing"),
            output("ajc", "/not-a-dir"),
            output("kotlinc", "/kotlin"),
            output("kapt", "/kapt"),
            output("javac", "/java"),
        ],
        ..Default::default()
    }];
    let resolved = resolve_classpath_from(&classpath_model(vec![module], Vec::new()), &source);
    assert!(resolved.unresolved.is_empty());
    assert_eq!(
        resolved
            .jars
            .iter()
            .map(|jar| (jar.path.clone(), jar.hash))
            .collect::<Vec<_>>(),
        [
            (PathBuf::from("/aspect"), [1; 16]),
            (PathBuf::from("/duplicate"), [2; 16])
        ]
    );
    assert_eq!(
        source.hashed_paths(),
        [PathBuf::from("/duplicate"), PathBuf::from("/aspect")]
    );
    assert_eq!(
        source.directory_probes(),
        [
            PathBuf::from("/aspect"),
            PathBuf::from("/missing"),
            PathBuf::from("/not-a-dir")
        ]
    );
}

#[test]
fn classpath_disk_and_memory_sources_agree_on_archive_observations() {
    use vlie_sync_core::resolve::{ClasspathSource, DiskClasspathSource, resolve_classpath_from};
    use vlie_test_mocks::classpath::MemoryClasspathSource;

    let dir = tempfile::tempdir().unwrap();
    let dependency = jar(dir.path(), "library.jar");
    let path = PathBuf::from(&dependency.path);
    let classes = dir.path().join("classes");
    std::fs::create_dir(&classes).unwrap();
    std::fs::write(classes.join("A.class"), b"class bytes").unwrap();
    let missing = dir.path().join("missing.jar");
    let disk = DiskClasspathSource;
    let mut memory = MemoryClasspathSource::default();
    memory.archive(&path, disk.hash(&path).unwrap());
    memory.directory(&classes, disk.hash(&classes).unwrap());
    let model = classpath_model(
        vec![module_with(
            ":app",
            vec![
                dependency,
                archive_at(classes.to_str().unwrap(), None),
                archive_at(missing.to_str().unwrap(), None),
            ],
            Vec::new(),
        )],
        Vec::new(),
    );
    for adapter in [&disk as &dyn ClasspathSource, &memory] {
        assert!(!adapter.is_directory(&path));
        assert!(adapter.is_directory(&classes));
        assert!(!adapter.is_directory(&missing));
        assert!(
            matches!(adapter.hash(&missing), Err(ResolveError::IoError(err)) if err.kind() == std::io::ErrorKind::NotFound)
        );
    }
    assert_eq!(
        resolve_classpath_from(&model, &memory),
        resolve_classpath(&model)
    );
}

#[test]
fn a_compiler_directory_that_cannot_be_fingerprinted_reports_its_error_once() {
    use std::io::ErrorKind;
    use vlie_sync_core::resolve::{UnresolvedArchive, resolve_classpath_from};
    use vlie_sync_core::{CompilationConfig, CompilerOutput};
    use vlie_test_mocks::classpath::MemoryClasspathSource;
    let mut source = MemoryClasspathSource::default();
    source.directory("/inaccessible", [0; 16]);
    source.fail_hash("/inaccessible", ErrorKind::PermissionDenied);
    source.directory("/disappeared", [0; 16]);
    source.fail_hash("/disappeared", ErrorKind::NotFound);
    let mut m = module_with(":app", Vec::new(), Vec::new());
    m.compilations = vec![CompilationConfig {
        name: "main".into(),
        other_outputs: ["/inaccessible", "/disappeared", "/inaccessible"]
            .into_iter()
            .map(|path| CompilerOutput {
                compiler: "ajc".into(),
                path: path.into(),
            })
            .collect(),
        ..Default::default()
    }];
    let resolved = resolve_classpath_from(&classpath_model(vec![m], Vec::new()), &source);
    assert!(resolved.jars.is_empty());
    assert_eq!(
        resolved.unresolved,
        [
            UnresolvedArchive::Unreadable {
                path: "/inaccessible".into(),
                reason: ResolveError::IoError(ErrorKind::PermissionDenied.into()).to_string()
            },
            UnresolvedArchive::NotFound {
                path: "/disappeared".into()
            },
        ]
    );
    assert_eq!(
        source.hashed_paths(),
        [
            PathBuf::from("/inaccessible"),
            PathBuf::from("/disappeared")
        ]
    );
}
