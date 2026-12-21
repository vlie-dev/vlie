// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dependency resolution for a synced model.
//!
//! Reads each archive at the path the build tool resolved it to, which the
//! sync recorded, and hashes it, because only the build knows which local
//! repository or cache holds it.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use thiserror::Error;

/// Resolution errors.
#[derive(Debug, Error)]
pub enum ResolveError {
    #[error("JDK not found")]
    JdkNotFound,
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
    #[error("failed to compute hash: {0}")]
    HashError(String),
}

/// A resolved JAR entry with path and content hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedJar {
    pub path: PathBuf,
    pub hash: [u8; 16],
    pub source_path: Option<PathBuf>,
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
    /// The archive is there but couldn't be read to fingerprint it.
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

/// JAR hash computation using xxhash3.
///
/// A classpath entry may be a *directory* of `.class` files rather than an
/// archive (Gradle's generated version-catalog accessors, an unpackaged
/// project dependency). A directory cannot be read as a byte stream, and its
/// own mtime only moves when an entry is added or removed — so it is digested
/// from every class file's relative path and content instead, sorted,
/// since directory order is not stable across filesystems. The hash keys the
/// stub disk cache, so it has to move when any class in the tree does.
pub fn compute_jar_hash(path: &Path) -> Result<[u8; 16], ResolveError> {
    Ok(*vlie_common::ContentHash::of_classpath_entry(path)?.as_bytes())
}

/// JDK detector.
///
/// Locates the JDK installation and its modules jar or rt.jar.
#[derive(Debug, Clone)]
pub struct JdkDetector {
    java_home: Option<PathBuf>,
}

impl JdkDetector {
    pub fn new() -> Self {
        let java_home = std::env::var("JAVA_HOME")
            .ok()
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|h| h.join("Library/Java/JavaVirtualMachines")))
            .filter(|p| p.exists());

        Self { java_home }
    }

    pub fn find_jdk_home(&self) -> Option<PathBuf> {
        if let Some(ref home) = self.java_home
            && home.exists()
        {
            return Some(home.clone());
        }

        if let Ok(java_home) = std::env::var("JAVA_HOME") {
            let path = PathBuf::from(java_home);
            if path.exists() {
                return Some(path);
            }
        }

        which::which("java")
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .filter(|p| p.exists())
    }

    pub fn find_modules_jar(&self) -> Option<PathBuf> {
        self.find_jdk_home().and_then(|home| {
            let jdk9_path = home.join("lib/modules");
            if jdk9_path.exists() {
                Some(jdk9_path)
            } else {
                let jdk8_path = home.join("jre/lib/rt.jar");
                if jdk8_path.exists() {
                    Some(jdk8_path)
                } else {
                    None
                }
            }
        })
    }

    pub fn find_jdk_modules(&self) -> Vec<PathBuf> {
        let Some(home) = self.find_jdk_home() else {
            return Vec::new();
        };

        let mut modules = Vec::new();

        if let Ok(entries) = std::fs::read_dir(home.join("jmods")) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().map(|e| e == "jmod").unwrap_or(false) {
                    modules.push(path);
                }
            }
        }

        modules
    }
}

impl Default for JdkDetector {
    fn default() -> Self {
        Self::new()
    }
}

/// Resolves the archives a synced model names, each at the path its build
/// resolved it to, and the JDK.
#[derive(Debug, Clone)]
pub struct DepResolver {
    jdk: JdkDetector,
}

impl DepResolver {
    pub fn new() -> Self {
        Self {
            jdk: JdkDetector::new(),
        }
    }

    pub fn resolve_jdk(&self) -> Option<PathBuf> {
        self.jdk.find_modules_jar()
    }

    /// Every archive `config` names, found and fingerprinted, and each one
    /// resolution left off with the reason.
    pub fn find_all_jars(&self, config: &crate::sync::ProjectConfig) -> ResolvedClasspath {
        let mut jars = Vec::new();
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
        let mut seen: FxHashSet<String> = FxHashSet::default();

        // Both shapes are read: a pooled model references `jar_pool` by index,
        // an older or non-Gradle one carries its jars inline. Chaining them
        // means neither backend needs to know which the other produced.
        for module in &config.modules {
            let mut pooled = Vec::with_capacity(module.dependency_refs.len());
            for r in &module.dependency_refs {
                match config.jar_pool.get(r.index) {
                    Some(dep) => pooled.push(dep),
                    None => unresolved.push(UnresolvedArchive::MissingPoolEntry {
                        module: module.id.clone(),
                        index: r.index,
                    }),
                }
            }
            for dep in module.dependencies.iter().chain(pooled) {
                if seen.contains(dep.path.as_str()) {
                    continue;
                }
                seen.insert(dep.path.clone());

                let jar_path = PathBuf::from(&dep.path);
                if jar_path.exists() {
                    match compute_jar_hash(&jar_path) {
                        Ok(hash) => {
                            let source_path = dep.source_path.as_ref().map(PathBuf::from);
                            jars.push(ResolvedJar {
                                path: jar_path,
                                hash,
                                source_path,
                            });
                        }
                        Err(e) => unresolved.push(UnresolvedArchive::Unreadable {
                            path: jar_path,
                            reason: e.to_string(),
                        }),
                    }
                } else {
                    unresolved.push(UnresolvedArchive::NotFound { path: jar_path });
                }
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
                    if !path.is_dir() || !seen.insert(output.path.clone()) {
                        continue;
                    }
                    if let Ok(hash) = compute_jar_hash(&path) {
                        jars.push(ResolvedJar {
                            path,
                            hash,
                            source_path: None,
                        });
                    }
                }
            }
        }

        jars.sort_by(|a, b| a.path.cmp(&b.path));
        ResolvedClasspath { jars, unresolved }
    }
}

impl Default for DepResolver {
    fn default() -> Self {
        Self::new()
    }
}

/// The classpath a [`ProjectConfig`](crate::sync::ProjectConfig) names.
///
/// Reads each dependency archive the model names, computes its hash, and
/// returns each with the source archive the model names for it, for
/// populating the Salsa `ClasspathInput`, beside every archive it couldn't
/// resolve, for the caller to report.
pub fn resolve_classpath(config: &crate::sync::ProjectConfig) -> ResolvedClasspath {
    DepResolver::new().find_all_jars(config)
}

#[cfg(test)]
mod tests {
    use super::resolve_classpath;
    use crate::sync::{DependencyConfig, DependencyRef};

    fn jar(dir: &std::path::Path, name: &str) -> DependencyConfig {
        let path = dir.join(name);
        std::fs::write(&path, b"not really a jar").unwrap();
        DependencyConfig {
            id: name.to_string(),
            group: "g".into(),
            artifact: name.into(),
            version: "1".into(),
            classifier: None,
            path: path.to_string_lossy().into_owned(),
            source_path: None,
            scope: "compile".into(),
            direct: true,
        }
    }

    fn module_with(
        id: &str,
        dependencies: Vec<DependencyConfig>,
        dependency_refs: Vec<DependencyRef>,
    ) -> crate::sync::ModuleConfig {
        crate::sync::ModuleConfig {
            id: id.into(),
            display_name: None,
            path: Some(".".into()),
            source_roots: Vec::new(),
            dependencies,
            dependency_refs,
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            unresolved_dependencies: Vec::new(),
        }
    }

    /// The whole point of pooling: a model that references `jar_pool` by index
    /// must resolve to exactly the classpath an inline model does. If these ever
    /// diverge, every project synced after the change silently loses jars.
    #[test]
    fn pooled_and_inline_models_resolve_to_the_same_classpath() {
        let dir = tempfile::tempdir().unwrap();
        let a = jar(dir.path(), "a.jar");
        let b = jar(dir.path(), "b.jar");

        let inline = crate::sync::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            version: 1,
            synced_at: None,
            build_system: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            modules: vec![
                module_with(":one", vec![a.clone(), b.clone()], Vec::new()),
                module_with(":two", vec![a.clone()], Vec::new()),
            ],
        };
        let pooled = crate::sync::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            version: 1,
            synced_at: None,
            build_system: None,
            jar_pool: vec![a, b],
            working_set: Vec::new(),
            modules: vec![
                module_with(
                    ":one",
                    Vec::new(),
                    vec![
                        DependencyRef {
                            index: 0,
                            scope: "compile".into(),
                        },
                        DependencyRef {
                            index: 1,
                            scope: "compile".into(),
                        },
                    ],
                ),
                module_with(
                    ":two",
                    Vec::new(),
                    vec![DependencyRef {
                        index: 0,
                        scope: "compile".into(),
                    }],
                ),
            ],
        };

        let paths = |c: &crate::sync::ProjectConfig| -> Vec<String> {
            resolve_classpath(c)
                .jars
                .into_iter()
                .map(|j| j.path.to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(paths(&inline), paths(&pooled));
        assert_eq!(
            paths(&pooled).len(),
            2,
            "both jars, deduplicated across modules"
        );
    }

    /// A reference past the end of the pool must be reported and skipped, not
    /// panic: a truncated or hand-edited model should degrade, not crash the
    /// sync.
    #[test]
    fn an_out_of_range_pool_reference_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let a = jar(dir.path(), "only.jar");
        let config = crate::sync::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            version: 1,
            synced_at: None,
            build_system: None,
            jar_pool: vec![a],
            working_set: Vec::new(),
            modules: vec![module_with(
                ":one",
                Vec::new(),
                vec![
                    DependencyRef {
                        index: 0,
                        scope: "compile".into(),
                    },
                    DependencyRef {
                        index: 99,
                        scope: "compile".into(),
                    },
                ],
            )],
        };
        let resolved = resolve_classpath(&config);
        assert_eq!(resolved.jars.len(), 1);
        assert_eq!(
            resolved.unresolved,
            [super::UnresolvedArchive::MissingPoolEntry {
                module: ":one".into(),
                index: 99,
            }]
        );
    }

    /// An archive the model names that isn't on disk is left off the
    /// classpath and reported with its path, so the check that reads the
    /// model can say why its classes don't resolve.
    #[test]
    fn a_missing_archive_is_reported_with_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let present = jar(dir.path(), "present.jar");
        let missing = jar(dir.path(), "missing.jar");
        std::fs::remove_file(&missing.path).unwrap();
        let config = crate::sync::ProjectConfig {
            build_files: None,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            modules: vec![module_with(
                ":one",
                vec![present.clone(), missing.clone()],
                Vec::new(),
            )],
        };
        let resolved = resolve_classpath(&config);
        assert_eq!(resolved.jars.len(), 1);
        assert_eq!(resolved.jars[0].path, PathBuf::from(&present.path));
        let not_found = super::UnresolvedArchive::NotFound {
            path: PathBuf::from(&missing.path),
        };
        assert_eq!(resolved.unresolved, std::slice::from_ref(&not_found));
        assert_eq!(
            not_found.to_string(),
            format!("JAR not found: {}", missing.path)
        );
    }

    use std::path::PathBuf;

    use crate::resolve::{DepResolver, JdkDetector, ResolveError, ResolvedJar, compute_jar_hash};

    #[test]
    fn compute_jar_hash_nonexistent() {
        let path = PathBuf::from("/nonexistent/path/to/jar.jar");
        let result = compute_jar_hash(&path);
        assert!(result.is_err());
    }

    /// Regression test: two modules can declare the same `group:artifact:
    /// version` id but resolve to genuinely different jar files — a
    /// classifier/platform variant one module depends on (a `-gwt`-style
    /// emulation jar, missing classes the plain jar has) is not
    /// interchangeable with the plain jar another module depends on, even
    /// though the reported coordinate is identical. Deduping by id alone let
    /// whichever module's dependency was processed first silently shadow
    /// every other module's jar for that id, permanently hiding classes only
    /// the second jar provides (the real-world case: guava-gwt's Truth
    /// GWT-emulation jar has no `Truth` class at all, so every
    /// `Truth.assertThat` reference from guava-testlib/guava-tests — which
    /// depend on the real `truth` jar under the same coordinate — resolved
    /// as permanently unresolved).
    #[test]
    fn find_all_jars_keeps_distinct_jars_sharing_the_same_dependency_id() {
        let tmp = tempfile::TempDir::new().unwrap();
        let gwt_jar = tmp.path().join("truth-gwt.jar");
        let real_jar = tmp.path().join("truth-real.jar");
        std::fs::write(&gwt_jar, b"gwt-variant").unwrap();
        std::fs::write(&real_jar, b"real-variant").unwrap();

        let dep = |path: &std::path::Path| crate::sync::DependencyConfig {
            id: "com.google.truth:truth:1.4.5".to_string(),
            group: "com.google.truth".to_string(),
            artifact: "truth".to_string(),
            version: "1.4.5".to_string(),
            classifier: None,
            path: path.to_string_lossy().to_string(),
            source_path: None,
            scope: "compile".to_string(),
            direct: true,
        };
        let config = crate::sync::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: None,
            modules: vec![
                crate::sync::ModuleConfig {
                    dependency_refs: Vec::new(),
                    id: ":guava-gwt".to_string(),
                    display_name: None,
                    path: None,
                    source_roots: Vec::new(),
                    dependencies: vec![dep(&gwt_jar)],
                    module_deps: Vec::new(),
                    compiler: None,
                    compilations: Vec::new(),
                    java_module: None,
                    declared_java_module: None,
                    coordinates: None,
                    exported_classpath: Vec::new(),
                    unresolved_dependencies: Vec::new(),
                },
                crate::sync::ModuleConfig {
                    dependency_refs: Vec::new(),
                    id: ":guava-tests".to_string(),
                    display_name: None,
                    path: None,
                    source_roots: Vec::new(),
                    dependencies: vec![dep(&real_jar)],
                    module_deps: Vec::new(),
                    compiler: None,
                    compilations: Vec::new(),
                    java_module: None,
                    declared_java_module: None,
                    coordinates: None,
                    exported_classpath: Vec::new(),
                    unresolved_dependencies: Vec::new(),
                },
            ],
        };

        let resolver = DepResolver::new();
        let jars = resolver.find_all_jars(&config).jars;
        let paths: Vec<_> = jars.iter().map(|j| j.path.clone()).collect();
        assert!(
            paths.contains(&gwt_jar) && paths.contains(&real_jar),
            "both jars sharing the same dependency id must be kept, got {paths:?}"
        );
    }

    #[test]
    fn jdk_detector_new() {
        let detector = JdkDetector::new();
        // Just ensure it creates without panic
        assert!(detector.java_home.is_some() || detector.java_home.is_none());
    }

    #[test]
    fn dep_resolver_new() {
        let resolver = DepResolver::new();
        // Just ensure it creates without panic
        let _ = resolver.jdk.java_home;
    }

    #[test]
    fn resolve_error_display() {
        let err = ResolveError::JdkNotFound;
        assert_eq!(err.to_string(), "JDK not found");
    }

    #[test]
    fn resolved_jar_clone() {
        let jar = ResolvedJar {
            path: PathBuf::from("/test.jar"),
            hash: [2u8; 16],
            source_path: Some(PathBuf::from("/test-sources.jar")),
        };
        let cloned = jar.clone();
        assert_eq!(jar.path, cloned.path);
        assert_eq!(jar.hash, cloned.hash);
        assert_eq!(jar.source_path, cloned.source_path);
    }

    #[test]
    fn resolved_jar_without_source() {
        let jar = ResolvedJar {
            path: PathBuf::from("/test.jar"),
            hash: [3u8; 16],
            source_path: None,
        };
        assert!(jar.source_path.is_none());
    }
}
