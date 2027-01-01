// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem scan data and source identities.

use super::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CachedTreeRead {
    Include,
    SkipCached,
}

/// Per-file seed reused from a warm sibling during discovery and read.
pub struct FileSeed {
    /// Preferred file ID from the sibling base.
    pub file_id: FileId,
    /// Source encoding used to decode the file.
    pub encoding: vlie_vfs::SourceEncoding,
    /// Content hash of the decoded file.
    pub hash: ContentHash,
    /// Any undecodable byte record from decoding.
    pub undecodable: Option<Arc<vlie_core::Undecodable>>,
    /// Target modification time observed by delta comparison.
    pub target_mtime: Option<std::time::SystemTime>,
    /// Shared interned file entry.
    pub interned: Arc<crate::interner::InternedFile>,
    /// Whether the target path is already canonical.
    pub known_canonical: bool,
}

/// One additional compilation view of a physical source file (ADR-0437).
#[derive(Clone)]
pub struct FileView {
    /// Canonical path of the source file.
    pub path: PathBuf,
    /// Compilation owning this view.
    pub compilation: vlie_salsa::CompilationId,
    /// Optional target language version override.
    pub versions: Option<TargetVersions>,
    /// Optional Java module placement.
    pub placement: Option<vlie_salsa::ModulePlacement>,
    /// Whether this compilation view's classpath is incomplete.
    pub classpath_incomplete: bool,
}

/// Pre-interned metadata carried alongside a scanned file during sibling attach.
pub struct SeededScanEntry {
    /// Optional preferred `FileId` preserved from the sibling base.
    pub preferred_id: Option<FileId>,
    /// Interned content entry.
    pub interned: Arc<crate::interner::InternedFile>,
    /// Whether the path is already known canonical.
    pub known_canonical: bool,
}

/// What scanning one workspace root read from disk: its modules and every
/// source file they compile, read, with what each file belongs to. It holds
/// no database and no VFS, so the language server scans on a background
/// job and applies the scan on its main loop (ADR-0457).
pub struct WorkspaceScan {
    pub model_fingerprint: u64,
    /// The canonical workspace root the scan read.
    pub workspace_root: PathBuf,
    /// An existing build descriptor for configuration diagnostics.
    pub workspace_descriptor: Option<PathBuf>,
    pub modules: Vec<ModuleRoots>,
    pub source_roots: Vec<PathBuf>,
    /// Each admitted source file in discovery order, with what reading it
    /// gave.
    pub discovered: Vec<(PathBuf, FileLanguage, std::io::Result<vlie_vfs::DiskRead>)>,
    /// Optional pre-interned entries keyed by discovered file path.
    pub seeded: FxHashMap<PathBuf, SeededScanEntry>,
    /// Validated namespace of the warm sibling snapshot that produced
    /// `seeded`, used to distinguish a trusted shrunk subset from a corrupted
    /// seeded scan.
    pub seeded_namespace: Option<vlie_core::SnapshotIdentityNamespace>,
    /// Optional shared-content handles keyed by discovered file path (used by
    /// read-only ref overlays to share unchanged artifacts with the working tree).
    pub shared_overrides: FxHashMap<PathBuf, vlie_salsa::SharedContent>,
    /// Discovered paths populated from virtual ref blobs; interned by their own
    /// path (canonicalizing only the parent) so a working-tree symlink cannot
    /// alias them to its target.
    pub virtual_paths: FxHashSet<PathBuf>,
    pub views: Vec<FileView>,
    pub path_versions: BTreeMap<PathBuf, TargetVersions>,
    /// The versions of a file no module overrides, compiled by the detected
    /// JDK's javac.
    pub default_versions: TargetVersions,
    pub path_modules: BTreeMap<PathBuf, smol_str::SmolStr>,
    pub path_compilations: BTreeMap<PathBuf, vlie_salsa::CompilationId>,
    /// Where the module system places each file of a module compiled with a
    /// module source path or a patch.
    pub path_placements: BTreeMap<PathBuf, vlie_salsa::ModulePlacement>,
    pub classpath_incomplete: FxHashSet<PathBuf>,
    pub module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>>,
    /// Whether a synced project model claims the root's modules.
    pub synced: bool,
    /// The paths a synced module claims as sources.
    pub trusted: FxHashSet<PathBuf>,
    /// The roots those paths lie under: each synced module's source roots
    /// and every module's source path entries, which the VFS trusts for a
    /// file that arrives after bootstrap.
    pub trusted_roots: Vec<PathBuf>,
    /// Each source root with the encoding its module's `-encoding` names,
    /// which its Java files decode with (ADR-0546).
    pub encodings: Vec<(PathBuf, vlie_vfs::SourceEncoding)>,
    /// Each module's source path entries, as logical paths (ADR-0570).
    pub source_path_roots: SourcePathRoots,
    /// The files on a source path that no compiled root holds.
    pub source_path_files: FxHashSet<PathBuf>,
    /// What the build's javac reported in the last sync that compiled
    /// (ADR-0592).
    pub captured: Option<vlie_sync_core::capture::CapturedModel>,
    /// What reading the synced model warned of.
    pub model_warning: Option<String>,
    pub layout: SourceLayout,
    /// The kept files a copy that decodes alike was left out for (REQ-7029): a
    /// change to one may bring its copy back.
    pub copy_keepers: FxHashSet<PathBuf>,
    /// The directories the walk couldn't read, for a reason other than
    /// their absence: what lies under one is unknown, not gone.
    pub unread: Vec<PathBuf>,
    /// The working-set selection captured from this root's validated model.
    pub working_set: WorkingSet,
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
        self.collect_read_files(CachedTreeRead::Include)
    }

    /// Like [`Self::read_files`], omitting entries whose pre-interned sibling
    /// entry already holds an in-memory `ItemTree`.
    pub fn uncached_read_files(&self) -> Vec<ReadFile> {
        self.collect_read_files(CachedTreeRead::SkipCached)
    }

    fn collect_read_files(&self, mode: CachedTreeRead) -> Vec<ReadFile> {
        let mut canonical_dirs: FxHashMap<PathBuf, PathBuf> = FxHashMap::default();
        let mut canonical_of = |path: &Path| -> PathBuf {
            if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
                if let Some(canon_parent) = canonical_dirs.get(parent) {
                    canon_parent.join(name)
                } else {
                    let canon_parent = Vfs::canonical_path(parent);
                    let full = canon_parent.join(name);
                    canonical_dirs.insert(parent.to_path_buf(), canon_parent);
                    full
                }
            } else {
                Vfs::canonical_path(path)
            }
        };
        let is_cached = |raw: &Path, canon: &Path| {
            mode == CachedTreeRead::SkipCached
                && self
                    .seeded
                    .get(raw)
                    .is_some_and(|seed| seed.interned.has_item_tree(canon))
        };

        if self.views.is_empty() {
            return self
                .discovered
                .iter()
                .filter_map(|(path, language, read)| {
                    let Ok(vlie_vfs::DiskRead::Loaded { hash, .. }) = read else {
                        return None;
                    };
                    let canon = canonical_of(path);
                    if is_cached(path, &canon) {
                        return None;
                    }
                    Some(ReadFile {
                        path: vlie_core::logical_path(&canon),
                        compilation: self.path_compilations.get(path).cloned(),
                        language: map_language(*language),
                        content_hash: *hash,
                    })
                })
                .collect();
        }

        let mut read: FxHashMap<&Path, (PathBuf, vlie_salsa::Language, ContentHash)> =
            FxHashMap::with_capacity_and_hasher(self.discovered.len(), Default::default());
        let mut out = Vec::with_capacity(self.discovered.len() + self.views.len());
        for (path, language, disk) in &self.discovered {
            let Ok(vlie_vfs::DiskRead::Loaded { hash, .. }) = disk else {
                continue;
            };
            let lang = map_language(*language);
            let canon = canonical_of(path);
            if !is_cached(path, &canon) {
                out.push(ReadFile {
                    path: vlie_core::logical_path(&canon),
                    compilation: self.path_compilations.get(path).cloned(),
                    language: lang,
                    content_hash: *hash,
                });
            }
            read.insert(path.as_path(), (canon, lang, *hash));
        }
        for view in &self.views {
            let Some((canon, language, content_hash)) = read.get(view.path.as_path()) else {
                continue;
            };
            if is_cached(&view.path, canon) {
                continue;
            }
            out.push(ReadFile {
                path: vlie_core::logical_path(canon),
                compilation: Some(view.compilation.clone()),
                language: *language,
                content_hash: *content_hash,
            });
        }
        out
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
pub struct VirtualRefOverlay<'a> {
    /// Canonical-root-joined paths whose bytes come from Git blobs at the ref.
    pub files: &'a FxHashMap<PathBuf, Vec<u8>>,
    /// Canonical-root-joined paths absent at the ref.
    pub removed: &'a FxHashSet<PathBuf>,
    /// Optional disk-backed working-tree texts shared zero-copy for unchanged files.
    pub working_tree: Option<&'a crate::working_tree::WorkingTreeSnapshot>,
}
