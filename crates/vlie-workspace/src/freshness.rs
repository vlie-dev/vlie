// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared bootstrap freshness checks for retained command and editor sessions.

use std::path::{Path, PathBuf};

use vlie_vfs::Vfs;

/// A classpath or generated-class content identity, including missing paths.
#[derive(Clone, PartialEq, Eq)]
pub struct ArchiveStamp {
    path: PathBuf,
    hash: Option<[u8; 16]>,
    access: ArchiveAccess,
}

/// The authority used by the bootstrap reader for this fingerprint.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ArchiveAccess {
    Ordinary,
    Authorized,
}

impl ArchiveStamp {
    fn hash(path: &Path, access: ArchiveAccess) -> Option<[u8; 16]> {
        if access == ArchiveAccess::Authorized {
            return vlie_common::ContentHash::of_authorized_classpath_entry_cached(path)
                .ok()
                .map(|hash| *hash.as_bytes());
        }
        let metadata = std::fs::metadata(path).ok()?;
        if metadata.is_file() || metadata.is_dir() {
            vlie_project::compute_jar_hash(path).ok()
        } else {
            None
        }
    }

    /// Whether this path still has the installed content identity.
    pub fn is_current(&self) -> bool {
        self.hash == Self::hash(&self.path, self.access)
    }

    /// Keep the content identities used to construct the database inputs.
    /// Missing entries are inputs too, including a processor or generated
    /// class that arrives without a new project model.
    pub fn before_load(root: &Path) -> Vec<Self> {
        let mut paths = rustc_hash::FxHashSet::default();
        if let Ok(Some(model)) = vlie_project::load_project_config(root) {
            paths.extend(
                model
                    .jar_pool
                    .iter()
                    .chain(model.modules.iter().flat_map(|module| &module.dependencies))
                    .map(|dep| PathBuf::from(&dep.path)),
            );
            paths.extend(
                model
                    .modules
                    .iter()
                    .flat_map(|module| module.effective_compilations())
                    .flat_map(|compilation| compilation.other_outputs.into_iter())
                    .filter(|output| !output.analyzed_from_source())
                    .map(|output| PathBuf::from(output.path)),
            );
        }
        let mut hashes: rustc_hash::FxHashMap<_, _> = paths
            .into_iter()
            .map(|path| {
                let access = ArchiveAccess::Ordinary;
                let hash = Self::hash(&path, access);
                (path.clone(), Self { path, hash, access })
            })
            .collect();
        if let Some(captured) = vlie_project::sync::capture::load_captured(root) {
            for class in captured
                .compilations
                .iter()
                .flat_map(|compilation| &compilation.generated)
            {
                let file = PathBuf::from(&class.file);
                let class_path = format!("{}.class", class.name.replace('.', "/"));
                if class
                    .name
                    .split('.')
                    .try_fold(file.as_path(), |path, _| path.parent())
                    .is_some_and(|root| {
                        vlie_common::join_path(root, Path::new(&class_path)) == file
                    })
                {
                    // The generated-class input supplies the actual hash
                    // when bootstrap reads the class successfully.
                    hashes.entry(file.clone()).or_insert(Self {
                        path: file,
                        hash: None,
                        access: ArchiveAccess::Authorized,
                    });
                }
            }
        }
        hashes.into_values().collect()
    }

    /// Record the archive identities actually installed in the database.
    pub fn of(
        db: &vlie_salsa::VlieDatabase,
        missing_archives: &[PathBuf],
        before: Vec<Self>,
    ) -> Vec<Self> {
        let mut stamps: rustc_hash::FxHashMap<_, _> = before
            .into_iter()
            .map(|stamp| (stamp.path.clone(), stamp))
            .collect();
        for path in missing_archives {
            stamps.insert(
                path.clone(),
                Self {
                    path: path.clone(),
                    hash: None,
                    access: ArchiveAccess::Authorized,
                },
            );
        }
        if let Some(classpath) = db.classpath() {
            for jar in classpath.jars(db).iter() {
                stamps.insert(
                    jar.path.clone(),
                    Self {
                        path: jar.path.clone(),
                        hash: Some(jar.hash),
                        access: ArchiveAccess::Ordinary,
                    },
                );
            }
        }
        if let Some(options) = db.compiler_options() {
            for javac in options
                .by_module(db)
                .values()
                .chain(options.by_compilation(db).values())
                .chain(std::iter::once(options.default(db)))
            {
                for path in javac.processor_path.iter().flatten() {
                    stamps.insert(
                        path.clone(),
                        Self {
                            path: path.clone(),
                            hash: None,
                            access: ArchiveAccess::Authorized,
                        },
                    );
                }
                // Patch archives are fingerprinted through the authorized
                // reader when their classpath entries are installed.
                for path in javac.patch_modules.iter().flat_map(|(_, paths)| paths) {
                    if let Some(stamp) = stamps.get_mut(path) {
                        stamp.access = ArchiveAccess::Authorized;
                    }
                }
            }
            for jar in options.processor_archives(db).iter() {
                stamps.insert(
                    jar.path.clone(),
                    Self {
                        path: jar.path.clone(),
                        hash: Some(jar.hash),
                        access: ArchiveAccess::Authorized,
                    },
                );
            }
        }
        if let Some(captured) = db.external_diagnostics() {
            for class in captured.generated_classes(db).iter() {
                let path =
                    vlie_common::join_path(&class.root.path, Path::new(class.class_path.as_str()));
                stamps.insert(
                    path.clone(),
                    Self {
                        path,
                        hash: Some(class.root.hash),
                        access: ArchiveAccess::Authorized,
                    },
                );
            }
        }
        stamps.into_values().collect()
    }
}

/// Inputs whose change requires a new bootstrap (source root placement,
/// classpath, trust or command configuration).
#[derive(Clone, PartialEq, Eq)]
pub struct BootstrapSettings {
    /// Physical workspace root.
    pub root: PathBuf,
    root_created: Option<std::time::SystemTime>,
    model: Result<vlie_common::ContentHash, std::io::ErrorKind>,
    conventions: Option<vlie_project::ConventionModel>,
    config: Option<ConfigInput>,
    captured: Result<vlie_common::ContentHash, std::io::ErrorKind>,
    extension_lock: Result<vlie_common::ContentHash, std::io::ErrorKind>,
    /// Whether the per-user list grants this root trust.
    pub trusted: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct ConfigInput {
    path: PathBuf,
    settings: Result<crate::ProjectSettings, Result<vlie_common::ContentHash, std::io::ErrorKind>>,
}

impl BootstrapSettings {
    /// Capture all bootstrap settings from disk for the folder `root` names,
    /// which need not be its canonical path.
    pub fn read(root: &Path, config: Option<&Path>) -> Self {
        let named = root;
        let config = config
            .map(Path::to_path_buf)
            .or_else(|| vlie_project::config::find_config_file(root));
        let root = Vfs::canonical_path(root);
        // Keep only the raw-byte identities of the project metadata inputs.
        let fingerprint =
            |path: &Path| vlie_common::ContentHash::of_file(path).map_err(|error| error.kind());
        let model = fingerprint(&vlie_common::join_path(
            &root,
            Path::new(".vlie/project.json"),
        ));
        // Convention detection runs alongside synced models in bootstrap
        // (`bootstrap::model::resolve_modules`), so keep its result even when
        // `.vlie/project.json` exists or is malformed.
        let conventions = vlie_project::detect_project(&root);
        Self {
            root_created: root.metadata().and_then(|metadata| metadata.created()).ok(),
            model,
            conventions,
            captured: fingerprint(&vlie_common::join_path(
                &root,
                Path::new(".vlie/captured.json"),
            )),
            extension_lock: fingerprint(&vlie_common::join_path(
                &root,
                Path::new(".vlie/extensions.lock"),
            )),
            trusted: vlie_project::is_workspace_trusted(&root),
            config: config.map(|path| {
                let settings = match vlie_project::load(&path) {
                    Ok(mut config) => {
                        config.daemon_ignored = false;
                        config.starlark.unknown_keys.clear();
                        Ok(crate::ProjectSettings::new(&config, named))
                    }
                    Err(_) => Err(fingerprint(&path)),
                };
                ConfigInput {
                    path: Vfs::canonical_path(&path),
                    settings,
                }
            }),
            root,
        }
    }
}

/// The disk inputs from one workspace bootstrap, captured before scanning.
#[derive(Clone)]
pub struct BootstrapFingerprint {
    /// The path the folder was named by. A configuration file is searched
    /// for upward from it, so another path of the same folder can reach
    /// another file and names the same one differently.
    folder: PathBuf,
    settings: BootstrapSettings,
    archives: Vec<ArchiveStamp>,
}

impl BootstrapFingerprint {
    /// Capture the model inputs and archive paths before indexing the folder
    /// `root` names, which need not be its canonical path.
    pub fn before(root: &Path) -> Self {
        Self {
            folder: root.to_path_buf(),
            settings: BootstrapSettings::read(root, None),
            archives: ArchiveStamp::before_load(root),
        }
    }

    /// Use the classpath and captured class hashes actually installed by indexing.
    pub fn installed(&mut self, db: &vlie_salsa::VlieDatabase, missing: &[PathBuf]) {
        self.archives = ArchiveStamp::of(db, missing, std::mem::take(&mut self.archives));
    }

    /// Whether disk bootstrap inputs still match the installed workspace.
    pub fn is_current(&self) -> bool {
        self.settings == BootstrapSettings::read(&self.folder, None)
            && self.archives.iter().all(ArchiveStamp::is_current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;
    use vlie_common::ContentHash;

    #[test]
    fn a_changed_class_directory_service_descriptor_invalidates_bootstrap() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let services = root.join("META-INF/services");
        std::fs::create_dir_all(&services).unwrap();
        let descriptor = services.join("p.Svc");
        std::fs::write(&descriptor, "p.One\n").unwrap();
        let stamps = [ArchiveAccess::Ordinary, ArchiveAccess::Authorized].map(|access| {
            ArchiveStamp {
                path: root.to_owned(),
                hash: ArchiveStamp::hash(root, access),
                access,
            }
        });
        assert!(stamps[0].hash.is_some() && stamps[0].hash == stamps[1].hash);
        assert!(stamps.iter().all(ArchiveStamp::is_current));
        std::fs::write(&descriptor, "p.Two\n").unwrap();
        assert!(!stamps.iter().any(ArchiveStamp::is_current));
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_processor_subdirectory_keeps_fingerprint_current() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Arc;

        struct RestoreMode(PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("processors");
        let unreadable = directory.join("unreadable");
        let class = directory.join("Processor.class");
        std::fs::create_dir_all(&unreadable).unwrap();
        std::fs::write(&class, b"processor").unwrap();
        std::fs::write(unreadable.join("Hidden.class"), b"hidden").unwrap();
        let _mode = RestoreMode(unreadable.clone());
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();

        let javac = Arc::new(vlie_salsa::JavacOptions {
            processor_path: Some(vec![directory.clone()]),
            ..Default::default()
        });
        let archives = crate::bootstrap::processor_archives([&javac]);
        assert_eq!(archives.len(), 1);
        assert_eq!(
            archives[0].hash,
            vlie_project::compute_jar_hash(&directory).unwrap()
        );

        let mut db = vlie_salsa::VlieDatabase::new();
        let options = vlie_salsa::CompilerOptions::builder(
            Default::default(),
            Default::default(),
            javac,
            Default::default(),
            archives,
        )
        .new(&db);
        db.set_compiler_options(options);
        let stamps = ArchiveStamp::of(&db, &[], Default::default());
        let stamp = stamps.iter().find(|stamp| stamp.path == directory).unwrap();
        assert!(stamp.is_current());
        std::fs::write(&class, b"changed").unwrap();
        assert!(!stamp.is_current());
    }

    /// REQ-6222: an editor may name its folder by another path than the
    /// canonical one, such as a symbolic link, or a Windows path without the
    /// verbatim prefix. The inputs are the same files, so nothing changed.
    #[test]
    fn a_fingerprint_taken_through_another_path_of_the_root_is_current() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir(&root).unwrap();
        let config = root.join(".vlie.toml");
        std::fs::write(&config, "[analysis]\njobs = 2\n").unwrap();
        #[cfg(unix)]
        let named = {
            let link = directory.path().join("link");
            std::os::unix::fs::symlink(&root, &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let named = root.clone();
        assert_ne!(named, root.canonicalize().unwrap());

        let fingerprint = BootstrapFingerprint::before(&named);
        assert!(fingerprint.is_current(), "no input changed");
        std::fs::write(&config, "[analysis]\njobs = 3\n").unwrap();
        assert!(!fingerprint.is_current(), "the configuration changed");
    }

    /// REQ-6222: a command session stays warm between calls that name its
    /// folder, or that folder's configuration, by different paths.
    #[test]
    fn bootstrap_settings_agree_across_the_paths_of_one_folder() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        std::fs::create_dir(&root).unwrap();
        let text = "[lint]\nexclude = [\"gen/**\"]\n";
        std::fs::write(root.join(".vlie.toml"), text).unwrap();
        #[cfg(unix)]
        let named = {
            let link = directory.path().join("link");
            std::os::unix::fs::symlink(&root, &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let named = root.clone();
        let canonical = root.canonicalize().unwrap();
        assert_ne!(named, canonical);

        let settings = BootstrapSettings::read(&canonical, None);
        assert!(settings == BootstrapSettings::read(&named, None));
        for folder in [&named, &canonical] {
            let config = folder.join(".vlie.toml");
            assert!(settings == BootstrapSettings::read(&canonical, Some(&config)));
            assert!(settings == BootstrapSettings::read(&named, Some(&config)));
        }

        // The same text in another folder has globs of that folder.
        let other = directory.path().join(".vlie.toml");
        std::fs::write(&other, text).unwrap();
        assert!(settings != BootstrapSettings::read(&canonical, Some(&other)));
    }

    /// REQ-6222: a configuration above two links to one folder can give each
    /// of them path-scoped settings of its own.
    #[cfg(unix)]
    #[test]
    fn bootstrap_settings_tell_links_apart_that_path_globs_do() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let links = directory.path().join("links");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&links).unwrap();
        let (first, second) = (links.join("first"), links.join("second"));
        std::os::unix::fs::symlink(&root, &first).unwrap();
        std::os::unix::fs::symlink(&root, &second).unwrap();
        let agree = |text: &str| {
            std::fs::write(links.join(".vlie.toml"), text).unwrap();
            BootstrapSettings::read(&first, None) == BootstrapSettings::read(&second, None)
        };
        assert!(agree("[analysis]\njobs = 2\n"));
        assert!(!agree("[lint]\nexclude = [\"first/gen/**\"]\n"));

        // Another path of that configuration's folder tells nothing apart.
        let alias = directory.path().join("alias");
        std::os::unix::fs::symlink(&links, &alias).unwrap();
        let settings = BootstrapSettings::read(&first, None);
        let (named, config) = (alias.join("first"), alias.join(".vlie.toml"));
        assert!(settings == BootstrapSettings::read(&named, None));
        assert!(settings == BootstrapSettings::read(&first, Some(&config)));
        assert!(settings == BootstrapSettings::read(&named, Some(&links.join(".vlie.toml"))));
    }

    /// REQ-6222: a configuration above a symbolic link belongs to the folder
    /// opened through the link, and so does the folder the link leads to.
    #[cfg(unix)]
    #[test]
    fn a_fingerprint_follows_the_link_its_folder_was_named_by() {
        let directory = tempfile::tempdir().unwrap();
        let (first, second) = (directory.path().join("1"), directory.path().join("2"));
        let links = directory.path().join("links");
        for folder in [&first, &second, &links] {
            std::fs::create_dir(folder).unwrap();
        }
        let link = links.join("folder");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        let config = links.join(".vlie.toml");
        std::fs::write(&config, "[analysis]\njobs = 2\n").unwrap();

        let fingerprint = BootstrapFingerprint::before(&link);
        assert!(fingerprint.is_current(), "no input changed");
        std::fs::write(&config, "[analysis]\njobs = 3\n").unwrap();
        assert!(!fingerprint.is_current(), "the configuration changed");

        let fingerprint = BootstrapFingerprint::before(&link);
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&second, &link).unwrap();
        assert!(!fingerprint.is_current(), "the link leads elsewhere");
    }

    /// Bootstrap fingerprints retain raw metadata bytes and missing inputs.
    #[test]
    fn bootstrap_metadata_preserves_raw_content_identities() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let metadata = root.join(".vlie");
        let model = metadata.join("project.json");
        let captured = metadata.join("captured.json");
        let lock = metadata.join("extensions.lock");
        let config = root.join(".vlie.toml");

        let missing = BootstrapSettings::read(root, Some(&config));
        for fingerprint in [missing.model, missing.captured, missing.extension_lock] {
            assert_eq!(fingerprint, Err(ErrorKind::NotFound));
        }

        assert_eq!(
            missing.config.unwrap().settings,
            Err(Err(ErrorKind::NotFound))
        );

        std::fs::create_dir(&metadata).unwrap();
        let model_bytes = b"{}\r\n";
        let captured_bytes = b"[]\n";
        let lock_bytes = b"lock\xff\n";
        let config_bytes = b"[analysis]\r\njobs = 2\r\n";
        std::fs::write(&model, model_bytes).unwrap();
        std::fs::write(&captured, captured_bytes).unwrap();
        std::fs::write(&lock, lock_bytes).unwrap();
        std::fs::write(&config, config_bytes).unwrap();

        let saved = BootstrapSettings::read(root, Some(&config));
        assert_eq!(saved.model, Ok(ContentHash::of_bytes(model_bytes)));
        assert_eq!(saved.captured, Ok(ContentHash::of_bytes(captured_bytes)));
        assert_eq!(saved.extension_lock, Ok(ContentHash::of_bytes(lock_bytes)));
        assert_eq!(
            saved.config.as_ref().unwrap().settings,
            Ok(crate::ProjectSettings::new(
                &vlie_project::load(&config).unwrap(),
                root
            ))
        );
        std::fs::write(&config, "[analysis]\njobs = 2\n[daemon]\nenabled = false\n").unwrap();
        assert!(saved == BootstrapSettings::read(root, Some(&config)));
        std::fs::write(&config, "[analysis]\njobs = 3\n").unwrap();
        assert!(saved != BootstrapSettings::read(root, Some(&config)));
        std::fs::write(&config, config_bytes).unwrap();

        // A same-length replacement also invalidates the bootstrap identity.
        std::fs::write(&captured, b"{}\n").unwrap();
        let changed = BootstrapSettings::read(root, Some(&config));
        assert!(saved != changed);
        assert_eq!(changed.captured, Ok(ContentHash::of_bytes(b"{}\n")));
    }

    #[test]
    fn malformed_model_still_tracks_convention_changes_and_broken_config_edits() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(root.join(".vlie").join("project.json"), "not valid json").unwrap();
        let config = root.join(".vlie.toml");
        std::fs::write(&config, "[analysis\nbroken = 1\n").unwrap();

        let before = BootstrapSettings::read(root, Some(&config));

        // Adding a Maven descriptor changes convention detection even with a malformed model.
        std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
        let after_pom = BootstrapSettings::read(root, Some(&config));
        assert!(before != after_pom);

        // Editing one invalid `.vlie.toml` into a different invalid `.vlie.toml` invalidates.
        std::fs::write(&config, "[analysis\nbroken = 2\n").unwrap();
        let after_config = BootstrapSettings::read(root, Some(&config));
        assert!(after_pom != after_config);
    }

    #[test]
    fn archive_stamp_detects_missing_modified_and_new_archives() {
        let directory = tempfile::tempdir().unwrap();
        let jar = directory.path().join("dep.jar");
        let missing = directory.path().join("absent.jar");
        std::fs::write(&jar, b"v1").unwrap();

        let initial = vec![ArchiveStamp {
            hash: ArchiveStamp::hash(&jar, ArchiveAccess::Ordinary),
            path: jar.clone(),
            access: ArchiveAccess::Ordinary,
        }];
        let db = vlie_salsa::VlieDatabase::default();
        let stamps = ArchiveStamp::of(&db, std::slice::from_ref(&missing), initial);
        assert!(stamps.iter().all(ArchiveStamp::is_current));

        std::fs::write(&jar, b"v2-modified").unwrap();
        assert!(!stamps.iter().all(ArchiveStamp::is_current));

        std::fs::write(&jar, b"v1").unwrap();
        assert!(stamps.iter().all(ArchiveStamp::is_current));

        std::fs::write(&missing, b"arrived").unwrap();
        assert!(!stamps.iter().all(ArchiveStamp::is_current));
    }
}
