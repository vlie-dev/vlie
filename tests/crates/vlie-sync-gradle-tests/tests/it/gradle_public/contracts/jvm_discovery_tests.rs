// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle jvm discovery tests.

use super::*;

pub(super) const JAVA: &str = if cfg!(windows) { "java.exe" } else { "java" };

pub(super) fn write_discovery_jdk(home: &Path, version: &str, launcher: &str) {
    let compiler = if launcher == "java.exe" {
        "javac.exe"
    } else {
        "javac"
    };
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join(launcher), "").unwrap();
    std::fs::write(bin.join(compiler), "").unwrap();
    std::fs::write(
        home.join("release"),
        format!("JAVA_VERSION=\"{version}\"\n"),
    )
    .unwrap();
}

/// A JDK mise installed is found: without it, a build asking for a toolchain
/// other than the one on `JAVA_HOME` could not be satisfied from an
/// installed JDK, so Gradle failed or tried to download one.
#[test]
fn discover_java_installations_finds_a_mise_managed_jdk() {
    let tmp = tempfile::TempDir::new().unwrap();
    let jdk_dir = tmp.path().join("installs/java/25.0.2");
    write_discovery_jdk(&jdk_dir, "25.0.2", JAVA);

    let found = discover_java_installations_under(&[tmp.path().join("installs/java")], []);
    let real = jdk_dir.canonicalize().unwrap();
    assert_eq!(
        found,
        vec![vlie_project_model::trust::strip_verbatim_prefix(&real)]
    );
}

/// A JDK installed by SDKMAN must be available to Gradle's JVM retry
/// even when mise has no Java installations.
#[test]
fn discover_java_installations_finds_an_sdkman_jdk() {
    use vlie_sync_gradle::jvm::{discover_java_installations_from, java_installation_roots};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let home = Path::new(if cfg!(windows) {
        "C:/sdkman-home"
    } else {
        "/sdkman-home"
    });
    let jdk = home.join(".sdkman/candidates/java/25.0.2-tem");
    let mut source = MemoryWorkspaceSource::new(home);
    source.file(jdk.join("bin").join(JAVA), []);
    let compiler = if cfg!(windows) { "javac.exe" } else { "javac" };
    source.file(jdk.join("bin").join(compiler), []);
    source.file(jdk.join("release"), "JAVA_VERSION=\"25.0.2\"\n");
    let environment = [
        ("HOME", home.to_path_buf()),
        ("USERPROFILE", home.to_path_buf()),
        ("SDKMAN_DIR", home.join(".sdkman")),
        ("MISE_DATA_DIR", home.join("mise")),
    ]
    .into_iter()
    .collect();
    let roots = java_installation_roots(&environment);
    let found = discover_java_installations_from(&source, &roots, []);
    assert_eq!(found, [jdk]);
}

/// System and managed installations supply the same retry candidates on
/// every host, including bundle layouts and Windows launchers.
#[test]
fn discover_java_installations_covers_host_layouts_in_version_order() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let linux = root.join("usr/lib/jvm");
    let mac = root.join("Library/Java/JavaVirtualMachines");
    let program_files = root.join("Program Files");
    let home = root.join("home");
    let mise = root.join("custom-mise");
    let installations = [
        (linux.join("jdk-8"), "1.8.0_402", "java"),
        (home.join(".sdkman/candidates/java/11"), "11.0.2", "java"),
        (
            program_files.join("Eclipse Adoptium/jdk-17"),
            "17.0.1",
            "java.exe",
        ),
        (mac.join("jdk-21.jdk/Contents/Home"), "21.0.2", "java"),
        (mise.join("installs/java/25"), "25.0.2", "java"),
        (root.join("explicit-jdk"), "26.0.1", "java"),
        (root.join("path-jdk"), "27.0.1", "java"),
    ];
    for (jdk, version, launcher) in &installations {
        write_discovery_jdk(jdk, version, launcher);
    }
    std::fs::create_dir_all(linux.join("incomplete-jdk/bin")).unwrap();
    let embedded_jre = installations[0].0.join("jre/bin");
    std::fs::create_dir_all(&embedded_jre).unwrap();
    std::fs::write(embedded_jre.join("java"), "").unwrap();

    let mut roots = vlie_runtime::jdk::system_install_roots(&[linux, mac], &[program_files]);
    roots.push(installations[0].0.clone());
    roots.extend(managed_java_roots(Some(&home), |name| {
        (name == "MISE_DATA_DIR").then(|| mise.clone().into_os_string())
    }));
    let path = std::env::join_paths([installations[6].0.join("bin")]).unwrap();
    let on_path = vlie_runtime::jdk::java_home_on_path(&path).unwrap();
    let found = discover_java_installations_under(
        &roots,
        [
            installations[5].0.clone(),
            on_path,
            installations[0].0.clone(),
        ],
    );
    let expected: Vec<_> = installations
        .iter()
        .map(|(jdk, _, _)| {
            vlie_project_model::trust::strip_verbatim_prefix(&jdk.canonicalize().unwrap())
        })
        .collect();
    assert_eq!(found, expected);
    assert_eq!(java_home_at_least(&found, 20), Some(expected[3].clone()));
    assert_eq!(java_home_below(&found, 21), Some(expected[2].clone()));
}

/// A launcher stub (even with a javac stub) has no versioned compiler
/// home. A directory named javac is also insufficient.
#[test]
fn discover_java_installations_rejects_path_stubs_and_invalid_compilers() {
    let tmp = tempfile::TempDir::new().unwrap();
    let usr = tmp.path().join("usr");
    let bin = usr.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("java"), "").unwrap();
    std::fs::write(bin.join("javac"), "").unwrap();
    let path = std::env::join_paths([&bin]).unwrap();
    let home = vlie_runtime::jdk::java_home_on_path(&path).unwrap();
    assert!(discover_java_installations_under(&[], [home.clone()]).is_empty());
    std::fs::write(usr.join("release"), "JAVA_VERSION=unknown\n").unwrap();
    assert!(discover_java_installations_under(&[], [home.clone()]).is_empty());
    std::fs::write(usr.join("release"), "JAVA_VERSION=\"21\"\n").unwrap();
    std::fs::remove_file(bin.join("javac")).unwrap();
    std::fs::create_dir(bin.join("javac")).unwrap();
    assert!(discover_java_installations_under(&[], [home]).is_empty());
}

/// The PATH launcher of Java 8 can live below its nested runtime even
/// for a JDK outside all scanned installation roots.
#[test]
fn discover_java_installations_resolves_nested_java_8_path_launcher() {
    let tmp = tempfile::TempDir::new().unwrap();
    let jdk = tmp.path().join("custom-jdk");
    write_discovery_jdk(&jdk, "1.8.0_402", JAVA);
    let runtime_bin = jdk.join("jre/bin");
    std::fs::create_dir_all(&runtime_bin).unwrap();
    std::fs::write(runtime_bin.join(JAVA), "").unwrap();
    let path = std::env::join_paths([runtime_bin]).unwrap();
    let home = vlie_runtime::jdk::java_home_on_path(&path).unwrap();
    assert_eq!(
        discover_java_installations_under(&[], [home]),
        vec![vlie_project_model::trust::strip_verbatim_prefix(
            &jdk.canonicalize().unwrap()
        )]
    );
}

/// The XDG mise data directory is searched even without MISE_DATA_DIR.
#[test]
fn discover_java_installations_finds_mise_under_xdg_data_home() {
    let tmp = tempfile::TempDir::new().unwrap();
    let data = tmp.path().join("data");
    let jdk = data.join("mise/installs/java/21");
    write_discovery_jdk(&jdk, "21.0.2", JAVA);
    for home in [Some(tmp.path()), None] {
        let roots = managed_java_roots(home, |name| {
            (name == "XDG_DATA_HOME").then(|| data.clone().into_os_string())
        });
        assert_eq!(
            discover_java_installations_under(&roots, []),
            vec![vlie_project_model::trust::strip_verbatim_prefix(
                &jdk.canonicalize().unwrap()
            )]
        );
    }
}

/// A version-alias entry (`mise` symlinks `21`/`21.0`/`21.0.2` to the same
/// real install) must be deduplicated to one canonical path, not reported
/// as several distinct candidates.
#[test]
fn discover_java_installations_deduplicates_version_alias_symlinks() {
    let tmp = tempfile::TempDir::new().unwrap();
    let real_jdk = tmp.path().join("installs/java/21.0.2");
    write_discovery_jdk(&real_jdk, "21.0.2", JAVA);
    #[cfg(unix)]
    {
        let java_dir = tmp.path().join("installs/java");
        std::os::unix::fs::symlink(&real_jdk, java_dir.join("21")).unwrap();
        std::os::unix::fs::symlink(&real_jdk, java_dir.join("21.0")).unwrap();
    }

    let found = discover_java_installations_under(&[tmp.path().join("installs/java")], []);
    let real = real_jdk.canonicalize().unwrap();
    assert_eq!(
        found,
        vec![vlie_project_model::trust::strip_verbatim_prefix(&real)]
    );
}

/// `mise` moves its installs with `MISE_DATA_DIR` and keeps them outside
/// `~/.local/share` on Windows, where a build that needs another JDK or
/// Gradle found none of them.
#[test]
fn mise_installs_are_looked_up_where_mise_keeps_them() {
    let dir = |vars: &[(&str, &str)]| {
        retry::mise_data_dir_from(Some(Path::new("home")), |name| {
            let value = vars.iter().find(|(key, _)| *key == name)?.1;
            Some(value.into())
        })
        .unwrap()
    };
    let xdg = ("XDG_DATA_HOME", "xdg");
    let local = ("LOCALAPPDATA", "local");
    assert_eq!(
        dir(&[("MISE_DATA_DIR", "own"), xdg, local]),
        Path::new("own")
    );
    assert_eq!(
        dir(&[("MISE_DATA_DIR", ""), xdg, local]),
        Path::new("xdg/mise")
    );
    let expected = if cfg!(windows) {
        "local/mise"
    } else {
        "home/.local/share/mise"
    };
    assert_eq!(dir(&[local]), Path::new(expected));
    assert_eq!(dir(&[]), Path::new("home/.local/share/mise"));
}

/// No `mise` Java installs at all (or no known home directory) is not an
/// error — callers must treat it as "nothing extra to advertise".
#[test]
fn discover_java_installations_is_empty_when_mise_has_no_java_installs() {
    let tmp = tempfile::TempDir::new().unwrap();
    assert!(discover_java_installations_under(&[tmp.path().join("installs/java")], []).is_empty());
}

#[test]
fn discover_java_installations_follows_the_sync_environment() {
    let tmp = tempfile::TempDir::new().unwrap();
    let jdk = tmp.path().join("sdkman/candidates/java/25.0.2-tem");
    write_discovery_jdk(&jdk, "25.0.2", JAVA);
    let environment: vlie_sync_core::environment::SyncEnvironment = [
        ("HOME", tmp.path().to_path_buf()),
        ("SDKMAN_DIR", tmp.path().join("sdkman")),
    ]
    .into_iter()
    .collect();

    let found = discover_java_installations(&environment);
    assert!(
        found.contains(&jdk.canonicalize().unwrap()),
        "SDKMAN JDK {jdk:?} missing from {found:?}"
    );
}

#[test]
fn gradle_jdk_search_roots_use_program_files_from_the_sync_environment() {
    use vlie_sync_gradle::jvm::java_installation_roots;
    let root = std::path::absolute("virtual-program-files").unwrap();
    let first = root.join("Program Files");
    let second = root.join("Program Files (x86)");
    let environment = [
        ("ProgramFiles", first.clone()),
        ("ProgramW6432", first.clone()),
        ("ProgramFiles(x86)", second.clone()),
    ]
    .into_iter()
    .collect();
    let roots = java_installation_roots(&environment);
    assert_eq!(
        roots
            .iter()
            .filter(|path| path.as_path() == first.join("Eclipse Adoptium"))
            .count(),
        1
    );
    assert!(roots.contains(&second.join("Eclipse Adoptium")));
    let roots = java_installation_roots(&std::iter::empty::<(String, String)>().collect());
    assert!(!roots.iter().any(|path| path.starts_with(&root)));
}

#[test]
fn observed_jdk_installations_require_compiler_launcher_and_valid_release() {
    use vlie_sync_gradle::jvm::{
        discover_java_installations_from, java_home_at_least_from, java_home_below_from,
    };
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-jdk-discovery").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    let java8 = root.join("jdk8");
    let java17 = root.join("jdk17");
    let java21 = root.join("jdk21.jdk/Contents/Home");
    for (jdk, release) in [
        (&java8, "1.8.0_402"),
        (&java17, "17.0.1"),
        (&java21, "21.0.1"),
    ] {
        source.file(jdk.join("bin/java"), "");
        source.file(jdk.join("bin/javac"), "");
        source.file(jdk.join("release"), format!("JAVA_VERSION=\"{release}\"\n"));
    }
    source.file(java8.join("jre/bin/java"), "");
    source.link(root.join("alias17"), &java17);
    let invalid = root.join("invalid");
    source.file(invalid.join("bin/java"), "");
    source.file(invalid.join("bin/javac"), "");
    source.file(invalid.join("release"), [0xff]);
    let missing = root.join("missing");
    source.file(missing.join("bin/java"), "");
    source.directory(missing.join("bin/javac"));
    source.file(missing.join("release"), "JAVA_VERSION=25");
    let found = discover_java_installations_from(
        &source,
        std::slice::from_ref(&root),
        [java8.join("jre"), root.join("alias17")],
    );
    assert_eq!(found, [java8, java17.clone(), java21.clone()]);
    assert_eq!(java_home_at_least_from(&source, &found, 18), Some(java21));
    assert_eq!(java_home_below_from(&source, &found, 21), Some(java17));
    assert_eq!(java_home_at_least_from(&source, &found, 22), None);
    assert_eq!(java_home_below_from(&source, &found, 8), None);
}
