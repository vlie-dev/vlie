// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie_salsa::{ClassOutputDirectory, VlieDatabase};
use vlie_vfs::Vfs;
use vlie_workspace::bootstrap_workspace;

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
            "version": vlie_project_model::PROJECT_CONFIG_VERSION,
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
        vlie_analysis::compilation_diagnostics(db).iter().any(|d| {
            d.diagnostic.kind == vlie_diagnostics::DiagnosticKind::OutputDirRequiredWithModule
        })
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

    model["version"] = serde_json::json!(vlie_project_model::PROJECT_CONFIG_VERSION);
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
