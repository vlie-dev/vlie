// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem scan data and source identities.

use super::*;

/// One additional compilation view of a physical source file (ADR-0437).
#[derive(Clone)]
pub(crate) struct FileView {
    pub(crate) path: PathBuf,
    pub(crate) compilation: vlie_salsa::CompilationId,
    pub(crate) versions: Option<TargetVersions>,
    pub(crate) placement: Option<vlie_salsa::ModulePlacement>,
    pub(crate) classpath_incomplete: bool,
}

/// Pre-interned metadata carried alongside a scanned file during sibling attach.
pub(crate) struct SeededScanEntry {
    pub(crate) preferred_id: Option<FileId>,
    pub(crate) interned: Arc<crate::interner::InternedFile>,
    pub(crate) known_canonical: bool,
}

/// What scanning one workspace root read from disk: its modules and every
/// source file they compile, read, with what each file belongs to. It holds
/// no database and no VFS, so the language server scans on a background
/// job and applies the scan on its main loop (ADR-0457).
pub struct WorkspaceScan {
    pub(crate) model_fingerprint: u64,
    /// The canonical workspace root the scan read.
    pub(crate) workspace_root: PathBuf,
    /// An existing build descriptor for configuration diagnostics.
    pub(crate) workspace_descriptor: Option<PathBuf>,
    pub(crate) modules: Vec<ModuleRoots>,
    pub(crate) source_roots: Vec<PathBuf>,
    /// Each admitted source file in discovery order, with what reading it
    /// gave.
    pub(crate) discovered: Vec<(PathBuf, FileLanguage, std::io::Result<vlie_vfs::DiskRead>)>,
    /// Optional pre-interned entries keyed by discovered file path.
    pub(crate) seeded: FxHashMap<PathBuf, SeededScanEntry>,
    /// Validated namespace of the warm sibling snapshot that produced
    /// `seeded`, used to distinguish a trusted shrunk subset from a corrupted
    /// seeded scan.
    pub(crate) seeded_namespace: Option<vlie_common::SnapshotIdentityNamespace>,
    /// Optional shared-content handles keyed by discovered file path (used by
    /// read-only ref overlays to share unchanged artifacts with the working tree).
    pub(crate) shared_overrides: FxHashMap<PathBuf, vlie_salsa::SharedContent>,
    /// Discovered paths populated from virtual ref blobs; interned by their own
    /// path (canonicalizing only the parent) so a working-tree symlink cannot
    /// alias them to its target.
    pub(crate) virtual_paths: FxHashSet<PathBuf>,
    pub(crate) views: Vec<FileView>,
    pub(crate) path_versions: BTreeMap<PathBuf, TargetVersions>,
    /// The versions of a file no module overrides, compiled by the detected
    /// JDK's javac.
    pub(crate) default_versions: TargetVersions,
    pub(crate) path_modules: BTreeMap<PathBuf, smol_str::SmolStr>,
    pub(crate) path_compilations: BTreeMap<PathBuf, vlie_salsa::CompilationId>,
    /// Where the module system places each file of a module compiled with a
    /// module source path or a patch.
    pub(crate) path_placements: BTreeMap<PathBuf, vlie_salsa::ModulePlacement>,
    pub(crate) classpath_incomplete: FxHashSet<PathBuf>,
    pub(crate) module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>>,
    /// Whether a synced project model claims the root's modules.
    pub(crate) synced: bool,
    /// The paths a synced module claims as sources.
    pub(crate) trusted: FxHashSet<PathBuf>,
    /// The roots those paths lie under: each synced module's source roots
    /// and every module's source path entries, which the VFS trusts for a
    /// file that arrives after bootstrap.
    pub(crate) trusted_roots: Vec<PathBuf>,
    /// Each source root with the encoding its module's `-encoding` names,
    /// which its Java files decode with (ADR-0546).
    pub(crate) encodings: Vec<(PathBuf, vlie_vfs::SourceEncoding)>,
    /// Each module's source path entries, as logical paths (ADR-0570).
    pub(crate) source_path_roots: SourcePathRoots,
    /// The files on a source path that no compiled root holds.
    pub(crate) source_path_files: FxHashSet<PathBuf>,
    /// What the build's javac reported in the last sync that compiled
    /// (ADR-0592).
    pub(crate) captured: Option<vlie_project::sync::capture::CapturedModel>,
    /// What reading the synced model warned of.
    pub(crate) model_warning: Option<String>,
    pub(crate) layout: SourceLayout,
    /// The kept files a copy that decodes alike was left out for (REQ-7029): a
    /// change to one may bring its copy back.
    pub(crate) copy_keepers: FxHashSet<PathBuf>,
    /// The directories the walk couldn't read, for a reason other than
    /// their absence: what lies under one is unknown, not gone.
    pub(crate) unread: Vec<PathBuf>,
    /// The working-set selection captured from this root's validated model.
    pub(crate) working_set: WorkingSet,
}

impl WorkspaceScan {
    /// Fingerprint of the project model used to discover these sources.
    pub fn model_fingerprint(&self) -> u64 {
        self.model_fingerprint
    }

    /// The working-set selection captured from this root's validated model.
    pub fn working_set(&self) -> &WorkingSet {
        &self.working_set
    }

    /// Every file and compilation view the scan read, as applying the scan
    /// gives them to the inputs, so the workspace store can be probed for
    /// them before the scan is applied.
    pub fn read_files(&self) -> Vec<ReadFile> {
        let read: FxHashMap<&Path, (vlie_salsa::Language, ContentHash)> = self
            .discovered
            .iter()
            .filter_map(|(path, language, read)| match read {
                Ok(vlie_vfs::DiskRead::Loaded { hash, .. }) => {
                    Some((path.as_path(), (map_language(*language), *hash)))
                }
                _ => None,
            })
            .collect();
        let entry = |path: &Path, compilation: Option<vlie_salsa::CompilationId>| {
            let (language, content_hash) = *read.get(path)?;
            Some(ReadFile {
                path: vlie_common::logical_path(&Vfs::canonical_path(path)),
                compilation,
                language,
                content_hash,
            })
        };
        let primaries = self
            .discovered
            .iter()
            .filter_map(|(path, _, _)| entry(path, self.path_compilations.get(path).cloned()));
        let views = self
            .views
            .iter()
            .filter_map(|view| entry(&view.path, Some(view.compilation.clone())));
        primaries.chain(views).collect()
    }
}

/// One file, or one compilation's view of it, as a scan read it and as its
/// input holds it once the scan is applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadFile {
    /// The file's logical path.
    pub path: smol_str::SmolStr,
    /// The compilation that compiles it, if any.
    pub compilation: Option<vlie_salsa::CompilationId>,
    /// The language it is read as.
    pub language: vlie_salsa::Language,
    /// The hash of its content.
    pub content_hash: ContentHash,
}

/// Virtual file overrides for discovering a workspace at a Git ref without a
/// physical worktree.
pub(crate) struct VirtualRefOverlay<'a> {
    /// Canonical-root-joined paths whose bytes come from Git blobs at the ref.
    pub(crate) files: &'a FxHashMap<PathBuf, Vec<u8>>,
    /// Canonical-root-joined paths absent at the ref.
    pub(crate) removed: &'a FxHashSet<PathBuf>,
    /// Optional disk-backed working-tree texts shared zero-copy for unchanged files.
    pub(crate) working_tree: Option<&'a crate::ref_overlay::WorkingTreeSnapshot>,
}
