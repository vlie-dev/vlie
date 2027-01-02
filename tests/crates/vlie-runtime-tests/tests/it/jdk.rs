// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use vlie_runtime::jdk::*;
use vlie_runtime::jdk_feature_version;
use vlie_runtime_tests::{is_child, run_again};

/// The directories under `Program Files` that the installers of the JDK
/// distributions for Windows use.
const VENDORS: [&str; 7] = [
    "Java",
    "Eclipse Adoptium",
    "Microsoft",
    "Zulu",
    "Amazon Corretto",
    "BellSoft",
    "Semeru",
];

/// A 64-bit Windows process has the same directory in `ProgramFiles` and
/// `ProgramW6432`, and a 32-bit one has it in `ProgramFiles` and
/// `ProgramFiles(x86)`. Its vendor directories are searched once.
#[test]
fn each_program_files_directory_is_searched_once() {
    if is_child() {
        let expected = std::env::var("EXPECTED").unwrap();
        let expected: Vec<_> = expected.split_terminator(',').map(PathBuf::from).collect();
        let found = program_files();
        assert_eq!(found, expected);
        let roots = system_install_roots(&[], &found);
        let vendors = expected
            .iter()
            .flat_map(|dir| VENDORS.map(|vendor| dir.join(vendor)));
        assert_eq!(roots, vendors.collect::<Vec<_>>());
        return;
    }
    const VARIABLES: [&str; 3] = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"];
    for (values, expected) in [
        ([Some("64"), Some("64"), Some("32")], "64,32"),
        ([Some("32"), Some("64"), Some("32")], "32,64"),
        ([Some("64"), Some(""), Some("")], "64"),
        ([Some("a"), Some("b"), Some("c")], "a,b,c"),
        ([None, Some("b"), None], "b"),
        ([None, None, None], ""),
    ] {
        run_again(
            "jdk::each_program_files_directory_is_searched_once",
            |command| {
                command.env("EXPECTED", expected);
                for (variable, value) in VARIABLES.into_iter().zip(values) {
                    command.env_remove(variable);
                    if let Some(value) = value {
                        command.env(variable, value);
                    }
                }
            },
        );
    }
}

/// The JDK that a distribution marks as its default comes before the directory
/// with all of them, and the roots of Unix before those of Windows.
#[test]
fn install_roots_are_searched_in_order() {
    let unix = unix_install_roots();
    let position = |path: &str| {
        unix.iter()
            .position(|root| root == Path::new(path))
            .unwrap()
    };
    for default in ["default-java", "default", "java"] {
        assert!(position(&format!("/usr/lib/jvm/{default}")) < position("/usr/lib/jvm"));
    }
    position("/Library/Java/JavaVirtualMachines");
    assert!(unix.iter().all(|root| root.is_absolute() || cfg!(windows)));

    let roots = system_install_roots(&unix, &[PathBuf::from("programs")]);
    assert_eq!(roots[..unix.len()], unix);
    assert_eq!(roots.len(), unix.len() + VENDORS.len());
    assert_eq!(system_install_roots(&unix, &[]), unix);
}

#[test]
fn a_bundle_keeps_its_home_inside() {
    assert_eq!(
        home_candidates(Path::new("jdk-25.jdk")),
        [
            Path::new("jdk-25.jdk/Contents/Home"),
            Path::new("jdk-25.jdk")
        ]
    );
}

/// The `PATH` that lists `dirs`.
fn search_path(dirs: &[&Path]) -> std::ffi::OsString {
    std::env::join_paths(dirs).unwrap()
}

fn launcher(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"").unwrap();
}

/// The launcher is a file named `java`, and the first one on the path decides.
#[test]
fn the_first_launcher_on_the_path_names_the_home() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (one, two, none) = (root.join("one"), root.join("two"), root.join("none"));
    launcher(&one.join("bin/java"));
    launcher(&two.join("bin/java.exe"));
    fs::create_dir_all(none.join("bin/java")).unwrap();
    let home = |homes: &[&Path]| {
        let dirs: Vec<_> = homes.iter().map(|home| home.join("bin")).collect();
        java_home_on_path(&search_path(
            &dirs.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
        ))
    };
    assert_eq!(home(&[&one, &two]), Some(one.clone()));
    assert_eq!(home(&[&two, &one]), Some(two));
    assert_eq!(
        home(&[&none, &one]),
        Some(one),
        "a directory is no launcher"
    );
    assert_eq!(home(&[&none, &root.join("absent")]), None);
    assert_eq!(java_home_on_path(std::ffi::OsStr::new("")), None);
}

/// A shim starts some JDK, but doesn't lie in it.
#[test]
fn a_launcher_outside_a_bin_directory_has_no_home() {
    let dir = tempfile::tempdir().unwrap();
    launcher(&dir.path().join("shims/java"));
    let path = search_path(&[&dir.path().join("shims")]);
    assert_eq!(java_home_on_path(&path), None);
}

/// Distributions link `/usr/bin/java` to the JDK in use, often through another
/// link.
#[cfg(unix)]
#[test]
fn a_linked_launcher_leads_to_its_jdk() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    launcher(&root.join("jvm/jdk/bin/java"));
    fs::create_dir_all(root.join("usr/bin")).unwrap();
    symlink("../../etc/java", root.join("usr/bin/java")).unwrap();
    fs::create_dir(root.join("etc")).unwrap();
    symlink("../jvm/jdk/bin/java", root.join("etc/java")).unwrap();
    let path = search_path(&[&root.join("usr/bin")]);
    assert_eq!(java_home_on_path(&path), Some(root.join("jvm/jdk")));
}

/// The version comes from the `release` file of the home, whose text another
/// crate reads, and a home without one has no version.
#[test]
fn a_home_has_the_version_of_its_release_file() {
    let dir = tempfile::tempdir().unwrap();
    let release = dir.path().join("release");
    assert_eq!(jdk_feature_version(dir.path()), None);
    for (text, version) in [
        (
            &b"IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"21.0.4\"\n"[..],
            Some(21),
        ),
        (b"JAVA_VERSION=\"1.8.0_402\"", Some(8)),
        (b"IMPLEMENTOR=\"Eclipse Adoptium\"\n", None),
        (b"", None),
        (b"JAVA_VERSION=\"21\"\n\xff", None),
    ] {
        fs::write(&release, text).unwrap();
        assert_eq!(jdk_feature_version(dir.path()), version, "{text:?}");
    }
    fs::remove_file(&release).unwrap();
    fs::create_dir(&release).unwrap();
    assert_eq!(jdk_feature_version(dir.path()), None);
}
