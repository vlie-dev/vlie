// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Prepare the sibling engine for integration tests of the client package.

use std::fs::OpenOptions;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

pub(super) fn prepare(client: &str, engine: &Path) {
    static READY: OnceLock<()> = OnceLock::new();
    READY.get_or_init(|| {
        if std::env::var_os("VLIE_TEST_EXACT_ARCHIVE").is_some() {
            assert_archived_engine(engine);
        } else {
            ensure_matching_engine(engine, || rebuild(client, engine));
        }
    });
}

fn matches_build(engine: &Path) -> bool {
    Command::new(engine)
        .arg("--build-id")
        .output()
        .is_ok_and(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).trim() == vlie::BUILD_ID
        })
}

/// Replay must use the exact sibling engine shipped in the archive.
pub(super) fn assert_archived_engine(engine: &Path) {
    assert!(
        matches_build(engine),
        "archived engine {} does not match test build {}",
        engine.display(),
        vlie::BUILD_ID
    );
}

/// The lock is shared by the separate nextest processes. Recheck after
/// acquiring it, since another test may have built the engine while we waited.
pub(super) fn ensure_matching_engine(engine: &Path, build: impl FnOnce()) {
    if matches_build(engine) {
        return;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(engine.with_extension("test-build.lock"))
        .expect("open the integration-test engine build lock");
    let mut lock = fd_lock::RwLock::new(file);
    let _guard = lock
        .write()
        .expect("lock the integration-test engine build");
    if !matches_build(engine) {
        build();
        assert!(
            matches_build(engine),
            "{} does not match test build {}",
            engine.display(),
            vlie::BUILD_ID
        );
    }
}

fn rebuild(client: &str, engine: &Path) {
    // An archive is an installation of its own. Never replace its artifacts
    // with an engine compiled from the checkout on the test runner.
    assert_eq!(
        Path::new(client),
        vlie_test_support::workspace_bin("vlie", "vlie").as_path(),
        "archived client has a missing or mismatched engine"
    );
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    // Nextest exports the build script's revision into the test environment.
    // Check the actual checkout before invoking Cargo with that value removed.
    let revision = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&workspace)
        .output()
        .expect("read the source revision");
    assert!(revision.status.success(), "{revision:?}");
    assert_eq!(
        String::from_utf8_lossy(&revision.stdout).trim(),
        vlie::BUILD_COMMIT,
        "build both packages from the test binary's source revision"
    );
    let profile_dir = engine.parent().expect("engine profile directory");
    let profile = profile_dir.file_name().unwrap().to_str().unwrap();
    let profile = if profile == "debug" { "dev" } else { profile };
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args([
            "build",
            "--offline",
            "-p",
            "vlied",
            "--bin",
            "vlied",
            "--profile",
            profile,
        ])
        .arg("--target-dir")
        .arg(profile_dir.parent().expect("engine target directory"))
        .current_dir(&workspace)
        .env_remove("VLIE_BUILD_COMMIT")
        .status()
        .expect("build the sibling engine");
    assert!(
        status.success(),
        "building the sibling engine failed: {status}"
    );
}
