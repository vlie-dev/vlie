// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a load reads the synced project model: from `.vlie/project.json`
//! alone, forward-compatibly, and falling back to convention detection when
//! the model doesn't load.

use vlie_salsa::{ClassOutputDirectory, VlieDatabase};

use super::*;

/// Every root path the load gives its modules, relative to `root`.
fn root_paths(modules: &[ModuleRoots], root: &Path) -> Vec<String> {
    modules
        .iter()
        .flat_map(|m| &m.roots)
        .filter_map(|r| r.path.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

/// A project at a new temporary root with a Maven layout whose `mvnw`
/// leaves `ran` behind if anything runs it.
fn project() -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(root.join("src/main/java")).unwrap();
    std::fs::write(root.join("src/main/java/A.java"), "class A {}").unwrap();
    vlie_test_support::write_executable(
        root.join("mvnw"),
        "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    tmp
}

/// REQ-1127: a model that doesn't parse, as a killed write or a hand edit
/// leaves it, gives the load no synced modules, and convention detection
/// supplies the roots instead.
#[test]
fn a_malformed_model_falls_back_to_convention_detection() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 2, "modules": [{"id": ":app", "sou"#,
    )
    .unwrap();
    assert!(resolve_synced_modules(&root).is_none());
    let resolved = resolve_modules(&root);
    assert_eq!(resolved.synced_root_count, 0);
    assert!(
        root_paths(&resolved.modules, &root).contains(&"src/main/java".to_string()),
        "{:?}",
        root_paths(&resolved.modules, &root)
    );
    assert!(scan_classpath(std::slice::from_ref(&root)).1.is_empty());

    let report = bootstrap_workspace(&mut VlieDatabase::default(), &mut Vfs::new(), &root);
    let warning = report.model_warning.expect("the load warns of the model");
    assert!(warning.contains("convention detection"), "{warning}");
    assert!(warning.contains("vlie sync --resync"), "{warning}");
}

/// REQ-1127: a model a newer sync wrote loads with every field this reader
/// knows.
#[test]
fn a_model_from_a_newer_schema_loads_its_modules() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 99, "a_later_field": [1], "modules": [
            {"id": ":app", "path": ".", "a_later_module_field": {},
             "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java",
                               "a_later_root_field": 1}]}]}"#,
    )
    .unwrap();
    let modules = resolve_synced_modules(&root).expect("the newer model's modules");
    assert_eq!(modules[0].id.as_deref(), Some(":app"));
    assert_eq!(root_paths(&modules, &root), ["src/main/java"]);
    let warning = resolve_modules(&root)
        .model_warning
        .expect("the load warns of the newer schema");
    assert!(warning.contains("schema version 99"), "{warning}");
}

/// REQ-8722: a load of a synced project reads `.vlie/project.json` and runs
/// no build tool.
#[test]
fn a_load_of_a_synced_project_runs_no_build_tool() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 2, "build_system": "maven", "modules": [
            {"id": ":app", "path": ".",
             "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}]}]}"#,
    )
    .unwrap();
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    assert!(
        resolve_synced_modules(&root).is_some(),
        "the synced model loads"
    );
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);
    assert_eq!(report.files_indexed.len(), 1);
    assert_eq!(report.model_warning, None);
    assert!(
        !root.join("ran").exists(),
        "the load ran the build's wrapper"
    );
}

/// REQ-8661: every load of an incomplete model says what it lacks.
#[test]
fn an_incomplete_model_is_warned_of_by_the_load() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 2, "modules": [], "failed_builds": [
            {"path": ".", "error": "module :app: org.missing:lib:1.0", "unresolved_only": true}]}"#,
    )
    .unwrap();
    let report = bootstrap_workspace(&mut VlieDatabase::default(), &mut Vfs::new(), &root);
    let warning = report.model_warning.expect("the load warns of the model");
    assert_eq!(
        warning,
        "the synced model is incomplete:\n  the build in . left dependencies unresolved:\n    \
         module :app: org.missing:lib:1.0"
    );
}

#[test]
fn bootstrap_threads_class_output_dir_into_salsa_compilation() {
    let tmp = project();
    let root = tmp.path().canonicalize().unwrap();
    let main_out = root.join("target/classes");
    std::fs::create_dir_all(root.join("src/main/java/example")).unwrap();
    std::fs::write(
        root.join("src/main/java/example/module-info.java"),
        "module example {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        serde_json::json!({
            "version": vlie_project::sync::PROJECT_CONFIG_VERSION,
            "build_system": "maven",
            "modules": [{
                "id": ":app",
                "path": ".",
                "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}],
                "compilations": [
                    {
                        "name": "main",
                        "source_roots": ["src/main/java"],
                        "scopes": ["compile"],
                        "java_output": main_out.to_string_lossy(),
                        "java_compiler_args": ["-m", "example", "--module-source-path", "src/main/java"]
                    },
                    {
                        "name": "forked_no_d",
                        "source_roots": [],
                        "scopes": ["compile"],
                        "java_compiler_args": ["-Xlint:all"],
                        "java_compiler_command_line": true
                    },
                    {
                        "name": "forked_with_d",
                        "source_roots": [],
                        "scopes": ["compile"],
                        "java_compiler_args": ["-d", "custom/out"],
                        "java_compiler_command_line": true
                    },
                    {
                        "name": "forked_empty_d",
                        "source_roots": [],
                        "scopes": ["compile"],
                        "java_compiler_args": ["-d", ""],
                        "java_compiler_command_line": true
                    },
                    {
                        "name": "override_d",
                        "source_roots": [],
                        "scopes": ["compile"],
                        "java_output": main_out.to_string_lossy(),
                        "java_compiler_args": ["-d", "override/out"]
                    }
                ]
            }]
        })
        .to_string(),
    )
    .unwrap();

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);
    let compilations = db
        .file_compilations()
        .expect("file_compilations populated")
        .compilations(&db);
    let output_of = |name: &str| {
        compilations
            .get(&vlie_salsa::CompilationId {
                module: smol_str::SmolStr::new(":app"),
                name: smol_str::SmolStr::new(name),
            })
            .expect("compilation present")
            .class_output_dir
            .clone()
    };

    let compiler_options = db.compiler_options().expect("compiler options populated");
    let raw_output_of = |name: &str| {
        compiler_options.by_compilation(&db)[&vlie_salsa::CompilationId {
            module: ":app".into(),
            name: name.into(),
        }]
            .output_dir
            .clone()
    };
    assert_eq!(raw_output_of("main"), None);
    assert_eq!(raw_output_of("forked_no_d"), None);
    assert_eq!(
        raw_output_of("override_d"),
        Some(PathBuf::from("override/out"))
    );
    assert_eq!(raw_output_of("forked_empty_d"), Some(PathBuf::new()));
    assert_eq!(output_of("main"), ClassOutputDirectory::Present(main_out));
    assert_eq!(output_of("forked_no_d"), ClassOutputDirectory::Absent);
    assert_eq!(
        output_of("forked_with_d"),
        ClassOutputDirectory::Present(root.join("custom/out"))
    );
    assert_eq!(
        output_of("override_d"),
        ClassOutputDirectory::Present(root.join("override/out"))
    );
    assert_eq!(
        output_of("forked_empty_d"),
        ClassOutputDirectory::Present(root.clone())
    );
    let reports_missing_output = |db: &VlieDatabase| {
        vlie_analysis::compilation_diagnostics(db)
            .iter()
            .any(|d| d.diagnostic.kind == vlie_common::DiagnosticKind::OutputDirRequiredWithModule)
    };
    assert!(!reports_missing_output(&db));

    // An older version-3 model without `java_output` records an unknown location.
    let model_path = root.join(".vlie/project.json");
    let mut model: serde_json::Value = serde_json::from_str(
        r#"{"version": 3, "build_system": "maven", "modules": [
            {"id": ":app", "path": ".",
             "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}],
             "compilations": [{"name": "main", "source_roots": ["src/main/java"], "scopes": ["compile"],
                 "java_compiler_args": ["-m", "example", "--module-source-path", "src/main/java"]}]}]}"#,
    )
    .unwrap();
    std::fs::write(&model_path, model.to_string()).unwrap();
    let mut db_old = VlieDatabase::default();
    let mut vfs_old = Vfs::new();
    bootstrap_workspace(&mut db_old, &mut vfs_old, &root);
    let old_main = db_old
        .file_compilations()
        .expect("file_compilations populated")
        .compilations(&db_old)
        .get(&vlie_salsa::CompilationId {
            module: smol_str::SmolStr::new(":app"),
            name: smol_str::SmolStr::new("main"),
        })
        .expect("main compilation present")
        .class_output_dir
        .clone();
    assert_eq!(old_main, ClassOutputDirectory::Unknown);
    assert!(!reports_missing_output(&db_old));

    model["version"] = serde_json::json!(vlie_project::sync::PROJECT_CONFIG_VERSION);
    std::fs::write(&model_path, model.to_string()).unwrap();
    let mut db_absent = VlieDatabase::default();
    bootstrap_workspace(&mut db_absent, &mut Vfs::new(), &root);
    assert!(reports_missing_output(&db_absent));

    let args = &mut model["modules"][0]["compilations"][0]["java_compiler_args"];
    let without_output = args.clone();
    *args = serde_json::json!([
        "-m",
        "example",
        "--module-source-path",
        "src/main/java",
        "-d",
        ""
    ]);
    std::fs::write(&model_path, model.to_string()).unwrap();
    let mut db_empty = VlieDatabase::default();
    bootstrap_workspace(&mut db_empty, &mut Vfs::new(), &root);
    assert!(!reports_missing_output(&db_empty));
    model["modules"][0]["compilations"][0]["java_compiler_args"] = without_output;
    model["build_system"] = serde_json::json!("bazel");
    std::fs::write(&model_path, model.to_string()).unwrap();
    let mut db_bazel = VlieDatabase::default();
    bootstrap_workspace(&mut db_bazel, &mut Vfs::new(), &root);
    assert_eq!(
        db_bazel
            .file_compilations()
            .unwrap()
            .compilations(&db_bazel)[&vlie_salsa::CompilationId {
            module: ":app".into(),
            name: "main".into(),
        }]
            .class_output_dir,
        ClassOutputDirectory::Unknown
    );
    assert!(!reports_missing_output(&db_bazel));

    let execroot = root.join("execroot");
    let compilation = &mut model["modules"][0]["compilations"][0];
    compilation["java_compiler_args"] = serde_json::json!(["-m", "example", "-d", ""]);
    compilation["java_output"] = serde_json::json!(execroot.to_string_lossy());
    std::fs::write(&model_path, model.to_string()).unwrap();
    let mut db_bazel_output = VlieDatabase::default();
    bootstrap_workspace(&mut db_bazel_output, &mut Vfs::new(), &root);
    assert_eq!(
        db_bazel_output
            .file_compilations()
            .unwrap()
            .compilations(&db_bazel_output)[&vlie_salsa::CompilationId {
            module: ":app".into(),
            name: "main".into(),
        }]
            .class_output_dir,
        ClassOutputDirectory::Present(execroot)
    );
    assert!(!reports_missing_output(&db_bazel_output));
}

/// REQ-1113: a synced compilation whose classpath is incomplete — from its own
/// `classpath_incomplete` flag, its module's `unresolved_dependencies`, or a
/// failed nested build at its path — suppresses unresolved-name diagnostics
/// only for that view while sibling complete views and healthy modules still
/// report them, both at bootstrap and after incremental file placement.
#[test]
fn incomplete_compilation_gates_unresolved_diagnostics_per_view_and_incrementally() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "kmp/src/commonTest/kotlin/Shared.kt",
        "package p\nfun f(x: MissingExternalType): Int = 1\n",
    );
    write(
        "maven-missing/src/main/kotlin/Broken.kt",
        "package m\nfun g(x: MissingExternalType): Int = 1\n",
    );
    write(
        "nested/src/main/kotlin/Nested.kt",
        "package n\nfun h(x: MissingExternalType): Int = 1\n",
    );
    write(
        "healthy/src/main/kotlin/Healthy.kt",
        "package ok\nfun k(x: MissingExternalType): Int = 1\n",
    );
    write(
        ".vlie/project.json",
        r#"{
            "version": 2,
            "build_system": "gradle",
            "failed_builds": [
                {"path": "nested", "error": "nested build failed", "unresolved_only": false}
            ],
            "modules": [
                {
                    "id": ":kmp",
                    "path": "kmp",
                    "source_roots": [
                        {"path": "kmp/src/commonTest/kotlin", "kind": "test", "language": "kotlin"}
                    ],
                    "compilations": [
                        {
                            "name": "commonTest",
                            "source_roots": ["kmp/src/commonTest/kotlin"],
                            "scopes": ["commonTest"],
                            "target_platform": "common",
                            "classpath_incomplete": true
                        },
                        {
                            "name": "jvmTest",
                            "source_roots": ["kmp/src/commonTest/kotlin"],
                            "scopes": ["jvmTest"],
                            "target_platform": "jvm",
                            "classpath_incomplete": false
                        }
                    ]
                },
                {
                    "id": ":maven-missing",
                    "path": "maven-missing",
                    "source_roots": [
                        {"path": "maven-missing/src/main/kotlin", "kind": "source", "language": "kotlin"}
                    ],
                    "unresolved_dependencies": ["org.missing:dep:1.0"],
                    "compilations": [
                        {
                            "name": "main",
                            "source_roots": ["maven-missing/src/main/kotlin"],
                            "scopes": ["compile"]
                        }
                    ]
                },
                {
                    "id": ":nested",
                    "path": "nested",
                    "source_roots": [
                        {"path": "nested/src/main/kotlin", "kind": "source", "language": "kotlin"}
                    ],
                    "compilations": [
                        {
                            "name": "main",
                            "source_roots": ["nested/src/main/kotlin"],
                            "scopes": ["compile"]
                        }
                    ]
                },
                {
                    "id": ":healthy",
                    "path": "healthy",
                    "source_roots": [
                        {"path": "healthy/src/main/kotlin", "kind": "source", "language": "kotlin"}
                    ],
                    "compilations": [
                        {
                            "name": "main",
                            "source_roots": ["healthy/src/main/kotlin"],
                            "scopes": ["compile"]
                        }
                    ]
                }
            ]
        }"#,
    );

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);

    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let completeness = db.classpath_completeness().expect("completeness recorded");
    let compilations = db.file_compilations().expect("compilations recorded");
    let incomplete = completeness.incomplete(&db);
    let by_file = compilations.by_file(&db);

    let find_views = |db: &VlieDatabase, vfs: &Vfs, suffix: &str| -> Vec<(FileId, String)> {
        db.workspace()
            .unwrap()
            .files(db)
            .iter()
            .copied()
            .filter(|&id| vfs.file_path(id).ends_with(suffix))
            .map(|id| {
                let comp = db.file_compilations().unwrap().by_file(db)[&id]
                    .name
                    .to_string();
                (id, comp)
            })
            .collect()
    };

    let shared_views = find_views(&db, &vfs, "Shared.kt");
    assert_eq!(shared_views.len(), 2, "{shared_views:?}");
    let common_id = shared_views
        .iter()
        .find(|(_, c)| c == "commonTest")
        .unwrap()
        .0;
    let jvm_id = shared_views.iter().find(|(_, c)| c == "jvmTest").unwrap().0;
    assert!(incomplete.contains(&common_id));
    assert!(!incomplete.contains(&jvm_id));

    let maven_id = find_views(&db, &vfs, "Broken.kt")[0].0;
    let nested_id = find_views(&db, &vfs, "Nested.kt")[0].0;
    let healthy_id = find_views(&db, &vfs, "Healthy.kt")[0].0;
    assert!(incomplete.contains(&maven_id));
    assert!(incomplete.contains(&nested_id));
    assert!(!incomplete.contains(&healthy_id));
    assert_eq!(by_file[&healthy_id].name.as_str(), "main");

    let has_unresolved = |db: &VlieDatabase, id: FileId| {
        let sf = db.lookup_file(id).expect("source file registered");
        vlie_analysis::all_diagnostics(db, sf)
            .iter()
            .any(|d| d.kind.is_unresolved_name())
    };
    assert!(
        !has_unresolved(&db, common_id),
        "incomplete KMP commonTest view must suppress unresolved-name diagnostics"
    );
    assert!(
        has_unresolved(&db, jvm_id),
        "complete sibling jvmTest view of the same file must still report unresolved names"
    );
    assert!(!has_unresolved(&db, maven_id));
    assert!(!has_unresolved(&db, nested_id));
    assert!(has_unresolved(&db, healthy_id));

    // Incremental placement after bootstrap assigns the same per-view
    // completeness to newly created files.
    write(
        "kmp/src/commonTest/kotlin/Added.kt",
        "package p\nfun added(x: MissingExternalType): Int = 2\n",
    );
    write(
        "healthy/src/main/kotlin/AddedHealthy.kt",
        "package ok\nfun addedHealthy(x: MissingExternalType): Int = 2\n",
    );
    let discovery = crate::Discovery::of(std::slice::from_ref(&root), &vfs.disk_reader());
    crate::reconcile_membership(&mut db, &mut vfs, &discovery, &[]);

    let added_views = find_views(&db, &vfs, "Added.kt");
    assert_eq!(added_views.len(), 2, "{added_views:?}");
    let added_common = added_views
        .iter()
        .find(|(_, c)| c == "commonTest")
        .unwrap()
        .0;
    let added_jvm = added_views.iter().find(|(_, c)| c == "jvmTest").unwrap().0;
    let added_healthy = find_views(&db, &vfs, "AddedHealthy.kt")[0].0;
    let updated_incomplete = db.classpath_completeness().unwrap().incomplete(&db);
    assert!(updated_incomplete.contains(&added_common));
    assert!(!updated_incomplete.contains(&added_jvm));
    assert!(!updated_incomplete.contains(&added_healthy));
    assert!(!has_unresolved(&db, added_common));
    assert!(has_unresolved(&db, added_jvm));
    assert!(has_unresolved(&db, added_healthy));
}

/// REQ-1113, REQ-1114: verify exact Java and Kotlin diagnostic codes in
/// complete vs incomplete compilation views (both view orders), preservation
/// of syntax and intra-file semantic diagnostics, fast new-file placement
/// (`place_new_file`), clearing incompleteness on model refresh, transitive
/// producer `generated_sources_incomplete` propagation, and legacy partial
/// models written before `classpath_incomplete` existed.
#[test]
fn partial_model_gates_java_and_kotlin_codes_fast_placement_propagation_refresh_and_legacy() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let codes_of = |db: &VlieDatabase, id: FileId| -> Vec<&'static str> {
        let sf = db.lookup_file(id).expect("source file registered");
        vlie_analysis::all_diagnostics(db, sf)
            .iter()
            .map(|d| d.kind.code())
            .collect()
    };
    let find_views = |db: &VlieDatabase, vfs: &Vfs, suffix: &str| -> Vec<(FileId, String)> {
        db.workspace()
            .unwrap()
            .files(db)
            .iter()
            .copied()
            .filter(|&id| vfs.file_path(id).ends_with(suffix))
            .map(|id| {
                let comp = db.file_compilations().unwrap().by_file(db)[&id]
                    .name
                    .to_string();
                (id, comp)
            })
            .collect()
    };

    // Java file with unresolved import (J03001), unresolved type (J06001),
    // unresolved call (J06004), AND an intra-file duplicate local (J05003) +
    // syntax error (J01001) on a separate file.
    write(
        "java-shared/src/main/java/p/JavaShared.java",
        "package p;\n\
         import missing.pkg.Ghost;\n\
         class JavaShared {\n\
             Ghost field;\n\
             void m() {\n\
                 unknownCall();\n\
                 int dup = 1;\n\
                 int dup = 2;\n\
             }\n\
         }\n",
    );
    write(
        "java-shared/src/main/java/p/JavaSyntax.java",
        "package p;\nclass JavaSyntax { void m( }\n",
    );
    // Kotlin file with unresolved import (K03001), unresolved type (K06001),
    // unresolved call (K06004), and a local duplicate class declaration (K05001).
    write(
        "kmp-rev/src/commonMain/kotlin/p/KotlinShared.kt",
        "package p\n\
         import missing.pkg.Ghost\n\
         class Dup\n\
         class Dup\n\
         fun f(x: Ghost) {\n\
             unknownCall()\n\
         }\n",
    );
    write(
        "kmp-rev/src/commonMain/kotlin/p/KotlinSyntax.kt",
        "package p\nfun broken( {}\n",
    );
    // Producer/consumer generated-source propagation fixtures.
    write(
        "gen-lib/src/main/java/g/Prod.java",
        "package g;\nimport missing.GenType;\nclass Prod { GenType f; }\n",
    );
    write(
        "gen-lib/src/test/java/g/ProdTest.java",
        "package g;\nimport missing.GenType;\nclass ProdTest { GenType f; }\n",
    );
    write(
        "consumer/src/main/java/c/Cons.java",
        "package c;\nimport missing.GenType;\nclass Cons { GenType f; }\n",
    );
    write(
        "test-only-gen/src/main/java/t/MainOk.java",
        "package t;\nimport missing.Dep;\nclass MainOk { Dep f; }\n",
    );
    write(
        "test-only-gen/src/test/java/t/TestBroken.java",
        "package t;\nimport missing.Dep;\nclass TestBroken { Dep f; }\n",
    );

    let partial_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [
            {
                "id": ":java-shared",
                "path": "java-shared",
                "source_roots": [
                    {"path": "java-shared/src/main/java", "kind": "source", "language": "java"}
                ],
                "compilations": [
                    {
                        "name": "primaryComplete",
                        "source_roots": ["java-shared/src/main/java"],
                        "scopes": ["compile"],
                        "classpath_incomplete": false
                    },
                    {
                        "name": "secondaryIncomplete",
                        "source_roots": ["java-shared/src/main/java"],
                        "scopes": ["compile"],
                        "classpath_incomplete": true
                    }
                ]
            },
            {
                "id": ":kmp-rev",
                "path": "kmp-rev",
                "source_roots": [
                    {"path": "kmp-rev/src/commonMain/kotlin", "kind": "source", "language": "kotlin"}
                ],
                "compilations": [
                    {
                        "name": "jvmMain",
                        "source_roots": ["kmp-rev/src/commonMain/kotlin"],
                        "scopes": ["jvmMain"],
                        "target_platform": "jvm",
                        "classpath_incomplete": false
                    },
                    {
                        "name": "commonMain",
                        "source_roots": ["kmp-rev/src/commonMain/kotlin"],
                        "scopes": ["commonMain"],
                        "target_platform": "common",
                        "classpath_incomplete": true
                    }
                ]
            },
            {
                "id": ":gen-lib",
                "path": "gen-lib",
                "source_roots": [
                    {"path": "gen-lib/src/main/java", "kind": "source", "language": "java"},
                    {"path": "gen-lib/src/test/java", "kind": "test", "language": "java"}
                ],
                "compilations": [
                    {
                        "name": "main",
                        "source_roots": ["gen-lib/src/main/java"],
                        "scopes": ["compile"],
                        "generated_sources_incomplete": true
                    },
                    {
                        "name": "test",
                        "source_roots": ["gen-lib/src/test/java"],
                        "scopes": ["test"],
                        "depends_on": ["main"]
                    }
                ]
            },
            {
                "id": ":consumer",
                "path": "consumer",
                "source_roots": [
                    {"path": "consumer/src/main/java", "kind": "source", "language": "java"}
                ],
                "module_deps": [{"id": ":gen-lib", "scope": "compile"}],
                "compilations": [
                    {
                        "name": "main",
                        "source_roots": ["consumer/src/main/java"],
                        "scopes": ["compile"]
                    }
                ]
            },
            {
                "id": ":test-only-gen",
                "path": "test-only-gen",
                "source_roots": [
                    {"path": "test-only-gen/src/main/java", "kind": "source", "language": "java"},
                    {"path": "test-only-gen/src/test/java", "kind": "test", "language": "java"}
                ],
                "compilations": [
                    {
                        "name": "main",
                        "source_roots": ["test-only-gen/src/main/java"],
                        "scopes": ["compile"]
                    },
                    {
                        "name": "test",
                        "source_roots": ["test-only-gen/src/test/java"],
                        "scopes": ["test"],
                        "depends_on": ["main"],
                        "generated_sources_incomplete": true
                    }
                ]
            }
        ]
    }"#;
    write(".vlie/project.json", partial_model);

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    // 1. Java primary-complete vs secondary-incomplete: exact codes + local diagnostics preserved.
    let java_views = find_views(&db, &vfs, "JavaShared.java");
    assert_eq!(java_views.len(), 2, "{java_views:?}");
    let java_complete = java_views
        .iter()
        .find(|(_, c)| c == "primaryComplete")
        .unwrap()
        .0;
    let java_incomplete = java_views
        .iter()
        .find(|(_, c)| c == "secondaryIncomplete")
        .unwrap()
        .0;
    let jc = codes_of(&db, java_complete);
    let ji = codes_of(&db, java_incomplete);
    assert!(jc.contains(&"J03001"), "complete Java view: {jc:?}");
    assert!(jc.contains(&"J06007"), "complete Java view: {jc:?}");
    assert!(jc.contains(&"J06005"), "complete Java view: {jc:?}");
    assert!(!ji.contains(&"J03001"), "incomplete Java view: {ji:?}");
    assert!(!ji.contains(&"J06007"), "incomplete Java view: {ji:?}");
    assert!(!ji.contains(&"J06005"), "incomplete Java view: {ji:?}");
    assert!(
        ji.contains(&"J05005"),
        "intra-file duplicate declaration must stay active in incomplete Java view: {ji:?}"
    );
    let java_syntax_incomplete = find_views(&db, &vfs, "JavaSyntax.java")
        .into_iter()
        .find(|(_, c)| c == "secondaryIncomplete")
        .unwrap()
        .0;
    assert!(
        codes_of(&db, java_syntax_incomplete)
            .iter()
            .any(|c| c.starts_with("J01")),
        "syntax diagnostics must stay active in incomplete Java view"
    );

    // 2. Kotlin primary-complete (jvmMain) vs secondary-incomplete (commonMain): exact codes + local/syntax.
    let kt_views = find_views(&db, &vfs, "KotlinShared.kt");
    assert_eq!(kt_views.len(), 2, "{kt_views:?}");
    let kt_complete = kt_views.iter().find(|(_, c)| c == "jvmMain").unwrap().0;
    let kt_incomplete = kt_views.iter().find(|(_, c)| c == "commonMain").unwrap().0;
    let kc = codes_of(&db, kt_complete);
    let ki = codes_of(&db, kt_incomplete);
    assert!(kc.contains(&"K03001"), "complete Kotlin view: {kc:?}");
    assert!(kc.contains(&"K06001"), "complete Kotlin view: {kc:?}");
    assert!(kc.contains(&"K06004"), "complete Kotlin view: {kc:?}");
    assert!(!ki.contains(&"K03001"), "incomplete Kotlin view: {ki:?}");
    assert!(!ki.contains(&"K06001"), "incomplete Kotlin view: {ki:?}");
    assert!(!ki.contains(&"K06004"), "incomplete Kotlin view: {ki:?}");
    assert!(
        ki.iter().any(|c| c.starts_with("K05")),
        "local duplicate declaration must stay active in incomplete Kotlin view: {ki:?}"
    );
    let kt_syntax_incomplete = find_views(&db, &vfs, "KotlinSyntax.kt")
        .into_iter()
        .find(|(_, c)| c == "commonMain")
        .unwrap()
        .0;
    assert!(
        codes_of(&db, kt_syntax_incomplete)
            .iter()
            .any(|c| c.starts_with("K01")),
        "syntax diagnostics must stay active in incomplete Kotlin view"
    );

    // 3. Transitive generated-source propagation vs isolated test-only generator failure.
    let prod_id = find_views(&db, &vfs, "Prod.java")[0].0;
    let prod_test_id = find_views(&db, &vfs, "ProdTest.java")[0].0;
    let cons_id = find_views(&db, &vfs, "Cons.java")[0].0;
    let main_ok_id = find_views(&db, &vfs, "MainOk.java")[0].0;
    let test_broken_id = find_views(&db, &vfs, "TestBroken.java")[0].0;
    assert!(!codes_of(&db, prod_id).contains(&"J03001"));
    assert!(
        !codes_of(&db, prod_test_id).contains(&"J03001"),
        "test compilation depending on main with failed generator must suppress unresolved names"
    );
    assert!(
        !codes_of(&db, cons_id).contains(&"J03001"),
        "consumer depending on producer with failed generator must suppress unresolved names"
    );
    assert!(
        codes_of(&db, main_ok_id).contains(&"J03001"),
        "main compilation beside a test-only generator failure must keep unresolved diagnostics"
    );
    assert!(!codes_of(&db, test_broken_id).contains(&"J03001"));

    // 4. Fast new-file placement path (`layout::place_new_file` via `apply_validated_changes`).
    let fresh_path = root.join("java-shared/src/main/java/p/FastNew.java");
    let fresh_text = "package p;\nimport missing.FastGhost;\nclass FastNew { FastGhost g; }\n";
    std::fs::write(&fresh_path, fresh_text).unwrap();
    let fresh_lang = vlie_vfs::FileLanguage::from_path(&fresh_path);
    let fresh_id = vfs.intern_file(&fresh_path, fresh_lang);
    vfs.load_file(fresh_id).unwrap();
    let fresh_change = vlie_vfs::ValidatedChange {
        file: fresh_id,
        new_content: vfs.content(fresh_id),
        new_hash: vfs.content_hash(fresh_id),
        kind: vlie_vfs::ChangeKind::Created,
        language: fresh_lang,
        path: vlie_common::logical_path(vfs.file_path(fresh_id)),
        durability: vlie_vfs::FileDurability::Medium,
        undecodable: None,
    };
    crate::apply_validated_changes(&mut db, &mut vfs, &report.layout, vec![fresh_change]);
    let fast_views = find_views(&db, &vfs, "FastNew.java");
    assert_eq!(fast_views.len(), 2, "{fast_views:?}");
    let fast_complete = fast_views
        .iter()
        .find(|(_, c)| c == "primaryComplete")
        .unwrap()
        .0;
    let fast_incomplete = fast_views
        .iter()
        .find(|(_, c)| c == "secondaryIncomplete")
        .unwrap()
        .0;
    assert!(codes_of(&db, fast_complete).contains(&"J03001"));
    assert!(!codes_of(&db, fast_incomplete).contains(&"J03001"));

    // 5. Clearing incompleteness on model refresh (re-bootstrap) restores unresolved diagnostics
    //    on both primary files and reused secondary views without duplicating views.
    let healed_model = partial_model
        .replace(
            "\"classpath_incomplete\": true",
            "\"classpath_incomplete\": false",
        )
        .replace(
            "\"generated_sources_incomplete\": true",
            "\"generated_sources_incomplete\": false",
        );
    write(".vlie/project.json", &healed_model);
    bootstrap_workspace(&mut db, &mut vfs, &root);
    let refreshed_views = find_views(&db, &vfs, "JavaShared.java");
    assert_eq!(refreshed_views.len(), 2, "{refreshed_views:?}");
    let refreshed_incomplete = refreshed_views
        .into_iter()
        .find(|(_, c)| c == "secondaryIncomplete")
        .unwrap()
        .0;
    assert!(
        codes_of(&db, refreshed_incomplete).contains(&"J03001"),
        "clearing classpath_incomplete on model refresh must restore unresolved diagnostics"
    );
    let refreshed_cons = find_views(&db, &vfs, "Cons.java")[0].0;
    assert!(codes_of(&db, refreshed_cons).contains(&"J03001"));

    // 6. Legacy partial model (no `classpath_incomplete` field, only `unresolved_only` report).
    let legacy_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "failed_builds": [
            {
                "path": ".",
                "error": "module :consumer: 1 unresolved or skipped dependency: org.missing:dep:1.0 (main: not found)",
                "unresolved_only": true
            }
        ],
        "modules": [
            {
                "id": ":consumer",
                "path": "consumer",
                "source_roots": [
                    {"path": "consumer/src/main/java", "kind": "source", "language": "java"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["consumer/src/main/java"], "scopes": ["compile"]}
                ]
            },
            {
                "id": ":test-only-gen",
                "path": "test-only-gen",
                "source_roots": [
                    {"path": "test-only-gen/src/main/java", "kind": "source", "language": "java"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["test-only-gen/src/main/java"], "scopes": ["compile"]}
                ]
            }
        ]
    }"#;
    write(".vlie/project.json", legacy_model);
    let mut legacy_db = VlieDatabase::default();
    let mut legacy_vfs = Vfs::new();
    bootstrap_workspace(&mut legacy_db, &mut legacy_vfs, &root);
    legacy_db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let legacy_cons = find_views(&legacy_db, &legacy_vfs, "Cons.java")[0].0;
    let legacy_healthy = find_views(&legacy_db, &legacy_vfs, "MainOk.java")[0].0;
    assert!(
        !codes_of(&legacy_db, legacy_cons).contains(&"J03001"),
        "legacy partial model without classpath_incomplete must suppress unresolved names on reported compilation"
    );
    assert!(
        codes_of(&legacy_db, legacy_healthy).contains(&"J03001"),
        "legacy partial model must keep unresolved diagnostics on healthy sibling modules"
    );
}

/// REQ-1113, REQ-8721: recovering dependency lists after a reactor failure
/// must preserve the distinction between available and missing generator outputs.
#[cfg(unix)]
#[test]
fn maven_fallback_preserves_compilation_specific_generator_availability() {
    use std::fmt::Write;

    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |rel: &str, content: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    };
    write(
        "pom.xml",
        "<project><modules><module>complete</module><module>blocker</module>\
         <module>proto</module><module>kapt</module></modules></project>",
    );
    let protobuf = r#"<plugin><groupId>org.xolstice.maven.plugins</groupId>
        <artifactId>protobuf-maven-plugin</artifactId><executions><execution>
        <goals><goal>compile</goal><goal>compile-custom</goal></goals>
        <configuration><pluginId>grpc-java</pluginId></configuration>
        </execution></executions></plugin>"#;
    let kapt = r#"<plugin><groupId>org.jetbrains.kotlin</groupId>
        <artifactId>kotlin-maven-plugin</artifactId><executions><execution>
        <id>test-kapt</id><goals><goal>test-kapt</goal></goals><configuration>
        <annotationProcessorPaths><annotationProcessorPath><groupId>g</groupId>
        <artifactId>processor</artifactId><version>1</version></annotationProcessorPath>
        </annotationProcessorPaths></configuration></execution><execution>
        <id>test-compile</id><goals><goal>test-compile</goal></goals>
        </execution></executions></plugin>"#;
    let mut pom = String::from("<projects>");
    for (name, generator) in [
        ("complete", protobuf),
        ("blocker", ""),
        ("proto", protobuf),
        ("kapt", kapt),
    ] {
        let dir = root.join(name);
        write!(
            pom,
            "<project><groupId>g</groupId><artifactId>{name}</artifactId><version>1</version>
             <build><directory>{dir}/target</directory>
             <sourceDirectory>{dir}/src/main/java</sourceDirectory>
             <testSourceDirectory>{dir}/src/test/kotlin</testSourceDirectory>
             <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>
             <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
             <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals>
             </execution></executions></plugin>{generator}</plugins></build>
             <dependencies><dependency><groupId>g</groupId><artifactId>lib</artifactId>
             <version>1</version></dependency></dependencies></project>",
            dir = dir.display(),
        )
        .unwrap();
        write(&format!("{name}/pom.xml"), "<project/>");
    }
    pom.push_str("</projects>");
    write("effective-pom.fixture", &pom);
    for name in ["complete", "proto"] {
        write(
            &format!("{name}/src/main/proto/message.proto"),
            "syntax = \"proto3\"; message Message {}",
        );
    }
    write("blocker/src/main/java/Blocker.java", "class Blocker {}");
    write(
        "complete/src/main/java/Complete.java",
        "import missing.Ghost; class Complete { Ghost field; }",
    );
    write(
        "proto/src/main/java/Proto.java",
        "import generated.Message; class Proto { Message field; }",
    );
    write(
        "proto/src/test/kotlin/ProtoTest.java",
        "import generated.ServiceGrpc; class ProtoTest { ServiceGrpc field; }",
    );
    write(
        "kapt/src/main/java/Main.java",
        "import missing.Ghost; class Main { Ghost field; }",
    );
    write(
        "kapt/src/test/kotlin/Kapt.kt",
        "import generated.Controller_\nclass Kapt(val controller: Controller_)\n",
    );
    let jar = root.join("lib-1.jar");
    zip::ZipWriter::new(std::fs::File::create(&jar).unwrap())
        .finish()
        .unwrap();
    vlie_test_support::write_executable(
        root.join("mvnw"),
        r#"#!/bin/sh
case "$*" in
  *fallback-reactor*)
    echo fallback > fallback-ran
    for d in .vlie/fallback-reactor/m*; do
      echo "g:lib:jar:1:compile:$PWD/lib-1.jar" > "$d/deps.txt"
    done;;
  *help:effective-pom*)
    cp effective-pom.fixture .vlie/effective-pom.xml
    mkdir -p complete/.vlie complete/target/generated-sources/protobuf/java/generated
    echo 'package generated; public class Message {}' \
      > complete/target/generated-sources/protobuf/java/generated/Message.java
    mkdir -p complete/target/generated-sources/protobuf/grpc-java/generated
    echo 'package generated; public class ServiceGrpc {}' \
      > complete/target/generated-sources/protobuf/grpc-java/generated/ServiceGrpc.java
    echo "g:lib:jar:1:compile:$PWD/lib-1.jar" > complete/.vlie/dependencies.txt
    echo '[ERROR] Failed to execute goal on project blocker: Kotlin compilation failed'
    exit 1;;
esac
"#,
    )
    .unwrap();
    let options = vlie_project::SyncOptions::new(root.clone())
        .with_trust_policy(vlie_project::TrustPolicy::ClientTrusted)
        .offline();
    vlie_project::sync_maven(&root, &options).unwrap();
    assert!(root.join("fallback-ran").is_file());
    let model = vlie_project::load_project_config(&root).unwrap().unwrap();
    let compilation = |module: &str, name: &str| {
        model
            .modules
            .iter()
            .find(|m| m.id == module)
            .unwrap()
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap()
    };
    let complete = compilation(":complete", "main");
    for output in [
        "complete/target/generated-sources/protobuf/java/generated/Message.java",
        "complete/target/generated-sources/protobuf/grpc-java/generated/ServiceGrpc.java",
    ] {
        assert!(
            complete
                .source_roots
                .iter()
                .any(|path| root.join(output).starts_with(root.join(path))),
            "successful generator output {output} must remain in the model"
        );
    }
    assert!(!complete.generated_sources_incomplete);
    assert!(!compilation(":kapt", "main").generated_sources_incomplete);
    assert!(!compilation(":proto", "main").classpath_incomplete);
    assert!(!compilation(":kapt", "test").classpath_incomplete);
    assert!(!compilation(":proto", "test").generated_sources_incomplete);
    assert!(
        model
            .incomplete_compilations()
            .contains(&(":proto".into(), "test".into()))
    );
    assert!(
        !model
            .incomplete_compilations()
            .contains(&(":complete".into(), "main".into()))
    );
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, &root);
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let codes = |suffix: &str| {
        let id = db
            .workspace()
            .unwrap()
            .files(&db)
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with(suffix))
            .unwrap();
        let source = db.lookup_file(id).unwrap();
        vlie_analysis::all_diagnostics(&db, source)
            .iter()
            .map(|d| d.kind.code())
            .collect::<Vec<_>>()
    };
    assert!(codes("Complete.java").contains(&"J03001"));
    assert!(codes("Main.java").contains(&"J03001"));
    let actual = (
        compilation(":proto", "main").generated_sources_incomplete,
        compilation(":kapt", "test").generated_sources_incomplete,
        codes("Proto.java").contains(&"J03001"),
        codes("Kapt.kt").contains(&"K03001"),
    );
    assert_eq!(
        actual,
        (true, true, false, false),
        "missing protobuf and test-kapt outputs must mark their compilations incomplete \
         and suppress unresolved imports"
    );
    assert!(
        !codes("ProtoTest.java").contains(&"J03001"),
        "the test compilation must inherit missing main generator declarations"
    );
}

/// Minimal protobuf encoder for building a `.knm` `ProtoBuf.PackageFragment`
/// declaring one annotation class in `org.intellij.lang.annotations`.
fn annotation_knm(class_name: &str) -> Vec<u8> {
    fn varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
    }
    fn field_varint(out: &mut Vec<u8>, field: u32, v: u64) {
        varint(out, u64::from(field) << 3);
        varint(out, v);
    }
    fn field_bytes(out: &mut Vec<u8>, field: u32, data: &[u8]) {
        varint(out, (u64::from(field) << 3) | 2);
        varint(out, data.len() as u64);
        out.extend_from_slice(data);
    }
    fn msg(build: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut buf = Vec::new();
        build(&mut buf);
        buf
    }

    // String table:
    // 0: org, 1: intellij, 2: lang, 3: annotations, 4: <class_name>,
    // 5: kotlin, 6: Annotation, 7: String, 8: value, 9: prefix, 10: suffix
    let strings = [
        "org",
        "intellij",
        "lang",
        "annotations",
        class_name,
        "kotlin",
        "Annotation",
        "String",
        "value",
        "prefix",
        "suffix",
    ];
    let string_table = msg(|buf| {
        for s in strings {
            field_bytes(buf, 1, s.as_bytes());
        }
    });

    // Qualified name table:
    // 0: org (pkg), 1: org.intellij (pkg), 2: org.intellij.lang (pkg),
    // 3: org.intellij.lang.annotations (pkg), 4: org.intellij.lang.annotations.<class_name> (class),
    // 5: kotlin (pkg), 6: kotlin.Annotation (class), 7: kotlin.String (class)
    let qnames = [
        (None, 0u64, 1u64),
        (Some(0u64), 1, 1),
        (Some(1), 2, 1),
        (Some(2), 3, 1),
        (Some(3), 4, 0),
        (None, 5, 1),
        (Some(5), 6, 0),
        (Some(5), 7, 0),
    ];
    let qname_table = msg(|buf| {
        for (parent, short_name, kind) in qnames {
            let entry = msg(|e| {
                if let Some(p) = parent {
                    field_varint(e, 1, p);
                }
                field_varint(e, 2, short_name);
                if kind != 1 {
                    field_varint(e, 3, kind);
                }
            });
            field_bytes(buf, 1, &entry);
        }
    });

    let type_table = msg(|buf| {
        // Type 0: kotlin.Annotation; Type 1: kotlin.String
        for qn in [6u64, 7u64] {
            let ty = msg(|t| field_varint(t, 6, qn));
            field_bytes(buf, 1, &ty);
        }
    });

    let ctor = msg(|buf| {
        // value: String (required), prefix: String = "", suffix: String = ""
        for (name_idx, has_default) in [(8u64, false), (9u64, true), (10u64, true)] {
            let param = msg(|p| {
                if has_default {
                    field_varint(p, 1, 2); // DECLARES_DEFAULT_VALUE
                }
                field_varint(p, 2, name_idx);
                field_varint(p, 5, 1); // type_id = 1 (kotlin.String)
            });
            field_bytes(buf, 2, &param);
        }
    });

    let class = msg(|buf| {
        // PUBLIC (3 << 1) | ANNOTATION_CLASS (4 << 6) | IS_EXPECT (1 << 12) = 4358
        field_varint(buf, 1, 4358);
        field_bytes(buf, 2, &[0]); // packed supertype_id = [0] (kotlin.Annotation)
        field_varint(buf, 3, 4); // fq_name = 4
        field_bytes(buf, 8, &ctor);
        field_bytes(buf, 30, &type_table);
    });

    msg(|buf| {
        field_bytes(buf, 1, &string_table);
        field_bytes(buf, 2, &qname_table);
        field_bytes(buf, 4, &class);
    })
}

/// REQ-9716: a commonMain compilation resolves an annotation declared in a
/// composite metadata archive (`annotations-*-common.jar`) even when its JVM
/// target resolves a plain Java/POM artifact of the same `group:artifact`
/// whose variant is absent from `kmp_variants`. Non-JVM source sets are not
/// leaked into `commonMain`, missing declarations still report `K03001`, and
/// omitting the library from a depending platform still hides it.
#[test]
fn common_metadata_resolves_library_annotation_with_concrete_jvm_artifact() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |rel: &str, body: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, body).unwrap();
    };

    let common_jar = root.join("libs/annotations-26.1.0-common.jar");
    let jvm_jar = root.join("libs/annotations-23.0.0.jar");
    std::fs::create_dir_all(common_jar.parent().unwrap()).unwrap();
    {
        let file = std::fs::File::create(&common_jar).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file(vlie_stubs::PROJECT_STRUCTURE_ENTRY, opts)
            .unwrap();
        std::io::Write::write_all(
            &mut zip,
            br#"{"projectStructure":{"variants":[
              {"name":"jvmApiElements","sourceSet":["commonMain"]},
              {"name":"jsApiElements","sourceSet":["nonJvmMain","commonMain"]}],
              "sourceSets":[
                {"name":"commonMain","dependsOn":[]},
                {"name":"nonJvmMain","dependsOn":["commonMain"]}]}}"#,
        )
        .unwrap();
        zip.start_file("commonMain/default/manifest", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"unique_name=annotations_commonMain\n").unwrap();
        zip.start_file(
            "commonMain/default/linkdata/package_org.intellij.lang.annotations/0_annotations.knm",
            opts,
        )
        .unwrap();
        std::io::Write::write_all(&mut zip, &annotation_knm("Language")).unwrap();
        zip.start_file("nonJvmMain/default/manifest", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"unique_name=annotations_nonJvmMain\n").unwrap();
        zip.start_file(
            "nonJvmMain/default/linkdata/package_org.intellij.lang.annotations/0_annotations.knm",
            opts,
        )
        .unwrap();
        std::io::Write::write_all(&mut zip, &annotation_knm("NonJvmOnly")).unwrap();
        zip.finish().unwrap();
    }
    // Concrete JVM jar placeholder (valid empty zip) with matching coordinates.
    {
        let file = std::fs::File::create(&jvm_jar).unwrap();
        let zip = zip::ZipWriter::new(file);
        zip.finish().unwrap();
    }

    write(
        "test-utils/src/commonMain/kotlin/p/Clean.kt",
        "package p\n\
         import org.intellij.lang.annotations.Language\n\
         fun text(@Language(\"JSON\") input: String) = input\n",
    );
    write(
        "test-utils/src/commonMain/kotlin/p/Missing.kt",
        "package p\n\
         import org.intellij.lang.annotations.MissingAnnotation\n\
         import org.intellij.lang.annotations.NonJvmOnly\n\
         fun f() {}\n",
    );

    let make_model = |jvm_has_annotations: bool| {
        let jvm_classpath = if jvm_has_annotations {
            serde_json::json!([{"ref": 1}])
        } else {
            serde_json::json!([])
        };
        let jvm_scopes = if jvm_has_annotations {
            serde_json::json!(["jvmMain"])
        } else {
            serde_json::json!([])
        };
        serde_json::json!({
            "version": 2,
            "build_system": "gradle",
            "jar_pool": [
                {
                    "id": "org.jetbrains:annotations:26.1.0",
                    "group": "org.jetbrains",
                    "artifact": "annotations",
                    "version": "26.1.0",
                    "classifier": "common",
                    "path": common_jar.to_string_lossy(),
                    "scope": "commonMain"
                },
                {
                    "id": "org.jetbrains:annotations:23.0.0",
                    "group": "org.jetbrains",
                    "artifact": "annotations",
                    "version": "23.0.0",
                    "path": jvm_jar.to_string_lossy(),
                    "scope": "jvmMain"
                }
            ],
            "modules": [{
                "id": ":test-utils",
                "path": "test-utils",
                "source_roots": [
                    {"path": "test-utils/src/commonMain/kotlin", "kind": "source", "language": "kotlin"}
                ],
                "dependency_refs": [
                    {"ref": 0, "scope": "commonMain"},
                    {"ref": 1, "scope": "jvmMain"}
                ],
                "compilations": [
                    {
                        "name": "commonMain",
                        "target_platform": "common",
                        "source_roots": ["test-utils/src/commonMain/kotlin"],
                        "scopes": ["commonMain"],
                        "classpath": [{"ref": 0}]
                    },
                    {
                        "name": "jvmMain",
                        "target_platform": "jvm",
                        "kmp_default_source_set": true,
                        "kmp_depends_on": ["commonMain"],
                        "source_roots": [],
                        "scopes": jvm_scopes,
                        "classpath": jvm_classpath,
                        "kmp_variants": {
                            "org.example:other": ["jvmApiElements"]
                        }
                    },
                    {
                        "name": "jsMain",
                        "target_platform": "js",
                        "kmp_default_source_set": true,
                        "kmp_depends_on": ["commonMain"],
                        "source_roots": [],
                        "scopes": ["jsMain"],
                        "kmp_variants": {
                            "org.jetbrains:annotations": ["jsApiElements"]
                        }
                    }
                ]
            }]
        })
        .to_string()
    };

    let common_view = |db: &VlieDatabase, vfs: &Vfs, suffix: &str| {
        let compilations = db.file_compilations().unwrap().by_file(db);
        db.workspace()
            .unwrap()
            .files(db)
            .iter()
            .copied()
            .find(|&id| {
                vfs.file_path(id).ends_with(suffix)
                    && compilations
                        .get(&id)
                        .is_some_and(|c| c.name == "commonMain")
            })
            .map(|id| db.lookup_file(id).expect("source file registered"))
            .unwrap_or_else(|| panic!("commonMain view for {suffix}"))
    };
    let codes_of = |db: &VlieDatabase, file: vlie_salsa::SourceFile| -> Vec<&'static str> {
        vlie_analysis::all_diagnostics(db, file)
            .iter()
            .map(|d| d.kind.code())
            .collect()
    };

    // 1. Concrete JVM artifact present: `Language` resolves cleanly in commonMain,
    // while `MissingAnnotation` and `NonJvmOnly` both report K03001.
    let idx = vlie_stubs::JarClassIndex::build_from_path(&common_jar, None).unwrap();
    assert!(
        idx.source_set("commonMain")
            .contains("org.intellij.lang.annotations.Language"),
        "synthesized commonMain klib must declare Language"
    );
    write(".vlie/project.json", &make_model(true));
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);
    assert!(
        report.model_warning.is_none(),
        "unexpected model warning: {:?}",
        report.model_warning
    );
    assert!(
        bootstrap_classpath(&mut db, &root).is_empty(),
        "unexpected classpath warnings"
    );
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let clean = common_view(&db, &vfs, "Clean.kt");
    let clean_codes = codes_of(&db, clean);
    assert!(
        clean_codes.is_empty(),
        "Language annotation must resolve cleanly in commonMain, got {clean_codes:?}"
    );

    let missing = common_view(&db, &vfs, "Missing.kt");
    let missing_diags = vlie_analysis::all_diagnostics(&db, missing);
    let k03001_count = missing_diags
        .iter()
        .filter(|d| d.kind.code() == "K03001")
        .count();
    assert_eq!(
        k03001_count, 2,
        "both MissingAnnotation and NonJvmOnly must report K03001 in commonMain, got {missing_diags:?}"
    );

    // 2. When jvmMain genuinely omits the library, `Language` stays unresolved in commonMain.
    write(".vlie/project.json", &make_model(false));
    let mut db2 = VlieDatabase::default();
    let mut vfs2 = Vfs::new();
    bootstrap_workspace(&mut db2, &mut vfs2, &root);
    assert!(
        bootstrap_classpath(&mut db2, &root).is_empty(),
        "unexpected classpath warnings"
    );
    db2.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let clean_missing = common_view(&db2, &vfs2, "Clean.kt");
    assert!(
        codes_of(&db2, clean_missing).contains(&"K03001"),
        "Language must report K03001 when a depending platform omits the library"
    );
}

/// REQ-9716: a classpath-only project model whose composite metadata archive
/// and concrete JVM artifact are referenced only from `compilation.classpath`
/// (with empty `dependency_refs` and `dependencies`) resolves the library
/// annotation end-to-end in `commonMain` while keeping `K03001` for missing
/// and non-JVM-only declarations.
#[test]
fn common_metadata_resolves_classpath_only_model_without_dependency_refs() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |rel: &str, body: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, body).unwrap();
    };

    let common_jar = root.join("libs/annotations-26.1.0-common.jar");
    let jvm_jar = root.join("libs/annotations-23.0.0.jar");
    std::fs::create_dir_all(common_jar.parent().unwrap()).unwrap();
    {
        let file = std::fs::File::create(&common_jar).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file(vlie_stubs::PROJECT_STRUCTURE_ENTRY, opts)
            .unwrap();
        std::io::Write::write_all(
            &mut zip,
            br#"{"projectStructure":{"variants":[
              {"name":"jvmApiElements","sourceSet":["commonMain"]},
              {"name":"jsApiElements","sourceSet":["nonJvmMain","commonMain"]}],
              "sourceSets":[
                {"name":"commonMain","dependsOn":[]},
                {"name":"nonJvmMain","dependsOn":["commonMain"]}]}}"#,
        )
        .unwrap();
        zip.start_file("commonMain/default/manifest", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"unique_name=annotations_commonMain\n").unwrap();
        zip.start_file(
            "commonMain/default/linkdata/package_org.intellij.lang.annotations/0_annotations.knm",
            opts,
        )
        .unwrap();
        std::io::Write::write_all(&mut zip, &annotation_knm("Language")).unwrap();
        zip.start_file("nonJvmMain/default/manifest", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"unique_name=annotations_nonJvmMain\n").unwrap();
        zip.start_file(
            "nonJvmMain/default/linkdata/package_org.intellij.lang.annotations/0_annotations.knm",
            opts,
        )
        .unwrap();
        std::io::Write::write_all(&mut zip, &annotation_knm("NonJvmOnly")).unwrap();
        zip.finish().unwrap();
    }
    {
        let file = std::fs::File::create(&jvm_jar).unwrap();
        let zip = zip::ZipWriter::new(file);
        zip.finish().unwrap();
    }

    write(
        "test-utils/src/commonMain/kotlin/p/Clean.kt",
        "package p\n\
         import org.intellij.lang.annotations.Language\n\
         fun text(@Language(\"JSON\") input: String) = input\n",
    );
    write(
        "test-utils/src/commonMain/kotlin/p/Missing.kt",
        "package p\n\
         import org.intellij.lang.annotations.MissingAnnotation\n\
         import org.intellij.lang.annotations.NonJvmOnly\n\
         fun f() {}\n",
    );

    let model = serde_json::json!({
        "version": 2,
        "build_system": "gradle",
        "jar_pool": [
            {
                "id": "org.jetbrains:annotations:26.1.0",
                "group": "org.jetbrains",
                "artifact": "annotations",
                "version": "26.1.0",
                "classifier": "common",
                "path": common_jar.to_string_lossy(),
                "scope": "commonMain"
            },
            {
                "id": "org.jetbrains:annotations:23.0.0",
                "group": "org.jetbrains",
                "artifact": "annotations",
                "version": "23.0.0",
                "path": jvm_jar.to_string_lossy(),
                "scope": "jvmMain"
            }
        ],
        "modules": [{
            "id": ":test-utils",
            "path": "test-utils",
            "source_roots": [
                {"path": "test-utils/src/commonMain/kotlin", "kind": "source", "language": "kotlin"}
            ],
            "compilations": [
                {
                    "name": "commonMain",
                    "target_platform": "common",
                    "source_roots": ["test-utils/src/commonMain/kotlin"],
                    "scopes": ["commonMain"],
                    "classpath": [{"ref": 0}]
                },
                {
                    "name": "jvmMain",
                    "target_platform": "jvm",
                    "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonMain"],
                    "source_roots": [],
                    "scopes": ["jvmMain"],
                    "classpath": [{"ref": 1}],
                    "kmp_variants": {}
                },
                {
                    "name": "jsMain",
                    "target_platform": "js",
                    "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonMain"],
                    "source_roots": [],
                    "scopes": ["jsMain"],
                    "kmp_variants": {
                        "org.jetbrains:annotations": ["jsApiElements"]
                    }
                }
            ]
        }]
    })
    .to_string();

    write(".vlie/project.json", &model);
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);
    assert!(
        report.model_warning.is_none(),
        "unexpected model warning: {:?}",
        report.model_warning
    );
    assert!(
        bootstrap_classpath(&mut db, &root).is_empty(),
        "unexpected classpath warnings"
    );
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let compilations = db.file_compilations().unwrap().by_file(&db);
    let common_view = |suffix: &str| {
        db.workspace()
            .unwrap()
            .files(&db)
            .iter()
            .copied()
            .find(|&id| {
                vfs.file_path(id).ends_with(suffix)
                    && compilations
                        .get(&id)
                        .is_some_and(|c| c.name == "commonMain")
            })
            .map(|id| db.lookup_file(id).expect("source file registered"))
            .unwrap_or_else(|| panic!("commonMain view for {suffix}"))
    };

    let clean_codes: Vec<&'static str> =
        vlie_analysis::all_diagnostics(&db, common_view("Clean.kt"))
            .iter()
            .map(|d| d.kind.code())
            .collect();
    assert!(
        clean_codes.is_empty(),
        "Language annotation must resolve cleanly in classpath-only model, got {clean_codes:?}"
    );

    let missing_diags = vlie_analysis::all_diagnostics(&db, common_view("Missing.kt"));
    let k03001_count = missing_diags
        .iter()
        .filter(|d| d.kind.code() == "K03001")
        .count();
    assert_eq!(
        k03001_count, 2,
        "MissingAnnotation and NonJvmOnly must report K03001 in classpath-only model, got {missing_diags:?}"
    );
}

/// A synced Maven model claims the core module but leaves the nested
/// examples listed only in its inactive profile outside the build.
fn write_inactive_examples_model(root: &Path) {
    let write = |relative: &str, text: &str| {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "pom.xml",
        "<project><packaging>pom</packaging><modules><module>core</module></modules>\
         <profiles><profile><id>examples</id><modules><module>examples</module></modules>\
         </profile></profiles></project>",
    );
    write("core/pom.xml", "<project/>");
    write(
        "examples/pom.xml",
        "<project><packaging>pom</packaging><modules><module>first</module>\
         <module>second</module></modules></project>",
    );
    write("examples/first/pom.xml", "<project/>");
    write("examples/second/pom.xml", "<project/>");
    write(
        ".vlie/project.json",
        r#"{"version": 4, "build_system": "maven", "modules": [{
            "id": ":core", "path": "core",
            "compiler": {"kotlin_language_version": "2.0"},
            "source_roots": [
                {"path": "core/src/main/kotlin", "kind": "source", "language": "kotlin"},
                {"path": "core/src/test/kotlin", "kind": "test", "language": "kotlin"}
            ],
            "compilations": [
                {"name": "main", "source_roots": ["core/src/main/kotlin"], "scopes": ["compile"]},
                {"name": "test", "source_roots": ["core/src/test/kotlin"], "scopes": ["test"]}
            ]
        }]}"#,
    );
}

/// REQ-9760, REQ-5802: nested modules of an inactive Maven profile stay
/// indexed for navigation. Their same-named Kotlin classifiers cannot
/// produce errors or collide with a classifier in the default build.
/// Kotlinc 2.4.20 at language level 2.0 accepts the independent
/// main and test compilations, including the same-named Record classes,
/// and rejects each pair of colliding declarations compiled together.
#[test]
fn inactive_nested_kotlin_examples_do_not_redeclare_classifiers() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    write_inactive_examples_model(&root);

    let files = [
        (
            "core/src/main/kotlin/demo/Record.kt",
            "package demo\ndata class Record(val id: Int)",
            true,
        ),
        (
            "core/src/test/kotlin/demo/RecordTest.kt",
            "package demo\nclass RecordTest { fun value() = 0 }",
            true,
        ),
        (
            "core/src/test/kotlin/demo/Record.kt",
            "package demo\ndata class Record(val label: String)",
            true,
        ),
        (
            "examples/first/src/main/kotlin/demo/Record.kt",
            "package demo\ndata class Record(val title: String)",
            false,
        ),
        (
            "examples/second/src/main/kotlin/demo/Record.kt",
            "package demo\ndata class Record(val count: Long)",
            false,
        ),
        (
            "examples/first/src/test/kotlin/demo/RecordTest.kt",
            "package demo\nclass RecordTest { fun value() = 1 }",
            false,
        ),
        (
            "examples/second/src/test/kotlin/demo/RecordTest.kt",
            "package demo\nclass RecordTest { fun value() = 2 }",
            false,
        ),
    ];
    // Both pairs are genuine redeclarations within their own scope.
    // Only the default build's pair contributes errors to the report.
    let collisions = [
        (
            "core/src/main/kotlin/demo/First.kt",
            "package demo\nclass Collision",
            true,
        ),
        (
            "core/src/main/kotlin/demo/Second.kt",
            "package demo\nclass Collision(val number: Int)",
            true,
        ),
        (
            "examples/first/src/main/kotlin/demo/First.kt",
            "package demo\nclass DormantCollision",
            false,
        ),
        (
            "examples/first/src/main/kotlin/demo/Second.kt",
            "package demo\nclass DormantCollision(val number: Int)",
            false,
        ),
    ];
    for (relative, text, _) in files.into_iter().chain(collisions) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &root);
    assert!(
        report.model_warning.is_none(),
        "unexpected model warning: {:?}",
        report.model_warning
    );
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let build = db.default_build().expect("default build recorded");
    for (path, _, built) in files {
        let id = vfs.lookup(&root.join(path)).expect("source indexed");
        assert_eq!(build.builds(&db, id), built, "{path}");
        let source = db.lookup_file(id).expect("source registered");
        let diagnostics = vlie_analysis::all_diagnostics(&db, source);
        assert!(
            !diagnostics.iter().any(|d| {
                d.kind == vlie_common::DiagnosticKind::KClassifierRedeclaration
                    || (!built && d.kind.default_severity() == vlie_common::Severity::Error)
            }),
            "{path}: {diagnostics:?}"
        );
    }
    for (path, _, built) in collisions {
        let id = vfs.lookup(&root.join(path)).expect("source indexed");
        let source = db.lookup_file(id).expect("source registered");
        assert_eq!(build.builds(&db, id), built, "{path}");
        let semantic = vlie_analysis::semantic_diagnostics(&db, source);
        assert!(
            semantic
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::KClassifierRedeclaration),
            "{path}: {semantic:?}"
        );
        let diagnostics = vlie_analysis::all_diagnostics(&db, source);
        assert_eq!(
            diagnostics
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::KClassifierRedeclaration),
            built,
            "{path}: {diagnostics:?}"
        );
        if !built {
            assert!(
                !diagnostics
                    .iter()
                    .any(|d| d.kind.default_severity() == vlie_common::Severity::Error),
                "{path}: {diagnostics:?}"
            );
        }
    }
}
