// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Initial workspace population: project detection + filesystem walk → Salsa.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Setter;
use vlie_common::TargetVersions;
use vlie_project::sync::SourceFilter;
use vlie_salsa::{
    ClasspathCompleteness, ClasspathInput, ContentHash, Db, FileId, JarEntry, LanguageVersions,
    VfsChange, VlieDatabase, Workspace, apply_vfs_changes,
};
use vlie_vfs::{FileLanguage, Vfs};
use walkdir::WalkDir;

use crate::working_set::{RootModules, WorkingSet};

mod layout;

pub use layout::SourceLayout;
pub(crate) use layout::place_new_file;

mod apply;
mod archives;
mod classpath;
mod dedup;
mod discovery;
mod inputs;
mod model;
mod platform;
mod scan;
mod synced;
#[cfg(test)]
mod test_support;
mod walk;

pub use apply::apply_workspace_scan;
pub(crate) use apply::{apply_workspace_scan_with_interner, intern_into_db_with_shared};
pub(crate) use archives::processor_archives;
use archives::{
    ArchiveMetadataCache, after_boot_companions, compute_authorized_file_hash, compute_file_hash,
    gradle_module_path, missing_manifest_class_path, module_path_archives, parse_javac,
    patch_archives,
};
pub use classpath::{
    ClasspathScan, apply_classpath, bootstrap_classpath, bootstrap_classpath_roots, scan_classpath,
};
use dedup::{CopyKeeper, earlier_copy_owner, shares_copy};
#[cfg(test)]
use discovery::discover_modules;
pub use discovery::{
    DiscoveredWorkspace, bootstrap_without_sources, discover_workspace, scan_workspace,
};
pub(crate) use discovery::{
    discover_workspace_for_read, discover_workspace_with_ref_overlay,
    discover_workspace_with_seeds, discover_workspace_with_snapshot,
};
pub(crate) use inputs::{WorkspaceInputs, install_workspace_inputs};
#[cfg(test)]
use model::resolve_synced_modules;
pub(crate) use model::{
    ModuleRoot, ModuleRoots, ResolvedModules, SourcePathRoots, resolve_modules,
};
use model::{
    file_placement, overlay_file_exists, resolve_modules_with_overlay, root_module_placement,
    root_target_versions, source_path_target_versions,
};
pub(crate) use platform::detected_compiler;
pub use platform::{ClasspathWarning, UnreadableToolchain};
use platform::{
    PlatformCache, jar_release, java_compilation_platform, jdk_view_release_across,
    kotlin_compilation_platform, platform_view, push_jdk_companion, push_platform_archive,
    toolchain_system,
};
pub(crate) use scan::{FileView, SeededScanEntry, VirtualRefOverlay};
pub use scan::{ReadFile, WorkspaceScan};
use synced::synced_modules;
use walk::walk_source_files_with_overlay;
pub(crate) use walk::{map_language, walk_source_files, walk_source_files_pruned};

/// Result of an initial [`bootstrap_workspace`] call.
#[derive(Debug, Clone)]
pub struct BootstrapReport {
    /// Fingerprint of the project model captured by the source scan.
    pub model_fingerprint: u64,
    /// Source roots that were walked (convention-detected, or the workspace root itself
    /// as a fallback when no Gradle/Maven build files were found).
    pub source_roots: Vec<PathBuf>,
    /// Files interned into the Salsa workspace by this call.
    pub files_indexed: Vec<FileId>,
    /// What reading `.vlie/project.json` warned of: a model that doesn't
    /// load, so convention detection supplied the roots, or one a newer
    /// Vlie wrote (REQ-1127), or an incomplete one (REQ-8661).
    pub model_warning: Option<String>,
    /// How the scanned modules claim a source file, for one created later.
    pub layout: SourceLayout,
    /// The working-set selection captured from this workspace root's validated
    /// project model (`REQ-9907`).
    pub working_set: WorkingSet,
    /// Per-file module ownership recorded for this workspace root, preserving
    /// explicit unclaimed catch-all membership (`None`) across overlapping
    /// roots (`REQ-9907`).
    pub file_modules: RootModules,
}

/// Detects the project, walks its source roots, interns every `.java`/`.kt` file into
/// `vfs` and `db`, and populates the Salsa [`Workspace`] input.
///
/// Falls back to walking `workspace_root` itself when no Gradle/Maven build files are
/// found (`vlie_project::detect_project` returns `None`) — e.g. a single-file or
/// non-build-tool-managed directory should still be analysable.
///
/// Raises `db`'s [`vlie_salsa::AvailabilityLevel`] to `FullyParsed` once population
/// finishes. Classpath wiring raises availability to `FullSemantic`.
pub fn bootstrap_workspace(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    workspace_root: &Path,
) -> BootstrapReport {
    let span = tracing::debug_span!(
        "bootstrap_workspace",
        stage = "workspace_bootstrap",
        root = %workspace_root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let scan = scan_workspace(workspace_root, &vfs.disk_reader());
    let report = apply_workspace_scan(db, vfs, scan);
    span.record("file_count", report.files_indexed.len());
    report
}
