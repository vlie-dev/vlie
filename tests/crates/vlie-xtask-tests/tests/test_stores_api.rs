// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Gradle store lifecycle and Maven preparation orchestration.

use vlie_test_support as _;

mod maven {
    const EXPECTED_SYNC_GOALS: &[&str] = &[
        "help:effective-pom",
        "test-compile",
        "-Dmaven.main.skip=true",
        "dependency:tree",
        "dependency:list",
    ];
    use anyhow::{Context, Result};
    use std::path::Path;
    use vlie_xtask_test_stores::maven_repository::{Maven, fill_sync_tests, warm_cache};

    const CACHE_GOALS: &[&str] = &["help:effective-pom", "install"];

    #[test]
    fn cache_falls_back_to_the_central_mirror() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("maven");
        let mut maven = Scripted::new(&[false, true]);
        warm_cache(&mut maven, &project, CACHE_GOALS).unwrap();
        let settings = directory.path().join("mirror-settings.xml");
        assert_eq!(maven.calls[0].0, project);
        assert_eq!(
            maven.calls[0]
                .1
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            CACHE_GOALS
        );
        let mut mirrored = vec![
            "-s".to_owned(),
            settings.display().to_string(),
            "-U".to_owned(),
        ];
        mirrored.extend(CACHE_GOALS.iter().map(|goal| (*goal).to_owned()));
        assert_eq!(maven.calls[1], (project.clone(), mirrored));
        let settings_text = std::fs::read_to_string(&settings).unwrap();
        assert!(settings_text.contains("<mirrorOf>central</mirrorOf>"));
        assert!(settings_text.contains("maven-central.storage-download.googleapis.com"));
        // A failure on the mirror too still fails the job.
        let mut failing = Scripted::new(&[false, false]);
        assert!(warm_cache(&mut failing, &project, CACHE_GOALS).is_err());
    }

    #[test]
    fn a_warm_cache_makes_no_mirror_request() {
        let directory = tempfile::tempdir().unwrap();
        let mut maven = Scripted::new(&[true]);
        warm_cache(&mut maven, &directory.path().join("maven"), CACHE_GOALS).unwrap();
        assert_eq!(maven.calls.len(), 1);
        assert!(!directory.path().join("mirror-settings.xml").exists());
    }

    #[test]
    fn the_sync_test_plugins_are_downloaded_and_then_proved_offline() {
        let root = vlie_xtask_core::workspace::workspace_root().unwrap();
        let mut maven = Scripted::new(&[true, true]);
        fill_sync_tests(&mut maven, &root).unwrap();
        assert_eq!(
            maven.calls[0]
                .1
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            EXPECTED_SYNC_GOALS
        );
        assert_eq!(maven.calls[1].1[0], "-o");
        assert_eq!(
            maven.calls[1].1[1..]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            EXPECTED_SYNC_GOALS
        );
    }

    /// A Maven that answers each run from a script and records its calls.
    pub(super) struct Scripted {
        pub(super) answers: Vec<bool>,
        pub(super) calls: Vec<(std::path::PathBuf, Vec<String>)>,
        pub(super) sources: Vec<String>,
    }

    impl Scripted {
        pub(super) fn new(answers: &[bool]) -> Self {
            Self {
                answers: answers.iter().rev().copied().collect(),
                calls: Vec::new(),
                sources: Vec::new(),
            }
        }
    }

    impl Maven for Scripted {
        fn run(&mut self, project: &Path, args: &[String]) -> Result<bool> {
            self.calls.push((project.to_path_buf(), args.to_vec()));
            if let Ok(source) =
                std::fs::read_to_string(project.join("src/main/java/example/App.java"))
            {
                self.sources.push(source);
            }
            self.answers.pop().context("a scripted answer")
        }
    }
}

mod e2e {
    const MODEL_GOALS: &[&str] = &[
        "help:effective-pom",
        "process-test-sources",
        "-Dmaven.main.skip=true",
        "dependency:tree",
        "dependency:list",
    ];
    const GOALS: &[&str] = &[
        "help:effective-pom",
        "dependency:tree",
        "dependency:list",
        "install",
    ];
    const BROKEN: &str = "int broken = \"wrong\";";
    const FIXED: &str = "int broken = 1;";
    use super::maven::Scripted;
    use vlie_xtask_test_stores::prepare_e2e::prepare;

    fn e2e_fixture() -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("maven/src/main/java/example");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(
            source.join("App.java"),
            format!("class App {{ {BROKEN} }}\n"),
        )
        .unwrap();
        directory
    }

    #[test]
    fn the_model_project_is_warmed_and_then_run_offline() {
        let model = e2e_fixture();
        let mut maven = Scripted::new(&[true, true]);
        let project = model.path().join("maven");
        prepare(&mut maven, model.path(), Some(&project), false, None).unwrap();
        assert_eq!(
            maven.calls[0]
                .1
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            MODEL_GOALS
        );
        assert_eq!(maven.calls[1].1[0], "-o");
        assert_eq!(
            maven.calls[1].1[1..]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            MODEL_GOALS
        );
    }

    #[test]
    fn the_project_is_fixed_warmed_and_run_offline_and_sets_maven_args() {
        let e2e = e2e_fixture();
        let github_env = e2e.path().join("github-env");
        let mut maven = Scripted::new(&[true, true]);
        prepare(
            &mut maven,
            e2e.path(),
            None,
            false,
            Some(github_env.clone()),
        )
        .unwrap();
        assert_eq!(maven.calls.len(), 2);
        assert_eq!(
            maven.calls[0]
                .1
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            GOALS
        );
        assert_eq!(maven.calls[1].1[0], "-o");
        assert_eq!(
            maven.calls[1].1[1..]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            GOALS
        );
        assert_eq!(
            std::fs::read_to_string(github_env).unwrap(),
            "MAVEN_ARGS=-o\n"
        );
        // Maven saw the fixed source, and the fixture keeps its defect.
        assert!(maven.sources.iter().all(|source| source.contains(FIXED)));
        let original = e2e.path().join("maven/src/main/java/example/App.java");
        assert!(std::fs::read_to_string(original).unwrap().contains(BROKEN));
    }

    #[test]
    fn a_cache_hit_skips_the_warm_up() {
        let e2e = e2e_fixture();
        let mut maven = Scripted::new(&[true]);
        prepare(&mut maven, e2e.path(), None, true, None).unwrap();
        assert_eq!(maven.calls.len(), 1);
        assert_eq!(maven.calls[0].1[0], "-o");
    }

    #[test]
    fn an_incomplete_cache_fails_the_offline_run() {
        let e2e = e2e_fixture();
        let mut maven = Scripted::new(&[true, false]);
        let error = prepare(&mut maven, e2e.path(), None, false, None).unwrap_err();
        assert!(error.to_string().contains("offline"));
    }
}

mod gradle {
    use std::fs;
    use vlie_xtask_test_stores::gradle_store::{GradleInitScript, GradleStore};
    const STORE_MARKER: &str = ".vlie-gradle-test-store";

    #[test]
    fn parses_project_config_version_from_workspace() {
        let root = vlie_xtask_core::workspace::workspace_root().expect("workspace root");
        let init = GradleInitScript::read(&root).expect("bundled Gradle init script");
        let version = init.schema;
        assert!(version >= 1);
        let script = init.source;
        assert!(script.contains(&format!("version: {version}, build_system: 'gradle'")));
        assert!(!script.contains("@SCHEMA@"));
    }

    #[test]
    fn extracts_only_reusable_caches_and_marks_store_read_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let raw = dir.path().join("raw");
        let out = dir.path().join("store");

        let write = |rel: &str, bytes: &[u8]| {
            let path = raw.join(rel);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, bytes).expect("write");
        };

        // Reusable entries that should be kept (including native `.lock`
        // readiness flags that Gradle's NativeLibraryLocator checks).
        write("native/0.2.8/libgradle.so", b"so");
        write("native/0.2.8/libgradle.so.lock", b"true");
        write("caches/9.9.3/groovy-dsl/abc/init.class", b"class");
        write("caches/9.9.3/generated-gradle-jars/api.jar", b"jar");

        // Cache lock files, gc metadata, and ephemeral/path-dependent caches to drop.
        write("caches/9.9.3/groovy-dsl/groovy-dsl.lock", b"lock");
        write("caches/9.9.3/groovy-dsl/gc.properties", b"gc");
        write("caches/9.9.3/fileHashes/fileHashes.bin", b"hashes");
        write("caches/jars-9/abc/init", b"instrumented");
        write("caches/journal-1/file-access.bin", b"journal");
        write("caches/modules-2/files-2.1/dep.jar", b"dep");
        write("daemon/9.9.3/registry.bin", b"daemon");

        GradleStore::new(&out)
            .populate_from(&raw)
            .expect("extract read-only store");

        assert!(out.join(STORE_MARKER).is_file());
        assert!(out.join("native/0.2.8/libgradle.so").is_file());
        assert_eq!(
            fs::read(out.join("native/0.2.8/libgradle.so.lock")).expect("native lock"),
            b"true"
        );
        assert!(out.join("caches/9.9.3/groovy-dsl/abc/init.class").is_file());
        assert!(
            out.join("caches/9.9.3/generated-gradle-jars/api.jar")
                .is_file()
        );

        assert!(!out.join("caches/9.9.3/groovy-dsl/groovy-dsl.lock").exists());
        assert!(!out.join("caches/9.9.3/groovy-dsl/gc.properties").exists());
        assert!(!out.join("caches/9.9.3/fileHashes").exists());
        assert!(!out.join("caches/jars-9").exists());
        assert!(!out.join("caches/journal-1").exists());
        assert!(!out.join("caches/modules-2").exists());
        assert!(!out.join("daemon").exists());

        assert!(
            fs::metadata(out.join("caches/9.9.3/groovy-dsl/abc/init.class"))
                .expect("meta")
                .permissions()
                .readonly()
        );
        assert!(fs::metadata(&out).expect("meta").permissions().readonly());

        // Restore write permissions so tempfile cleanup succeeds cleanly.
        GradleStore::new(&out)
            .prepare_for_replacement()
            .expect("remove prepared store");
    }

    #[test]
    fn a_gradle_run_that_compiled_no_init_script_gives_no_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let raw = dir.path().join("raw");
        let out = dir.path().join("store");
        fs::create_dir_all(raw.join("native/0.2.8")).expect("mkdir");
        fs::create_dir_all(raw.join("caches/9.9.3/fileHashes")).expect("mkdir");
        let error = GradleStore::new(&out)
            .populate_from(&raw)
            .expect_err("nothing to reuse");
        assert!(error.to_string().contains("groovy-dsl"), "{error}");
        assert!(!out.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_store_entry_the_copy_would_leave_out_is_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let native = dir.path().join("raw/native/0.2.8");
        fs::create_dir_all(&native).expect("mkdir");
        fs::write(native.join("libgradle.so"), b"so").expect("write");
        std::os::unix::fs::symlink("libgradle.so", native.join("link.so")).expect("link");
        fs::create_dir_all(dir.path().join("raw/caches/9.9.3/groovy-dsl")).expect("mkdir");
        let error = GradleStore::new(&dir.path().join("out"))
            .populate_from(&dir.path().join("raw"))
            .expect_err("a store without the entry must not pass as complete");
        assert!(error.to_string().contains("link.so"), "{error}");
    }

    #[test]
    fn refuses_to_overwrite_unrelated_non_empty_directory_and_replaces_marked_store() {
        let dir = tempfile::tempdir().expect("tempdir");

        // An unrelated non-empty directory is refused and left untouched.
        let unrelated = dir.path().join("unrelated");
        fs::create_dir_all(&unrelated).expect("mkdir");
        fs::write(unrelated.join("keep.txt"), b"important").expect("write");
        let err = GradleStore::new(&unrelated)
            .prepare_for_replacement()
            .expect_err("must refuse");
        assert!(err.to_string().contains(STORE_MARKER), "{err}");
        assert_eq!(
            fs::read(unrelated.join("keep.txt")).expect("kept"),
            b"important"
        );

        // A regular file path is also refused.
        let file = dir.path().join("a-file");
        fs::write(&file, b"data").expect("write");
        assert!(GradleStore::new(&file).prepare_for_replacement().is_err());

        // An empty directory is accepted.
        let empty = dir.path().join("empty");
        fs::create_dir_all(&empty).expect("mkdir");
        GradleStore::new(&empty)
            .prepare_for_replacement()
            .expect("empty dir accepted");

        // A previously prepared read-only store carrying the marker is replaced.
        let store = dir.path().join("store");
        let raw = dir.path().join("raw");
        fs::create_dir_all(raw.join("caches/9.9.3/groovy-dsl")).expect("mkdir");
        fs::write(raw.join("caches/9.9.3/groovy-dsl/stale.txt"), b"old").expect("stale");
        let target = GradleStore::new(&store);
        target.populate_from(&raw).expect("read-only store");
        target
            .prepare_for_replacement()
            .expect("marked store replaced");
        assert!(!store.exists());
    }
}
