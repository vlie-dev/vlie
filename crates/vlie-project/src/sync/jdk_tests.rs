// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the JDK discovery, with version-manager shims as scripts.

use super::*;
use std::ffi::OsString;

use super::jdk::find_in;
use std::os::unix::fs::{PermissionsExt, symlink};

fn script(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("fixture")).expect("fixture");
    std::fs::write(path, text).expect("fixture");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("fixture");
}

/// A JDK at `home` whose `bin/javac` exists and whose `bin/java` reports
/// `home` as its `java.home`.
fn jdk(home: &Path) {
    script(&home.join("bin/javac"), "#!/bin/sh\n");
    script(
        &home.join("bin/java"),
        &format!("#!/bin/sh\necho '    java.home = {}' >&2\n", home.display()),
    );
}

/// A version manager at `<root>/Cellar/bin/mise`, with `javac` and
/// `java` shims in `<root>/shims` that resolve to it, and the JDK
/// installed under `<root>/installs`, which the manager's `java`
/// starts.
fn shimmed(root: &Path) -> (PathBuf, PathBuf) {
    let installed = root.join("installs/temurin");
    jdk(&installed);
    let manager = root.join("Cellar/bin/mise");
    script(
        &manager,
        &format!(
            "#!/bin/sh\nexec '{}/bin/java' \"$@\"\n",
            installed.display()
        ),
    );
    let shims = root.join("shims");
    std::fs::create_dir_all(&shims).expect("fixture");
    symlink(&manager, shims.join("javac")).expect("fixture");
    symlink(&manager, shims.join("java")).expect("fixture");
    (shims, installed.canonicalize().expect("fixture"))
}

#[test]
fn a_javac_shim_stands_for_the_jdk_its_java_reports() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (shims, installed) = shimmed(&root);
    let found = find_in(&root, None, Some(&joined(&[&shims])));
    assert_eq!(found, Ok(installed));
}

#[test]
fn a_java_home_with_a_javac_wins_over_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (shims, _) = shimmed(&root);
    let explicit = root.join("explicit");
    jdk(&explicit);
    let found = find_in(&root, Some(explicit.as_os_str()), Some(&joined(&[&shims])));
    assert_eq!(found, Ok(explicit));
}

#[test]
fn an_invalid_java_home_falls_back_to_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (shims, installed) = shimmed(&root);
    let bogus = root.join("no-jdk");
    let found = find_in(&root, Some(bogus.as_os_str()), Some(&joined(&[&shims])));
    assert_eq!(found, Ok(installed));
}

#[test]
fn a_javac_in_a_jdk_is_that_jdk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("jdk");
    jdk(&home);
    let found = find_in(&root, None, Some(&joined(&[&home.join("bin")])));
    assert_eq!(found, Ok(home));
}

#[test]
fn the_jre_a_jdk_8_reports_gives_the_jdk_above_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("jdk8");
    script(&home.join("bin/javac"), "#!/bin/sh\n");
    script(
        &home.join("jre/bin/java"),
        &format!(
            "#!/bin/sh\necho '    java.home = {}/jre' >&2\n",
            home.display()
        ),
    );
    let bin = root.join("path");
    std::fs::create_dir_all(&bin).unwrap();
    symlink(home.join("jre/bin/java"), bin.join("java")).unwrap();
    assert_eq!(find_in(&root, None, Some(&joined(&[&bin]))), Ok(home));
}

#[test]
fn each_failed_step_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let none = find_in(&root, None, Some(&joined(&[&empty]))).unwrap_err();
    assert_eq!(
        none.to_string(),
        "JAVA_HOME is not set; no javac is on the path; no java is on the path"
    );

    // A manager whose java reports a home with no javac.
    let manager = root.join("Cellar/bin/mise");
    script(&manager, "#!/bin/sh\necho '    java.home = /nowhere' >&2\n");
    let shims = root.join("shims");
    std::fs::create_dir_all(&shims).unwrap();
    symlink(&manager, shims.join("javac")).unwrap();
    symlink(&manager, shims.join("java")).unwrap();
    let bogus = root.join("bogus");
    let miss = find_in(&root, Some(bogus.as_os_str()), Some(&joined(&[&shims]))).unwrap_err();
    let text = miss.to_string();
    assert!(text.contains(&format!("JAVA_HOME ({}) has no bin/javac", bogus.display())));
    assert!(text.contains("the javac on the path resolves to"), "{text}");
    assert!(text.contains("which is in no JDK"), "{text}");
    assert!(text.contains("reports no JDK with a javac"), "{text}");
}

#[test]
fn a_java_shim_picks_the_version_of_the_project_it_runs_in() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let pinned = root.join("installs/pinned");
    jdk(&pinned);
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join(".java-home"), pinned.display().to_string()).unwrap();
    // A manager that starts the java the working directory pins.
    let manager = root.join("Cellar/bin/mise");
    script(
        &manager,
        "#!/bin/sh\nread -r home < .java-home\nexec \"$home/bin/java\" \"$@\"\n",
    );
    let shims = root.join("shims");
    std::fs::create_dir_all(&shims).unwrap();
    symlink(&manager, shims.join("java")).unwrap();
    let found = find_in(&project, None, Some(&joined(&[&shims])));
    assert_eq!(found, Ok(pinned));
}

/// The path with `dirs` before it, for the tests' `PATH`.
fn joined(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).expect("fixture")
}
