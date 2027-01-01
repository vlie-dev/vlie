// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};
    use vlie_xtask::ci::prepare_env::*;
    use vlie_xtask_core::workspace::workspace_root;

    /// The harness judges a fixture by the javac that recorded its verdict.
    #[test]
    fn a_jdk_is_pinned_for_every_reference_javac() {
        let root = workspace_root().expect("the workspace");
        let reference = Reference::load(&root).expect("the reference compilers");
        let default = java_pins(&root, "").expect("the root pins");
        pin_of(&default, &reference.javac.version).expect("the default JDK");
        let gold = java_pins(&root, GOLD_TOOLCHAINS).expect("the pins of the gold tests");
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
        let root = workspace_root().expect("the workspace");
        let reference = Reference::load(&root).expect("the reference compilers");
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
        let root = workspace_root().expect("the workspace");
        let reference = Reference::load(&root).expect("the reference compilers");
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
}
