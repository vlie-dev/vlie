// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolve compiler archive options and manifest class paths.

use super::*;

/// The javac options `args` state for a compilation of the build module in
/// `module_dir`, where the build runs javac, with each processor path entry
/// read against it as javac's class loader reads a relative one, and the
/// path elements javac doesn't find there.
pub(super) fn parse_javac(args: &[String], module_dir: &Path) -> vlie_salsa::JavacOptions {
    let mut javac = vlie_salsa::JavacOptions::parse(args);
    javac.find_missing_path_elements_with(module_dir, &vlie_runtime::OsPathProbe);
    javac.resolve_paths(module_dir);
    javac
}

/// Per-workspace cache of JAR manifest `Class-Path` and declared-module probes
/// so shared dependency archives are opened once across all compilations.
#[derive(Default)]
pub(super) struct ArchiveMetadataCache {
    manifest_class_paths: FxHashMap<PathBuf, Vec<PathBuf>>,
    declared_modules: FxHashMap<PathBuf, bool>,
}

impl ArchiveMetadataCache {
    fn manifest_entries(&mut self, archive: &Path) -> &[PathBuf] {
        if !self.manifest_class_paths.contains_key(archive) {
            let entries = match vlie_runtime::filesystem::open_read(archive) {
                Ok(file) => vlie_binary_archives::manifest_class_path_from_file(archive, file),
                Err(_) => Vec::new(),
            };
            self.manifest_class_paths
                .insert(archive.to_path_buf(), entries);
        }
        &self.manifest_class_paths[archive]
    }

    fn declares_module(&mut self, entry: &Path) -> bool {
        if let Some(&cached) = self.declared_modules.get(entry) {
            return cached;
        }
        let declared = vlie_binary_archives::declared_archive_module(entry).is_some();
        self.declared_modules.insert(entry.to_path_buf(), declared);
        declared
    }
}

/// The fingerprinted archives every processor path of `options` names, each
/// once, leaving out missing or unreadable entries and reporting refusals.
pub(crate) fn processor_archives<'a>(
    options: impl IntoIterator<Item = &'a Arc<vlie_salsa::JavacOptions>>,
) -> Arc<[vlie_salsa::JarEntry]> {
    let mut seen: FxHashSet<&Path> = FxHashSet::default();
    options
        .into_iter()
        .flat_map(|javac| javac.processor_path.iter().flatten())
        .filter(|path| seen.insert(path.as_path()))
        .filter_map(
            |path| match vlie_runtime::hash_authorized_classpath_entry_cached(path) {
                Ok(hash) => Some(vlie_salsa::JarEntry::new(path.clone(), *hash.as_bytes())),
                Err(error) => {
                    if !matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) {
                        tracing::warn!(
                            path = %path.display(),
                            %error,
                            "processor archive could not be read"
                        );
                    }
                    None
                }
            },
        )
        .collect()
}
/// A compilation's `archives` with the JDK 8 boot class path archives
/// beside its platform's `rt.jar`, `companions`, read first, because javac 8
/// reads the whole boot class path before the class path: a dependency that
/// repackages `javax.crypto` doesn't shadow `jce.jar`'s. An archive both
/// name keeps its boot position.
pub(super) fn after_boot_companions(
    companions: Vec<PathBuf>,
    archives: Vec<PathBuf>,
) -> Vec<PathBuf> {
    if companions.is_empty() {
        return archives;
    }
    let mut seen: FxHashSet<PathBuf> = companions.iter().cloned().collect();
    let mut ordered = companions;
    ordered.reserve(archives.len());
    for archive in archives {
        if seen.insert(archive.clone()) {
            ordered.push(archive);
        }
    }
    ordered
}

/// The archives of `module_archives` that a compilation's javac reads
/// through its `--module-path`, in the module path's order: each the module
/// path names itself, or that sits in a directory it names (REQ-7930).
/// javac's `ModuleFinder` resolves the module path before the class path
/// is read, so a module of the path wins over a class path copy of its
/// packages. An archive the module's dependencies don't name is in no
/// compilation's list and every compilation of the module reads it already.
pub(super) fn module_path_archives(
    module_archives: &[PathBuf],
    module_path: &[PathBuf],
) -> Vec<PathBuf> {
    if module_path.is_empty() || module_archives.is_empty() {
        return Vec::new();
    }
    let mut by_exact: FxHashMap<&Path, Vec<&Path>> = FxHashMap::default();
    let mut by_parent: FxHashMap<&Path, Vec<&Path>> = FxHashMap::default();
    for archive in module_archives {
        by_exact
            .entry(archive.as_path())
            .or_default()
            .push(archive.as_path());
        if let Some(parent) = archive.parent() {
            by_parent.entry(parent).or_default().push(archive.as_path());
        }
    }
    let mut seen: FxHashSet<&Path> = FxHashSet::default();
    let mut archives = Vec::new();
    for entry in module_path {
        if let Some(exact) = by_exact.get(entry.as_path()) {
            for &archive in exact {
                if seen.insert(archive) {
                    archives.push(archive.to_path_buf());
                }
            }
        }
        if let Some(children) = by_parent.get(entry.as_path()) {
            for &archive in children {
                if seen.insert(archive) {
                    archives.push(archive.to_path_buf());
                }
            }
        }
    }
    archives
}

/// The entries the manifest `Class-Path` attributes of `class_path`'s
/// archives add that don't exist, each once (REQ-6966): javac's
/// `FSInfo.getJarClassPath` adds each entry an archive's manifest names,
/// read against the archive's directory, follows the entries that exist in
/// turn, and its `Locations` warns `path.element.not.found` for each one
/// that doesn't; an entry the class path already names isn't added again.
pub(super) fn missing_manifest_class_path(
    class_path: &[PathBuf],
    cache: &mut ArchiveMetadataCache,
) -> Vec<PathBuf> {
    let mut seen: FxHashSet<PathBuf> = class_path.iter().cloned().collect();
    let mut next: Vec<PathBuf> = class_path.iter().rev().cloned().collect();
    let mut missing = Vec::new();
    while let Some(archive) = next.pop() {
        let mut found = Vec::new();
        for entry in cache.manifest_entries(&archive) {
            let exists = match vlie_runtime::filesystem::read_path_exists(entry) {
                Ok(exists) => exists,
                Err(error) => {
                    tracing::warn!(
                        path = %entry.display(),
                        %error,
                        "manifest classpath entry is refused"
                    );
                    continue;
                }
            };
            if !seen.insert(entry.clone()) {
                continue;
            }
            if exists {
                found.push(entry.clone());
            } else {
                missing.push(entry.clone());
            }
        }
        next.extend(found.into_iter().rev());
    }
    missing
}

/// The module path Gradle's `JavaCompile` infers for a compilation of a
/// named module from its `class_path` (ADR-0678): each entry that declares
/// itself a module, by a `module-info.class` or a manifest
/// `Automatic-Module-Name`, in class path order.
pub(super) fn gradle_module_path(
    class_path: &[PathBuf],
    cache: &mut ArchiveMetadataCache,
) -> Vec<PathBuf> {
    class_path
        .iter()
        .filter(|entry| cache.declares_module(entry))
        .cloned()
        .collect()
}

/// The archives `options`' `--patch-module` puts into a module, each with
/// that module and read against `module_dir`, where the build runs javac: an
/// archive file, never a directory, which names source the compilation
/// compiles into the module (ADR-0645). elasticsearch patches `java.base`
/// with a jar of Java 21's foreign memory API compiled without its preview
/// marking.
pub(super) fn patch_archives(
    options: &vlie_salsa::JavacOptions,
    module_dir: &Path,
) -> Vec<vlie_salsa::PatchArchive> {
    options
        .patch_modules
        .iter()
        .flat_map(|(module, paths)| paths.iter().map(move |path| (module, path)))
        .map(|(module, path)| vlie_salsa::PatchArchive {
            module: module.clone(),
            path: module_dir.join(path),
        })
        .filter(|patch| vlie_runtime::filesystem::open_read(&patch.path).is_ok())
        .collect()
}

/// The archive fingerprint, or the unknown hash sentinel on a read failure.
pub(super) fn compute_file_hash(path: &Path) -> [u8; 16] {
    vlie_sync_core::compute_jar_hash(path).unwrap_or([0u8; 16])
}

/// Fingerprint a request-derived archive or class directory using its
/// authorized handles.
pub(super) fn compute_authorized_file_hash(path: &Path) -> Option<[u8; 16]> {
    vlie_runtime::hash_authorized_classpath_entry_cached(path)
        .ok()
        .map(|hash| *hash.as_bytes())
}
