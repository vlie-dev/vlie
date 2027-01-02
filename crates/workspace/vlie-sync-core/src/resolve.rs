// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dependency resolution for a synced model.
//!
//! Reads each archive at the path the build tool resolved it to, which the
//! sync recorded, and hashes it, because only the build knows which local
//! repository or cache holds it.

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use thiserror::Error;

/// Resolution errors.
#[derive(Debug, Error)]
pub enum ResolveError {
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
}

/// A resolved JAR entry with path and content hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedJar {
    pub path: PathBuf,
    pub hash: [u8; 16],
    pub source_path: Option<PathBuf>,
}

impl ResolvedJar {
    /// Open a resolved dependency through the active filesystem scope.
    /// A class directory has no archive file to inspect.
    ///
    /// # Errors
    /// An unreadable or removed dependency yields an unreadable-archive
    /// warning naming the resolved path.
    pub fn open(&self) -> Result<Option<std::fs::File>, UnresolvedArchive> {
        match vlie_runtime::filesystem::open_read(&self.path) {
            Ok(file) => Ok(Some(file)),
            Err(_)
                if vlie_runtime::filesystem::read_metadata(&self.path)
                    .is_ok_and(|metadata| metadata.is_dir()) =>
            {
                Ok(None)
            }
            Err(error) => Err(UnresolvedArchive::Unreadable {
                path: self.path.clone(),
                reason: error.to_string(),
            }),
        }
    }
}

/// An archive a project model names that resolution leaves off the
/// classpath, and why, for the caller to report where its user reads
/// warnings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UnresolvedArchive {
    /// A module references a `jar_pool` index the pool doesn't hold.
    MissingPoolEntry {
        /// The module's id.
        module: String,
        /// The index it references.
        index: usize,
    },
    /// No archive is at the path the build resolved it to.
    NotFound {
        /// The path the model names.
        path: PathBuf,
    },
    /// The archive could not be read while fingerprinting or reopening it.
    Unreadable {
        /// The path the model names.
        path: PathBuf,
        /// Why it couldn't be read.
        reason: String,
    },
}

impl std::fmt::Display for UnresolvedArchive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingPoolEntry { module, index } => write!(
                f,
                "module {module} references jar_pool[{index}], which does not exist"
            ),
            Self::NotFound { path } => write!(f, "JAR not found: {}", path.display()),
            Self::Unreadable { path, reason } => {
                write!(f, "failed to hash {}: {reason}", path.display())
            }
        }
    }
}

/// The archives a project model resolves to, in path order, and each archive
/// it names that resolution left off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedClasspath {
    /// Every archive found and fingerprinted, each once.
    pub jars: Vec<ResolvedJar>,
    /// Every archive the model names that isn't on [`Self::jars`].
    pub unresolved: Vec<UnresolvedArchive>,
}

/// The content hash of an archive, with xxhash3-128: a ZIP archive's is
/// the hash of its central directory, which names each entry with its size
/// and CRC-32, and any other file's the hash of its bytes.
///
/// A classpath entry may be a *directory* of `.class` files rather than an
/// archive (Gradle's generated version-catalog accessors, an unpackaged
/// project dependency). A directory cannot be read as a byte stream, and its
/// own mtime only moves when an entry is added or removed — so it is digested
/// from every class file and direct service descriptor's relative path
/// and content instead, sorted, since directory order is not stable.
/// The identity keys both stub reads and service-provider queries.
pub fn compute_jar_hash(path: &Path) -> Result<[u8; 16], ResolveError> {
    Ok(*vlie_runtime::hash_classpath_entry_cached(path)?.as_bytes())
}

/// Observations of resolved classpath entries. The classpath owner decides
/// which paths to load; the adapter fingerprints their contents, including
/// directories of class files, without choosing model dependencies.
pub trait ClasspathSource {
    /// Fingerprint the archive or class directory.
    ///
    /// # Errors
    /// Returns an I/O error when the path is missing or cannot be read.
    fn hash(&self, path: &Path) -> Result<[u8; 16], ResolveError>;

    /// Whether a non-analyzed compiler's output path is a class directory.
    fn is_directory(&self, path: &Path) -> bool;
}

/// The classpath source using the runtime's cached content fingerprints.
pub struct DiskClasspathSource;

impl ClasspathSource for DiskClasspathSource {
    fn hash(&self, path: &Path) -> Result<[u8; 16], ResolveError> {
        compute_jar_hash(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        path.is_dir()
    }
}

/// The classpath a [`ProjectConfig`](crate::ProjectConfig) names.
///
/// Reads each dependency archive the model names, computes its hash, and
/// returns each with the source archive the model names for it, for
/// populating the Salsa `ClasspathInput`, beside every archive it couldn't
/// resolve, for the caller to report.
pub fn resolve_classpath(config: &crate::ProjectConfig) -> ResolvedClasspath {
    resolve_classpath_from(config, &DiskClasspathSource)
}

/// Resolve a model's archive references from the supplied source of content
/// fingerprints and class directory observations.
pub fn resolve_classpath_from(
    config: &crate::ProjectConfig,
    source: &dyn ClasspathSource,
) -> ResolvedClasspath {
    let mut jars: Vec<ResolvedJar> = Vec::new();
    let mut unresolved = Vec::new();
    // Dedup by resolved *path*, not by GAV id: two modules can declare the
    // same `group:artifact:version` id but resolve to genuinely different
    // jars — a platform/classifier variant (e.g. a `-gwt`-classified
    // artifact one module depends on for GWT-compatible emulation) is a
    // distinct file from the plain jar another module depends on, even
    // though Gradle/Maven report the same coordinate for both. Deduping
    // by id alone let whichever module was processed first silently
    // shadow every other module's jar for that id — if the first jar
    // happened to lack a class the real one provides (guava-gwt's Truth
    // GWT-emulation jar has no `Truth.class` at all, unlike
    // guava-testlib/guava-tests' real `truth` jar), every reference to
    // that class from the *other* modules' files resolved as
    // permanently unresolved, with no way to tell it apart from a
    // genuine missing dependency.
    let mut seen: FxHashMap<String, Option<usize>> = FxHashMap::default();
    let mut seen_pool: FxHashSet<usize> = FxHashSet::default();
    let mut seen_missing_pool: FxHashSet<(&str, usize)> = FxHashSet::default();

    // Read every archive reference shape: pooled dependency references,
    // ordered compilation and exported classpaths, and inline dependencies.
    for module in &config.modules {
        let mut pooled = Vec::with_capacity(module.dependency_refs.len());
        let mut record_pool_index = |index: usize| match config.jar_pool.get(index) {
            Some(dep) => {
                if seen_pool.insert(index) {
                    pooled.push(dep);
                }
            }
            None => {
                if seen_missing_pool.insert((module.id.as_str(), index)) {
                    unresolved.push(UnresolvedArchive::MissingPoolEntry {
                        module: module.id.clone(),
                        index,
                    });
                }
            }
        };
        for r in &module.dependency_refs {
            record_pool_index(r.index);
        }
        let compilations = module.effective_compilations();
        for classpath in std::iter::once(&module.exported_classpath).chain(
            compilations
                .iter()
                .map(|compilation| &compilation.classpath),
        ) {
            for item in classpath {
                if let crate::ClasspathItem::Archive { index } = item {
                    record_pool_index(*index);
                }
            }
        }
        for dep in module.dependencies.iter().chain(pooled) {
            vlie_runtime::cancellation::checkpoint();
            if let Some(previous) = seen.get(dep.path.as_str()) {
                if let Some(index) = previous
                    && jars[*index].source_path.is_none()
                {
                    jars[*index].source_path = dep.source_path.as_ref().map(PathBuf::from);
                }
                continue;
            }
            let index = record_archive(
                &mut jars,
                &mut unresolved,
                source,
                PathBuf::from(&dep.path),
                dep.source_path.as_ref().map(PathBuf::from),
            );
            seen.insert(dep.path.clone(), index);
        }
    }

    // The class directories of compilers whose sources Vlie doesn't
    // analyze, such as ajc's, which Java code reads as classes
    // (REQ-9993).
    for module in &config.modules {
        for compilation in module.effective_compilations() {
            for output in compilation
                .other_outputs
                .iter()
                .filter(|o| !o.analyzed_from_source())
            {
                let path = PathBuf::from(&output.path);
                if seen.contains_key(&output.path) || !source.is_directory(&path) {
                    continue;
                }
                let index = record_archive(&mut jars, &mut unresolved, source, path, None);
                seen.insert(output.path.clone(), index);
            }
        }
    }

    jars.sort_by(|a, b| a.path.cmp(&b.path));
    ResolvedClasspath { jars, unresolved }
}

fn record_archive(
    jars: &mut Vec<ResolvedJar>,
    unresolved: &mut Vec<UnresolvedArchive>,
    source: &dyn ClasspathSource,
    path: PathBuf,
    source_path: Option<PathBuf>,
) -> Option<usize> {
    match source.hash(&path) {
        Ok(hash) => {
            let index = jars.len();
            jars.push(ResolvedJar {
                path,
                hash,
                source_path,
            });
            Some(index)
        }
        Err(ResolveError::IoError(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            unresolved.push(UnresolvedArchive::NotFound { path });
            None
        }
        Err(error) => {
            unresolved.push(UnresolvedArchive::Unreadable {
                path,
                reason: error.to_string(),
            });
            None
        }
    }
}
