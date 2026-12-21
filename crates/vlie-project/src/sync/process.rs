// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a build tool's process, which a cancelled sync stops
//! (REQ-9826).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A writable fallback `GRADLE_USER_HOME` when the caller did not set
/// `GRADLE_USER_HOME` and Gradle's default `~/.gradle` (or an existing
/// `native` or `caches` subdirectory inside it) cannot be written by this
/// process.
pub(super) fn fallback_gradle_user_home() -> Option<PathBuf> {
    fallback_gradle_user_home_with(
        std::env::var_os("GRADLE_USER_HOME"),
        dirs::home_dir(),
        || writable_fallback_dir(Path::new("gradle")),
    )
}

fn fallback_gradle_user_home_with(
    env_gradle_user_home: Option<OsString>,
    home_dir: Option<PathBuf>,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if env_gradle_user_home.is_some_and(|value| !value.is_empty()) {
        return None;
    }
    let usable = home_dir.is_some_and(|home| {
        let gradle = home.join(".gradle");
        dir_is_writable(&gradle)
            && ["native", "caches"]
                .into_iter()
                .all(|sub| optional_subdir_is_writable(&gradle.join(sub)))
    });
    if usable { None } else { fallback() }
}

/// A writable fallback `-Dmaven.repo.local` directory when neither
/// `MAVEN_OPTS` nor `MAVEN_ARGS` already sets `maven.repo.local` and Maven's
/// effective local repository (`<localRepository>` in `~/.m2/settings.xml`,
/// else `~/.m2/repository`, together with any existing `.locks` directory)
/// cannot be written by this process.
pub(super) fn fallback_maven_local_repo() -> Option<PathBuf> {
    fallback_maven_local_repo_with(
        std::env::var_os("MAVEN_OPTS"),
        std::env::var_os("MAVEN_ARGS"),
        dirs::home_dir(),
        || writable_fallback_dir(&Path::new("m2").join("repository")),
    )
}

fn fallback_maven_local_repo_with(
    maven_opts: Option<OsString>,
    maven_args: Option<OsString>,
    home_dir: Option<PathBuf>,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let sets_repo = [maven_opts, maven_args].into_iter().flatten().any(|value| {
        let text = value.to_string_lossy();
        text.contains("maven.repo.local")
    });
    if sets_repo {
        return None;
    }
    let Some(home) = home_dir else {
        return fallback();
    };
    let repo = match configured_maven_local_repo(&home) {
        ConfiguredRepo::Dynamic => return None,
        ConfiguredRepo::Path(path) => path,
    };
    let usable = dir_is_writable(&repo) && optional_subdir_is_writable(&repo.join(".locks"));
    if usable { None } else { fallback() }
}

enum ConfiguredRepo {
    Path(PathBuf),
    Dynamic,
}

/// The local repository Maven's `~/.m2/settings.xml` configures, falling back
/// to `~/.m2/repository`. Unresolved `${...}` placeholders other than
/// `${user.home}` leave repository selection to Maven.
fn configured_maven_local_repo(home: &Path) -> ConfiguredRepo {
    let settings = home.join(".m2").join("settings.xml");
    if let Ok(xml) = std::fs::read_to_string(&settings)
        && let Ok(doc) = roxmltree::Document::parse(&xml)
        && let Some(raw) = doc
            .root_element()
            .children()
            .find(|node| node.has_tag_name("localRepository"))
            .and_then(|node| node.text())
            .map(str::trim)
            .filter(|text| !text.is_empty())
    {
        let expanded = raw.replace("${user.home}", &home.to_string_lossy());
        if expanded.contains("${") {
            return ConfiguredRepo::Dynamic;
        }
        return ConfiguredRepo::Path(PathBuf::from(expanded));
    }
    ConfiguredRepo::Path(home.join(".m2").join("repository"))
}

/// A writable directory under Vlie's user cache, falling back to the system
/// temporary directory when the user cache itself cannot be written.
fn writable_fallback_dir(subpath: &Path) -> Option<PathBuf> {
    let candidates = [
        vlie_common::user_cache_dir().join(subpath),
        std::env::temp_dir().join("vlie").join(subpath),
    ];
    candidates
        .into_iter()
        .find(|candidate| std::fs::create_dir_all(candidate).is_ok() && dir_is_writable(candidate))
}

/// Whether `path` either does not exist yet or is a writable directory.
fn optional_subdir_is_writable(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Ok(_) => dir_is_writable(path),
        Err(_) => false,
    }
}

/// Whether this process can create files inside `dir` (or inside its nearest
/// existing ancestor when `dir` does not yet exist).
fn dir_is_writable(dir: &Path) -> bool {
    let target = match std::fs::symlink_metadata(dir) {
        Ok(_) => {
            if !dir.is_dir() {
                return false;
            }
            dir
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut ancestor = dir.parent();
            loop {
                let Some(candidate) = ancestor else {
                    return false;
                };
                match std::fs::symlink_metadata(candidate) {
                    Ok(_) => {
                        if !candidate.is_dir() {
                            return false;
                        }
                        break candidate;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        ancestor = candidate.parent();
                    }
                    Err(_) => return false,
                }
            }
        }
        Err(_) => return false,
    };
    static PROBE: AtomicU64 = AtomicU64::new(0);
    let probe = target.join(format!(
        ".vlie-write-probe-{}-{}",
        std::process::id(),
        PROBE.fetch_add(1, Ordering::Relaxed)
    ));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_cancelled_run_stops_the_process() {
        use std::{
            process::Command,
            sync::{Arc, atomic::AtomicBool},
            time::Duration,
        };

        let flag = Arc::new(AtomicBool::new(false));
        let options = super::super::SyncOptions::new(PathBuf::new()).cancellable(flag.clone());
        let started = std::time::Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            flag.store(true, Ordering::SeqCst);
        });
        let result = super::super::tool::run(
            Command::new("sleep").arg("30"),
            super::super::BuildTool::Gradle,
            &options,
        );
        assert!(matches!(result, Err(super::super::SyncError::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn gradle_fallback_respects_explicit_env_and_writable_default() {
        let dir = tempfile::tempdir().unwrap();
        let fallback = PathBuf::from("/fallback/gradle");

        // Explicit GRADLE_USER_HOME is always respected, even without a home dir.
        assert_eq!(
            fallback_gradle_user_home_with(Some(OsString::from("/custom/gradle")), None, || Some(
                fallback.clone()
            )),
            None
        );

        // Missing home dir falls back.
        assert_eq!(
            fallback_gradle_user_home_with(None, None, || Some(fallback.clone())),
            Some(fallback.clone())
        );

        // Empty GRADLE_USER_HOME with writable default home uses default.
        assert_eq!(
            fallback_gradle_user_home_with(
                Some(OsString::new()),
                Some(dir.path().to_path_buf()),
                || Some(fallback.clone())
            ),
            None
        );
        // Probing a non-existent `.gradle` does not create it.
        assert!(!dir.path().join(".gradle").exists());

        // Non-directory blocking `.gradle/caches` triggers fallback.
        let gradle = dir.path().join(".gradle");
        std::fs::create_dir_all(&gradle).unwrap();
        std::fs::write(gradle.join("caches"), "").unwrap();
        assert_eq!(
            fallback_gradle_user_home_with(None, Some(dir.path().to_path_buf()), || {
                Some(fallback.clone())
            }),
            Some(fallback)
        );
    }

    #[test]
    fn maven_fallback_respects_env_settings_and_unwritable_repo() {
        let dir = tempfile::tempdir().unwrap();
        let fallback = PathBuf::from("/fallback/m2");

        // Explicit maven.repo.local in MAVEN_OPTS or MAVEN_ARGS disables fallback.
        assert_eq!(
            fallback_maven_local_repo_with(
                Some(OsString::from("-Dmaven.repo.local=/custom")),
                None,
                None,
                || Some(fallback.clone())
            ),
            None
        );
        assert_eq!(
            fallback_maven_local_repo_with(
                None,
                Some(OsString::from("-Dmaven.repo.local=/custom")),
                None,
                || Some(fallback.clone())
            ),
            None
        );

        // Missing home dir falls back.
        assert_eq!(
            fallback_maven_local_repo_with(None, None, None, || Some(fallback.clone())),
            Some(fallback.clone())
        );

        // Writable default `~/.m2/repository` uses default without creating it.
        assert_eq!(
            fallback_maven_local_repo_with(None, None, Some(dir.path().to_path_buf()), || {
                Some(fallback.clone())
            }),
            None
        );
        assert!(!dir.path().join(".m2").exists());

        // Blocking `.m2/repository/.locks` triggers fallback.
        let repo = dir.path().join(".m2/repository");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join(".locks"), "").unwrap();
        assert_eq!(
            fallback_maven_local_repo_with(None, None, Some(dir.path().to_path_buf()), || {
                Some(fallback.clone())
            }),
            Some(fallback.clone())
        );

        // `<localRepository>` in settings.xml redirects the writability check.
        let custom_repo = dir.path().join("custom-repo");
        std::fs::create_dir_all(&custom_repo).unwrap();
        std::fs::write(
            dir.path().join(".m2/settings.xml"),
            format!(
                "<settings><localRepository>{}</localRepository></settings>",
                custom_repo.display()
            ),
        )
        .unwrap();
        assert_eq!(
            fallback_maven_local_repo_with(None, None, Some(dir.path().to_path_buf()), || {
                Some(fallback.clone())
            }),
            None
        );

        // Unresolved property placeholder in `<localRepository>` defers to Maven.
        std::fs::write(
            dir.path().join(".m2/settings.xml"),
            "<settings><localRepository>${env.M2_REPO}</localRepository></settings>",
        )
        .unwrap();
        assert_eq!(
            fallback_maven_local_repo_with(None, None, Some(dir.path().to_path_buf()), || {
                Some(fallback)
            }),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn readonly_tool_homes_trigger_fallback_for_non_root_users() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let ro_gradle = dir.path().join(".gradle");
        let ro_m2 = dir.path().join(".m2");
        std::fs::create_dir_all(&ro_gradle).unwrap();
        std::fs::create_dir_all(&ro_m2).unwrap();
        std::fs::set_permissions(&ro_gradle, std::fs::Permissions::from_mode(0o555)).unwrap();
        std::fs::set_permissions(&ro_m2, std::fs::Permissions::from_mode(0o555)).unwrap();

        let fallback = PathBuf::from("/fallback");
        // Skip permission assertions only if running as root where mode 0555 remains writable.
        if !dir_is_writable(&ro_gradle) {
            assert_eq!(
                fallback_gradle_user_home_with(None, Some(dir.path().to_path_buf()), || {
                    Some(fallback.clone())
                }),
                Some(fallback.clone())
            );
            assert_eq!(
                fallback_maven_local_repo_with(None, None, Some(dir.path().to_path_buf()), || {
                    Some(fallback)
                }),
                Some(PathBuf::from("/fallback"))
            );
        }

        // Restore write permissions so TempDir cleanup always succeeds.
        std::fs::set_permissions(&ro_gradle, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&ro_m2, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
