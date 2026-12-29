// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The writable user home a build tool runs with when its own can't be
//! written: Gradle's user home and Maven's local repository.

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

/// A writable fallback `-Dmaven.repo.local` directory for the build at
/// `root`, when neither `MAVEN_OPTS`, `MAVEN_ARGS` nor the build's `.mvn`
/// files already set `maven.repo.local`, which the argument would override,
/// and Maven's effective local repository (`<localRepository>` in
/// `~/.m2/settings.xml`, else `~/.m2/repository`, together with any existing
/// `.locks` directory) cannot be written by this process.
pub(super) fn fallback_maven_local_repo(root: &Path) -> Option<PathBuf> {
    fallback_maven_local_repo_with(
        [
            std::env::var_os("MAVEN_OPTS"),
            std::env::var_os("MAVEN_ARGS"),
        ],
        root,
        dirs::home_dir(),
        || writable_fallback_dir(&Path::new("m2").join("repository")),
    )
}

fn fallback_maven_local_repo_with(
    environment: [Option<OsString>; 2],
    root: &Path,
    home_dir: Option<PathBuf>,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let environment_sets_repo = environment
        .iter()
        .flatten()
        .any(|value| value.to_string_lossy().contains(MAVEN_REPO_PROPERTY));
    if environment_sets_repo || project_sets_local_repo(root) {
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

/// The property that names Maven's local repository.
const MAVEN_REPO_PROPERTY: &str = "maven.repo.local";

/// Whether the build at `root` names its local repository: in the arguments
/// of `maven.config` or the JVM options of `jvm.config`, in the nearest
/// `.mvn` directory at or above `root`, which is the one Maven reads.
fn project_sets_local_repo(root: &Path) -> bool {
    let Some(settings) = root
        .ancestors()
        .map(|dir| dir.join(".mvn"))
        .find(|dir| dir.is_dir())
    else {
        return false;
    };
    ["maven.config", "jvm.config"].iter().any(|name| {
        std::fs::read(settings.join(name))
            .is_ok_and(|text| String::from_utf8_lossy(&text).contains(MAVEN_REPO_PROPERTY))
    })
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
        let project = tempfile::tempdir().unwrap();
        let repo_for = |environment: [Option<OsString>; 2], home: Option<&Path>| {
            fallback_maven_local_repo_with(
                environment,
                project.path(),
                home.map(Path::to_path_buf),
                || Some(fallback.clone()),
            )
        };

        // Explicit maven.repo.local in MAVEN_OPTS or MAVEN_ARGS disables fallback.
        let custom = Some(OsString::from("-Dmaven.repo.local=/custom"));
        assert_eq!(repo_for([custom.clone(), None], None), None);
        assert_eq!(repo_for([None, custom], None), None);

        // Missing home dir falls back.
        assert_eq!(repo_for([None, None], None), Some(fallback.clone()));

        // Writable default `~/.m2/repository` uses default without creating it.
        assert_eq!(repo_for([None, None], Some(dir.path())), None);
        assert!(!dir.path().join(".m2").exists());

        // Blocking `.m2/repository/.locks` triggers fallback.
        let repo = dir.path().join(".m2/repository");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join(".locks"), "").unwrap();
        assert_eq!(
            repo_for([None, None], Some(dir.path())),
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
        assert_eq!(repo_for([None, None], Some(dir.path())), None);

        // Unresolved property placeholder in `<localRepository>` defers to Maven.
        std::fs::write(
            dir.path().join(".m2/settings.xml"),
            "<settings><localRepository>${env.M2_REPO}</localRepository></settings>",
        )
        .unwrap();
        assert_eq!(repo_for([None, None], Some(dir.path())), None);
    }

    /// A repository the project names in `.mvn` stays the one Maven uses,
    /// which the fallback's argument would override, from a module below
    /// that directory too.
    #[test]
    fn maven_fallback_leaves_the_repository_the_project_names() {
        let project = tempfile::tempdir().unwrap();
        let settings = project.path().join(".mvn");
        let module = project.path().join("services/app");
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::create_dir_all(&module).unwrap();
        let fallback = PathBuf::from("/fallback/m2");
        let repo_at = |root: &Path| {
            fallback_maven_local_repo_with([None, None], root, None, || Some(fallback.clone()))
        };

        std::fs::write(settings.join("maven.config"), "-T1C\n").unwrap();
        assert_eq!(repo_at(project.path()), Some(fallback.clone()));
        for name in ["maven.config", "jvm.config"] {
            let file = settings.join(name);
            std::fs::write(&file, "-Dmaven.repo.local=.repo\n").unwrap();
            assert_eq!(repo_at(project.path()), None, "{name}");
            assert_eq!(repo_at(&module), None, "{name}");
            std::fs::write(&file, "").unwrap();
        }

        // Maven reads the nearest `.mvn` alone.
        std::fs::write(settings.join("maven.config"), "-Dmaven.repo.local=.repo\n").unwrap();
        std::fs::create_dir(module.join(".mvn")).unwrap();
        assert_eq!(repo_at(&module), Some(fallback.clone()));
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
                fallback_maven_local_repo_with(
                    [None, None],
                    dir.path(),
                    Some(dir.path().to_path_buf()),
                    || Some(fallback)
                ),
                Some(PathBuf::from("/fallback"))
            );
        }

        // Restore write permissions so TempDir cleanup always succeeds.
        std::fs::set_permissions(&ro_gradle, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&ro_m2, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
