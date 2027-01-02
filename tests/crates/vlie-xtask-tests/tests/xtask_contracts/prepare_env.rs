// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_test_mocks::xtask_external::exit_status;
    use vlie_xtask::ci::prepare_env::*;
    use vlie_xtask_core::filesystem::ReadFileSystem;

    fn fixture() -> MemoryFileSystem {
        let mut files = MemoryFileSystem::default();
        files.put_file(
            "repo/tests/oracle/reference.toml",
            include_str!("../../../../../tests/oracle/reference.toml"),
        );
        files.put_file("repo/mise.toml", include_str!("../../../../../mise.toml"));
        files.put_file(
            "repo/tests/toolchains/gold/mise.toml",
            include_str!("../../../../../tests/toolchains/gold/mise.toml"),
        );
        files
    }

    /// The harness judges a fixture by the javac that recorded its verdict.
    #[test]
    fn a_jdk_is_pinned_for_every_reference_javac() {
        let files = fixture();
        let root = Path::new("repo");
        let reference = Reference::read(&files, root).expect("the reference compilers");
        let default = java_pins(&files, root, "").expect("the root pins");
        pin_of(&default, &reference.javac.version).expect("the default JDK");
        let gold = java_pins(&files, root, GOLD_TOOLCHAINS).expect("the pins of the gold tests");
        assert_eq!(gold.len(), reference.javac.releases.len());
        for (feature_release, version) in &reference.javac.releases {
            pin_of(&gold, version).expect("the JDK of an explicit release");
            assert_eq!(feature(version).expect("a version"), feature_release);
        }
    }

    #[test]
    fn a_pin_matches_the_whole_version() {
        let pins = ["temurin-26.0.2.1+1", "temurin-25.0.5+8.0.LTS"].map(str::to_owned);
        assert_eq!(pin_of(&pins, "25.0.5").expect("a pin"), pins[1]);
        assert!(pin_of(&pins, "26.0.2").is_err());
        assert!(pin_of(&pins, "27.0.1.1").is_err());
    }

    #[test]
    fn the_reference_names_each_jar_with_its_checksum() {
        let reference =
            Reference::read(&fixture(), Path::new("repo")).expect("the reference compilers");
        let jars = reference.jars().expect("the JARs");
        assert_eq!(jars.len(), 3);
        let version = &reference.kotlinc.version;
        assert_eq!(
            jars[0].path,
            format!("org/jetbrains/kotlin/kotlin-stdlib/{version}/kotlin-stdlib-{version}.jar")
        );
        for jar in jars {
            assert_eq!(jar.sha256.len(), 64, "{}", jar.file);
        }
    }

    #[test]
    fn a_job_sees_only_the_layers_it_activates() {
        let reference =
            Reference::read(&fixture(), Path::new("repo")).expect("the reference compilers");
        let names = |layers: &[Layer]| -> Vec<String> {
            let environment = reference
                .environment(Path::new("/env"), layers)
                .expect("an environment");
            environment
                .variables
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };
        assert!(names(&[Layer::Runner]).is_empty());
        let jdk = names(&[Layer::Runner, Layer::Jdk]);
        assert!(jdk.contains(&"JAVA_HOME".to_owned()) && jdk.contains(&"KOTLIN_STDLIB".to_owned()));
        assert!(!jdk.contains(&"VLIE_TEST_JDK_25".to_owned()));
        assert_eq!(
            names(&[Layer::Gold]),
            ["VLIE_TEST_JDK_25", "VLIE_TEST_JDK_26"]
        );
        let environment = reference
            .environment(Path::new("/env"), &[Layer::Runner, Layer::Jdk])
            .expect("an environment");
        assert_eq!(
            environment.paths,
            [
                PathBuf::from("/env/runner"),
                PathBuf::from("/env/jdk/jdk/bin")
            ]
        );
    }

    #[test]
    fn activation_requires_every_directory_and_regular_jar_before_returning_a_plan() {
        let mut files = fixture();
        let reference = Reference::read(&files, Path::new("repo")).unwrap();
        let env = Path::new("env");
        assert!(activate(&files, &reference, env, &[Layer::Jdk]).is_err());
        files.put_directory("env/jdk/jdk/bin");
        for jar in reference.jars().unwrap() {
            files.put_directory(env.join("jdk").join(&jar.file));
        }
        assert!(activate(&files, &reference, env, &[Layer::Jdk]).is_err());
        for jar in reference.jars().unwrap() {
            files.put_file(env.join("jdk").join(jar.file), b"jar");
        }
        assert_eq!(
            activate(&files, &reference, env, &[Layer::Jdk])
                .unwrap()
                .variables
                .len(),
            5
        );
        assert!(activate(&files, &reference, env, &[Layer::Runner, Layer::Jdk]).is_err());
    }

    #[test]
    fn filling_layers_invokes_the_pinned_tools_and_propagates_failures() {
        use std::process::Output;
        let mut files = fixture();
        files.put_file("tools/cargo-nextest", b"runner");
        // A failed archive restore may leave part of the selected layer.
        files.put_file("env/runner/partial", b"partial");
        files.put_file("env/gold/25/kept", b"gold");
        let root = Path::new("repo");
        let reference = Reference::read(&files, root).unwrap();
        let output = |code, stdout: &str| Output {
            status: exit_status(code),
            stdout: stdout.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        let mut runners = Vec::new();
        fill(
            &mut files,
            &mut |command| {
                runners.push(command.get_program().to_owned());
                Ok(output(0, "tools/cargo-nextest\n"))
            },
            root,
            &reference,
            Layer::Runner,
            Path::new("env/runner"),
        )
        .unwrap();
        assert_eq!(runners, ["mise"]);
        assert_eq!(
            files
                .read_text(Path::new("env/runner/cargo-nextest"))
                .unwrap(),
            "runner"
        );
        assert!(files.read_text(Path::new("env/runner/partial")).is_err());
        assert_eq!(
            files.read_text(Path::new("env/gold/25/kept")).unwrap(),
            "gold"
        );
        files.put_file("env/jdk/jdk/bin/partial", b"partial");
        let mut calls = Vec::new();
        fill(
            &mut files,
            &mut |command| {
                let program = command.get_program().to_owned();
                let args = command
                    .get_args()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect::<Vec<_>>();
                calls.push((program.clone(), args));
                Ok(output(
                    0,
                    if program == "mise" { "tools/jdk\n" } else { "" },
                ))
            },
            root,
            &reference,
            Layer::Jdk,
            Path::new("env/jdk"),
        )
        .unwrap();
        assert_eq!(calls.len(), 5);
        assert_eq!(calls[0].0, "mise");
        assert_eq!(calls[0].1[0], "where");
        assert_eq!(calls[1].0, "cp");
        assert!(
            calls[2..]
                .iter()
                .all(|(program, args)| program == "repo/tools/download.sh" && args[1].len() == 64)
        );
        assert!(
            files
                .read_text(Path::new("env/jdk/jdk/bin/partial"))
                .is_err()
        );
        assert_eq!(
            files
                .read_text(Path::new("env/runner/cargo-nextest"))
                .unwrap(),
            "runner"
        );
        assert_eq!(
            files.read_text(Path::new("env/gold/25/kept")).unwrap(),
            "gold"
        );
        assert!(
            fill(
                &mut files,
                &mut |_| Ok(output(1, "")),
                root,
                &reference,
                Layer::Gold,
                Path::new("env/gold")
            )
            .is_err()
        );
        assert!(
            fill(
                &mut files,
                &mut |_| Ok(output(0, "a\nb")),
                root,
                &reference,
                Layer::Runner,
                Path::new("env/runner")
            )
            .is_err()
        );
        // Never follow a substituted layer path when discarding a partial
        // restore.
        files.put_file("outside/kept", b"outside");
        files.put_symlink("env/linked", "../outside");
        assert!(
            fill(
                &mut files,
                &mut |_| panic!("a symlink cannot be prepared"),
                root,
                &reference,
                Layer::Runner,
                Path::new("env/linked")
            )
            .is_err()
        );
        assert_eq!(
            files.read_text(Path::new("outside/kept")).unwrap(),
            "outside"
        );
    }
}
