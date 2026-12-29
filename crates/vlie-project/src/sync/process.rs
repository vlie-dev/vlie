// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The writable user home a build tool runs with when its own can't be
//! written: Gradle's user home and Maven's local repository.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::hashes::{
    element_text, maven_base, maven_option_files, maven_words, parse_xml, read_text,
};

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
/// and Maven's effective local repository (`<localRepository>` in the settings
/// Maven reads, else `~/.m2/repository`, together with any existing `.locks`
/// directory) cannot be written by this process.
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
        .any(|value| sets_local_repo(value.to_string_lossy().split_whitespace()));
    let project = ProjectMaven::of(root);
    if environment_sets_repo || project.sets_local_repo {
        return None;
    }
    let repo = match configured_maven_local_repo(&project, home_dir.as_deref()) {
        ConfiguredRepo::Dynamic => return None,
        ConfiguredRepo::Path(path) => path,
        ConfiguredRepo::Unknown => return fallback(),
    };
    let usable = dir_is_writable(&repo) && optional_subdir_is_writable(&repo.join(".locks"));
    if usable { None } else { fallback() }
}

/// Whether one of `words`, the options of a JVM or of Maven, sets the property
/// that names Maven's local repository.
fn sets_local_repo<'a>(words: impl IntoIterator<Item = &'a str>) -> bool {
    words.into_iter().any(|word| {
        let word = word.trim_start_matches(['"', '\'']);
        let property = word
            .strip_prefix("-D")
            .or_else(|| word.strip_prefix("--define="))
            .unwrap_or(word);
        property.split('=').next() == Some("maven.repo.local")
    })
}

/// What the `.mvn` directory Maven reads for a build says about the local
/// repository.
#[derive(Default)]
struct ProjectMaven {
    /// Whether the arguments of `maven.config` or the JVM options of
    /// `jvm.config` name the repository.
    sets_local_repo: bool,
    /// The settings files `maven.config` names, as it writes them.
    user_settings: Option<String>,
    global_settings: Option<String>,
    /// The directory Maven runs in, which it resolves a relative path against.
    directory: PathBuf,
}

impl ProjectMaven {
    fn of(root: &Path) -> Self {
        let Ok(directory) = root.canonicalize() else {
            return Self::default();
        };
        let text = |name: &str| {
            maven_base(&directory)
                .and_then(|base| read_text(&base.join(".mvn").join(name)))
                .unwrap_or_default()
        };
        let (arguments, jvm) = (text("maven.config"), text("jvm.config"));
        let files = maven_option_files(&arguments);
        // Maven takes the first of an option given twice.
        let settings = |names: [&str; 2]| {
            files
                .iter()
                .find(|(option, _)| names.contains(option))
                .map(|(_, file)| (*file).to_owned())
        };
        Self {
            sets_local_repo: sets_local_repo(maven_words(&arguments).chain(maven_words(&jvm))),
            user_settings: settings(["-s", "--settings"]),
            global_settings: settings(["-gs", "--global-settings"]),
            directory,
        }
    }
}

enum ConfiguredRepo {
    Path(PathBuf),
    /// An expression names it, which Maven alone expands.
    Dynamic,
    /// The user has no home directory, and no settings file names another.
    Unknown,
}

/// The local repository that the settings Maven reads configure, falling back
/// to `~/.m2/repository`. The settings files that `project` names stand in for
/// the user's `~/.m2/settings.xml` and Maven's own, and the user's win over
/// Maven's. An unresolved `${...}` placeholder other than `${user.home}` leaves
/// repository selection to Maven.
fn configured_maven_local_repo(project: &ProjectMaven, home: Option<&Path>) -> ConfiguredRepo {
    let expand = |text: &str| {
        let text = match home {
            Some(home) => text.replace("${user.home}", &home.to_string_lossy()),
            None => text.to_owned(),
        };
        (!text.contains("${")).then(|| project.directory.join(text))
    };
    let user = match (&project.user_settings, home) {
        (Some(file), _) => Some(expand(file)),
        (None, Some(home)) => Some(Some(home.join(".m2").join("settings.xml"))),
        (None, None) => None,
    };
    let global = project.global_settings.as_deref().map(expand);
    for file in [user, global].into_iter().flatten() {
        let Some(file) = file else {
            return ConfiguredRepo::Dynamic;
        };
        if let Some(repo) = read_text(&file).and_then(|xml| settings_local_repo(&xml)) {
            return expand(&repo).map_or(ConfiguredRepo::Dynamic, ConfiguredRepo::Path);
        }
    }
    home.map_or(ConfiguredRepo::Unknown, |home| {
        ConfiguredRepo::Path(home.join(".m2").join("repository"))
    })
}

/// The `<localRepository>` of the settings file `xml`.
fn settings_local_repo(xml: &str) -> Option<String> {
    parse_xml(xml)?
        .root_element()
        .children()
        .find(|node| node.has_tag_name("localRepository"))
        .and_then(element_text)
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

        // A comment names nothing, nor does the property of the repositories
        // Maven only reads.
        for text in [
            "# -Dmaven.repo.local=.repo\n",
            "-Dmaven.repo.local.tail=/shared\n",
        ] {
            std::fs::write(settings.join("maven.config"), text).unwrap();
            assert_eq!(repo_at(project.path()), Some(fallback.clone()), "{text}");
        }

        // Maven reads the nearest `.mvn` alone.
        std::fs::write(settings.join("maven.config"), "-Dmaven.repo.local=.repo\n").unwrap();
        std::fs::create_dir(module.join(".mvn")).unwrap();
        assert_eq!(repo_at(&module), Some(fallback.clone()));
    }

    /// The settings files the project names decide the repository in place of
    /// the user's own.
    #[test]
    fn maven_fallback_reads_the_settings_the_project_names() {
        let dir = tempfile::tempdir().unwrap();
        let (home, project) = (dir.path().join("home"), dir.path().join("project"));
        std::fs::create_dir_all(project.join(".mvn")).unwrap();
        std::fs::create_dir_all(home.join(".m2")).unwrap();
        // The user's repository can't be written.
        std::fs::write(home.join(".m2/repository"), "").unwrap();
        let fallback = PathBuf::from("/fallback/m2");
        let repo_with = |options: &str| {
            std::fs::write(project.join(".mvn/maven.config"), options).unwrap();
            fallback_maven_local_repo_with([None, None], &project, Some(home.clone()), || {
                Some(fallback.clone())
            })
        };
        let settings = |file: &str, repo: &str| {
            let text = format!(
                "<settings><localRepository><!-- ci -->{repo}</localRepository></settings>"
            );
            std::fs::write(project.join(file), text).unwrap();
        };
        settings("ci.xml", ".repo");
        settings("computed.xml", "${env.CI_REPO}");
        settings("blocked.xml", "ci.xml");
        std::fs::write(project.join("plain.xml"), "<settings/>").unwrap();

        assert_eq!(repo_with("-T1C\n"), Some(fallback.clone()));
        for named in [
            "-s\nci.xml\n",
            "--settings=ci.xml\n",
            "-gs ci.xml\n",
            "-s plain.xml -gs ci.xml\n",
            "-s computed.xml\n",
            "-s ${ci.settings}\n",
        ] {
            assert_eq!(repo_with(named), None, "{named}");
        }
        for unnamed in [
            "# -s ci.xml\n",
            "--settings=\n",
            "-s plain.xml\n",
            "-s blocked.xml -gs ci.xml\n",
        ] {
            assert_eq!(repo_with(unnamed), Some(fallback.clone()), "{unnamed}");
        }
    }

    /// The project's `.mvn` is found from a root given relative to the working
    /// directory.
    #[test]
    fn maven_fallback_finds_the_project_from_a_relative_root() {
        let current = std::env::current_dir().unwrap();
        let project = tempfile::tempdir_in(&current).unwrap();
        let module = project.path().join("app");
        std::fs::create_dir_all(project.path().join(".mvn")).unwrap();
        std::fs::create_dir(&module).unwrap();
        std::fs::write(
            project.path().join(".mvn/jvm.config"),
            "-Xmx1g -Dmaven.repo.local=.repo\n",
        )
        .unwrap();
        // `..` hides the parents of the relative path.
        let relative = module.strip_prefix(&current).unwrap().join("../app");
        assert!(relative.is_relative());
        assert!(ProjectMaven::of(&relative).sets_local_repo);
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
