//! End-to-end tests for `vlie init` (`REQ-8862`).

use std::path::Path;
use std::process::{Command, Output};

fn init(dir: &Path, args: &[&str]) -> Output {
    Command::new(crate::vlie_bin())
        .arg("init")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn written(dir: &Path) -> toml::Table {
    std::fs::read_to_string(dir.join(".vlie.toml"))
        .expect("the file is written")
        .parse()
        .expect("the written file parses")
}

#[test]
fn plain_init_writes_a_commented_default_file() {
    let dir = tempfile::tempdir().unwrap();

    let out = init(dir.path(), &[]);

    assert_eq!(out.status.code(), Some(0));
    assert!(written(dir.path()).is_empty(), "every key is commented out");
    let text = std::fs::read_to_string(dir.path().join(".vlie.toml")).unwrap();
    for table in [
        "[project]",
        "[lint]",
        "[analysis]",
        "[extensions]",
        "[format]",
    ] {
        assert!(text.contains(&format!("# {table}")), "{table}");
    }
}

#[test]
fn every_flag_combination_parses_with_its_values() {
    for build_system in [None, Some("gradle"), Some("maven")] {
        for java in [None, Some("17")] {
            for kotlin in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let mut args = Vec::new();
                if let Some(b) = build_system {
                    args.extend(["--build-system", b]);
                }
                if let Some(j) = java {
                    args.extend(["--java-version", j]);
                }
                if kotlin {
                    args.push("--kotlin");
                }

                let out = init(dir.path(), &args);

                assert_eq!(out.status.code(), Some(0), "{args:?}");
                let config = written(dir.path());
                let project = config.get("project");
                assert_eq!(
                    project.and_then(|p| p.get("java_version")?.as_integer()),
                    java.map(|_| 17)
                );
                // Which release is the latest is the engine's unit tests'.
                assert_eq!(
                    project.is_some_and(|p| p.get("kotlin_version").is_some()),
                    kotlin
                );
                let text = std::fs::read_to_string(dir.path().join(".vlie.toml")).unwrap();
                match build_system {
                    Some(b) => assert!(text.contains(&format!("## Build system: {b}")), "{args:?}"),
                    None => assert!(!text.contains("## Build system:"), "{args:?}"),
                }
            }
        }
    }
}

#[test]
fn existing_file_is_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".vlie.toml"), "# mine\n").unwrap();

    let out = init(dir.path(), &["--kotlin"]);

    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("already exists"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".vlie.toml")).unwrap(),
        "# mine\n"
    );
}

#[test]
fn invalid_build_system_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();

    let out = init(dir.path(), &["--build-system", "ant"]);

    assert_eq!(out.status.code(), Some(2));
    assert!(!dir.path().join(".vlie.toml").exists());
}

#[test]
fn success_prints_the_created_line() {
    let dir = tempfile::tempdir().unwrap();

    let out = init(dir.path(), &[]);

    assert_eq!(String::from_utf8_lossy(&out.stdout), "Created .vlie.toml\n");
}

#[test]
fn quiet_prints_nothing() {
    let dir = tempfile::tempdir().unwrap();

    let out = init(dir.path(), &["--quiet"]);

    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    assert!(dir.path().join(".vlie.toml").exists());
}

#[cfg(unix)]
#[test]
fn unwritable_directory_exits_2() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    // A superuser writes anywhere, so there is nothing to check for one.
    let probe = dir.path().join("probe");
    let writable = std::fs::write(&probe, "").is_ok();

    let out = init(dir.path(), &[]);

    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    if !writable {
        assert_eq!(out.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&out.stderr).contains("cannot write .vlie.toml"));
    }
}
