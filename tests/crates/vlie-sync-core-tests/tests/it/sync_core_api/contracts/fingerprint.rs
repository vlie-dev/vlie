// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_sync_core::{BuildTool, fingerprint::Inputs};

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("a file path has a directory"))
            .expect("the directory is created");
        std::fs::write(path, content).expect("the file is written");
    }

    /// REQ-6223: the tool, the JDK, the Kotlin version from either source,
    /// `.vlie.toml`, the build files and the Vlie version each change the
    /// fingerprint.
    #[test]
    fn each_input_of_a_build_changes_its_fingerprint() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let (root, jdk17, jdk21) = (
            dir.path().join("root"),
            dir.path().join("jdk17"),
            dir.path().join("jdk21"),
        );
        write(&root, "build.gradle.kts", "plugins { java }\n");
        write(&jdk17, "release", "JAVA_VERSION=\"17\"\n");
        write(&jdk21, "release", "JAVA_VERSION=\"21\"\n");
        let read = |tool, jdk: &Path| Inputs::read(&root, tool, Some(jdk));
        let base = read(BuildTool::Gradle, &jdk17);
        assert_eq!(base, read(BuildTool::Gradle, &jdk17));

        let mut seen = vec![base.fingerprint()];
        let mut differs = |inputs: Inputs| {
            let fingerprint = inputs.fingerprint();
            assert!(!seen.contains(&fingerprint), "{inputs:?}");
            seen.push(fingerprint);
        };
        differs(read(BuildTool::Maven, &jdk17));
        differs(read(BuildTool::Gradle, &jdk21));
        differs(Inputs::read(&root, BuildTool::Gradle, None));
        differs(Inputs {
            version: "0.0.0-other",
            ..base.clone()
        });

        write(&root, "src/main/kotlin/A.kt", "class A\n");
        write(
            &root,
            "build.gradle.kts",
            "kotlinOptions { languageVersion = \"2.1\" }\n",
        );
        let convention = read(BuildTool::Gradle, &jdk17);
        assert_ne!(convention.kotlin, base.kotlin);
        differs(Inputs {
            build_files: base.build_files.clone(),
            ..convention
        });

        write(&root, "build.gradle.kts", "plugins { java }\n");
        write(&root, ".vlie.toml", "[project]\nkotlin_version = \"2.0\"\n");
        let configured = read(BuildTool::Gradle, &jdk17);
        assert_ne!(configured.kotlin, base.kotlin);
        differs(Inputs {
            settings: base.settings,
            ..configured.clone()
        });
        differs(Inputs {
            kotlin: base.kotlin,
            ..configured
        });

        std::fs::remove_file(root.join(".vlie.toml")).expect("the file is removed");
        write(&root, "build.gradle.kts", "plugins { java }\n// changed\n");
        differs(read(BuildTool::Gradle, &jdk17));
    }
}

#[test]
fn observed_fingerprint_reads_conventions_config_and_exact_model_hashes() {
    use vlie_sync_core::{BuildTool, SyncError, fingerprint::Inputs};
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-build-fingerprint").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    source.file(
        root.join("build.gradle.kts"),
        "kotlinOptions { languageVersion = \"2.1\" }",
    );
    source.file(root.join("src/main/kotlin/A.kt"), "class A");
    let read = |source: &MemoryWorkspaceSource| {
        Inputs::read_from(
            source,
            source,
            &root,
            BuildTool::Gradle,
            Some((Some(21), Some(25))),
        )
    };
    let observed = read(&source);
    assert!(!observed.kotlin.is_empty());
    assert_eq!(observed.fingerprint().to_hex().len(), 64);
    let user = root.join("user-config.toml");
    source.user_config(&user);
    source.file(&user, "[project]\nkotlin_version = \"2.2\"");
    let fallback = read(&source);
    assert_ne!(observed.kotlin, fallback.kotlin);
    assert_ne!(observed.settings, fallback.settings);
    source.file(
        root.join(".vlie.toml"),
        "[project]\nkotlin_version = \"2.0\"",
    );
    let configured = read(&source);
    assert_ne!(observed.kotlin, configured.kotlin);
    assert_ne!(fallback.kotlin, configured.kotlin);
    assert_ne!(observed.settings, configured.settings);
    assert_ne!(observed.fingerprint(), configured.fingerprint());
    let mut model: vlie_project_model::ProjectConfig =
        serde_json::from_str(r#"{"version":4,"modules":[]}"#).unwrap();
    assert!(!configured.held_by_from(&model, || panic!("no model hashes")));
    model.build_files = Some(configured.build_files.clone());
    assert!(configured.held_by_from(&model, || Ok(configured.clone())));
    assert!(!configured.held_by_from(&model, || Err(SyncError::Cancelled)));
    source.file(root.join("build.gradle.kts"), "// changed");
    assert!(!configured.held_by_from(&model, || Ok(read(&source))));
    model.build_files.as_mut().unwrap().clear();
    assert!(!configured.held_by_from(&model, || panic!("missing recorded hash")));
}
