// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the JDK discovery, with version-manager shims as scripts.

#[cfg(unix)]
use std::ffi::OsString;
#[cfg(unix)]
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(unix)]
use vlie_sync_core::jdk::JdkNotFound;
#[cfg(unix)]
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};

#[cfg(unix)]
fn find_in(
    root: &Path,
    java_home: Option<&std::ffi::OsStr>,
    path: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, JdkNotFound> {
    let options = SyncOptions::new(root.to_path_buf());
    vlie_sync_core::jdk::find_in(root, java_home, path, BuildTool::Maven, &options)
        .expect("discovery")
}

#[cfg(unix)]
fn script(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("fixture")).expect("fixture");
    vlie_test_support::write_executable(path, text).expect("fixture");
}

/// A JDK at `home` whose `bin/javac` exists and whose `bin/java` reports
/// `home` as its `java.home`.
#[cfg(unix)]
fn jdk(home: &Path) {
    std::fs::create_dir_all(home).expect("fixture");
    std::fs::write(home.join("release"), "JAVA_VERSION=\"25\"\n").expect("fixture");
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
#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn a_javac_shim_stands_for_the_jdk_its_java_reports() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (shims, installed) = shimmed(&root);
    let found = find_in(&root, None, Some(&joined(&[&shims])));
    assert_eq!(found, Ok(installed));
}

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn an_invalid_java_home_falls_back_to_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (shims, installed) = shimmed(&root);
    let bogus = root.join("no-jdk");
    let found = find_in(&root, Some(bogus.as_os_str()), Some(&joined(&[&shims])));
    assert_eq!(found, Ok(installed));
}

#[cfg(unix)]
#[test]
fn a_javac_in_a_jdk_is_that_jdk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("jdk");
    jdk(&home);
    let found = find_in(&root, None, Some(&joined(&[&home.join("bin")])));
    assert_eq!(found, Ok(home));
}

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn only_a_jre_stands_for_the_jdk_above_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("jdk");
    script(&home.join("bin/javac"), "#!/bin/sh\n");
    let bin = root.join("path");
    script(
        &bin.join("java"),
        &format!(
            "#!/bin/sh\necho '    java.home = {}/runtime' >&2\n",
            home.display()
        ),
    );
    let miss = find_in(&root, None, Some(&joined(&[&bin]))).unwrap_err();
    assert!(
        miss.to_string().contains("reports no JDK with a javac"),
        "{miss}"
    );
}

#[cfg(unix)]
#[test]
fn each_failed_step_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let none = find_in(&root, None, Some(&joined(&[&empty]))).unwrap_err();
    assert_eq!(
        none.to_string(),
        "JAVA_HOME is not set; no java is on the path; no javac is on the path"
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

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn the_java_on_the_path_wins_over_another_javac() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (runs, compiles) = (root.join("jdk-runs"), root.join("jdk-compiles"));
    jdk(&runs);
    jdk(&compiles);
    let bin = root.join("path");
    std::fs::create_dir_all(&bin).unwrap();
    symlink(runs.join("bin/java"), bin.join("java")).unwrap();
    symlink(compiles.join("bin/javac"), bin.join("javac")).unwrap();
    assert_eq!(find_in(&root, None, Some(&joined(&[&bin]))), Ok(runs));
}

#[cfg(unix)]
#[test]
fn a_shim_directory_named_bin_is_no_jdk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let installed = root.join("installed");
    jdk(&installed);
    let bin = root.join("project/bin");
    script(
        &bin.join("hermit"),
        &format!(
            "#!/bin/sh\nexec '{}/bin/java' \"$@\"\n",
            installed.display()
        ),
    );
    symlink(bin.join("hermit"), bin.join("java")).unwrap();
    symlink(bin.join("hermit"), bin.join("javac")).unwrap();
    assert_eq!(find_in(&root, None, Some(&joined(&[&bin]))), Ok(installed));
}

#[cfg(unix)]
#[test]
fn a_hanging_java_ends_with_the_timeout_or_the_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let bin = root.join("path");
    script(&bin.join("java"), "#!/bin/sh\nexec sleep 600\n");
    let path = joined(&[&bin, Path::new("/usr/bin"), Path::new("/bin")]);
    let discover = |options: &SyncOptions| {
        vlie_sync_core::jdk::find_in(&root, None, Some(&path), BuildTool::Maven, options)
    };

    let mut options = SyncOptions::new(root.clone());
    options.timeout = std::time::Duration::from_millis(200);
    assert!(matches!(discover(&options), Err(SyncError::Timeout { .. })));

    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut options = SyncOptions::new(root.clone());
    options = options.cancellable(cancelled.clone());
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    assert!(matches!(discover(&options), Err(SyncError::Cancelled)));
    canceller.join().unwrap();
}

/// The path with `dirs` before it, for the tests' `PATH`.
#[cfg(unix)]
fn joined(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).expect("fixture")
}

/// The public discovery the corpus harness fingerprints: `JAVA_HOME` first,
/// else the path, and nothing when neither names a JDK.
#[cfg(unix)]
#[test]
fn the_selected_jdk_follows_java_home_then_the_path() {
    let dir = tempfile::tempdir().expect("fixture");
    let (home, other) = (dir.path().join("home"), dir.path().join("other"));
    jdk(&home);
    jdk(&other);
    let path = OsString::from(other.join("bin"));
    let selected = |java_home: Option<&OsString>, path: Option<&OsString>| {
        vlie_sync_core::jdk::selected_jdk_in(
            dir.path(),
            java_home.map(OsString::as_os_str),
            path.map(OsString::as_os_str),
        )
    };
    let java_home = OsString::from(&home);
    assert_eq!(selected(Some(&java_home), Some(&path)), Some(home));
    assert_eq!(
        selected(None, Some(&path)).map(|p| p.canonicalize().expect("fixture")),
        Some(other.canonicalize().expect("fixture"))
    );
    assert_eq!(selected(None, Some(&OsString::new())), None);
}

/// The discovery port distinguishes a JVM that could not start from a
/// cancellation or deadline that must stop the enclosing sync.
#[test]
fn jdk_probe_maps_port_failures_and_sends_the_project_context() {
    use std::io::ErrorKind;
    use std::path::Path;
    use std::time::Duration;
    use vlie_core::{ProcessOutput, ProcessRequest};
    use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
    use vlie_test_mocks::MockProcessRunner;

    let runner = MockProcessRunner::new();
    let root = Path::new("/virtual/project");
    let java = Path::new("/virtual/bin/java");
    let path = std::ffi::OsStr::new("/virtual/bin");
    let timeout = Duration::from_secs(31);
    let options = SyncOptions::new(root.to_path_buf()).timeout(timeout);
    let probe = || {
        vlie_sync_core::jdk::reported_jdk_with(
            root,
            java,
            Some(path),
            BuildTool::Maven,
            &options,
            &runner,
        )
    };
    runner.script_err(java, ErrorKind::TimedOut, "time");
    assert!(
        matches!(probe(), Err(SyncError::Timeout { tool: BuildTool::Maven, after }) if after == timeout)
    );
    runner.script_err(java, ErrorKind::Interrupted, "cancel");
    assert!(matches!(probe(), Err(SyncError::Cancelled)));
    runner.script_err(java, ErrorKind::NotFound, "no process");
    assert_eq!(probe().unwrap(), None);
    runner.script_ok(
        java,
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: b"java.home.other = /jdk\n".to_vec(),
        },
    );
    assert_eq!(probe().unwrap(), None);
    let expected_request = ProcessRequest::new(java)
        .arg("-XshowSettings:properties")
        .arg("-version")
        .current_dir(root)
        .env("PATH", path);
    assert_eq!(runner.recorded_requests(), vec![expected_request; 4]);
}

#[test]
fn observed_jdk_release_and_compiler_home_require_valid_regular_inputs() {
    use vlie_sync_core::jdk::{jdk_feature_version_from, versioned_jdk_home_from};
    use vlie_test_mocks::MemoryWorkspaceSource;
    let root = std::path::absolute("virtual-jdk-home").unwrap();
    let mut source = MemoryWorkspaceSource::new(&root);
    let release = root.join("release");
    assert_eq!(jdk_feature_version_from(&source, &root), None);
    source.file(&release, "JAVA_VERSION=\"1.8.0_402\"\n");
    assert_eq!(jdk_feature_version_from(&source, &root), Some(8));
    assert_eq!(versioned_jdk_home_from(&source, &root), None);
    source.file(root.join("bin/javac.exe"), "compiler");
    assert_eq!(
        versioned_jdk_home_from(&source, &root.join("jre")),
        Some(root.clone())
    );
    assert_eq!(versioned_jdk_home_from(&source, &root.join("other")), None);
    source.file(&release, [0xff]);
    assert_eq!(jdk_feature_version_from(&source, &root), None);
    assert_eq!(versioned_jdk_home_from(&source, &root), None);
}
