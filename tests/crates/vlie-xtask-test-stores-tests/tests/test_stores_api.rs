// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle and Maven test-store preparation contracts.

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
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
    use vlie_test_mocks::xtask_external::ScriptedCalls;
    use vlie_xtask_core::filesystem::ReadFileSystem;
    use vlie_xtask_core::filesystem::effects::FileSystem;
    use vlie_xtask_test_stores::maven_repository::{Maven, fill_sync_tests, warm_cache};

    const CACHE_GOALS: &[&str] = &["help:effective-pom", "install"];

    fn fixture() -> MemoryFileSystem {
        let mut files = MemoryFileSystem::default();
        files.put_directory("probe/maven");
        files
    }

    #[test]
    fn cache_falls_back_to_the_central_mirror() {
        let mut files = fixture();
        let directory = Path::new("probe");
        let project = directory.join("maven");
        let mut maven = Scripted::new(&[false, true]);
        warm_cache(&mut files, &mut maven, &project, CACHE_GOALS).unwrap();
        let settings = directory.join("mirror-settings.xml");
        assert_eq!(maven.calls()[0].0, project);
        assert_eq!(
            maven.calls()[0]
                .1
                .iter()
                .map(|argument| argument.to_str().unwrap())
                .collect::<Vec<_>>(),
            CACHE_GOALS
        );
        let mut mirrored = vec![
            OsString::from("-s"),
            settings.as_os_str().to_owned(),
            OsString::from("-U"),
        ];
        mirrored.extend(CACHE_GOALS.iter().map(|goal| OsString::from(*goal)));
        assert_eq!(maven.calls()[1], (project.clone(), mirrored));
        let settings_text = files.read_text(&settings).unwrap();
        assert!(settings_text.contains("<mirrorOf>central</mirrorOf>"));
        assert!(settings_text.contains("maven-central.storage-download.googleapis.com"));
        // A failure on the mirror too still fails the job.
        let mut failing = Scripted::new(&[false, false]);
        assert!(warm_cache(&mut files, &mut failing, &project, CACHE_GOALS).is_err());
    }

    #[test]
    fn a_warm_cache_makes_no_mirror_request() {
        let mut files = fixture();
        let mut maven = Scripted::new(&[true]);
        warm_cache(
            &mut files,
            &mut maven,
            Path::new("probe/maven"),
            CACHE_GOALS,
        )
        .unwrap();
        assert_eq!(maven.calls().len(), 1);
        assert!(
            files
                .file_len(Path::new("probe/mirror-settings.xml"))
                .is_none()
        );
    }

    #[test]
    fn the_sync_test_plugins_are_downloaded_and_then_proved_offline() {
        let mut files = MemoryFileSystem::default();
        let root = Path::new("checkout");
        files.put_file(
            root.join("tests/crates/vlie-sync-maven-tests/tests/fixtures/maven-processor/pom.xml"),
            "fixture",
        );
        let mut maven = Scripted::new(&[true, true]);
        fill_sync_tests(&mut files, &mut maven, root, Path::new("scratch")).unwrap();
        assert_eq!(
            files.read_text(Path::new("scratch/maven/pom.xml")).unwrap(),
            "fixture"
        );
        assert_eq!(
            maven.calls()[0]
                .1
                .iter()
                .map(|argument| argument.to_str().unwrap())
                .collect::<Vec<_>>(),
            EXPECTED_SYNC_GOALS
        );
        assert_eq!(maven.calls()[1].1[0], "-o");
        assert_eq!(
            maven.calls()[1].1[1..]
                .iter()
                .map(|argument| argument.to_str().unwrap())
                .collect::<Vec<_>>(),
            EXPECTED_SYNC_GOALS
        );
    }

    #[test]
    fn a_runner_error_does_not_trigger_the_mirror() {
        let mut files = fixture();
        let mut maven = Scripted::new(&[]);
        let failure = warm_cache(
            &mut files,
            &mut maven,
            Path::new("probe/maven"),
            CACHE_GOALS,
        );
        assert_eq!(failure.unwrap_err().to_string(), "a scripted answer");
        assert_eq!(maven.calls().len(), 1);
        assert!(
            files
                .file_len(Path::new("probe/mirror-settings.xml"))
                .is_none()
        );
    }

    #[test]
    fn offline_failure_and_runner_error_are_distinct() {
        use vlie_xtask_test_stores::maven_repository::run_offline;
        let files = fixture();
        let mut failed = Scripted::new(&[false]);
        let project = Path::new("probe/maven");
        assert!(
            run_offline(&files, &mut failed, project, CACHE_GOALS)
                .unwrap_err()
                .to_string()
                .contains("cache is incomplete")
        );
        assert_eq!(failed.calls()[0].1, ["-o", "help:effective-pom", "install"]);
        let mut error = Scripted::new(&[]);
        assert_eq!(
            run_offline(&files, &mut error, project, CACHE_GOALS)
                .unwrap_err()
                .to_string(),
            "a scripted answer"
        );
    }

    #[test]
    fn a_mirror_settings_write_failure_prevents_the_second_execution() {
        let mut files = fixture();
        files.set_failure(
            FileOperation::Write,
            "probe/mirror-settings.xml",
            std::io::ErrorKind::PermissionDenied,
        );
        let mut maven = Scripted::new(&[false, true]);
        let result = warm_cache(
            &mut files,
            &mut maven,
            Path::new("probe/maven"),
            CACHE_GOALS,
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("mirror-settings.xml")
        );
        assert_eq!(maven.calls().len(), 1);
    }

    #[test]
    fn maven_runs_in_batch_mode_with_native_arguments_and_reports_exit_or_spawn_failure() {
        use vlie_test_mocks::xtask_external::exit_status;
        use vlie_xtask_test_stores::maven_repository::CommandMaven;
        let files = fixture();
        let arguments = [OsString::from("install")];
        for (code, expected) in [(0, true), (7, false)] {
            let mut maven = CommandMaven::new(Some(PathBuf::from("tools/mvn")), |command| {
                assert_eq!(command.get_program(), Path::new("tools/mvn").as_os_str());
                assert_eq!(command.get_current_dir(), Some(Path::new("project")));
                assert_eq!(command.get_args().collect::<Vec<_>>(), ["-B", "install"]);
                Ok(exit_status(code))
            });
            assert_eq!(
                maven.run(&files, Path::new("project"), &arguments).unwrap(),
                expected
            );
        }
        let mut missing = CommandMaven::new(None, |_| panic!("missing executable"));
        assert!(
            missing
                .run(&files, Path::new("project"), &arguments)
                .unwrap_err()
                .to_string()
                .contains("must be installed")
        );
        let mut failed = CommandMaven::new(Some(PathBuf::from("tools/mvn")), |_| {
            Err(std::io::ErrorKind::NotFound.into())
        });
        assert!(
            failed
                .run(&files, Path::new("project"), &arguments)
                .unwrap_err()
                .to_string()
                .contains("starting")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_mirror_settings_argument_preserves_non_utf8_paths() {
        use std::os::unix::ffi::OsStringExt as _;
        let parent = PathBuf::from(OsString::from_vec(vec![b'p', 0xff]));
        let project = parent.join("maven");
        let mut files = MemoryFileSystem::default();
        files.put_directory(&project);
        let mut maven = Scripted::new(&[false, true]);
        warm_cache(&mut files, &mut maven, &project, CACHE_GOALS).unwrap();
        assert_eq!(
            maven.calls()[1].1[1],
            parent.join("mirror-settings.xml").as_os_str()
        );
    }

    #[test]
    fn a_mirror_runner_error_propagates_after_the_first_failure() {
        let mut files = fixture();
        let mut maven = Scripted::new(&[false]);
        assert_eq!(
            warm_cache(
                &mut files,
                &mut maven,
                Path::new("probe/maven"),
                CACHE_GOALS
            )
            .unwrap_err()
            .to_string(),
            "a scripted answer"
        );
        assert_eq!(maven.calls().len(), 2);
    }

    #[test]
    fn sync_fixture_copy_failure_never_invokes_maven() {
        let mut files = MemoryFileSystem::default();
        files.put_directory("checkout");
        let mut maven = Scripted::new(&[]);
        assert!(
            fill_sync_tests(
                &mut files,
                &mut maven,
                Path::new("checkout"),
                Path::new("scratch")
            )
            .is_err()
        );
        assert!(maven.calls().is_empty());
    }

    /// A Maven that answers each run from a script and records its calls.
    pub(super) struct Scripted {
        execution: ScriptedCalls<(PathBuf, Vec<OsString>), bool>,
        pub(super) sources: Vec<String>,
        capture_sources: bool,
    }

    impl Scripted {
        pub(super) fn new(answers: &[bool]) -> Self {
            Self {
                execution: ScriptedCalls::new(answers.iter().copied()),
                sources: Vec::new(),
                capture_sources: false,
            }
        }

        pub(super) fn capture_sources(&mut self) {
            self.capture_sources = true;
        }

        pub(super) fn calls(&self) -> &[(PathBuf, Vec<OsString>)] {
            self.execution.calls()
        }
    }

    impl Maven for Scripted {
        fn run(
            &mut self,
            files: &dyn FileSystem,
            project: &Path,
            args: &[OsString],
        ) -> Result<bool> {
            if self.capture_sources
                && let Ok(source) = files.read_text(&project.join("src/main/java/example/App.java"))
            {
                self.sources.push(source);
            }
            self.execution
                .call((project.to_path_buf(), args.to_vec()))
                .context("a scripted answer")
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
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
    use vlie_xtask_core::filesystem::ReadFileSystem;
    use vlie_xtask_test_stores::prepare_e2e::{Preparation, prepare};

    fn e2e_fixture() -> MemoryFileSystem {
        let mut files = MemoryFileSystem::default();
        files.put_file(
            "fixture/maven/src/main/java/example/App.java",
            format!("class App {{ {BROKEN} }}\n"),
        );
        files
    }

    fn options() -> Preparation<'static> {
        Preparation {
            e2e: Path::new("fixture"),
            model_project: None,
            cache_hit: false,
            github_env: None,
            scratch: Path::new("scratch"),
        }
    }

    #[test]
    fn the_model_project_is_warmed_and_then_run_offline() {
        let mut model = e2e_fixture();
        let mut maven = Scripted::new(&[true, true]);
        prepare(
            &mut model,
            &mut maven,
            Preparation {
                model_project: Some(Path::new("fixture/maven")),
                cache_hit: true,
                github_env: Some(Path::new("github-env")),
                ..options()
            },
        )
        .unwrap();
        assert!(model.file_len(Path::new("github-env")).is_none());
        assert_eq!(
            maven.calls()[0]
                .1
                .iter()
                .map(|argument| argument.to_str().unwrap())
                .collect::<Vec<_>>(),
            MODEL_GOALS
        );
        assert_eq!(maven.calls()[1].1[0], "-o");
        assert_eq!(
            maven.calls()[1].1[1..]
                .iter()
                .map(|argument| argument.to_str().unwrap())
                .collect::<Vec<_>>(),
            MODEL_GOALS
        );
    }

    #[test]
    fn the_project_is_fixed_warmed_and_run_offline_and_sets_maven_args() {
        let mut e2e = e2e_fixture();
        let github_env = Path::new("github-env");
        let mut maven = Scripted::new(&[true, true]);
        maven.capture_sources();
        prepare(
            &mut e2e,
            &mut maven,
            Preparation {
                github_env: Some(github_env),
                ..options()
            },
        )
        .unwrap();
        assert_eq!(maven.calls().len(), 2);
        assert_eq!(
            maven.calls()[0]
                .1
                .iter()
                .map(|argument| argument.to_str().unwrap())
                .collect::<Vec<_>>(),
            GOALS
        );
        assert_eq!(maven.calls()[1].1[0], "-o");
        assert_eq!(
            maven.calls()[1].1[1..]
                .iter()
                .map(|argument| argument.to_str().unwrap())
                .collect::<Vec<_>>(),
            GOALS
        );
        assert_eq!(e2e.read_text(github_env).unwrap(), "MAVEN_ARGS=-o\n");
        // Maven saw the fixed source, and the fixture keeps its defect.
        assert_eq!(maven.sources.len(), 2);
        assert!(maven.sources.iter().all(|source| source.contains(FIXED)));
        let original = Path::new("fixture/maven/src/main/java/example/App.java");
        assert!(e2e.read_text(original).unwrap().contains(BROKEN));
    }

    #[test]
    fn a_cache_hit_skips_the_warm_up() {
        let mut e2e = e2e_fixture();
        let mut maven = Scripted::new(&[true]);
        prepare(
            &mut e2e,
            &mut maven,
            Preparation {
                cache_hit: true,
                ..options()
            },
        )
        .unwrap();
        assert_eq!(maven.calls().len(), 1);
        assert_eq!(maven.calls()[0].1[0], "-o");
    }

    #[test]
    fn an_incomplete_cache_fails_the_offline_run() {
        let mut e2e = e2e_fixture();
        let mut maven = Scripted::new(&[true, false]);
        let error = prepare(&mut e2e, &mut maven, options()).unwrap_err();
        assert!(error.to_string().contains("offline"));
    }
    #[test]
    fn source_copy_failure_prevents_maven_and_environment_updates() {
        let mut files = e2e_fixture();
        files.set_failure(
            FileOperation::Copy,
            "scratch/maven",
            std::io::ErrorKind::PermissionDenied,
        );
        let mut maven = Scripted::new(&[]);
        assert!(prepare(&mut files, &mut maven, options()).is_err());
        assert!(maven.calls().is_empty());
    }

    #[test]
    fn environment_failure_is_reported_after_the_offline_proof() {
        let mut files = e2e_fixture();
        files.set_failure(
            FileOperation::Write,
            "github-env",
            std::io::ErrorKind::PermissionDenied,
        );
        let mut maven = Scripted::new(&[true, true]);
        let failure = prepare(
            &mut files,
            &mut maven,
            Preparation {
                github_env: Some(Path::new("github-env")),
                ..options()
            },
        )
        .unwrap_err();
        assert!(failure.to_string().contains("github-env"));
        assert_eq!(maven.calls().len(), 2);
    }

    #[test]
    fn fixture_source_read_and_write_failures_stop_before_maven() {
        let path = "scratch/maven/src/main/java/example/App.java";
        for operation in [FileOperation::Read, FileOperation::Write] {
            let mut files = e2e_fixture();
            files.set_failure(operation, path, std::io::ErrorKind::PermissionDenied);
            let mut maven = Scripted::new(&[]);
            let error = prepare(&mut files, &mut maven, options()).unwrap_err();
            assert!(
                error.to_string().contains("App.java")
                    || error.to_string().contains("permission denied"),
                "{error:#}"
            );
            assert!(maven.calls().is_empty());
        }
    }

    #[test]
    fn model_projects_probe_offline_even_on_cache_hits_and_report_incomplete_cache() {
        let mut files = e2e_fixture();
        let mut maven = Scripted::new(&[true, false]);
        let error = prepare(
            &mut files,
            &mut maven,
            Preparation {
                model_project: Some(Path::new("fixture/maven")),
                cache_hit: true,
                github_env: Some(Path::new("github-env")),
                ..options()
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("offline"));
        assert_eq!(maven.calls().len(), 2);
        assert!(files.file_len(Path::new("github-env")).is_none());
        assert!(
            files
                .read_text(Path::new("scratch/maven/src/main/java/example/App.java"))
                .unwrap()
                .contains(BROKEN)
        );
    }

    #[test]
    fn failed_warming_never_appends_the_offline_environment() {
        let mut files = e2e_fixture();
        files.put_file("github-env", "EXISTING=yes\n");
        let mut maven = Scripted::new(&[false, false]);
        let error = prepare(
            &mut files,
            &mut maven,
            Preparation {
                github_env: Some(Path::new("github-env")),
                ..options()
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("Central mirror"));
        assert_eq!(maven.calls().len(), 2);
        assert_eq!(
            files.read_text(Path::new("github-env")).unwrap(),
            "EXISTING=yes\n"
        );
    }

    #[test]
    fn offline_environment_append_preserves_earlier_settings() {
        let mut files = e2e_fixture();
        files.put_file("github-env", "EXISTING=yes\n");
        let mut maven = Scripted::new(&[true]);
        prepare(
            &mut files,
            &mut maven,
            Preparation {
                cache_hit: true,
                github_env: Some(Path::new("github-env")),
                ..options()
            },
        )
        .unwrap();
        assert_eq!(
            files.read_text(Path::new("github-env")).unwrap(),
            "EXISTING=yes\nMAVEN_ARGS=-o\n"
        );
    }
}

mod gradle {
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
    use vlie_xtask_core::filesystem::ReadFileSystem;
    use vlie_xtask_core::filesystem::effects::{EntryKind, FileSystem};
    use vlie_xtask_test_stores::gradle_store::{GradleStore, init_script_from_sources};
    const STORE_MARKER: &str = ".vlie-gradle-test-store";

    #[test]
    fn parses_project_config_version_from_workspace() {
        let model = include_str!("../../../../crates/workspace/vlie-project-model/src/model.rs");
        let template = include_str!(
            "../../../../crates/workspace/vlie-sync-gradle/src/vlie-gradle-init.gradle"
        );
        let script = init_script_from_sources(model, template).expect("bundled Gradle init script");
        let declaration = model
            .lines()
            .find(|line| {
                line.trim_start()
                    .starts_with("pub const PROJECT_CONFIG_VERSION:")
            })
            .unwrap();
        let version: u32 = declaration
            .split_once('=')
            .unwrap()
            .1
            .trim()
            .trim_end_matches(';')
            .parse()
            .unwrap();
        assert!(version >= 1);
        assert!(script.contains(&format!("version: {version}, build_system: 'gradle'")));
        assert!(!script.contains("@SCHEMA@"));
    }

    #[test]
    fn schema_substitution_replaces_every_marker() {
        let model = "    pub const PROJECT_CONFIG_VERSION: u32 =  42;";
        let script = init_script_from_sources(model, "v=@SCHEMA@ and @SCHEMA@").unwrap();
        assert_eq!(script, "v=42 and 42");
    }

    #[test]
    fn invalid_or_missing_model_schema_fails() {
        for model in [
            "",
            "const PROJECT_CONFIG_VERSION: u32 = 12;",
            "pub const PROJECT_CONFIG_VERSION: u32 = -1;",
            "pub const PROJECT_CONFIG_VERSION: u32 = 4294967296;",
            "pub const PROJECT_CONFIG_VERSION: u32 = 12",
        ] {
            assert!(
                init_script_from_sources(model, "@SCHEMA@").is_err(),
                "{model}"
            );
        }
        let boundary = init_script_from_sources(
            "pub const PROJECT_CONFIG_VERSION: u32 = 4294967295;",
            "@SCHEMA@",
        )
        .unwrap();
        assert_eq!(boundary, u32::MAX.to_string());
    }

    fn init_sources() -> MemoryFileSystem {
        let mut files = MemoryFileSystem::default();
        files.put_file(
            "checkout/crates/workspace/vlie-project-model/src/model.rs",
            "pub const PROJECT_CONFIG_VERSION: u32 = 42;",
        );
        files.put_file(
            "checkout/crates/workspace/vlie-sync-gradle/src/vlie-gradle-init.gradle",
            "schema=@SCHEMA@",
        );
        files
    }

    #[test]
    fn gradle_compiles_the_init_script_with_an_isolated_offline_home() {
        use vlie_test_mocks::xtask_external::exit_status;
        let mut files = init_sources();
        files.put_directory("staging");
        GradleStore::new(Path::new("store"))
            .prepare(
                &mut files,
                Path::new("checkout"),
                Path::new("scratch"),
                Path::new("staging"),
                Some(Path::new("gradle")),
                |files, command| {
                    assert_eq!(command.get_program(), "gradle");
                    assert_eq!(
                        command.get_current_dir(),
                        Some(Path::new("scratch/project"))
                    );
                    let args: Vec<_> = command.get_args().collect();
                    assert!(args.contains(&std::ffi::OsStr::new("--offline")));
                    assert!(args.contains(&std::ffi::OsStr::new("--no-daemon")));
                    assert!(args.contains(&std::ffi::OsStr::new("vliePrepareClasspath")));
                    assert!(args.contains(&std::ffi::OsStr::new("vlieProjectModel")));
                    assert!(
                        args.contains(&Path::new("scratch/vlie-gradle-init.gradle").as_os_str())
                    );
                    assert!(
                        command
                            .get_envs()
                            .any(|(key, value)| key == "GRADLE_USER_HOME"
                                && value == Some(Path::new("scratch/gradle-home").as_os_str()))
                    );
                    assert!(
                        command
                            .get_envs()
                            .any(|(key, value)| key == "GRADLE_RO_DEP_CACHE" && value.is_none())
                    );
                    assert_eq!(
                        files.read_text(Path::new("scratch/vlie-gradle-init.gradle"))?,
                        "schema=42"
                    );
                    assert_eq!(
                        files.read_text(Path::new("scratch/project/src/main/java/Seed.java"))?,
                        "class Seed {}\n"
                    );
                    let cache = Path::new("scratch/gradle-home/caches/9.9.3/groovy-dsl");
                    files.create_dir_all(cache)?;
                    files.write(&cache.join("init.class"), b"class")?;
                    Ok(std::process::Output {
                        status: exit_status(0),
                        stdout: vec![],
                        stderr: vec![],
                    })
                },
            )
            .unwrap();
        assert_eq!(
            files
                .read_bytes(Path::new("store/caches/9.9.3/groovy-dsl/init.class"))
                .unwrap(),
            b"class"
        );
    }

    #[test]
    fn missing_or_failed_gradle_cannot_yield_a_store_source() {
        use vlie_test_mocks::xtask_external::exit_status;
        let mut files = init_sources();
        let error = GradleStore::new(Path::new("store"))
            .prepare(
                &mut files,
                Path::new("checkout"),
                Path::new("scratch"),
                Path::new("staging"),
                None,
                |_, _| panic!("Gradle is absent"),
            )
            .unwrap_err();
        assert!(error.to_string().contains("must be installed"));
        let error = GradleStore::new(Path::new("store"))
            .prepare(
                &mut files,
                Path::new("checkout"),
                Path::new("scratch"),
                Path::new("staging"),
                Some(Path::new("gradle")),
                |_, _| {
                    Ok(std::process::Output {
                        status: exit_status(2),
                        stdout: b"out".to_vec(),
                        stderr: b"error".to_vec(),
                    })
                },
            )
            .unwrap_err();
        assert!(error.to_string().contains("out\nerror"));
        let error = GradleStore::new(Path::new("store"))
            .prepare(
                &mut files,
                Path::new("checkout"),
                Path::new("scratch"),
                Path::new("staging"),
                Some(Path::new("gradle")),
                |_, _| Err(std::io::ErrorKind::NotFound.into()),
            )
            .unwrap_err();
        assert!(error.to_string().contains("starting gradle"));
    }

    #[test]
    fn preparing_a_store_rejects_an_unrelated_destination_before_running_gradle() {
        let mut files = init_sources();
        files.put_file("store/keep.txt", "outside");
        let error = GradleStore::new(Path::new("store"))
            .prepare(
                &mut files,
                Path::new("checkout"),
                Path::new("scratch"),
                Path::new("staging"),
                Some(Path::new("gradle")),
                |_, _| unreachable!("an invalid destination must not start Gradle"),
            )
            .unwrap_err();
        assert!(error.to_string().contains("refusing to overwrite"));
        assert_eq!(
            files.read_text(Path::new("store/keep.txt")).unwrap(),
            "outside"
        );
        assert!(files.entry_kind(Path::new("scratch")).is_err());
    }

    fn populate(files: &mut MemoryFileSystem, target: &str, staging: &str) -> anyhow::Result<()> {
        files.put_directory(staging);
        GradleStore::new(Path::new(target)).populate_from(
            files,
            Path::new("raw"),
            Path::new(staging),
        )
    }

    fn raw_store() -> MemoryFileSystem {
        let mut files = MemoryFileSystem::default();
        files.put_file("raw/caches/9.9.3/groovy-dsl/abc/init.class", b"class");
        files
    }

    #[test]
    fn extracts_only_reusable_caches_and_marks_store_read_only() {
        let mut files = raw_store();
        for (path, contents) in [
            ("native/0.2.8/libgradle.so", "so"),
            ("native/0.2.8/libgradle.so.lock", "true"),
            ("caches/9.9.3/generated-gradle-jars/api.jar", "jar"),
            ("caches/9.9.3/kotlin-dsl/file", "dsl"),
            ("caches/9.9.3/groovy-dsl/groovy-dsl.lock", "lock"),
            ("caches/9.9.3/groovy-dsl/gc.properties", "gc"),
            ("caches/9.9.3/fileHashes/fileHashes.bin", "hashes"),
            ("caches/jars-9/abc/init", "instrumented"),
            ("caches/journal-1/file-access.bin", "journal"),
            ("caches/modules-2/files-2.1/dep.jar", "dep"),
            ("daemon/9.9.3/registry.bin", "daemon"),
        ] {
            files.put_file(format!("raw/{path}"), contents);
        }
        populate(&mut files, "store", "staging").unwrap();
        for (path, contents) in [
            (STORE_MARKER, "vlie-gradle-test-store\n"),
            ("native/0.2.8/libgradle.so", "so"),
            ("native/0.2.8/libgradle.so.lock", "true"),
            ("caches/9.9.3/groovy-dsl/abc/init.class", "class"),
            ("caches/9.9.3/generated-gradle-jars/api.jar", "jar"),
            ("caches/9.9.3/kotlin-dsl/file", "dsl"),
        ] {
            let path = Path::new("store").join(path);
            assert_eq!(files.read_text(&path).unwrap(), contents);
            assert!(files.readonly(&path));
        }
        for missing in [
            "caches/9.9.3/groovy-dsl/groovy-dsl.lock",
            "caches/9.9.3/groovy-dsl/gc.properties",
            "caches/9.9.3/fileHashes",
            "caches/jars-9",
            "caches/journal-1",
            "caches/modules-2",
            "daemon",
        ] {
            assert!(
                files.entry_kind(&Path::new("store").join(missing)).is_err(),
                "{missing}"
            );
        }
        assert!(files.readonly(Path::new("store")));
        assert!(files.readonly(Path::new("store/caches/9.9.3/groovy-dsl/abc")));
    }

    #[test]
    fn a_gradle_run_that_compiled_no_init_script_gives_no_store() {
        let mut files = MemoryFileSystem::default();
        files.put_directory("raw/native/0.2.8");
        files.put_directory("raw/caches/9.9.3/fileHashes");
        let error = populate(&mut files, "store", "staging").unwrap_err();
        assert!(error.to_string().contains("groovy-dsl"));
        assert!(files.entry_kind(Path::new("store")).is_err());
    }

    #[test]
    fn a_store_entry_the_copy_would_leave_out_is_an_error() {
        let mut files = raw_store();
        files.put_file("raw/native/0.2.8/libgradle.so", b"so");
        files.put_symlink("raw/native/0.2.8/link.so", "libgradle.so");
        let error = populate(&mut files, "store", "staging").unwrap_err();
        assert!(error.to_string().contains("link.so"));
        assert!(files.entry_kind(Path::new("store")).is_err());
        assert!(files.entry_kind(Path::new("staging")).is_err());
    }

    #[test]
    fn replacement_does_not_follow_links_to_other_directories_or_files() {
        let mut files = raw_store();
        files.put_file("external/data", "outside");
        files
            .set_readonly(Path::new("external/data"), true)
            .unwrap();
        files.put_file(format!("external/{STORE_MARKER}"), "marker");
        files.put_symlink("linked", "external");
        assert!(populate(&mut files, "linked", "staging1").is_err());
        assert_eq!(
            files.entry_kind(Path::new("linked")).unwrap(),
            EntryKind::Symlink
        );
        assert!(files.readonly(Path::new("external/data")));
        files.put_symlink(
            format!("store/{STORE_MARKER}"),
            format!("../external/{STORE_MARKER}"),
        );
        assert!(populate(&mut files, "store", "staging2").is_err());
        files
            .remove_file(&Path::new("store").join(STORE_MARKER))
            .unwrap();
        files.put_file(format!("store/{STORE_MARKER}"), "marker");
        files.put_symlink("store/link", "../external/data");
        populate(&mut files, "store", "staging3").unwrap();
        assert_eq!(
            files.read_text(Path::new("external/data")).unwrap(),
            "outside"
        );
        assert!(files.readonly(Path::new("external/data")));
        assert!(files.entry_kind(Path::new("store/link")).is_err());
    }

    #[test]
    fn refuses_to_overwrite_unrelated_non_empty_directory_and_replaces_marked_store() {
        let mut files = raw_store();
        files.put_file("unrelated/keep.txt", "important");
        let err = populate(&mut files, "unrelated", "staging1").unwrap_err();
        assert!(err.to_string().contains(STORE_MARKER));
        assert_eq!(
            files.read_text(Path::new("unrelated/keep.txt")).unwrap(),
            "important"
        );
        files.put_file("a-file", "data");
        assert!(populate(&mut files, "a-file", "staging2").is_err());
        files.put_directory("empty");
        populate(&mut files, "empty", "staging3").unwrap();
        files.put_file("raw/caches/9.9.3/groovy-dsl/old.txt", "old");
        populate(&mut files, "store", "staging4").unwrap();
        files
            .remove_file(Path::new("raw/caches/9.9.3/groovy-dsl/old.txt"))
            .unwrap();
        populate(&mut files, "store", "staging5").unwrap();
        assert!(
            files
                .entry_kind(Path::new("store/caches/9.9.3/groovy-dsl/old.txt"))
                .is_err()
        );
        assert!(files.readonly(Path::new("store")));
        assert!(files.entry_kind(Path::new("staging5.old")).is_err());
    }

    #[test]
    fn a_failed_extraction_preserves_the_previous_store() {
        let mut files = raw_store();
        populate(&mut files, "store", "staging1").unwrap();
        files.put_file("raw/caches/9.9.3/groovy-dsl/abc/init.class", "new");
        files.set_failure(
            FileOperation::Copy,
            "staging2/caches/9.9.3/groovy-dsl/abc/init.class",
            std::io::ErrorKind::PermissionDenied,
        );
        assert!(populate(&mut files, "store", "staging2").is_err());
        assert_eq!(
            files
                .read_text(Path::new("store/caches/9.9.3/groovy-dsl/abc/init.class"))
                .unwrap(),
            "class"
        );
        assert!(files.readonly(Path::new("store")));
        assert!(files.entry_kind(Path::new("staging2")).is_err());
    }

    #[test]
    fn a_failed_publication_without_a_previous_store_cleans_staging() {
        let mut files = raw_store();
        files.set_failure(
            FileOperation::Rename,
            "store",
            std::io::ErrorKind::PermissionDenied,
        );
        assert!(populate(&mut files, "store", "staging").is_err());
        assert!(files.entry_kind(Path::new("store")).is_err());
        assert!(files.entry_kind(Path::new("staging")).is_err());
    }
    #[test]
    fn failed_replacement_restores_the_original_and_a_retry_publishes_the_new_store() {
        let mut files = raw_store();
        populate(&mut files, "store", "staging1").unwrap();
        files.put_file("raw/caches/9.9.3/groovy-dsl/abc/init.class", "new");
        files.fail_once(
            FileOperation::Rename,
            "store",
            std::io::ErrorKind::PermissionDenied,
        );
        let error = populate(&mut files, "store", "staging2").unwrap_err();
        assert!(error.to_string().contains("publishing store"));
        assert_eq!(
            files
                .read_text(Path::new("store/caches/9.9.3/groovy-dsl/abc/init.class"))
                .unwrap(),
            "class"
        );
        assert!(files.readonly(Path::new("store")));
        assert!(files.entry_kind(Path::new("staging2.old")).is_err());
        assert!(files.entry_kind(Path::new("staging2")).is_err());
        populate(&mut files, "store", "staging3").unwrap();
        assert_eq!(
            files
                .read_text(Path::new("store/caches/9.9.3/groovy-dsl/abc/init.class"))
                .unwrap(),
            "new"
        );
    }

    #[test]
    fn failed_restoration_retains_both_stores_for_recovery() {
        let mut files = raw_store();
        populate(&mut files, "store", "staging1").unwrap();
        files.put_file("raw/caches/9.9.3/groovy-dsl/abc/init.class", "new");
        files.set_failure(
            FileOperation::Rename,
            "store",
            std::io::ErrorKind::PermissionDenied,
        );
        let error = populate(&mut files, "store", "staging2").unwrap_err();
        assert!(error.to_string().contains("restoring store from"));
        assert_eq!(
            files
                .read_text(Path::new(
                    "staging2.old/caches/9.9.3/groovy-dsl/abc/init.class"
                ))
                .unwrap(),
            "class"
        );
        assert_eq!(
            files
                .read_text(Path::new("staging2/caches/9.9.3/groovy-dsl/abc/init.class"))
                .unwrap(),
            "new"
        );
        assert!(files.entry_kind(Path::new("store")).is_err());
        assert!(files.readonly(Path::new("staging2")));
        assert!(files.readonly(Path::new("staging2.old")));
    }

    #[test]
    fn a_failed_backup_move_and_failed_backup_validation_preserve_the_store() {
        for (operation, path) in [
            (FileOperation::Rename, "staging2.old"),
            (
                FileOperation::Metadata,
                "staging2.old/.vlie-gradle-test-store",
            ),
        ] {
            let mut files = raw_store();
            populate(&mut files, "store", "staging1").unwrap();
            files.put_file("raw/caches/9.9.3/groovy-dsl/abc/init.class", "new");
            files.fail_once(operation, path, std::io::ErrorKind::PermissionDenied);
            let error = populate(&mut files, "store", "staging2").unwrap_err();
            assert!(
                error.to_string().contains("staging existing")
                    || error.to_string().contains("permission denied"),
                "{error:#}"
            );
            assert_eq!(
                files
                    .read_text(Path::new("store/caches/9.9.3/groovy-dsl/abc/init.class"))
                    .unwrap(),
                "class"
            );
            assert!(files.entry_kind(Path::new("staging2")).is_err());
        }
    }

    #[test]
    fn an_existing_staging_entry_never_gets_overwritten() {
        for path in ["staging/keep", "staging.old"] {
            let mut files = raw_store();
            files.put_file(path, "keep");
            assert!(
                populate(&mut files, "store", "staging")
                    .unwrap_err()
                    .to_string()
                    .contains("already exists")
            );
            assert_eq!(files.read_text(Path::new(path)).unwrap(), "keep");
        }
    }

    #[test]
    fn cache_metadata_failures_are_reported_and_optional_files_are_ignored() {
        for (path, operation) in [
            ("raw/caches", FileOperation::Metadata),
            ("raw/caches", FileOperation::Children),
            ("raw/native", FileOperation::Metadata),
        ] {
            let mut files = raw_store();
            files.set_failure(operation, path, std::io::ErrorKind::PermissionDenied);
            assert!(populate(&mut files, "store", "staging").is_err());
            assert!(files.entry_kind(Path::new("store")).is_err());
        }
        let mut files = raw_store();
        files.put_file("raw/caches/not-a-version", b"file");
        files.put_file("raw/native", b"file");
        populate(&mut files, "store", "staging").unwrap();
        assert!(files.entry_kind(Path::new("store/native")).is_err());
        let mut files = raw_store();
        files.put_symlink("raw/native", "external");
        assert!(
            populate(&mut files, "store", "staging")
                .unwrap_err()
                .to_string()
                .contains("raw/native")
        );
    }

    #[cfg(unix)]
    #[test]
    fn cache_with_non_utf8_file_name_is_retained_without_text_conversion() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt as _};
        let mut files = raw_store();
        let file_name = OsString::from_vec(vec![b'a', 0xff]);
        files.put_file(
            Path::new("raw/caches/9.9.3/groovy-dsl").join(&file_name),
            b"content",
        );
        populate(&mut files, "store", "staging").unwrap();
        assert_eq!(
            files
                .read_bytes(&Path::new("store/caches/9.9.3/groovy-dsl").join(&file_name))
                .unwrap(),
            b"content"
        );
    }

    #[test]
    fn sealing_failure_cleans_the_partial_target_without_changing_the_previous_store() {
        let mut files = raw_store();
        populate(&mut files, "store", "staging1").unwrap();
        files.fail_once(
            FileOperation::Permissions,
            "staging2",
            std::io::ErrorKind::PermissionDenied,
        );
        assert!(populate(&mut files, "store", "staging2").is_err());
        assert!(files.readonly(Path::new("store")));
        assert!(files.entry_kind(Path::new("staging2")).is_err());
    }

    #[test]
    fn a_sealed_directory_can_be_published_only_within_the_same_parent() {
        let mut files = raw_store();
        files.put_directory("elsewhere");
        populate(&mut files, "store", "staging").unwrap();
        let error = files
            .rename(Path::new("store"), Path::new("elsewhere/store"))
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(files.readonly(Path::new("store")));
        files
            .rename(Path::new("store"), Path::new("previous"))
            .unwrap();
        assert!(files.readonly(Path::new("previous")));
        files
            .rename(Path::new("previous"), Path::new("store"))
            .unwrap();
        // An existing sealed store also survives a refused cross-parent staging plan.
        let error = populate(&mut files, "store", "elsewhere/stage").unwrap_err();
        assert!(error.to_string().contains("same parent"));
        assert!(files.readonly(Path::new("store")));
        assert_eq!(
            files
                .read_text(Path::new("store/caches/9.9.3/groovy-dsl/abc/init.class"))
                .unwrap(),
            "class"
        );
    }

    #[cfg(unix)]
    #[test]
    fn native_publication_and_replacement_keep_the_gradle_store_read_only() {
        use std::{fs, path::Path};
        use vlie_xtask_core::filesystem::OsFiles;

        // The native adapter runs against the real permission and rename rules.
        // Reopen directories on teardown so TempDir can remove a sealed store.
        struct Fixture(tempfile::TempDir);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let mut files = OsFiles;
                let mut dirs = vec![self.0.path().to_path_buf()];
                while let Some(dir) = dirs.pop() {
                    let _ = files.set_readonly(&dir, false);
                    if let Ok(children) = files.children(&dir) {
                        dirs.extend(children.into_iter().filter(|path| {
                            files
                                .entry_kind(path)
                                .is_ok_and(|kind| kind == EntryKind::Directory)
                        }));
                    }
                }
            }
        }
        let fixture = Fixture(tempfile::tempdir().unwrap());
        let root = fixture.0.path();
        let raw_home = root.join("raw");
        let cache = Path::new("caches/9.9.3/groovy-dsl/abc/init.class");
        fs::create_dir_all(raw_home.join(cache).parent().unwrap()).unwrap();
        let output = root.join("store");
        let store = GradleStore::new(&output);
        for (stage, content) in [("first", "class"), ("second", "replacement")] {
            let staging = root.join(stage);
            fs::create_dir(&staging).unwrap();
            fs::write(raw_home.join(cache), content).unwrap();
            store
                .populate_from(&mut OsFiles, &raw_home, &staging)
                .unwrap();
            assert_eq!(fs::read_to_string(output.join(cache)).unwrap(), content);
            for path in [
                output.clone(),
                output.join("caches"),
                output.join(cache),
                output.join(STORE_MARKER),
            ] {
                assert!(fs::metadata(path).unwrap().permissions().readonly());
            }
            assert!(!staging.exists());
            assert!(!root.join(format!("{stage}.old")).exists());
        }
    }
}
