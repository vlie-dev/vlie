// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_xtask_core::filesystem::copy_tree;

#[test]
fn copies_nested_directories() {
    let from = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(from.path().join("a/b")).unwrap();
    std::fs::write(from.path().join("a/b/c.txt"), "text").unwrap();
    let to = tempfile::tempdir().unwrap();
    let target = to.path().join("copy");
    copy_tree(from.path(), &target).unwrap();
    assert_eq!(
        std::fs::read_to_string(target.join("a/b/c.txt")).unwrap(),
        "text"
    );
}

#[cfg(unix)]
#[test]
fn lookup_passes_over_a_file_that_is_not_executable() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;
    use std::process::Command;
    use vlie_xtask_core::process::find_on_path;

    const EXPECTED: &str = "VLIE_TEST_LOOKUP_EXPECTED";
    const CHILD: &str = "VLIE_TEST_LOOKUP_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let expected = std::env::var_os(EXPECTED).map(PathBuf::from);
        assert_eq!(find_on_path("tool"), expected);
        assert_eq!(find_on_path("absent"), None);
        return;
    }
    let (plain, runnable) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for (directory, mode) in [(&plain, 0o644), (&runnable, 0o755)] {
        let file = directory.path().join("tool");
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let both = std::env::join_paths([plain.path(), runnable.path()]).unwrap();
    let one = plain.path().as_os_str().to_owned();
    for (path, expected) in [(both, Some(runnable.path().join("tool"))), (one, None)] {
        // Each child gets its own PATH, so concurrently running tests keep their environment.
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "lookup_passes_over_a_file_that_is_not_executable",
            ])
            .env(CHILD, "1")
            .env("PATH", path)
            .env_remove(EXPECTED);
        if let Some(expected) = expected {
            child.env(EXPECTED, expected);
        }
        let result = child.output().unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
    }
}
