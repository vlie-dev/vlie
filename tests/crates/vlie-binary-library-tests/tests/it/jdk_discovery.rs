// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::path::{Path, PathBuf};
use vlie_binary_archives::{
    JdkSearch, JdkSource, archive_version_fingerprint, detect_jdk, jdk_at, list_jdk_entries,
};

#[test]
fn archive_version_fingerprint_reads_content_even_with_restored_mtime() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("modules");
    std::fs::write(&path, b"one!").unwrap();
    let modified = path.metadata().unwrap().modified().unwrap();
    let first = archive_version_fingerprint(&path);
    std::fs::write(&path, b"two!").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_ne!(first, archive_version_fingerprint(&path));
    assert_eq!(
        archive_version_fingerprint(&path),
        *vlie_core::ContentHash::of_bytes(b"two!").as_bytes()
    );
}

/// BUG-0853: a directory of JDKs, as macOS lays them out at
/// `<name>.jdk/Contents/Home` and Linux at `/usr/lib/jvm/<name>`, gives
/// its newest JDK.
#[test]
fn a_directory_of_jdks_gives_the_newest() {
    let dir = tempfile::tempdir().unwrap();
    let modules = |home: PathBuf| {
        std::fs::create_dir_all(home.join("lib")).unwrap();
        std::fs::write(home.join("lib/modules"), b"").unwrap();
        home.join("lib/modules")
    };
    modules(dir.path().join("jdk-21.0.2.jdk/Contents/Home"));
    let newest = modules(dir.path().join("temurin-25.jdk/Contents/Home"));
    modules(dir.path().join("java-17-openjdk"));
    assert_eq!(
        detect_with(&JdkSearch {
            unix_roots: &[dir.path().to_owned()],
            ..bare()
        }),
        JdkSource::JImage { path: newest }
    );
    let home = dir.path().join("java-17-openjdk");
    assert_eq!(
        jdk_at(&home),
        JdkSource::JImage {
            path: home.join("lib/modules")
        }
    );
    assert_eq!(jdk_at(&dir.path().join("missing")), JdkSource::Unknown);
}

fn jdk_home(home: &Path) {
    std::fs::create_dir_all(home.join("lib")).unwrap();
    std::fs::write(home.join("lib/modules"), b"").unwrap();
}

/// REQ-8623: the `java` launcher on `PATH` names its JDK's home, through
/// the links a package manager puts between the two, without running it.
#[cfg(unix)]
#[test]
fn the_java_launcher_on_path_names_its_jdk() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("jdk-21");
    jdk_home(&home);
    std::fs::create_dir_all(home.join("bin")).unwrap();
    std::fs::write(home.join("bin/java"), b"").unwrap();
    let shims = dir.path().join("shims");
    std::fs::create_dir(&shims).unwrap();
    std::os::unix::fs::symlink(home.join("bin/java"), shims.join("java")).unwrap();

    let path = std::env::join_paths([dir.path().join("empty"), shims]).unwrap();
    let (found, origin) = JdkSearch {
        path: Some(path),
        ..bare()
    }
    .inspect();
    assert_eq!(
        found,
        JdkSource::JImage {
            path: home.canonicalize().unwrap().join("lib/modules")
        }
    );
    assert_eq!(origin, Some("PATH"));
    assert_eq!(
        detect_with(&JdkSearch {
            path: Some(std::ffi::OsString::new()),
            ..bare()
        }),
        JdkSource::Unknown
    );
}

/// A launcher outside a `bin` directory names no JDK home.
#[test]
fn a_launcher_outside_a_bin_directory_has_no_home() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("java"), b"").unwrap();
    assert_eq!(
        detect_with(&JdkSearch {
            path: Some(dir.path().as_os_str().to_owned()),
            ..bare()
        }),
        JdkSource::Unknown
    );
}

fn detect_with(search: &JdkSearch<'_>) -> JdkSource {
    search.inspect().0
}

/// An environment with no JDK candidates.
fn bare<'a>() -> JdkSearch<'a> {
    JdkSearch {
        java_home: None,
        unix_roots: &[],
        program_files: &[],
        path: None,
    }
}

/// REQ-8623: each vendor directory a Windows installer uses, under the
/// value of any of the `Program Files` variables, gives its newest JDK.
#[test]
fn a_program_files_directory_gives_each_vendors_newest_jdk() {
    for vendor in [
        "Java",
        "Eclipse Adoptium",
        "Microsoft",
        "Zulu",
        "Amazon Corretto",
        "BellSoft",
        "Semeru",
    ] {
        let program_files = tempfile::tempdir().unwrap();
        let root = program_files.path().join(vendor);
        jdk_home(&root.join("jdk-17.0.9.9-hotspot"));
        let newest = root.join("jdk-21.0.2.13-hotspot");
        jdk_home(&newest);
        let roots = [
            PathBuf::from("/nonexistent"),
            program_files.path().to_owned(),
        ];
        let found = detect_with(&JdkSearch {
            program_files: &roots,
            ..bare()
        });
        assert_eq!(
            found,
            JdkSource::JImage {
                path: newest.join("lib/modules")
            },
            "{vendor}"
        );
    }
}

/// REQ-8623: `JAVA_HOME` wins over the install directories, which win
/// over `PATH`, and a JDK reachable only through `PATH` is found last.
#[cfg(unix)]
#[test]
fn detection_searches_the_environment_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let on_path = dir.path().join("on-path");
    jdk_home(&on_path);
    std::fs::create_dir_all(on_path.join("bin")).unwrap();
    std::fs::write(on_path.join("bin/java"), b"").unwrap();
    let path = std::env::join_paths([on_path.join("bin")]).unwrap();
    let on_path_modules = JdkSource::JImage {
        path: on_path.canonicalize().unwrap().join("lib/modules"),
    };
    assert_eq!(
        detect_with(&JdkSearch {
            path: Some(path.clone()),
            ..bare()
        }),
        on_path_modules
    );

    let installed = dir.path().join("installed");
    jdk_home(&installed.join("jdk-21"));
    let roots = [installed.clone()];
    let from_roots = JdkSource::JImage {
        path: installed.join("jdk-21/lib/modules"),
    };
    assert_eq!(
        detect_with(&JdkSearch {
            unix_roots: &roots,
            path: Some(path.clone()),
            ..bare()
        }),
        from_roots
    );

    let home = dir.path().join("home");
    jdk_home(&home);
    assert_eq!(
        detect_with(&JdkSearch {
            java_home: Some(home.clone()),
            unix_roots: &roots,
            path: Some(path),
            ..bare()
        }),
        JdkSource::JImage {
            path: home.join("lib/modules")
        }
    );
    assert_eq!(detect_with(&bare()), JdkSource::Unknown);
}

#[test]
fn jdk_source_is_known() {
    assert!(
        JdkSource::JImage {
            path: PathBuf::from("/fake"),
        }
        .is_known()
    );
    assert!(
        JdkSource::RtJar {
            path: PathBuf::from("/fake"),
        }
        .is_known()
    );
    assert!(!JdkSource::Unknown.is_known());
}

#[test]
fn jdk_source_path() {
    let p = PathBuf::from("/usr/lib/jvm/java/lib/modules");
    let source = JdkSource::JImage { path: p.clone() };
    assert_eq!(source.path(), Some(p.as_path()));
}

#[test]
fn jdk_unknown_path_is_none() {
    assert_eq!(JdkSource::Unknown.path(), None);
}

/// A named nested JDK type (`java.util.Map$Entry`) must be indexed so
/// `import java.util.Map.Entry;` resolves — regression test for the jimage
/// listing that used to skip every class containing '$', discarding named
/// nested types along with true anonymous/local classes. Skips locally,
/// and fails on CI, when no JDK is found.
#[test]
fn list_jdk_entries_includes_named_nested_types() {
    let jdk = detect_jdk();
    if vlie_test_support::lacks("a JDK (JAVA_HOME)", jdk.is_known()) {
        return;
    }
    let entries = list_jdk_entries(&jdk).expect("list JDK entries");
    let fqns: rustc_hash::FxHashSet<&str> = entries.iter().map(|(fqn, _)| fqn.as_str()).collect();
    assert!(
        fqns.contains("java.util.Map$Entry"),
        "expected java.util.Map$Entry to be indexed"
    );
    assert!(
        !fqns.iter().any(|fqn| fqn
            .rsplit('$')
            .next()
            .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit()))),
        "anonymous/local classes (digit after the last '$') should still be excluded"
    );
}
