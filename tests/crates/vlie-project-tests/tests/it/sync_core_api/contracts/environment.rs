// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    #[cfg(unix)]
    use std::{path::Path, time::Duration};
    use vlie_sync_core::SyncEnvironment;

    #[cfg(unix)]
    fn environment(variables: &[(&str, &str)]) -> SyncEnvironment {
        variables.iter().copied().collect()
    }

    /// Windows compares names without case, so an import replaces the
    /// client's value however either spells the name.
    #[test]
    fn an_overlay_replaces_a_name_of_another_case() {
        let client = SyncEnvironment::collect([("Https_Proxy", "old"), ("Path", "/bin")], true);
        let merged = client.overlaid([("HTTPS_PROXY".into(), "new".into())]);
        assert_eq!(merged.var("https_proxy").unwrap(), "new");
        let passed = merged.allowed(&[]);
        let names: Vec<_> = passed.iter().map(|(name, _)| name.clone()).collect();
        assert_eq!(names, ["HTTPS_PROXY", "Path"]);
        assert_eq!(
            merged.digest(),
            SyncEnvironment::collect([("HTTPS_PROXY", "new"), ("PATH", "/bin")], true).digest()
        );

        let apart = SyncEnvironment::collect([("a", "1"), ("A", "2")], false);
        assert_eq!(apart.var("a").unwrap(), "1");
        assert_eq!(apart.var("A").unwrap(), "2");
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

    #[cfg(unix)]
    #[test]
    fn a_shell_that_fails_or_hangs_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let take = |profile: &str, timeout| {
            shell(dir.path(), profile)
                .login_shell_variables(dir.path(), timeout)
                .unwrap_err()
                .to_string()
        };
        let failed = take("echo hunter2; exit 3", Duration::from_secs(600));
        assert!(failed.contains("exit status: 3"), "{failed}");
        assert!(!failed.contains("hunter2"), "{failed}");
        let hung = take("sleep 600", Duration::from_millis(200));
        assert!(hung.contains("did not end within"), "{hung}");
    }
}
