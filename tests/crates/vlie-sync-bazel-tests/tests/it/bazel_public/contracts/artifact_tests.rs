// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source and archive observations used by Bazel model construction.

use std::io::{Cursor, ErrorKind};

use super::*;
use vlie_test_mocks::MemoryWorkspaceSource;

fn archive(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.add_directory("empty/", options).unwrap();
    for (name, contents) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(contents.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn bazel_artifact_source_disk_and_memory_contract() {
    use model::{BazelArtifactSource, DiskBazelArtifactSource};
    use std::io::{Read, Seek, SeekFrom};

    let temp = tempfile::tempdir().unwrap();
    let root =
        vlie_project_model::trust::strip_verbatim_prefix(&temp.path().canonicalize().unwrap());
    let workspace = root.join("workspace");
    let execution = root.join("execroot");
    let artifact = execution.join("generated.srcjar");
    let classes = execution.join("classes");
    fs::create_dir(&workspace).unwrap();
    fs::create_dir_all(&classes).unwrap();
    fs::write(&artifact, b"artifact").unwrap();

    // The execution root may lie outside the source workspace.
    let mut memory = MemoryWorkspaceSource::new(&workspace);
    memory.directory(&classes);
    memory.file(&artifact, b"artifact");
    let disk = DiskBazelArtifactSource;
    for (name, source) in [
        ("disk", &disk as &dyn BazelArtifactSource),
        ("memory", &memory as &dyn BazelArtifactSource),
    ] {
        assert!(source.exists(&artifact), "{name}");
        assert!(source.is_file(&artifact), "{name}");
        assert!(source.exists(&classes), "{name}");
        assert!(!source.is_file(&classes), "{name}");
        let missing = execution.join("missing");
        assert!(!source.exists(&missing), "{name}");
        assert!(!source.is_file(&missing), "{name}");

        let mut opened = source.open(&artifact).unwrap();
        let mut content = Vec::new();
        Read::read_to_end(&mut opened, &mut content).unwrap();
        assert_eq!(content, b"artifact", "{name}");
        Seek::seek(&mut opened, SeekFrom::Start(3)).unwrap();
        content.clear();
        Read::read_to_end(&mut opened, &mut content).unwrap();
        assert_eq!(content, b"ifact", "{name}");

        let dest = workspace.join(format!("{name}.srcjar"));
        source.copy_file(&artifact, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"artifact", "{name}");
        for (path, error) in [
            (&missing, ErrorKind::NotFound),
            (&classes, ErrorKind::InvalidInput),
        ] {
            assert!(
                matches!(source.open(path), Err(err) if err.kind() == error),
                "{name}"
            );
            assert_eq!(
                source.copy_file(path, &dest).unwrap_err().kind(),
                error,
                "{name}"
            );
        }
        assert_eq!(fs::read(&dest).unwrap(), b"artifact", "{name}");
        assert!(source.copy_file(&artifact, &missing.join("out")).is_err());
    }
}

#[test]
fn source_observations_group_local_roots_and_stage_only_safe_generated_files() {
    let workspace = tempfile::tempdir().unwrap();
    let root =
        vlie_project_model::trust::strip_verbatim_prefix(&workspace.path().canonicalize().unwrap());
    let execution = root.join("execroot");
    let mut source = MemoryWorkspaceSource::new(&root);
    for (path, text) in [
        ("Root.java", "class Root {}"),
        ("src/a/A.java", "class A {}"),
        ("src/b/B.java", "class B {}"),
        ("other/C.java", "class C {}"),
    ] {
        source.file(root.join(path), text);
    }
    source.file(
        execution.join("external/repo/External.java"),
        "class External {}",
    );
    source.file(execution.join("gen/Fallback.java"), "class Fallback {}");
    source.file(execution.join("src/Remote.java"), "class Remote {}");
    source.directory(execution.join("gen/Directory.java"));
    source.file(
        execution.join("gen/generated.srcjar"),
        archive(&[
            ("generated/Jar.java", "class Jar {}"),
            ("generated/Skip.kt", "class Skip"),
            ("../Escape.java", "class Escape {}"),
            ("/Absolute.java", "class Absolute {}"),
            ("generated/readme.txt", "ignore"),
        ]),
    );
    let target: model::AspectTarget = serde_json::from_value(json!({
        "label": "//:app", "kind": "java_library",
        "srcs": [
            {"path":"Root.java"}, {"path":"src/a/A.java"}, {"path":"src/a/A.java"},
            {"path":"src/b/B.java"}, {"path":"other/C.java"},
            {"path":"src/Remote.java"},
            {"path":"external/repo/External.java", "short_path":"../repo/External.java"}
        ],
        "generated_srcs": [
            {"path":"gen/Fallback.java", "short_path":"../repo/../Escape.java"},
            {"path":"gen/Directory.java"}, {"path":"gen/Missing.java"}
        ],
        "generated_srcjars": [{"path":"gen/generated.srcjar"}, {"path":"gen/Missing.srcjar"}]
    }))
    .unwrap();

    let config = model::prepare_project_config_from(
        &source,
        &root,
        &execution,
        vec![target],
        &FxHashSet::default(),
    )
    .unwrap()
    .commit(&root)
    .unwrap();
    let module = &config.modules[0];
    let hand_roots: Vec<_> = module
        .source_roots
        .iter()
        .filter(|root| !root.generated)
        .map(|root| root.path.as_str())
        .collect();
    assert_eq!(hand_roots, [".", "other", "src"]);
    let comp = &module.compilations[0];
    assert_eq!(
        comp.source_filter.as_ref().unwrap().includes,
        [
            "C.java",
            "Root.java",
            "_external/repo/External.java",
            "a/A.java",
            "b/B.java",
            "gen/Fallback.java",
            "generated/Jar.java",
            "src/Remote.java",
        ]
    );
    assert!(comp.generated_sources_incomplete);
    let generated = module
        .source_roots
        .iter()
        .find(|root| root.generated)
        .unwrap();
    let staging = root.join(&generated.path);
    for (file, contents) in [
        ("_external/repo/External.java", "class External {}"),
        ("gen/Fallback.java", "class Fallback {}"),
        ("generated/Jar.java", "class Jar {}"),
        ("src/Remote.java", "class Remote {}"),
    ] {
        assert_eq!(fs::read_to_string(staging.join(file)).unwrap(), contents);
    }
    for file in [
        "generated/Skip.kt",
        "generated/readme.txt",
        "Absolute.java",
        "gen/Directory.java",
        "../Escape.java",
    ] {
        assert!(
            !staging.join(file).exists(),
            "unexpected generated artifact {file}"
        );
    }
    assert!(!root.join("src/a/A.java").exists());
    assert!(!execution.exists());
}

#[test]
fn source_observation_read_failures_discard_staging_and_preserve_live_sources() {
    for (archive, malformed) in [(false, false), (true, false), (true, true)] {
        let workspace = tempfile::tempdir().unwrap();
        let root = vlie_project_model::trust::strip_verbatim_prefix(
            &workspace.path().canonicalize().unwrap(),
        );
        let execution = root.join("execroot");
        let live = root.join(".vlie/bazel-gen/old/Old.java");
        write_file(&live, "class Old {}");
        let mut source = MemoryWorkspaceSource::new(&root);
        source.file(execution.join("gen/Good.java"), "class Good {}");
        let mut target = json!({
            "label": "//:app", "kind": "java_library",
            "generated_srcs": [{"path":"gen/Good.java"}]
        });
        if archive {
            target["generated_srcjars"] = json!([{"path":"gen/Bad.srcjar"}]);
            if malformed {
                source.file(execution.join("gen/Bad.srcjar"), "not a zip archive");
            } else {
                source.unreadable(execution.join("gen/Bad.srcjar"));
            }
        } else {
            target["generated_srcs"]
                .as_array_mut()
                .unwrap()
                .push(json!({"path":"gen/Bad.java"}));
            source.unreadable(execution.join("gen/Bad.java"));
        }
        let target = serde_json::from_value(target).unwrap();
        let result = model::prepare_project_config_from(
            &source,
            &root,
            &execution,
            vec![target],
            &FxHashSet::default(),
        );
        if malformed {
            assert!(
                matches!(result, Err(SyncError::ParseError(message)) if message.contains("Bad.srcjar"))
            );
        } else {
            assert!(
                matches!(result, Err(SyncError::IoError(error)) if error.kind() == ErrorKind::PermissionDenied)
            );
        }
        assert_eq!(fs::read_to_string(&live).unwrap(), "class Old {}");
        assert_eq!(fs::read_dir(root.join(".vlie")).unwrap().count(), 1);
    }
}

#[test]
fn classpath_observations_include_directories_and_detect_each_missing_artifact_kind() {
    for missing in [
        None,
        Some("boot.jar"),
        Some("processor.jar"),
        Some("classes"),
        Some("ignored-boot.jar"),
    ] {
        let workspace = tempfile::tempdir().unwrap();
        let root = vlie_project_model::trust::strip_verbatim_prefix(
            &workspace.path().canonicalize().unwrap(),
        );
        let execution = root.join("execroot");
        let mut source = MemoryWorkspaceSource::new(&root);
        source.file(root.join("Source.java"), "class Source {}");
        for path in ["boot.jar", "processor.jar"] {
            if missing != Some(path) {
                source.file(execution.join(path), []);
            }
        }
        if missing != Some("classes") {
            source.directory(execution.join("classes"));
        }
        let mut target = json!({
            "label":"//:app", "kind":"java_library", "srcs":[{"path":"Source.java"}],
            "boot_classpath":["boot.jar"], "processor_classpath":["processor.jar"],
            "compile_classpath":["classes"]
        });
        if missing == Some("ignored-boot.jar") {
            target["boot_classpath"] = json!(["ignored-boot.jar"]);
            target["javac_options"] = json!(["--release", "17"]);
        }
        let config = model::prepare_project_config_from(
            &source,
            &root,
            &execution,
            vec![serde_json::from_value(target).unwrap()],
            &FxHashSet::default(),
        )
        .unwrap()
        .commit(&root)
        .unwrap();
        let comp = &config.modules[0].compilations[0];
        assert_eq!(
            comp.classpath_incomplete,
            missing.is_some_and(|path| path != "ignored-boot.jar"),
            "{missing:?}"
        );
        assert!(!comp.generated_sources_incomplete);
        assert_eq!(comp.classpath.len(), 1);
        assert!(config.jar_pool[0].path.ends_with("/classes"));
    }
}

#[test]
fn ksp2_provider_observations_read_services_and_ignore_malformed_or_absent_services() {
    let workspace = tempfile::tempdir().unwrap();
    let root =
        vlie_project_model::trust::strip_verbatim_prefix(&workspace.path().canonicalize().unwrap());
    let execution = root.join("execroot");
    let mut source = MemoryWorkspaceSource::new(&root);
    source.file(root.join("app/Source.kt"), "class Source");
    let service = "META-INF/services/com.google.devtools.ksp.processing.SymbolProcessorProvider";
    source.file(
        execution.join("provider.jar"),
        archive(&[(
            service,
            " # comment\ncom.First # comment\ncom.Second\ncom.First\n",
        )]),
    );
    source.file(
        execution.join("ordinary.jar"),
        archive(&[("README", "no service")]),
    );
    source.file(execution.join("malformed.jar"), "not an archive");
    source.file(
        execution.join("bad-service.jar"),
        archive(&[(service, " ")]),
    );
    let mut target: model::AspectTarget = serde_json::from_value(json!({
        "label":"//app:app", "kind":"kt_jvm_library", "is_kotlin":true,
        "srcs":[{"path":"app/Source.kt"}]
    }))
    .unwrap();
    let graph = actions::parse_actions(json!({
        "targets":[{"id":1,"label":"//app:app"}],
        "actions":[
            {"targetId":1,"mnemonic":"KotlinCompile","arguments":["--sources","app/Source.kt"]},
            {"targetId":1,"mnemonic":"KotlinKsp2","arguments":["--processor_classpath","provider.jar","ordinary.jar","malformed.jar","bad-service.jar","missing.jar"]}
        ]
    }).to_string().as_bytes()).unwrap();
    target.apply_actions(graph.actions_for(&target));
    let config = model::prepare_project_config_from(
        &source,
        &root,
        &execution,
        vec![target],
        &FxHashSet::default(),
    )
    .unwrap()
    .commit(&root)
    .unwrap();
    let module = &config.modules[0];
    assert_eq!(
        module.compiler.as_ref().unwrap().annotation_processors,
        ["com.First", "com.Second"]
    );
    assert!(module.compilations[0].classpath_incomplete);
    assert!(!module.compilations[0].generated_sources_incomplete);
}
