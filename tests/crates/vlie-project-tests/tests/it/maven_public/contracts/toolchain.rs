// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::pom::parse_reactor;
    use vlie_sync_maven::toolchain::*;
    use std::path::{Path, PathBuf};

    /// REQ-9985: each compilation takes the `jdkToolchain` of its own
    /// execution, else the compiler plugin's, else the JDK
    /// `maven-toolchains-plugin` selects, and the version requirement picks a
    /// JDK of `toolchains.xml` as Maven matches it.
    #[test]
    fn a_compilation_takes_its_toolchains_jdk() {
        let reactor = parse_reactor(
            r#"<projects>
              <project><artifactId>check_api</artifactId><build><directory>/r/a/target</directory>
                <plugins><plugin><artifactId>maven-compiler-plugin</artifactId>
                  <executions><execution><id>default-compile</id>
                    <configuration><jdkToolchain><version>21</version></jdkToolchain>
                      </configuration>
                  </execution></executions>
                </plugin></plugins></build></project>
              <project><artifactId>tests</artifactId><build><directory>/r/b/target</directory>
                <plugins>
                  <plugin><artifactId>maven-toolchains-plugin</artifactId>
                    <configuration><toolchains><jdk><version>[17,)</version></jdk>
                      </toolchains></configuration>
                  </plugin>
                  <plugin><artifactId>maven-compiler-plugin</artifactId>
                    <executions><execution><id>default-testCompile</id>
                      <configuration><jdkToolchain><version>25</version></jdkToolchain>
                        </configuration>
                    </execution></executions>
                  </plugin>
                </plugins></build></project>
              <project><artifactId>plain</artifactId><build><directory>/r/c/target</directory>
                </build></project>
            </projects>"#,
        );
        let specs: Vec<[Option<&str>; 2]> = reactor
            .iter()
            .map(|p| [p.toolchains[0].as_deref(), p.toolchains[1].as_deref()])
            .collect();
        assert_eq!(
            specs,
            [
                [Some("21"), None],
                [Some("[17,)"), Some("25")],
                [None, None]
            ]
        );
        assert_eq!(reactor[0].outputs[0], Path::new("/r/a/target/classes"));
        let toolchains = Toolchains::parse(
            r#"<toolchains>
              <toolchain><type>jdk</type><provides><version>17</version></provides>
                <configuration><jdkHome>/jdk/17</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>21</version></provides>
                <configuration><jdkHome>/jdk/21</jdkHome></configuration></toolchain>
            </toolchains>"#,
        );
        assert_eq!(toolchains.home("21").as_deref(), Some("/jdk/21"));
        assert_eq!(toolchains.home("[18,)").as_deref(), Some("/jdk/21"));
        assert_eq!(toolchains.home("[17,21)").as_deref(), Some("/jdk/17"));
        assert_eq!(toolchains.home("25"), None);
        assert!(version_meets("1.8", "8"));
        assert!(!version_meets("21", "(21,25]"));
    }

    #[test]
    fn a_toolchain_the_host_meets_is_the_hosts() {
        let none = Toolchains::default();
        let jdk = |feature| HostJdk {
            home: Some(PathBuf::from("/jdk/host")),
            feature: Some(feature),
        };
        assert!(!jdk(8).differs_for("1.8", &none));
        assert!(!jdk(21).differs_for("[17,)", &none));
        assert!(!jdk(21).differs_for("21", &none));
        assert!(jdk(17).differs_for("[21,)", &none));
        assert!(jdk(21).differs_for("17", &none));
        let unknown = HostJdk {
            home: None,
            feature: None,
        };
        assert!(unknown.differs_for("17", &none));

        let installed = Toolchains::parse(
            r#"<toolchains>
              <toolchain><type>jdk</type><provides><version>17</version></provides>
                <configuration><jdkHome>/jdk/17</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>21</version></provides>
                <configuration><jdkHome>/jdk/host</jdkHome></configuration></toolchain>
            </toolchains>"#,
        );
        assert!(jdk(21).differs_for("[17,)", &installed));
        assert!(!jdk(21).differs_for("21", &installed));
    }

    /// Only a source level can select a JDK older than the host.
    #[test]
    fn compatible_toolchains_cover_both_ends_of_the_host_range() {
        let installed = Toolchains::parse(
            r#"<toolchains>
              <toolchain><type>jdk</type><provides><version>25</version></provides>
                <configuration><jdkHome>/jdk/25</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>17</version></provides>
                <configuration><jdkHome>/jdk/17</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>11</version></provides>
                <configuration><jdkHome>/jdk/11</jdkHome></configuration></toolchain>
              <toolchain><type>jdk</type><provides><version>8</version></provides>
                <configuration><jdkHome>/jdk/8</jdkHome></configuration></toolchain>
            </toolchains>"#,
        );
        let host = HostJdk {
            home: None,
            feature: Some(21),
        };
        assert_eq!(
            host.compatible_toolchain(Some(25), None, &installed)
                .as_deref(),
            Some("/jdk/25")
        );
        assert_eq!(host.compatible_toolchain(None, Some(17), &installed), None);
        assert_eq!(host.compatible_toolchain(Some(7), None, &installed), None);
        for (level, home) in [(5, "/jdk/8"), (6, "/jdk/11"), (7, "/jdk/17")] {
            assert_eq!(
                host.compatible_toolchain(None, Some(level), &installed)
                    .as_deref(),
                Some(home)
            );
        }
    }

    #[test]
    fn derive_gav_from_repository_path_reads_real_coordinates() {
        let path = Path::new(
            "/home/u/.m2/repository/\
                io/dropwizard/metrics/metrics-core/3.2.5/metrics-core-3.2.5.jar",
        );
        assert_eq!(
            derive_gav_from_repository_path(path, None),
            Some((
                "io.dropwizard.metrics".to_string(),
                "metrics-core".to_string(),
                "3.2.5".to_string(),
            ))
        );
    }

    #[test]
    fn derive_gav_from_repository_path_distinguishes_same_artifact_different_groups() {
        let a = derive_gav_from_repository_path(
            Path::new(
                "/home/u/.m2/repository/\
                io/dropwizard/metrics/metrics-core/3.2.5/metrics-core-3.2.5.jar",
            ),
            None,
        );
        let b = derive_gav_from_repository_path(
            Path::new(
                "/home/u/.m2/repository/\
                io/dropwizard/metrics5/metrics-core/5.0.0-rc17/metrics-core-5.0.0-rc17.jar",
            ),
            None,
        );
        assert_ne!(a, b);
    }

    #[test]
    fn derive_gav_from_repository_path_none_outside_a_repository_root() {
        assert_eq!(
            derive_gav_from_repository_path(
                Path::new("/some/other/place/metrics-core-3.2.5.jar"),
                None
            ),
            None
        );
    }

    #[test]
    fn evaluated_repository_defines_the_coordinate_boundary() {
        let repository = Path::new("/data/m2cache");
        let jar = repository.join("com/repository/example/lib/1.0/lib-1.0-tests.jar");
        assert_eq!(
            derive_gav_from_repository_path(&jar, Some(repository)),
            Some(("com.repository.example".into(), "lib".into(), "1.0".into()))
        );
        for path in [
            "/data/m2cache-other/com/example/lib/1.0/lib-1.0.jar",
            "/some/repository/com/example/lib/1.0/lib-1.0.jar",
        ] {
            assert_eq!(
                derive_gav_from_repository_path(Path::new(path), Some(repository)),
                None,
                "{path} is outside the evaluated repository"
            );
        }
    }

    #[test]
    fn the_local_repository_is_the_first_evaluated_line() {
        assert_eq!(
            evaluated_local_repository("/home/u/.m2/repository\n/home/u/.m2/repository\n"),
            Some(PathBuf::from("/home/u/.m2/repository"))
        );
        assert_eq!(
            evaluated_local_repository("\n  /repo  \n"),
            Some(PathBuf::from("/repo"))
        );
        assert_eq!(
            evaluated_local_repository("null object or invalid expression"),
            None
        );
        assert_eq!(evaluated_local_repository(""), None);
    }

    #[test]
    fn dependency_config_keeps_unversioned_jars_without_dash() {
        let dep = dependency_config("/opt/jdk/lib/tools.jar", "compile", None)
            .expect("unversioned jar outside repository layout must not be dropped");
        assert_eq!(dep.artifact, "tools");
        assert_eq!(dep.path, "/opt/jdk/lib/tools.jar");
        assert_eq!(dep.scope, "compile");
    }

    #[test]
    fn version_meets_matches_normalized_minor_and_patch_versions() {
        assert!(version_meets("21.0", "21"));
        assert!(version_meets("21.0.0", "21"));
        assert!(version_meets("1.8", "8"));
        assert!(!version_meets("21.0.2", "21"));
        assert!(!version_meets("1.8.0_412", "8"));
        assert!(version_meets("21.0.2", "[21,22)"));
        assert!(version_meets("17.0.12", "[17,18)"));
        assert!(!version_meets("17.0.12", "21"));
    }
}
