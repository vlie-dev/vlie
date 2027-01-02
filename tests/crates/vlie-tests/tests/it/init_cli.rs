//! End-to-end tests for `vlie init` (`REQ-8862`).

#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Output;

#[cfg(unix)]
fn init(dir: &Path, args: &[&str]) -> Output {
    crate::vlie_command()
        .arg("init")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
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
