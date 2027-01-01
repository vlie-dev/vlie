// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::Path;
    use std::process::Command;
    use vlie_sync_core::{EnvironmentImport, SyncEnvironment};

    fn environment(variables: &[(&str, &str)]) -> SyncEnvironment {
        variables.iter().copied().collect()
    }

    #[test]
    fn only_allowed_and_named_variables_pass() {
        let filtered = environment(&[
            ("PATH", "/bin"),
            ("https_proxy", "http://proxy:3128"),
            ("JAVA_HOME", "/jdk"),
            ("ORG_GRADLE_PROJECT_repoUser", "me"),
            ("NEXUS_PASSWORD", "secret"),
            ("AWS_SECRET_ACCESS_KEY", "other"),
        ])
        .allowed(&["NEXUS_PASSWORD".to_owned()]);
        for name in [
            "PATH",
            "https_proxy",
            "JAVA_HOME",
            "ORG_GRADLE_PROJECT_repoUser",
            "NEXUS_PASSWORD",
        ] {
            assert!(filtered.var(name).is_some(), "{name}");
        }
        assert_eq!(filtered.var("AWS_SECRET_ACCESS_KEY"), None);
        assert!(!format!("{filtered:?}").contains("secret"));
    }

    #[cfg(unix)]
    #[test]
    fn a_command_gets_the_environment_and_keeps_what_its_caller_set() {
        let mut command = Command::new("/usr/bin/env");
        command.env("JAVA_HOME", "/chosen").env_remove("HTTP_PROXY");
        environment(&[("JAVA_HOME", "/jdk"), ("HTTP_PROXY", "p"), ("PATH", "/bin")])
            .apply(&mut command);
        let output = command.output().unwrap();
        let mut lines: Vec<_> = std::str::from_utf8(&output.stdout)
            .unwrap()
            .lines()
            .collect();
        lines.sort_unstable();
        assert_eq!(lines, ["JAVA_HOME=/chosen", "PATH=/bin"]);
    }

    #[test]
    fn an_environment_file_overrides_and_reports_a_bad_line_without_its_text() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("sync.env"),
            "# proxy\nexport HTTPS_PROXY='http://proxy:3128'\n\nMAVEN_OPTS=\"-Xmx1g -Da=b\"\n",
        )
        .unwrap();
        let import = EnvironmentImport {
            file: Some("sync.env".into()),
            login_shell: false,
        };
        let imported = environment(&[("HTTPS_PROXY", "old")])
            .import(&import, dir.path())
            .unwrap();
        assert_eq!(imported.var("HTTPS_PROXY").unwrap(), "http://proxy:3128");
        assert_eq!(imported.var("MAVEN_OPTS").unwrap(), "-Xmx1g -Da=b");

        std::fs::write(dir.path().join("sync.env"), "A=1\nhunter2\n").unwrap();
        let error = environment(&[])
            .import(&import, dir.path())
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("line 2 of"), "{error}");
        assert!(!error.contains("hunter2"), "{error}");
    }

    #[test]
    fn every_variable_is_part_of_the_digest() {
        let digest = |socket| environment(&[("PATH", "/bin"), ("SSH_AUTH_SOCK", socket)]).digest();
        assert_eq!(digest("a"), digest("a"));
        assert_ne!(digest("a"), digest("b"));
    }

    /// A fake login shell running `profile` before the command it is given.
    #[cfg(unix)]
    fn shell(dir: &Path, profile: &str) -> SyncEnvironment {
        let shell = dir.join("shell");
        vlie_test_support::write_executable(
            &shell,
            format!("#!/bin/sh\n{profile}\nexec /bin/sh -c \"$3\"\n"),
        )
        .unwrap();
        environment(&[
            ("SHELL", shell.to_str().unwrap()),
            ("PATH", "/usr/bin:/bin"),
            ("A", "client"),
            ("B", "client"),
            ("C", "client"),
        ])
    }

    /// The client's value, then the shell's over it, then the file's, then
    /// the filter. A process the profile leaves running holds the pipe open.
    #[cfg(unix)]
    #[test]
    fn the_shell_and_then_the_file_override_the_client() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sync.env"), "C=file\n").unwrap();
        let client = shell(
            dir.path(),
            "echo welcome\nexport B=shell C=shell D=shell\nsleep 600 &",
        );
        let imported = client
            .import(
                &EnvironmentImport {
                    file: Some("sync.env".into()),
                    login_shell: true,
                },
                dir.path(),
            )
            .unwrap()
            .allowed(&["A".into(), "B".into(), "C".into()]);
        assert_eq!(imported.var("A").unwrap(), "client");
        assert_eq!(imported.var("B").unwrap(), "shell");
        assert_eq!(imported.var("C").unwrap(), "file");
        assert_eq!(imported.var("D"), None);
    }

    #[test]
    fn an_unreadable_environment_file_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let error = environment(&[])
            .import(
                &EnvironmentImport {
                    file: Some("absent.env".into()),
                    login_shell: false,
                },
                dir.path(),
            )
            .unwrap_err()
            .to_string();
        assert!(error.contains("absent.env"), "{error}");
    }

    #[test]
    fn empty_sync_environment_does_not_leak_host_home_and_supports_export_tab() {
        let env = environment(&[]);
        assert_eq!(env.home(), None);
        let dir = tempfile::tempdir().unwrap();
        let err = env
            .import(
                &EnvironmentImport {
                    file: Some("~/secrets.env".into()),
                    login_shell: false,
                },
                dir.path(),
            )
            .unwrap_err();
        assert!(err.to_string().contains("secrets.env"), "{err}");
        std::fs::write(dir.path().join("tab.env"), "export\tFOO=bar\n").unwrap();
        let imported = env
            .import(
                &EnvironmentImport {
                    file: Some("tab.env".into()),
                    login_shell: false,
                },
                dir.path(),
            )
            .unwrap();
        assert_eq!(
            imported
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect::<Vec<_>>(),
            vec![("FOO".into(), "bar".into())]
        );
    }
}
