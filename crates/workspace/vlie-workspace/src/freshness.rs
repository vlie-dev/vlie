// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared bootstrap freshness checks for retained command and editor sessions.

use std::path::{Path, PathBuf};

use vlie_vfs::Vfs;

/// A classpath or generated-class content identity, including missing paths.
#[derive(Clone, PartialEq, Eq)]
pub struct ArchiveStamp {
    pub path: PathBuf,
    pub hash: Option<[u8; 16]>,
    pub access: ArchiveAccess,
}

/// The authority used by the bootstrap reader for this fingerprint.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ArchiveAccess {
    Ordinary,
    Authorized,
}

impl ArchiveStamp {
    pub fn hash(path: &Path, access: ArchiveAccess) -> Option<[u8; 16]> {
        if access == ArchiveAccess::Authorized {
            return vlie_runtime::hash_authorized_classpath_entry_cached(path)
                .ok()
                .map(|hash| *hash.as_bytes());
        }
        let metadata = std::fs::metadata(path).ok()?;
        if metadata.is_file() || metadata.is_dir() {
            vlie_sync_core::compute_jar_hash(path).ok()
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
        if let Ok(Some(model)) = vlie_project_model::load_project_config(root) {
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
        if let Some(captured) = vlie_sync_core::capture::load_captured(root) {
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
                    .is_some_and(|root| vlie_core::join_path(root, Path::new(&class_path)) == file)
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
                    vlie_core::join_path(&class.root.path, Path::new(class.class_path.as_str()));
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
    pub root_created: Option<std::time::SystemTime>,
    pub model: Result<vlie_core::ContentHash, std::io::ErrorKind>,
    pub conventions: Option<vlie_project_model::ConventionModel>,
    pub config: Option<ConfigInput>,
    pub captured: Result<vlie_core::ContentHash, std::io::ErrorKind>,
    pub extension_lock: Result<vlie_core::ContentHash, std::io::ErrorKind>,
    /// Whether the per-user list grants this root trust.
    pub trusted: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ConfigInput {
    pub path: PathBuf,
    pub settings:
        Result<crate::ProjectSettings, Result<vlie_core::ContentHash, std::io::ErrorKind>>,
}

impl BootstrapSettings {
    /// Capture all bootstrap settings from disk for the folder `root` names,
    /// which need not be its canonical path.
    pub fn read(root: &Path, config: Option<&Path>) -> Self {
        let named = root;
        let config = config
            .map(Path::to_path_buf)
            .or_else(|| vlie_project_model::config::find_config_file(root));
        let root = Vfs::canonical_path(root);
        // Keep only the raw-byte identities of the project metadata inputs.
        let fingerprint = |path: &Path| vlie_runtime::hash_file(path).map_err(|error| error.kind());
        let model = fingerprint(&vlie_core::join_path(
            &root,
            Path::new(".vlie/project.json"),
        ));
        // Convention detection runs alongside synced models in bootstrap
        // (`bootstrap::model::resolve_modules`), so keep its result even when
        // `.vlie/project.json` exists or is malformed.
        let conventions = vlie_project_model::detect_project(&root);
        Self {
            root_created: root.metadata().and_then(|metadata| metadata.created()).ok(),
            model,
            conventions,
            captured: fingerprint(&vlie_core::join_path(
                &root,
                Path::new(".vlie/captured.json"),
            )),
            extension_lock: fingerprint(&vlie_core::join_path(
                &root,
                Path::new(".vlie/extensions.lock"),
            )),
            trusted: vlie_project_model::is_workspace_trusted(&root),
            config: config.map(|path| {
                let settings = match vlie_project_model::load(&path) {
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
