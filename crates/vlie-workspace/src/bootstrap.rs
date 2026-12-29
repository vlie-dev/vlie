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
    VfsChange, Workspace, apply_vfs_changes,
};
use vlie_vfs::{FileLanguage, Vfs};
use walkdir::WalkDir;

use crate::working_set::{RootModules, WorkingSet};

mod layout;

pub use layout::SourceLayout;
pub(crate) use layout::place_new_file;

/// A module's source roots paired with its detected target versions.
///
/// Different modules in a multi-module Gradle/Maven workspace can declare
/// different `sourceCompatibility`/`jvmTarget` values — see
/// `project/specs/SPC-0180-target-language-versions.md` for how per-module
/// detection results turn into per-file [`LanguageVersions`] overrides.
#[derive(Clone)]
pub(crate) struct ModuleRoots {
    /// Build-tool identity of the module (`:byte-buddy-dep`, a Maven module
    /// path, or a convention-detected module directory), recorded per file as
    /// [`vlie_salsa::ModuleAssignments`] so a check that reasons about a
    /// *compilation* rather than the whole workspace has something to ask.
    /// `None` for the workspace-root catch-all, which is not a real module.
    pub(crate) id: Option<smol_str::SmolStr>,
    pub(crate) roots: Vec<ModuleRoot>,
    /// Whether this module lacks a build-resolved classpath.
    pub(crate) classpath_incomplete: bool,
    pub(crate) versions: TargetVersions,
    /// Whether a build declared a language version, even if it equals the default.
    pub(crate) version_detected: bool,
    /// The modules this one is compiled against, when the project model
    /// states every edge (ADR-0387); `None` leaves the module seeing every
    /// module's types.
    pub(crate) deps: Option<Vec<smol_str::SmolStr>>,
    /// The compilations each of this module's compilations compiles against
    /// when the project model states every edge, scoped to each compilation's
    /// own classpath / dependency scopes (never mixing `test` or `archTest`
    /// edges into `main`).
    pub(crate) compilation_deps: BTreeMap<smol_str::SmolStr, Vec<vlie_salsa::CompilationId>>,
    /// The module's compilations by name (ADR-0437).
    pub(crate) compilations: BTreeMap<smol_str::SmolStr, vlie_salsa::Compilation>,
    /// The JEP 238 dependency view selected by each compilation.
    pub(crate) jar_releases: BTreeMap<smol_str::SmolStr, u16>,
    /// Maven or Gradle compilations with no compiler home in the model.
    pub(crate) unpinned: BTreeSet<smol_str::SmolStr>,
    /// The equivalent for a build module with no compilation records.
    pub(crate) unpinned_module: bool,
    /// The names of the compilations that compile its tests.
    pub(crate) tests: BTreeSet<smol_str::SmolStr>,
    /// Where javac's module system places the module's Java sources, when
    /// the project model records a module source path or a patch.
    pub(crate) java_module: Option<vlie_project::JavaModulePlacement>,
    /// Plugin-declared JPMS module name exposed to dependent sibling modules
    /// when the module's compiled sources contain no `module-info.java`.
    pub(crate) declared_java_module: Option<smol_str::SmolStr>,
    /// The javac options the project model's javac arguments state for the
    /// module (ADR-0535), `None` when no model states them.
    pub(crate) javac: Option<Arc<vlie_salsa::JavacOptions>>,
    /// The javac options of each compilation the project model gives
    /// arguments of its own (ADR-0615).
    pub(crate) compilation_javac: BTreeMap<smol_str::SmolStr, Arc<vlie_salsa::JavacOptions>>,
    /// The build file that states the module's options, where a
    /// compilation-level diagnostic of the module is shown (ADR-0545);
    /// `None` for a module no project model states.
    pub(crate) descriptor: Option<PathBuf>,
    /// The module's source path, the `-sourcepath` of its javac arguments
    /// with each entry resolved against the module's directory, `None` when
    /// the arguments give none (ADR-0570).
    pub(crate) source_path: Option<Vec<PathBuf>>,
    /// The source path of each compilation whose own javac arguments give it
    /// another than `source_path`, `None` when they give it none.
    pub(crate) compilation_source_paths: BTreeMap<smol_str::SmolStr, Option<Vec<PathBuf>>>,
}

impl ModuleRoots {
    /// Each directory javac reads a source of this module from on demand:
    /// the module's source path, then its compilations' own, each once.
    pub(crate) fn source_path_entries(&self) -> Vec<&PathBuf> {
        let mut entries: Vec<&PathBuf> = Vec::new();
        for entry in self
            .source_path
            .iter()
            .chain(self.compilation_source_paths.values().flatten())
            .flatten()
        {
            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }
        entries
    }
}

/// The source paths of a scanned workspace as logical paths (ADR-0570).
#[derive(Default)]
pub(crate) struct SourcePathRoots {
    /// Each module's, where its javac arguments give one.
    pub(crate) by_module: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>>,
    /// That of each compilation given another than its module's.
    pub(crate) by_compilation: BTreeMap<vlie_salsa::CompilationId, Option<Vec<smol_str::SmolStr>>>,
}

impl SourcePathRoots {
    /// Whether no module and no compilation has a source path of its own.
    pub(crate) fn is_empty(&self) -> bool {
        self.by_module.is_empty() && self.by_compilation.is_empty()
    }

    /// Renames each module `remap` holds to the ID it's installed under.
    fn qualify(&mut self, remap: &FxHashMap<smol_str::SmolStr, smol_str::SmolStr>) {
        for (raw, qualified) in remap {
            if let Some(entries) = self.by_module.remove(raw) {
                self.by_module.insert(qualified.clone(), entries);
            }
        }
        self.by_compilation = std::mem::take(&mut self.by_compilation)
            .into_iter()
            .map(|(mut compilation, entries)| {
                if let Some(qualified) = remap.get(&compilation.module) {
                    compilation.module = qualified.clone();
                }
                (compilation, entries)
            })
            .collect();
    }
}

/// The placement of a file under `root`, a source root of a module the
/// project model places as `java_module`.
fn file_placement(
    java_module: &vlie_project::JavaModulePlacement,
    root: &Path,
) -> vlie_salsa::ModulePlacement {
    match java_module {
        vlie_project::JavaModulePlacement::SourcePath { name } => {
            // The root is compared with files' logical paths, which come from
            // their canonical paths.
            let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            vlie_salsa::ModulePlacement::SourcePath {
                name: smol_str::SmolStr::new(name),
                root: vlie_common::logical_path(&canonical),
            }
        }
        vlie_project::JavaModulePlacement::Patch { name } => vlie_salsa::ModulePlacement::Patch {
            name: smol_str::SmolStr::new(name),
        },
    }
}

/// One source root of a module, and the compilation that compiles it.
#[derive(Clone)]
pub(crate) struct ModuleRoot {
    pub(crate) path: PathBuf,
    pub(crate) generated: bool,
    /// The compilation's name within the module, or `None` for the
    /// catch-all, whose files have no compilation.
    pub(crate) compilation: Option<smol_str::SmolStr>,
    /// The Java level the compilation targets where the model names one
    /// per compilation, as a test source set compiled at a later release
    /// has, and whether it is a `--release`.
    pub(crate) java: Option<(vlie_common::JavaVersion, bool)>,
    /// Whether the compilation's own compiler arguments enable preview,
    /// where the model records them per compilation.
    pub(crate) java_preview: Option<bool>,
    /// The feature version of the toolchain JDK whose javac compiles the
    /// compilation, where the model names one (REQ-9472).
    pub(crate) java_compiler: Option<vlie_common::JavaVersion>,
    /// The files under the root the build's compiler compiles, so the module
    /// doesn't claim the others (REQ-9903).
    pub(crate) filter: vlie_project::sync::SourceFilter,
    /// Whether this root's compilation has an incomplete classpath or missing
    /// generated sources.
    pub(crate) classpath_incomplete: bool,
}

impl ModuleRoot {
    fn new(path: PathBuf, compilation: Option<&str>) -> Self {
        Self {
            path,
            generated: false,
            compilation: compilation.map(smol_str::SmolStr::new),
            java: None,
            java_preview: None,
            java_compiler: None,
            filter: vlie_project::sync::SourceFilter::default(),
            classpath_incomplete: false,
        }
    }

    /// Whether the build compiles `path`, a file the walk found under this
    /// root, which names it under `canonical`, the root's canonical path.
    fn compiles(&self, canonical: &Path, path: &Path) -> bool {
        self.filter.is_empty()
            || path
                .strip_prefix(canonical)
                .map_or(true, |relative| self.filter.admits(relative))
    }
}

/// The compilations a module with no project model has: `main` and `test`,
/// each seeing the whole classpath, and `test` seeing `main`.
fn convention_compilations(module: &str) -> BTreeMap<smol_str::SmolStr, vlie_salsa::Compilation> {
    let main = vlie_salsa::CompilationId {
        module: smol_str::SmolStr::new(module),
        name: smol_str::SmolStr::new_static("main"),
    };
    BTreeMap::from([
        (
            main.name.clone(),
            vlie_salsa::Compilation {
                archives: None,
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        ),
        (
            smol_str::SmolStr::new_static("test"),
            vlie_salsa::Compilation {
                archives: None,
                friend_compilations: vec![main.clone()],
                depends_on: vec![main],
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        ),
    ])
}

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
/// Raises `db`'s [`vlie_salsa::AvailabilityLevel`] to `ItemTree` once population
/// finishes. JDK/classpath wiring (`FullSemantic`) is a separate concern (#164, #265).
pub fn bootstrap_workspace<D: Db>(
    db: &mut D,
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

/// Detect the project at `workspace_root`, walk its source roots and read
/// every source file `reader` admits, touching no database.
pub fn scan_workspace(workspace_root: &Path, reader: &vlie_vfs::DiskReader) -> WorkspaceScan {
    discover_workspace(workspace_root, reader).read(reader, || {})
}

/// What discovering one workspace root found: its modules and the source
/// files reading will read, not yet read. Reading is the scan's costliest
/// part, so a caller that reports progress counts the files of every root
/// first and then reads them (ADR-0469).
pub struct DiscoveredWorkspace {
    pub(crate) scan: WorkspaceScan,
    pub(crate) files: Vec<(PathBuf, FileLanguage)>,
}

impl DiscoveredWorkspace {
    /// How many source files reading will read.
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Every source file indexing keeps, by the path the walk found it at,
    /// in discovery order: the files under each module's roots the build
    /// compiles, each copy of an earlier file that decodes to the same text left out, and
    /// nothing a pruned resources directory or an exclusion holds.
    pub fn source_files(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().map(|(path, _)| path.as_path())
    }

    /// Read every discovered file through `reader`, each Java file decoded
    /// with its source root's encoding, calling `on_file` after each one.
    pub fn read(self, reader: &vlie_vfs::DiskReader, mut on_file: impl FnMut()) -> WorkspaceScan {
        let DiscoveredWorkspace { mut scan, files } = self;
        let span = tracing::debug_span!(
            "read_workspace",
            stage = "workspace_bootstrap",
            root = %scan.workspace_root.display(),
            file_count = tracing::field::Empty,
        );
        let _entered = span.enter();
        let mut reader = reader.clone();
        reader.set_source_encodings(scan.encodings.iter().cloned());
        scan.discovered = files
            .into_iter()
            .map(|(path, language)| {
                let read = reader.read(&path);
                on_file();
                (path, language, read)
            })
            .collect();
        span.record("file_count", scan.discovered.len());
        scan
    }
}

/// Detect the project at `workspace_root` and walk its source roots for
/// the files `reader` admits, reading none of them and touching no
/// database.
pub fn discover_workspace(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
) -> DiscoveredWorkspace {
    discover_workspace_with_snapshot(workspace_root, reader, None)
}

/// Use validated VFS content identities for files the scanner has read.
pub(crate) fn discover_workspace_with_snapshot(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    snapshot: Option<&vlie_vfs::ScanSnapshot>,
) -> DiscoveredWorkspace {
    let known: FxHashMap<PathBuf, crate::layout::SourceFingerprint> = snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.files)
        .filter_map(|file| {
            Some((
                file.path.clone(),
                crate::layout::SourceFingerprint::from_known(file)?,
            ))
        })
        .collect();
    discover_workspace_with_fingerprints(workspace_root, reader, &known, None, None)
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

/// Discover a workspace while reusing decoded fingerprints from unchanged
/// sibling files whose encoding matches the target root's encoding.
pub(crate) fn discover_workspace_with_seeds(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    seeds: &FxHashMap<PathBuf, crate::attach::FileSeed>,
) -> DiscoveredWorkspace {
    discover_workspace_with_fingerprints(
        workspace_root,
        reader,
        &FxHashMap::default(),
        Some(seeds),
        None,
    )
}

/// Discover a workspace as it appears at a Git ref overlay, without mutating
/// the working tree.
pub(crate) fn discover_workspace_with_ref_overlay(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    overlay: &VirtualRefOverlay<'_>,
) -> DiscoveredWorkspace {
    discover_workspace_with_fingerprints(
        workspace_root,
        reader,
        &FxHashMap::default(),
        None,
        Some(overlay),
    )
}

/// Bootstrap `workspace_root` with no source file of its own, for text that is
/// checked outside any workspace. The classpath is bootstrapped as usual.
pub fn bootstrap_without_sources<D: Db>(
    db: &mut D,
    vfs: &mut Vfs,
    workspace_root: &Path,
) -> BootstrapReport {
    let mut resolved = resolve_modules(workspace_root);
    // The last module is the walk of the root itself; without its root it
    // reads nothing, and no other module is kept.
    resolved.modules.drain(..resolved.modules.len() - 1);
    resolved.synced_root_count = 0;
    for module in &mut resolved.modules {
        module.roots.clear();
    }
    let discovered = discover_modules(
        workspace_root,
        &vfs.disk_reader(),
        resolved,
        &FxHashMap::default(),
        None,
        None,
        detected_compiler(),
    );
    let scan = discovered.read(&vfs.disk_reader(), || {});
    apply_workspace_scan(db, vfs, scan)
}

fn discover_workspace_with_fingerprints(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    known_snapshot: &FxHashMap<PathBuf, crate::layout::SourceFingerprint>,
    seeds: Option<&FxHashMap<PathBuf, crate::attach::FileSeed>>,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> DiscoveredWorkspace {
    discover_modules(
        workspace_root,
        reader,
        resolve_modules_with_overlay(workspace_root, overlay),
        known_snapshot,
        seeds,
        overlay,
        detected_compiler(),
    )
}

/// Walk the source roots of `resolved`'s modules under `workspace_root`.
fn discover_modules(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    mut resolved: ResolvedModules,
    known_snapshot: &FxHashMap<PathBuf, crate::layout::SourceFingerprint>,
    seeds: Option<&FxHashMap<PathBuf, crate::attach::FileSeed>>,
    overlay: Option<&VirtualRefOverlay<'_>>,
    detected: vlie_common::JavaVersion,
) -> DiscoveredWorkspace {
    let span = tracing::debug_span!(
        "discover_workspace",
        stage = "workspace_bootstrap",
        root = %workspace_root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let modules = &resolved.modules;
    // A root several compilations share is listed once.
    let mut walked = FxHashSet::default();
    let source_roots: Vec<PathBuf> = modules
        .iter()
        .flat_map(|m| m.roots.iter().map(|r| r.path.clone()))
        .filter(|path| walked.insert(path.clone()))
        .collect();
    // ADR-0546: a root's Java files decode with the encoding its first
    // module's `-encoding` names, as that module keeps the root's files. A
    // source path entry's files decode with it too, because javac reads
    // them with the compilation's `-encoding` (ADR-0570).
    let mut encoded = FxHashSet::default();
    let encodings: Vec<(PathBuf, vlie_vfs::SourceEncoding)> = modules
        .iter()
        .flat_map(|m| {
            let encoding = vlie_vfs::SourceEncoding::javac(
                m.javac.as_ref().and_then(|javac| javac.encoding.as_deref()),
            );
            m.roots
                .iter()
                .map(|r| r.path.clone())
                .chain(m.source_path_entries().into_iter().cloned())
                .map(move |path| (path, encoding.clone()))
        })
        .filter(|(path, _)| encoded.insert(path.clone()))
        .collect();

    let mut dedup_reader = reader.clone();
    dedup_reader.set_source_encodings(encodings.iter().cloned());
    let fingerprint_of = |path: &Path| {
        if let Some(bytes) = overlay.and_then(|overlay| overlay.files.get(path)) {
            return match dedup_reader.decode_bytes(path, bytes) {
                vlie_vfs::DiskRead::Loaded {
                    hash, undecodable, ..
                } => crate::layout::SourceFingerprint::Loaded { hash, undecodable },
                vlie_vfs::DiskRead::TooLarge => crate::layout::SourceFingerprint::TooLarge,
            };
        }
        if let Some(shared) = overlay
            .and_then(|overlay| overlay.working_tree)
            .and_then(|wt| wt.get(path))
            && shared.encoding == dedup_reader.encoding_for(path)
        {
            return crate::layout::SourceFingerprint::Loaded {
                hash: shared.hash,
                undecodable: shared.undecodable.clone(),
            };
        }
        if let Some(fp) = known_snapshot.get(path) {
            return fp.clone();
        }
        if let Some(seed) = seeds.and_then(|map| map.get(path))
            && seed.encoding == dedup_reader.encoding_for(path)
        {
            return crate::layout::SourceFingerprint::Loaded {
                hash: seed.hash,
                undecodable: seed.undecodable.clone(),
            };
        }
        crate::layout::SourceFingerprint::read(&dedup_reader, path)
    };

    let catch_all_index = modules.len() - 1;

    // Walk each module's roots separately (rather than flattening first) so every
    // discovered file can be tagged with its owning module's detected versions —
    // a multi-module workspace can have different `sourceCompatibility` per module.
    let mut discovered: Vec<(PathBuf, FileLanguage)> = Vec::new();
    let mut path_versions: BTreeMap<PathBuf, TargetVersions> = BTreeMap::new();
    // A file no toolchain claims compiles with the detected JDK's javac,
    // which decides the class-file versions it reads (REQ-9472).
    let default_versions = TargetVersions {
        java_compiler: detected,
        ..TargetVersions::default()
    };
    let mut path_modules: BTreeMap<PathBuf, smol_str::SmolStr> = BTreeMap::new();
    let mut path_compilations: BTreeMap<PathBuf, vlie_salsa::CompilationId> = BTreeMap::new();
    let mut path_placements: BTreeMap<PathBuf, vlie_salsa::ModulePlacement> = BTreeMap::new();
    // The paths a further compilation compiles (either another compilation of
    // the same module or another synced module sharing a physical source root),
    // each with that compilation's own metadata, in discovery order.
    let mut views: Vec<FileView> = Vec::new();
    let mut classpath_incomplete: FxHashSet<PathBuf> = FxHashSet::default();
    // A path discovered under an explicitly synced module's own source root
    // (`.vlie/project.json`, `idx < resolved.synced_root_count`) is
    // authoritative — the real build tool named this exact directory as
    // source, generated or not (`target/generated-sources/annotations`,
    // `build/generated/...`). The generic `target/`/`build/` exclusion
    // heuristic `Vfs::populate_from_walk` applies to everything else exists
    // to keep an *unconfigured* recursive scan from indexing raw build
    // output; it must not override an explicit source root the sync step
    // deliberately reported, or annotation-processor-generated code (real,
    // analyzable source once it exists on disk) never enters the workspace
    // at all — see the "Match/API DSL" false-positive family this exact gap
    // caused (`$Cons`/`$Nil`/`$Developer` unresolved despite the generated
    // file existing and even being listed in `project.json`).
    let mut trusted: FxHashSet<PathBuf> = FxHashSet::default();
    let mut seen = FxHashSet::default();
    // Byte-identical files reached through different source roots are one file
    // analyzed several times. guava's `LocalCache.java` appears four times —
    // once in `guava/src` and three more under `guava-gwt/target/`, because the
    // GWT module republishes the same sources — and every copy is lowered,
    // inferred and reported independently.
    //
    // Keying on content rather than path is what catches that: the paths differ,
    // the work does not. The first path wins, so which copy survives is decided
    // by module and root order, not by filesystem enumeration order.
    let mut by_content: FxHashMap<u64, CopyKeeper> = FxHashMap::default();
    // Deduplication reads each file as indexing will, through the VFS's
    // reader with each root's encoding (REQ-1008).
    let mut copy_keepers: FxHashSet<PathBuf> = FxHashSet::default();
    let mut candidates = BTreeMap::new();
    let mut unread: Vec<PathBuf> = Vec::new();
    // The compilation edge beside each module edge a lost copy adds, so the
    // compilation that lost the file still sees the one that kept it.
    let mut copy_edges: Vec<(vlie_salsa::CompilationId, vlie_salsa::CompilationId)> = Vec::new();
    // ADR-0387: the edges of each module whose edges the project model
    // states. A module that loses a file to an earlier module's copy, by path
    // or by content, still compiles against that file, so it gains an edge to
    // the module that kept it.
    let mut module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>> = modules
        .iter()
        .filter_map(|m| Some((m.id.clone()?, m.deps.clone()?)))
        .collect();
    // Per-compilation edges stated by the project model, before any shared
    // copy adds a module edge, so `shares_copy` never conflates `test` /
    // `archTest` dependencies with `main`.
    let stated_compilation_edges: BTreeMap<
        vlie_salsa::CompilationId,
        Vec<vlie_salsa::CompilationId>,
    > = modules
        .iter()
        .filter(|m| m.deps.is_some())
        .flat_map(|m| {
            let id = m.id.clone();
            m.compilation_deps.iter().filter_map(move |(comp, deps)| {
                Some((
                    vlie_salsa::CompilationId {
                        module: id.clone()?,
                        name: comp.clone(),
                    },
                    deps.clone(),
                ))
            })
        })
        .collect();
    let mut add_edge = |from: &Option<smol_str::SmolStr>, to: Option<&smol_str::SmolStr>| {
        if let (Some(from), Some(to)) = (from, to)
            && from != to
            && let Some(deps) = module_dependencies.get_mut(from)
            && !deps.contains(to)
        {
            deps.push(to.clone());
        }
    };
    // ADR-0570: each module's source path, as logical paths, and the files
    // on it that no compiled root holds.
    let mut source_path_roots = SourcePathRoots::default();
    let mut source_path_files: FxHashSet<PathBuf> = FxHashSet::default();
    let mut order = crate::layout::SourceOrder::default();
    for (idx, module) in modules.iter().enumerate() {
        vlie_common::cancellation::checkpoint();
        // The source path is walked after every module's compiled roots, so
        // a compiled file keeps its path and wins a name it shares with a
        // source path file, and before the catch-all, which would compile
        // what it finds.
        if idx == catch_all_index {
            for module in modules {
                let Some(id) = &module.id else {
                    continue;
                };
                let canonical_of = |entry: &PathBuf| {
                    if overlay.is_some() {
                        Vfs::canonical_path(entry)
                    } else {
                        std::fs::canonicalize(entry).unwrap_or_else(|_| entry.clone())
                    }
                };
                let logical = |entries: &Vec<PathBuf>| -> Vec<smol_str::SmolStr> {
                    entries
                        .iter()
                        .map(|entry| vlie_common::logical_path(&canonical_of(entry)))
                        .collect()
                };
                if let Some(entries) = &module.source_path {
                    source_path_roots
                        .by_module
                        .insert(id.clone(), logical(entries));
                }
                for (name, entries) in &module.compilation_source_paths {
                    source_path_roots.by_compilation.insert(
                        vlie_salsa::CompilationId {
                            module: id.clone(),
                            name: name.clone(),
                        },
                        entries.as_ref().map(logical),
                    );
                }
                for entry in module.source_path_entries() {
                    let canonical = canonical_of(entry);
                    order.push_root(
                        entry.clone(),
                        canonical.clone(),
                        true,
                        true,
                        SourceFilter::default(),
                    );
                    for (path, language) in
                        walk_source_files_with_overlay(&canonical, &mut unread, overlay)
                    {
                        if language != FileLanguage::Java || !seen.insert(path.clone()) {
                            continue;
                        }
                        if let Some(versions) =
                            source_path_target_versions(module, default_versions)
                        {
                            path_versions.insert(path.clone(), versions);
                        }
                        path_modules.insert(path.clone(), id.clone());
                        trusted.insert(path.clone());
                        source_path_files.insert(path.clone());
                        candidates
                            .entry(path.clone())
                            .or_insert_with(|| fingerprint_of(&path));
                        discovered.push((path, language));
                    }
                }
            }
        }
        for root in &module.roots {
            let canonical = if overlay.is_some() {
                Vfs::canonical_path(&root.path)
            } else {
                root.path
                    .canonicalize()
                    .unwrap_or_else(|_| root.path.clone())
            };
            order.push_root(
                root.path.clone(),
                canonical.clone(),
                idx < resolved.synced_root_count,
                false,
                root.filter.clone(),
            );
            for (path, language) in walk_source_files_with_overlay(&canonical, &mut unread, overlay)
            {
                // A file the build's compiler skips belongs to no module of
                // this root, so a later one, the catch-all at the last, takes
                // it as a file outside the default build (REQ-9760).
                if !root.compiles(&canonical, &path) {
                    continue;
                }
                let root_javac = root
                    .compilation
                    .as_deref()
                    .and_then(|name| module.compilation_javac.get(name))
                    .or(module.javac.as_ref());
                let current_compilation = match (&module.id, &root.compilation) {
                    (Some(id), Some(name)) => Some(vlie_salsa::CompilationId {
                        module: id.clone(),
                        name: name.clone(),
                    }),
                    _ => None,
                };
                if seen.contains(&path) {
                    // ADR-0437: another compilation of the same module, or
                    // another synced module sharing the same physical source
                    // root, gets its own compilation view. Trailing convention
                    // modules (`idx >= resolved.synced_root_count`) must not
                    // mint views for files already claimed by a synced module.
                    let cross_module_synced =
                        idx < resolved.synced_root_count && trusted.contains(&path);
                    let view = current_compilation.clone().filter(|c| {
                        path_modules.get(&path) == Some(&c.module) || cross_module_synced
                    });
                    match view {
                        Some(compilation) => {
                            let new = path_compilations.get(&path) != Some(&compilation)
                                && !views
                                    .iter()
                                    .any(|v| v.path == path && v.compilation == compilation);
                            if new {
                                let versions = root_target_versions(module, root, default_versions);
                                let placement = root_module_placement(
                                    module,
                                    root,
                                    root_javac,
                                    &path,
                                    workspace_root,
                                );
                                views.push(FileView {
                                    path: path.clone(),
                                    compilation,
                                    versions,
                                    placement,
                                    classpath_incomplete: module.classpath_incomplete
                                        || root.classpath_incomplete,
                                });
                            }
                        }
                        None => {
                            add_edge(&module.id, path_modules.get(&path));
                            if let (Some(from), Some(to)) =
                                (current_compilation, path_compilations.get(&path))
                            {
                                copy_edges.push((from, to.clone()));
                            }
                        }
                    }
                    continue;
                }
                // Identical files patched into two modules are two classes,
                // so the placement `--patch-module` gives counts too, whether
                // stated on the module or on this root's compilation.
                let patched = module.java_module.clone().or_else(|| {
                    root_javac
                        .and_then(|javac| javac.patched_module(&path, workspace_root))
                        .map(|name| vlie_project::JavaModulePlacement::Patch {
                            name: name.to_string(),
                        })
                });
                // A copy is the same work only where its names mean the same
                // classes: a compilation that compiles against the keeper's
                // compilation anyway (and whose own dependents also reach the
                // keeper), as guava-gwt republishes `:guava`'s sources. A
                // compilation that only shares a test-only edge or exposes the
                // type to dependents that cannot reach the keeper keeps its
                // copy.
                let fingerprint = candidates
                    .entry(path.clone())
                    .or_insert_with(|| fingerprint_of(&path));
                if let Some(keeper) = earlier_copy_owner(
                    fingerprint,
                    &path,
                    patched.as_ref(),
                    &mut by_content,
                    &current_compilation,
                ) && shares_copy(
                    &stated_compilation_edges,
                    &current_compilation,
                    keeper.compilation.as_ref(),
                ) {
                    let owner = keeper.compilation;
                    let owner_module = owner.as_ref().map(|c| &c.module);
                    add_edge(&module.id, owner_module);
                    if let (Some(from), Some(to)) = (current_compilation, owner) {
                        copy_edges.push((from, to));
                    }
                    copy_keepers.insert(keeper.path);
                    continue;
                }
                seen.insert(path.clone());
                // Only a module that actually detected a version (REQ-3311)
                // becomes a per-file override. `module.versions` defaults to
                // `TargetVersions::default()` when nothing was detected — a
                // module with no declared `sourceCompatibility`, or the
                // catch-all — and `LanguageVersions::resolve` prefers an
                // override to the default, so recording one unconditionally
                // for every file made the `.vlie.toml` `[project]` default
                // `apply_language_versions` sets afterward unreachable.
                if let Some(versions) = root_target_versions(module, root, default_versions) {
                    path_versions.insert(path.clone(), versions);
                }
                if let Some(id) = &module.id {
                    path_modules.insert(path.clone(), id.clone());
                    if let Some(compilation) = current_compilation {
                        path_compilations.insert(path.clone(), compilation);
                    }
                }
                if let Some(placement) =
                    root_module_placement(module, root, root_javac, &path, workspace_root)
                {
                    path_placements.insert(path.clone(), placement);
                }
                if module.classpath_incomplete || root.classpath_incomplete {
                    classpath_incomplete.insert(path.clone());
                }
                if idx < resolved.synced_root_count {
                    trusted.insert(path.clone());
                }
                discovered.push((path, language));
            }
        }
    }

    for (from, to) in copy_edges {
        if from.module == to.module {
            continue;
        }
        if let Some(compilation) = resolved
            .modules
            .iter_mut()
            .find(|m| m.id.as_ref() == Some(&from.module))
            .and_then(|m| m.compilations.get_mut(&from.name))
            && !compilation.depends_on.contains(&to)
        {
            compilation.depends_on.push(to);
        }
    }

    let mut layout = SourceLayout::new(
        &resolved.modules,
        &layout::ScanContext {
            workspace_root,
            default_versions,
            synced_root_count: resolved.synced_root_count,
        },
        order,
        candidates,
    );
    // Reading is the scan's costliest part, so it reads only what indexing
    // keeps: a path the build names as source, or one no exclusion covers,
    // within the size limit, since no larger file is interned (REQ-1089).
    let files: Vec<_> = discovered
        .into_iter()
        .filter(|(path, _)| {
            let fits = if let Some(bytes) = overlay.and_then(|overlay| overlay.files.get(path)) {
                bytes.len() as u64 <= reader.max_file_size()
            } else {
                reader.fits(path)
            };
            reader.admits(path, trusted.contains(path)) && fits
        })
        .collect();
    let trusted_roots: Vec<_> = resolved
        .modules
        .iter()
        .take(resolved.synced_root_count)
        .flat_map(|m| m.roots.iter().map(|r| r.path.clone()))
        .chain(
            resolved
                .modules
                .iter()
                .flat_map(|m| m.source_path_entries().into_iter().cloned()),
        )
        .collect();
    let mut reader = reader.clone();
    reader.set_trusted_roots(trusted_roots.iter().cloned());
    layout.record_unread(unread.iter().filter(|path| !reader.prunes(path)).cloned());
    let unread_files: Vec<_> = files
        .iter()
        .filter(|(path, _)| layout.unread_candidate(path))
        .map(|(path, _)| path.clone())
        .collect();
    layout.record_unread(unread_files);
    span.record("file_count", files.len());
    DiscoveredWorkspace {
        scan: WorkspaceScan {
            model_fingerprint: resolved.model_fingerprint,
            workspace_root: workspace_root
                .canonicalize()
                .unwrap_or_else(|_| workspace_root.to_path_buf()),
            workspace_descriptor: resolved.workspace_descriptor,
            synced: resolved.synced_root_count > 0,
            modules: resolved.modules,
            source_roots,
            discovered: Vec::new(),
            seeded: FxHashMap::default(),
            shared_overrides: FxHashMap::default(),
            virtual_paths: overlay
                .map(|overlay| overlay.files.keys().cloned().collect())
                .unwrap_or_default(),
            views,
            path_versions,
            default_versions,
            path_modules,
            path_compilations,
            path_placements,
            classpath_incomplete,
            module_dependencies,
            trusted,
            trusted_roots,
            encodings,
            source_path_roots,
            source_path_files,
            captured: vlie_project::sync::capture::load_captured(workspace_root),
            model_warning: resolved.model_warning,
            layout,
            copy_keepers,
            unread,
            working_set: resolved.working_set,
        },
        files,
    }
}

/// Fills the outside-diagnostics input from a sync's capture, merged with
/// what earlier roots put there (ADR-0592). An entry whose file the
/// workspace doesn't hold, or whose hash doesn't read, is dropped: the
/// capture is the build's output, checked again where it enters.
fn apply_captured<D: Db>(
    db: &mut D,
    vfs: &Vfs,
    captured: vlie_project::sync::capture::CapturedModel,
    remap: &FxHashMap<smol_str::SmolStr, smol_str::SmolStr>,
) {
    let mut entries: Vec<vlie_salsa::ExternalDiagnostic> = db
        .external_diagnostics()
        .map(|e| e.entries(db).to_vec())
        .unwrap_or_default();
    let mut generated_classes: Vec<vlie_salsa::GeneratedClassFile> = db
        .external_diagnostics()
        .map(|e| e.generated_classes(db).to_vec())
        .unwrap_or_default();
    let provenance = smol_str::SmolStr::new(captured.synced_at.as_deref().unwrap_or("unknown"));
    for compilation in captured.compilations {
        let module = compilation.module.map(|m| {
            let id = smol_str::SmolStr::from(m);
            remap.get(&id).cloned().unwrap_or(id)
        });
        // ADR-0605: each class file a processor generated, read from the
        // class output directory that holds it, keyed by its own content.
        for class in &compilation.generated {
            let class_path = format!("{}.class", class.name.replace('.', "/"));
            let file = Path::new(&class.file);
            let root = class
                .name
                .split('.')
                .try_fold(file, |path, _| path.parent());
            let Some(root) = root.filter(|root| root.join(&class_path) == file && file.is_file())
            else {
                continue;
            };
            generated_classes.push(vlie_salsa::GeneratedClassFile {
                module: module.clone(),
                name: smol_str::SmolStr::new(&class.name),
                root: vlie_salsa::JarEntry::new(root.to_path_buf(), compute_file_hash(file)),
                class_path: smol_str::SmolStr::new(class_path),
            });
        }
        for d in compilation.diagnostics {
            let position = match &d.file {
                Some(file) => {
                    let Some(file_id) = vfs.lookup(Path::new(file)) else {
                        continue;
                    };
                    let Some(text_hash) = d
                        .text_hash
                        .as_deref()
                        .and_then(vlie_common::ContentHash::from_hex)
                    else {
                        continue;
                    };
                    Some(vlie_salsa::ExternalPosition {
                        file: file_id,
                        line: d.line,
                        column: d.column,
                        offset_utf16: d.offset,
                        text_hash,
                    })
                }
                None => None,
            };
            entries.push(vlie_salsa::ExternalDiagnostic {
                producer: if d.kotlinc {
                    vlie_salsa::Producer::BuildKotlinc
                } else {
                    vlie_salsa::Producer::BuildJavac {
                        processor: d.processor.map(smol_str::SmolStr::from),
                    }
                },
                key: smol_str::SmolStr::new(&d.key),
                error: d.kind == "ERROR",
                position,
                module: module.clone(),
                message: smol_str::SmolStr::new(&d.message),
                provenance: provenance.clone(),
            });
        }
    }
    let input = vlie_salsa::ExternalDiagnostics::new(db, entries.into(), generated_classes.into());
    db.set_external_diagnostics(input);
}

/// Intern a scan's files into `vfs` and `db` and populate the Salsa
/// [`Workspace`] input, merged with what earlier roots put there.
pub fn apply_workspace_scan<D: Db>(
    db: &mut D,
    vfs: &mut Vfs,
    scan: WorkspaceScan,
) -> BootstrapReport {
    apply_workspace_scan_with_interner(db, vfs, scan, None).0
}

/// Intern a scan's files into `vfs` and `db`, optionally sharing source texts
/// and derived artifacts through `interner_ctx`.
pub(crate) fn apply_workspace_scan_with_interner<D: Db>(
    db: &mut D,
    vfs: &mut Vfs,
    scan: WorkspaceScan,
    mut interner_ctx: Option<(
        &crate::interner::ContentInterner,
        crate::interner::InternerPartition,
        &mut crate::interner::SessionRetention,
    )>,
) -> (
    BootstrapReport,
    FxHashMap<FileId, Arc<crate::interner::InternedFile>>,
) {
    let span = tracing::debug_span!(
        "apply_workspace_scan",
        stage = "workspace_bootstrap",
        root = %scan.workspace_root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let WorkspaceScan {
        model_fingerprint,
        workspace_root,
        workspace_descriptor,
        modules,
        source_roots,
        discovered,
        mut seeded,
        mut shared_overrides,
        virtual_paths,
        views,
        path_versions,
        default_versions,
        path_modules,
        path_compilations,
        path_placements,
        classpath_incomplete,
        module_dependencies,
        synced,
        trusted,
        trusted_roots,
        encodings,
        source_path_roots,
        source_path_files,
        captured,
        model_warning,
        mut layout,
        copy_keepers,
        unread: _,
        working_set,
    } = scan;
    // A file read again later, for a change on disk or a closed editor
    // buffer, decodes as the scan read it (REQ-8268), and one that arrives
    // under a root the build names as source passes the exclusions as the
    // scan's files did.
    vfs.set_source_encodings(encodings);
    vfs.set_trusted_roots(trusted_roots);
    vfs.reserve(discovered.len());
    if let Some(max_preferred) = seeded
        .values()
        .filter_map(|seed| seed.preferred_id)
        .map(FileId::index)
        .max()
    {
        vfs.reserve_ids_up_to(max_preferred.saturating_add(1));
    }
    let mut file_ids: Vec<FileId> = Vec::with_capacity(discovered.len());
    let mut interned_by_id: FxHashMap<FileId, Arc<crate::interner::InternedFile>> =
        FxHashMap::default();
    let mut shared_by_id: FxHashMap<FileId, vlie_salsa::SharedContent> = FxHashMap::default();
    let mut canonical_dirs: FxHashMap<PathBuf, PathBuf> = FxHashMap::default();
    let mut raw_to_id: FxHashMap<PathBuf, FileId> =
        FxHashMap::with_capacity_and_hasher(discovered.len(), Default::default());
    for (path, language, read) in discovered {
        vlie_common::cancellation::checkpoint();
        let read = match read {
            // REQ-1089: a file that grew past the size limit since the walk
            // is never interned.
            Ok(vlie_vfs::DiskRead::TooLarge) => continue,
            Ok(read) => read,
            Err(e) if vlie_vfs::is_confirmed_absent(e.kind()) => continue,
            Err(e) => {
                layout.record_unread([path.clone()]);
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "skipped a file workspace bootstrap couldn't read"
                );
                continue;
            }
        };
        let seed_entry = seeded.remove(&path);
        let (preferred_id, known_canonical, mut entry) = match seed_entry {
            Some(seed) => (seed.preferred_id, seed.known_canonical, Some(seed.interned)),
            None => (None, virtual_paths.contains(&path), None),
        };
        let read = match read {
            vlie_vfs::DiskRead::Loaded {
                content,
                hash,
                mtime,
                undecodable,
            } => {
                let content = if let Some((interner, partition, retention)) = interner_ctx.as_mut()
                {
                    let interned = entry.take().unwrap_or_else(|| {
                        interner.intern(*partition, hash, map_language(language), content)
                    });
                    let shared_text = interned.content();
                    retention.retain(Arc::clone(&interned));
                    entry = Some(interned);
                    shared_text
                } else {
                    content
                };
                vlie_vfs::DiskRead::Loaded {
                    content,
                    hash,
                    mtime,
                    undecodable,
                }
            }
            vlie_vfs::DiskRead::TooLarge => continue,
        };
        let file_id = if known_canonical
            && let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        {
            let canonical_parent = canonical_dirs
                .entry(parent.to_path_buf())
                .or_insert_with(|| Vfs::canonical_path(parent));
            vfs.intern_known_canonical(canonical_parent.join(name), language, preferred_id)
        } else if preferred_id.is_some() {
            vfs.intern_file_with_id(&path, language, preferred_id)
        } else {
            vfs.intern_file(&path, language)
        };
        let shared_override = shared_overrides.remove(&path);
        raw_to_id.insert(path, file_id);
        vfs.install(file_id, read);
        let shared = entry
            .as_ref()
            .map(crate::interner::InternedFile::shared_content)
            .or(shared_override);
        if let Some(shared) = &shared {
            shared_by_id.insert(file_id, shared.clone());
        }
        intern_into_db_with_shared(db, vfs, file_id, shared);
        if let Some(entry) = entry {
            interned_by_id.insert(file_id, entry);
        }
        file_ids.push(file_id);
    }
    let resolve_id =
        |vfs: &Vfs, path: &Path| raw_to_id.get(path).copied().or_else(|| vfs.lookup(path));

    // ADR-0437: one view of a shared file for each further compilation that
    // compiles it, so every query keyed by the view answers for that
    // compilation.
    let existing_compilations: BTreeMap<FileId, vlie_salsa::CompilationId> = db
        .file_compilations()
        .map(|fc| fc.by_file(db).clone())
        .unwrap_or_default();
    let mut reused_views: FxHashSet<FileId> = FxHashSet::default();
    let interned: FxHashSet<FileId> = file_ids.iter().copied().collect();
    let mut view_compilations: Vec<(FileId, vlie_salsa::CompilationId)> = Vec::new();
    let mut view_versions: Vec<(FileId, Option<TargetVersions>)> = Vec::new();
    let mut view_placements: Vec<(FileId, Option<vlie_salsa::ModulePlacement>)> = Vec::new();
    let mut view_incomplete: Vec<(FileId, bool)> = Vec::new();
    for file_view in views {
        vlie_common::cancellation::checkpoint();
        let Some(file) = resolve_id(vfs, &file_view.path).filter(|file| interned.contains(file))
        else {
            continue;
        };
        let view = vfs
            .ids_of(file)
            .into_iter()
            .skip(1)
            .find(|id| {
                existing_compilations.get(id) == Some(&file_view.compilation)
                    && reused_views.insert(*id)
            })
            .unwrap_or_else(|| vfs.add_view(file));
        let shared = interned_by_id
            .get(&file)
            .map(crate::interner::InternedFile::shared_content)
            .or_else(|| shared_by_id.get(&file).cloned());
        if intern_into_db_with_shared(db, vfs, view, shared) {
            file_ids.push(view);
            view_compilations.push((view, file_view.compilation));
            view_versions.push((view, file_view.versions));
            view_placements.push((view, file_view.placement));
            view_incomplete.push((view, file_view.classpath_incomplete));
        }
    }

    let mut keepers: BTreeSet<FileId> = db
        .workspace()
        .map(|w| w.copy_keepers(db).clone())
        .unwrap_or_default();
    keepers.extend(copy_keepers.iter().filter_map(|path| resolve_id(vfs, path)));

    let mut overrides: BTreeMap<FileId, TargetVersions> = db
        .language_versions()
        .map(|lv| lv.overrides(db).clone())
        .unwrap_or_default();
    for &file_id in &file_ids {
        let canonical = vfs.file_path(file_id);
        if let Some(&versions) = path_versions.get(canonical) {
            overrides.insert(file_id, versions);
        }
    }
    for (view, versions) in view_versions {
        match versions {
            Some(v) => {
                overrides.insert(view, v);
            }
            None => {
                overrides.remove(&view);
            }
        }
    }

    let mut assignments: BTreeMap<FileId, smol_str::SmolStr> = db
        .module_assignments()
        .map(|ma| ma.by_file(db).clone())
        .unwrap_or_default();
    let mut root_modules: FxHashMap<FileId, Option<smol_str::SmolStr>> = file_ids
        .iter()
        .copied()
        .map(|file_id| (file_id, None))
        .collect();
    for (path, id) in &path_modules {
        if let Some(file_id) = resolve_id(vfs, path) {
            assignments.insert(file_id, id.clone());
            root_modules.insert(file_id, Some(id.clone()));
        }
    }
    for (view, compilation) in &view_compilations {
        assignments.insert(*view, compilation.module.clone());
        root_modules.insert(*view, Some(compilation.module.clone()));
    }

    let mut by_file: BTreeMap<FileId, vlie_salsa::CompilationId> = db
        .file_compilations()
        .map(|fc| fc.by_file(db).clone())
        .unwrap_or_default();
    for (path, id) in &path_compilations {
        if let Some(file_id) = resolve_id(vfs, path) {
            by_file.insert(file_id, id.clone());
        }
    }
    by_file.extend(view_compilations);

    let scanned: FxHashSet<FileId> = file_ids.iter().copied().collect();
    let view_ids: FxHashSet<FileId> = view_incomplete.iter().map(|(id, _)| *id).collect();
    let mut incomplete: BTreeSet<FileId> = db
        .classpath_completeness()
        .map(|cc| cc.incomplete(db).clone())
        .unwrap_or_default();
    incomplete.retain(|id| !scanned.contains(id));
    for &file_id in &file_ids {
        if view_ids.contains(&file_id) {
            continue;
        }
        let canonical = vfs.file_path(file_id);
        if classpath_incomplete.contains(canonical) {
            incomplete.insert(file_id);
        }
    }
    for (view, is_incomplete) in view_incomplete {
        if is_incomplete {
            incomplete.insert(view);
        }
    }

    let mut unbuilt: BTreeSet<FileId> = db
        .default_build()
        .map(|build| build.unbuilt(db).clone())
        .unwrap_or_default();
    unbuilt.retain(|id| !scanned.contains(id));
    if synced {
        unbuilt.extend(
            file_ids
                .iter()
                .copied()
                .filter(|&id| !trusted.contains(vfs.file_path(id))),
        );
    }

    let mut placements: BTreeMap<FileId, vlie_salsa::ModulePlacement> = db
        .module_placements()
        .map(|p| p.by_file(db).clone())
        .unwrap_or_default();
    for (path, placement) in path_placements {
        if let Some(file_id) = resolve_id(vfs, &path) {
            placements.insert(file_id, placement);
        }
    }
    for (view, placement) in view_placements {
        match placement {
            Some(p) => {
                placements.insert(view, p);
            }
            None => {
                placements.remove(&view);
            }
        }
    }

    let mut on_source_path: BTreeSet<FileId> = db
        .source_paths()
        .map(|p| p.files(db).clone())
        .unwrap_or_default();
    on_source_path.retain(|id| !scanned.contains(id));
    on_source_path.extend(
        source_path_files
            .iter()
            .filter_map(|path| resolve_id(vfs, path))
            .filter(|id| scanned.contains(id)),
    );

    install_workspace_inputs(
        db,
        vfs,
        WorkspaceInputs {
            workspace_root: &workspace_root,
            workspace_descriptor,
            modules: &modules,
            file_ids: &file_ids,
            keepers,
            overrides,
            default_versions,
            assignments,
            module_dependencies,
            by_file,
            incomplete,
            unbuilt,
            placements,
            source_path_roots,
            on_source_path,
            captured,
        },
    );

    span.record("file_count", file_ids.len());
    (
        BootstrapReport {
            model_fingerprint,
            source_roots,
            files_indexed: file_ids,
            model_warning,
            layout,
            working_set,
            file_modules: RootModules::from_map(root_modules),
        },
        interned_by_id,
    )
}

/// Workspace-level Salsa inputs installed by both full scans and fast sibling
/// attaches so both paths maintain one single source of truth.
pub(crate) struct WorkspaceInputs<'a> {
    pub(crate) workspace_root: &'a Path,
    pub(crate) workspace_descriptor: Option<PathBuf>,
    pub(crate) modules: &'a [ModuleRoots],
    pub(crate) file_ids: &'a [FileId],
    pub(crate) keepers: BTreeSet<FileId>,
    pub(crate) overrides: BTreeMap<FileId, TargetVersions>,
    pub(crate) default_versions: TargetVersions,
    pub(crate) assignments: BTreeMap<FileId, smol_str::SmolStr>,
    pub(crate) module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>>,
    pub(crate) by_file: BTreeMap<FileId, vlie_salsa::CompilationId>,
    pub(crate) incomplete: BTreeSet<FileId>,
    pub(crate) unbuilt: BTreeSet<FileId>,
    pub(crate) placements: BTreeMap<FileId, vlie_salsa::ModulePlacement>,
    pub(crate) source_path_roots: SourcePathRoots,
    pub(crate) on_source_path: BTreeSet<FileId>,
    pub(crate) captured: Option<vlie_project::sync::capture::CapturedModel>,
}

pub(crate) fn install_workspace_inputs<D: Db>(db: &mut D, vfs: &Vfs, inputs: WorkspaceInputs<'_>) {
    let WorkspaceInputs {
        workspace_root,
        workspace_descriptor,
        modules,
        file_ids,
        keepers,
        overrides,
        default_versions,
        mut assignments,
        module_dependencies,
        mut by_file,
        incomplete,
        unbuilt,
        placements,
        mut source_path_roots,
        on_source_path,
        captured,
    } = inputs;

    let root_id = vlie_common::logical_path(workspace_root);
    // Disambiguate module IDs that collide with modules already installed by
    // another workspace root so each root retains independent compiler
    // options, build descriptors, compilations, and working-set filtering
    // regardless of workspace-folder installation order (`REQ-9907`).
    let has_other_root = db
        .module_assignments()
        .is_some_and(|ma| ma.workspace_roots(db).iter().any(|root| *root != root_id));
    let mut remap: FxHashMap<smol_str::SmolStr, smol_str::SmolStr> = FxHashMap::default();
    if has_other_root {
        let mut existing_ids: FxHashSet<smol_str::SmolStr> = FxHashSet::default();
        if let Some(opts) = db.compiler_options() {
            existing_ids.extend(opts.by_module(db).keys().cloned());
            existing_ids.extend(opts.descriptors(db).keys().cloned());
        }
        if let Some(fc) = db.file_compilations() {
            existing_ids.extend(fc.compilations(db).keys().map(|c| c.module.clone()));
        }
        if let Some(ma) = db.module_assignments() {
            existing_ids.extend(ma.dependencies(db).keys().cloned());
        }
        for module in modules {
            if let Some(id) = &module.id
                && existing_ids.contains(id)
            {
                let qualified = smol_str::format_smolstr!("{root_id}\0{id}");
                remap.insert(id.clone(), qualified);
            }
        }
    }
    let map_id = |id: &smol_str::SmolStr| remap.get(id).cloned().unwrap_or_else(|| id.clone());
    if !remap.is_empty() {
        let root_files: FxHashSet<FileId> = file_ids.iter().copied().collect();
        for (file, module) in &mut assignments {
            if root_files.contains(file)
                && let Some(qualified) = remap.get(module)
            {
                *module = qualified.clone();
            }
        }
        for (file, comp) in &mut by_file {
            if root_files.contains(file)
                && let Some(qualified) = remap.get(&comp.module)
            {
                comp.module = qualified.clone();
            }
        }
    }
    let module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>> =
        if remap.is_empty() {
            module_dependencies
        } else {
            module_dependencies
                .into_iter()
                .map(|(k, deps)| (map_id(&k), deps.iter().map(&map_id).collect()))
                .collect()
        };
    source_path_roots.qualify(&remap);

    let existing = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    let all_files: Arc<[FileId]> = if existing.is_empty() {
        Arc::from(file_ids)
    } else {
        // Deduplicate keeping first-seen order: when two files declare the same
        // type, the earlier one wins, so the order must not change between runs.
        let mut listed = FxHashSet::default();
        existing
            .into_iter()
            .chain(file_ids.iter().copied())
            .filter(|&id| listed.insert(id))
            .collect()
    };
    let workspace = Workspace::builder(all_files).copy_keepers(keepers).new(db);
    db.set_workspace(workspace);

    let detected = default_versions.java_compiler;
    let default_versions = TargetVersions {
        java_compiler: detected.max(default_versions.java),
        ..default_versions
    };
    let language_versions = LanguageVersions::builder(overrides, default_versions)
        .detected_compiler(Some(detected))
        .new(db);
    db.set_language_versions(language_versions);

    let mut declared_modules: BTreeMap<smol_str::SmolStr, smol_str::SmolStr> = db
        .module_assignments()
        .map(|ma| ma.declared_modules(db).clone())
        .unwrap_or_default();
    for module in modules {
        if let (Some(id), Some(name)) = (&module.id, &module.declared_java_module) {
            declared_modules.insert(map_id(id), name.clone());
        }
    }
    let mut dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>> = db
        .module_assignments()
        .map(|ma| ma.dependencies(db).clone())
        .unwrap_or_default();
    dependencies.extend(module_dependencies);
    let mut generated = db
        .module_assignments()
        .map(|ma| ma.generated_roots(db).clone())
        .unwrap_or_default();
    for root in modules
        .iter()
        .flat_map(|m| &m.roots)
        .filter(|r| r.generated)
    {
        let path = root
            .path
            .canonicalize()
            .unwrap_or_else(|_| root.path.clone());
        generated.insert(vlie_common::logical_path(&path));
    }
    let mut workspace_roots = db
        .module_assignments()
        .map(|ma| ma.workspace_roots(db).clone())
        .unwrap_or_default();
    workspace_roots.insert(vlie_common::logical_path(workspace_root));
    let module_assignments = vlie_salsa::ModuleAssignments::new(db, assignments, dependencies);
    module_assignments
        .set_workspace_roots(db)
        .to(workspace_roots);
    if !generated.is_empty() {
        module_assignments.set_generated_roots(db).to(generated);
    }
    if !declared_modules.is_empty() {
        module_assignments
            .set_declared_modules(db)
            .to(declared_modules);
    }
    db.set_module_assignments(module_assignments);

    let (mut compilations, mut tests, mut jar_releases) = db
        .file_compilations()
        .map(|fc| {
            (
                fc.compilations(db).clone(),
                fc.tests(db).clone(),
                fc.jar_releases(db).clone(),
            )
        })
        .unwrap_or_default();
    let (
        mut options,
        mut compilation_options,
        mut descriptors,
        mut unpinned_modules,
        mut unpinned_compilations,
        mut module_names,
    ) = db
        .compiler_options()
        .map(|o| {
            (
                o.by_module(db).clone(),
                o.by_compilation(db).clone(),
                o.descriptors(db).clone(),
                o.unpinned_modules(db).clone(),
                o.unpinned_compilations(db).clone(),
                o.module_names(db).clone(),
            )
        })
        .unwrap_or_default();
    for (raw, qualified) in &remap {
        module_names.insert(qualified.clone(), raw.clone());
    }
    descriptors.remove(&root_id);
    for module in modules {
        let mapped = module.id.as_ref().map(&map_id);
        if let (Some(id), Some(javac)) = (&mapped, &module.javac) {
            options.insert(id.clone(), Arc::clone(javac));
        }
        if let Some(id) = &mapped {
            compilation_options.retain(|c: &vlie_salsa::CompilationId, _| &c.module != id);
            unpinned_modules.remove(id);
            if module.unpinned_module {
                unpinned_modules.insert(id.clone());
            }
            for (name, compilation) in &module.compilations {
                let key = vlie_salsa::CompilationId {
                    module: id.clone(),
                    name: name.clone(),
                };
                if module.unpinned.contains(name) {
                    unpinned_compilations.insert(key.clone());
                } else {
                    unpinned_compilations.remove(&key);
                }
                if let Some(&release) = module.jar_releases.get(name) {
                    jar_releases.insert(key.clone(), release);
                }
                if module.tests.contains(name) {
                    tests.insert(key.clone());
                } else {
                    tests.remove(&key);
                }
                let mut compilation = compilation.clone();
                if !remap.is_empty() {
                    for dep in &mut compilation.depends_on {
                        if let Some(qualified) = remap.get(&dep.module) {
                            dep.module = qualified.clone();
                        }
                    }
                }
                compilations.insert(key, compilation);
            }
            for (name, javac) in &module.compilation_javac {
                let compilation = vlie_salsa::CompilationId {
                    module: id.clone(),
                    name: name.clone(),
                };
                compilation_options.insert(compilation, Arc::clone(javac));
            }
        }
        if let (Some(id), Some(descriptor)) = (&mapped, &module.descriptor) {
            descriptors.insert(id.clone(), descriptor.clone());
        }
    }
    if let Some(descriptor) = workspace_descriptor {
        descriptors.insert(root_id, descriptor);
    }
    let processor_archives =
        processor_archives(options.values().chain(compilation_options.values()));
    let compiler_options = vlie_salsa::CompilerOptions::builder(
        options,
        compilation_options,
        Arc::default(),
        descriptors,
        processor_archives,
    )
    .unpinned_compilations(unpinned_compilations)
    .unpinned_modules(unpinned_modules)
    .module_names(module_names)
    .new(db);
    db.set_compiler_options(compiler_options);
    if let Some(captured) = captured {
        apply_captured(db, vfs, captured, &remap);
    }
    let file_compilations = vlie_salsa::FileCompilations::builder(by_file, compilations)
        .tests(tests)
        .jar_releases(jar_releases)
        .new(db);
    db.set_file_compilations(file_compilations);

    let classpath_completeness = ClasspathCompleteness::new(db, incomplete);
    db.set_classpath_completeness(classpath_completeness);

    let default_build = vlie_salsa::DefaultBuild::new(db, unbuilt);
    db.set_default_build(default_build);

    let module_placements = vlie_salsa::ModulePlacements::new(db, placements);
    db.set_module_placements(module_placements);

    let (mut by_module, default_entries, mut by_compilation) = db
        .source_paths()
        .map(|p| {
            (
                p.by_module(db).clone(),
                p.default(db).clone(),
                p.by_compilation(db).clone(),
            )
        })
        .unwrap_or_default();
    by_compilation.retain(|c: &vlie_salsa::CompilationId, _| {
        modules
            .iter()
            .all(|m| m.id.as_ref().map(&map_id).as_ref() != Some(&c.module))
    });
    by_module.extend(source_path_roots.by_module);
    by_compilation.extend(source_path_roots.by_compilation);
    let source_paths = vlie_salsa::SourcePaths::builder(by_module, default_entries, on_source_path)
        .by_compilation(by_compilation)
        .new(db);
    db.set_source_paths(source_paths);

    db.set_availability(vlie_salsa::AvailabilityLevel::FullyParsed);
}

/// Detect the JDK and Kotlin stdlib, and load project dependency JARs, then
/// register them as the Salsa [`ClasspathInput`] so that `workspace_type_index`
/// can include bytecode types.
///
/// Safe to call even when no JDK/stdlib is found (classpath will contain only dep
/// JARs) or when `.vlie/project.json` is absent (classpath will contain only the
/// JDK/stdlib). Sets availability to [`vlie_salsa::AvailabilityLevel::FullSemantic`],
/// and returns each warning the scan raised: a toolchain JDK whose platform it
/// couldn't read (REQ-9471), or a dependency archive it couldn't resolve.
#[must_use = "report every ClasspathWarning where the user reads warnings (REQ-8661)"]
pub fn bootstrap_classpath<D: Db>(db: &mut D, workspace_root: &Path) -> Vec<ClasspathWarning> {
    bootstrap_classpath_roots(db, std::slice::from_ref(&workspace_root.to_path_buf()))
}

/// [`bootstrap_classpath`] for a workspace of several roots: one classpath
/// holding the JDK, the Kotlin stdlib and every root's dependency JARs,
/// each JAR once, in root order.
///
/// The classpath is one input for the whole database, so indexing roots one
/// at a time would leave only the last root's dependencies on it.
#[must_use = "report every ClasspathWarning where the user reads warnings (REQ-8661)"]
pub fn bootstrap_classpath_roots<D: Db>(
    db: &mut D,
    workspace_roots: &[PathBuf],
) -> Vec<ClasspathWarning> {
    apply_classpath(db, scan_classpath(workspace_roots))
}

/// The classpath scanning the workspace roots found, each archive hashed,
/// before it becomes the database's input. Hashing every archive is the
/// costly part, so the language server scans on a background job
/// (ADR-0457).
#[must_use = "pass to apply_classpath and report every ClasspathWarning (REQ-8661)"]
pub struct ClasspathScan(Vec<JarEntry>, Vec<ClasspathWarning>);

impl ClasspathScan {
    /// The scan of `jars`, with the library caches brought in line with
    /// them: the shared cache records the content each path holds and drops
    /// replaced content no path holds any more, and each root's project
    /// cache keeps only the scanned content (REQ-1155). This waits for the
    /// caches' cross-process write lock, so it runs where the scan runs,
    /// never on a thread that answers requests (REQ-6049).
    fn reconciled(
        jars: Vec<JarEntry>,
        warnings: Vec<ClasspathWarning>,
        workspace_roots: &[PathBuf],
        shared_cache_dir: &Path,
    ) -> Self {
        if let Err(error) = vlie_stubs::record_archives(shared_cache_dir, &jars) {
            tracing::warn!(%error, "shared classpath cache unavailable");
        }
        let valid: Vec<_> = jars.iter().map(|j| j.hash).collect();
        for root in workspace_roots {
            if let Err(error) = vlie_stubs::invalidate_stale_cache(
                &vlie_stubs::default_cache_dir(Some(root)),
                &valid,
            ) {
                tracing::warn!(%error, "project classpath cache unavailable");
            }
        }
        Self(jars, warnings)
    }
}

/// Set the scanned classpath as the one [`ClasspathInput`], and return each
/// warning the scan raised, for the caller to report where its user reads
/// warnings.
#[must_use = "report every ClasspathWarning where the user reads warnings (REQ-8661)"]
pub fn apply_classpath<D: Db>(db: &mut D, scan: ClasspathScan) -> Vec<ClasspathWarning> {
    let jars_arc: Arc<[JarEntry]> = Arc::from(scan.0);
    let classpath = ClasspathInput::new(db, jars_arc);
    db.set_classpath(classpath);
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    scan.1
}

/// Find the JDK view, the Kotlin stdlib and every root's dependency
/// archives, and hash each, touching no database.
pub fn scan_classpath(workspace_roots: &[PathBuf]) -> ClasspathScan {
    // The library cache opens here, outside every query, so the queries
    // reading the classpath's stubs and indexes read it from their first
    // call and never open the store themselves (REQ-3114).
    vlie_stubs::open_stub_cache();
    let mut jars: Vec<JarEntry> = Vec::new();
    let mut warnings: Vec<ClasspathWarning> = Vec::new();
    let mut seen_toolchains: FxHashSet<PathBuf> = FxHashSet::default();
    let mut seen_unresolved: FxHashSet<vlie_project::UnresolvedArchive> = FxHashSet::default();
    // A model that doesn't load gives no classpath; `synced_model` warns of
    // it once, as the load falls back to convention detection.
    let configs: Vec<(&PathBuf, vlie_project::ProjectConfig)> = workspace_roots
        .iter()
        .filter_map(|root| Some((root, vlie_project::load_project_config(root).ok()??)))
        .collect();
    // The classpath is one input, so it holds one JDK view: the release of
    // the first root that has a project model.
    let release = configs
        .first()
        .and_then(|(_, config)| jdk_view_release(config));

    // JDK: its `ct.sym` view at the release every Java module compiles with,
    // as `javac --release` reads it, else the runtime image (jimage or rt.jar).
    if let Some((path, view_release)) = platform_view(release) {
        let companions = vlie_stubs::jdk_boot_companion_jars(&path);
        let hash = compute_file_hash(&path);
        jars.push(match view_release {
            Some(release) => JarEntry::at_release(path, hash, release),
            None => JarEntry::new(path, hash),
        });
        for companion in companions {
            push_jdk_companion(&mut jars, companion);
        }
    }
    // `ct.sym` at each other release a compilation's `--release` names, and
    // the runtime image of each other JDK a compilation's toolchain compiles
    // against, each of which only its compilations read (REQ-9985,
    // ADR-0571, ADR-0645).
    let host = detected_compiler();
    let host_platform =
        platform_view(None).map(|(path, release)| vlie_salsa::PlatformArchive { path, release });
    let mut releases: FxHashMap<PathBuf, BTreeSet<u16>> = FxHashMap::default();
    let mut patches = Vec::new();
    for (root, config) in &configs {
        vlie_common::cancellation::checkpoint();
        for module in &config.modules {
            let module_dir = root.join(module.path.as_deref().unwrap_or(""));
            let module_archives = module.module_archives(config);
            for compilation in module.effective_compilations() {
                let comp_args = compilation
                    .java_compiler_args
                    .as_ref()
                    .or(module.compiler.as_ref().map(|c| &c.java_compiler_args));
                let options = comp_args
                    .map(|args| vlie_salsa::JavacOptions::parse(args))
                    .unwrap_or_default();
                let preview = options.enable_preview;
                let view = jar_release(module, &compilation, host);
                for path in module
                    .compilation_archives(config, &compilation)
                    .into_iter()
                    .chain(module_path_archives(&module_archives, &options.module_path))
                {
                    releases.entry(path).or_default().insert(view);
                }
                for patch in patch_archives(&options, &module_dir) {
                    releases.entry(patch.path.clone()).or_default().insert(view);
                    patches.push(patch.path);
                }
                let (java_platform, java_unreadable) = java_compilation_platform(
                    module,
                    &compilation,
                    preview,
                    host,
                    host_platform.as_ref(),
                    &mut |release, java_home| {
                        release_ct_sym(release.into(), java_home).map(|path| {
                            vlie_salsa::PlatformArchive {
                                path,
                                release: Some(release.into()),
                            }
                        })
                    },
                );
                if let Some(warning) = java_unreadable
                    && seen_toolchains.insert(warning.home.clone())
                {
                    warnings.push(ClasspathWarning::UnreadableToolchain(warning));
                }
                if let Some(platform) = java_platform {
                    push_platform_archive(&mut jars, platform);
                }
                let kotlin_jdk_release = compilation
                    .kotlin_compiler_args
                    .as_ref()
                    .or_else(|| module.compiler.as_ref().map(|c| &c.kotlin_compiler_args))
                    .and_then(|args| vlie_salsa::KotlincOptions::parse(args).jdk_release);
                let (kotlin_platform, kotlin_unreadable) = kotlin_compilation_platform(
                    module,
                    &compilation,
                    kotlin_jdk_release,
                    host_platform.as_ref(),
                );
                if let Some(warning) = kotlin_unreadable
                    && seen_toolchains.insert(warning.home.clone())
                {
                    warnings.push(ClasspathWarning::UnreadableToolchain(warning));
                }
                if let Some(platform) = kotlin_platform {
                    push_platform_archive(&mut jars, platform);
                }
            }
        }
    }

    // One pool entry per physical dependency, except for JEP 238 archives
    // whose class entries depend on the referencing compilation's release.
    let mut listed: FxHashSet<PathBuf> = jars.iter().map(|jar| jar.path.clone()).collect();
    let mut add_archive = |path: PathBuf, hash, sources: Option<PathBuf>| {
        // A composite metadata archive is read one source set at a time,
        // each its own entry, as the compilations that read it choose.
        if let Some(composite) = vlie_stubs::CompositeArchive::open(&path) {
            for source_set in composite.source_sets {
                jars.push(
                    JarEntry::source_set_of(path.clone(), hash, source_set)
                        .with_sources(sources.clone()),
                );
            }
        } else if vlie_stubs::is_multi_release_jar(&path) {
            let views = releases
                .remove(&path)
                .unwrap_or_else(|| BTreeSet::from([u16::from(host.0)]));
            for release in views {
                jars.push(
                    JarEntry::at_release(path.clone(), hash, release).with_sources(sources.clone()),
                );
            }
        } else {
            jars.push(JarEntry::new(path, hash).with_sources(sources));
        }
    };
    // The fallback Kotlin stdlib can itself be a multi-release dependency.
    if let Some(path) = vlie_stubs::detect_kotlin_stdlib()
        && listed.insert(path.clone())
    {
        let hash = compute_file_hash(&path);
        add_archive(path, hash, None);
    }
    for (_, config) in &configs {
        vlie_common::cancellation::checkpoint();
        let resolved = vlie_project::resolve_classpath(config);
        for unresolved in resolved.unresolved {
            if !seen_unresolved.contains(&unresolved) {
                seen_unresolved.insert(unresolved.clone());
                warnings.push(ClasspathWarning::UnresolvedArchive(unresolved));
            }
        }
        for jar in resolved.jars {
            if listed.insert(jar.path.clone()) {
                add_archive(jar.path, jar.hash, jar.source_path);
            }
        }
    }
    for patch in patches {
        if listed.insert(patch.clone()) {
            let hash = compute_file_hash(&patch);
            add_archive(patch, hash, None);
        }
    }
    ClasspathScan::reconciled(
        jars,
        warnings,
        workspace_roots,
        &vlie_stubs::default_cache_dir(None),
    )
}

/// The javac options `args` state for a compilation of the build module in
/// `module_dir`, where the build runs javac, with each processor path entry
/// read against it as javac's class loader reads a relative one, and the
/// path elements javac doesn't find there.
fn parse_javac(args: &[String], module_dir: &Path) -> vlie_salsa::JavacOptions {
    let mut javac = vlie_salsa::JavacOptions::parse(args);
    javac.find_missing_path_elements(module_dir);
    javac.resolve_paths(module_dir);
    javac
}

/// The fingerprinted archives every processor path of `options` names, each
/// once, leaving out an entry that doesn't exist.
pub(crate) fn processor_archives<'a>(
    options: impl IntoIterator<Item = &'a Arc<vlie_salsa::JavacOptions>>,
) -> Arc<[vlie_salsa::JarEntry]> {
    let mut seen = FxHashSet::default();
    options
        .into_iter()
        .flat_map(|javac| javac.processor_path.iter().flatten())
        .filter(|path| path.exists() && seen.insert(path.to_path_buf()))
        .map(|path| vlie_salsa::JarEntry::new(path.clone(), compute_file_hash(path)))
        .collect()
}

/// `javac` with the `--system` the compilations on `platforms` compile with
/// when each reads the platform of a toolchain JDK other than the workspace's
/// (REQ-9985): Java 25's javac compiles against another JDK's modules only
/// through `--system`, as the conformance oracle runs such a build
/// (REQ-7063), so `Arguments.validate` gives no `source.no.system.modules.path`
/// for it. Options that name a `--system` of their own keep it.
fn toolchain_system<'a>(
    mut javac: vlie_salsa::JavacOptions,
    platforms: impl IntoIterator<Item = Option<&'a vlie_salsa::PlatformArchive>>,
    workspace_platform: Option<&vlie_salsa::PlatformArchive>,
) -> vlie_salsa::JavacOptions {
    if javac.system.is_some() {
        return javac;
    }
    let mut platforms = platforms.into_iter();
    let Some(Some(first)) = platforms.next() else {
        return javac;
    };
    // `ct.sym` at a release is `--release`'s view, never a `--system`.
    if first.release.is_none()
        && Some(first) != workspace_platform
        && platforms.all(|p| p == Some(first))
    {
        javac.system = Some(smol_str::SmolStr::new(first.path.to_string_lossy()));
    }
    javac
}

/// The `ct.sym` serving `--release` at `release`: the detected JDK's first so
/// every compilation at the same release shares one archive, or the toolchain
/// JDK's own `ct.sym` when the detected JDK does not hold `release` (for
/// example `--release 26` on a JDK 27 toolchain).
fn release_ct_sym(release: u16, java_home: Option<&str>) -> Option<PathBuf> {
    if let Some((view, Some(_))) = platform_view(Some(release)) {
        return Some(view);
    }
    let home = Path::new(java_home?);
    let image = vlie_stubs::jdk_at(home).path()?.to_path_buf();
    vlie_stubs::jdk_release_view(&image, release)
}

/// The workspace's JDK view: the detected JDK's `ct.sym` at `release`, as
/// `javac --release` reads it, with that release, or else its runtime image
/// (jimage or rt.jar).
fn platform_view(release: Option<u16>) -> Option<(PathBuf, Option<u16>)> {
    let jdk = vlie_stubs::detect_jdk();
    let image = jdk.path()?;
    let view = release
        .and_then(|release| Some((vlie_stubs::jdk_release_view(image, release)?, Some(release))));
    Some(view.unwrap_or_else(|| (image.to_path_buf(), None)))
}

/// Why the classpath a scan found falls short of the one the project model
/// names, each for the caller to report: the CLI on stderr, the language
/// server in its client's log.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ClasspathWarning {
    /// A toolchain JDK whose platform can't be read, so its compilations
    /// read the detected JDK's (REQ-9471).
    UnreadableToolchain(UnreadableToolchain),
    /// A dependency archive the model names that isn't on the classpath.
    UnresolvedArchive(vlie_project::UnresolvedArchive),
}

impl std::fmt::Display for ClasspathWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnreadableToolchain(toolchain) => toolchain.fmt(f),
            Self::UnresolvedArchive(archive) => archive.fmt(f),
        }
    }
}

/// A toolchain JDK whose platform Vlie can't read, so the compilations on
/// it read the detected JDK's instead (REQ-9471).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UnreadableToolchain {
    /// The JDK's home, as the project model names it.
    pub home: PathBuf,
    /// Why its platform can't be read, with each cause.
    pub reason: String,
}

impl std::fmt::Display for UnreadableToolchain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the toolchain JDK at {} can't be read ({}), so its compilations read the detected JDK's platform",
            self.home.display(),
            self.reason
        )
    }
}

/// The JDK platform a JVM compilation's Java sources read, and any warning
/// from an unreadable toolchain JDK.
///
/// A compilation with `--release` reads `ct.sym` at that release unless
/// `--enable-preview` targets the compiling JDK itself, in which case javac
/// reads that JDK's runtime image. An unrestricted compilation (no
/// `--release`) reads its toolchain JDK's runtime image, or the detected
/// host JDK's full runtime image (`host_platform`) when `java_home` is
/// unset, matches the detected JDK's feature version, or has no readable
/// `release` file. Both `scan_classpath` and `synced_modules` call this
/// function so the archive assigned to `Compilation::platform` is always
/// present in the classpath pool.
fn java_compilation_platform(
    module: &vlie_project::ModuleConfig,
    compilation: &vlie_project::CompilationConfig,
    preview: bool,
    host: vlie_common::JavaVersion,
    host_platform: Option<&vlie_salsa::PlatformArchive>,
    release_view: &mut impl FnMut(u8, Option<&str>) -> Option<vlie_salsa::PlatformArchive>,
) -> (
    Option<vlie_salsa::PlatformArchive>,
    Option<UnreadableToolchain>,
) {
    if !compilation.target_platform.uses_jvm() {
        return (None, None);
    }
    let release = module.release_of(compilation).filter(|&release| {
        let compiler = compilation
            .java_home
            .as_deref()
            .and_then(toolchain_compiler)
            .unwrap_or(host);
        !(preview && compiler.0 == release)
    });
    if let Some(release) = release
        && let Some(view) = release_view(release, compilation.java_home.as_deref())
    {
        return (Some(view), None);
    }
    if let Some(home) = module
        .platform_home(compilation)
        .or(compilation.java_home.as_deref())
    {
        let (platform, unreadable) =
            toolchain_platform(Path::new(home), module.source_of(compilation));
        return (platform.or_else(|| host_platform.cloned()), unreadable);
    }
    (host_platform.cloned(), None)
}

/// Add `platform` and any JDK 8 boot companions beside it to `jars`,
/// reusing an already-computed hash when `jars` holds the same file at
/// another release.
fn push_platform_archive(jars: &mut Vec<JarEntry>, platform: vlie_salsa::PlatformArchive) {
    let companions = vlie_stubs::jdk_boot_companion_jars(&platform.path);
    if !jars
        .iter()
        .any(|jar| jar.path == platform.path && jar.release == platform.release)
    {
        let hash = jars
            .iter()
            .find(|jar| jar.path == platform.path)
            .map_or_else(|| compute_file_hash(&platform.path), |jar| jar.hash);
        jars.push(match platform.release {
            Some(release) => JarEntry::at_release(platform.path, hash, release),
            None => JarEntry::new(platform.path, hash),
        });
    }
    for companion in companions {
        push_jdk_companion(jars, companion);
    }
}

/// The JDK platform a JVM compilation's Kotlin sources read, when the
/// compilation has Kotlin sources or Kotlin compiler options, and any warning
/// from an unreadable toolchain JDK.
///
/// Kotlinc restricts the JDK API surface only when `-Xjdk-release` is passed;
/// otherwise it compiles against its toolchain JDK (or the detected host JDK's
/// runtime image when `java_home` is unset, matches the host, or has no
/// readable `release` file). Both `scan_classpath` and `synced_modules` call
/// this function so the archive assigned to `Compilation::kotlin_platform` is
/// always present in the classpath pool.
fn kotlin_compilation_platform(
    module: &vlie_project::ModuleConfig,
    compilation: &vlie_project::CompilationConfig,
    kotlin_jdk_release: Option<u8>,
    host_platform: Option<&vlie_salsa::PlatformArchive>,
) -> (
    Option<vlie_salsa::PlatformArchive>,
    Option<UnreadableToolchain>,
) {
    let has_kotlin = compilation.target_platform.uses_jvm()
        && (compilation.kotlin_compiler_args.is_some()
            || module.source_roots.iter().any(|r| {
                r.language.as_deref() == Some("kotlin")
                    && compilation.source_roots.contains(&r.path)
            }));
    if !has_kotlin {
        return (None, None);
    }
    if let Some(release) = kotlin_jdk_release
        && let Some(path) = release_ct_sym(release.into(), compilation.java_home.as_deref())
    {
        return (
            Some(vlie_salsa::PlatformArchive {
                path,
                release: Some(release.into()),
            }),
            None,
        );
    }
    if let Some(home) = compilation.java_home.as_deref() {
        let (platform, unreadable) = toolchain_platform(Path::new(home), None);
        return (platform.or_else(|| host_platform.cloned()), unreadable);
    }
    (host_platform.cloned(), None)
}

/// The platform a compilation on the toolchain JDK at `home` reads,
/// compiling at `level`, or `None` where the workspace's view serves it,
/// and the warning to report where the JDK's own platform can't be read.
///
/// The JDK's runtime image serves where its feature version differs from
/// the detected JDK's: one of the same version serves the same API, so the
/// workspace's view stands in for it and its classes are read once
/// (REQ-9985). Where the image can't be read, the detected JDK's view at
/// `level` serves, as `platform_view` gives it (REQ-9471).
fn toolchain_platform(
    home: &Path,
    level: Option<u8>,
) -> (
    Option<vlie_salsa::PlatformArchive>,
    Option<UnreadableToolchain>,
) {
    let Some(path) = toolchain_image(home) else {
        return (None, None);
    };
    let source = vlie_stubs::jdk_at(home);
    match vlie_stubs::check_jdk_readable(&source) {
        Ok(()) => (
            Some(vlie_salsa::PlatformArchive {
                path,
                release: None,
            }),
            None,
        ),
        Err(error) => {
            let chain: Vec<String> =
                std::iter::successors(Some(&error as &dyn std::error::Error), |e| e.source())
                    .map(ToString::to_string)
                    .collect();
            let reason = chain.join(": ");
            let fallback_release = level.map(u16::from).or_else(|| {
                vlie_common::jdk_feature_version(home).and_then(|v| u16::try_from(v).ok())
            });
            let fallback = platform_view(fallback_release)
                .map(|(path, release)| vlie_salsa::PlatformArchive { path, release });
            let warning = UnreadableToolchain {
                home: home.to_path_buf(),
                reason,
            };
            (fallback, Some(warning))
        }
    }
}

/// The runtime image of the JDK at `home`, where its feature version
/// differs from the detected JDK's.
fn toolchain_image(home: &Path) -> Option<PathBuf> {
    let feature = vlie_common::jdk_feature_version(home)?;
    if detected_feature() == Some(feature) {
        return None;
    }
    vlie_stubs::jdk_at(home).path().map(Path::to_path_buf)
}

/// The feature version of the JDK Vlie detects, read from its home's
/// `release` file.
fn detected_feature() -> Option<u32> {
    let detected = vlie_stubs::detect_jdk();
    let home = detected
        .path()?
        .ancestors()
        .find(|dir| dir.join("release").is_file())?;
    vlie_common::jdk_feature_version(home)
}

/// The JDK whose javac compiles a file no toolchain claims: the detected
/// one, or the latest supported release where none is found (REQ-9472).
pub(crate) fn detected_compiler() -> vlie_common::JavaVersion {
    detected_feature()
        .and_then(|feature| u8::try_from(feature).ok())
        .map_or(vlie_common::JavaVersion::LATEST, vlie_common::JavaVersion)
}

/// The feature version of the toolchain JDK at `home`, whose javac decides
/// which class-file versions its compilations read (REQ-9472).
fn toolchain_compiler(home: &str) -> Option<vlie_common::JavaVersion> {
    vlie_common::jdk_feature_version(Path::new(home))
        .and_then(|feature| u8::try_from(feature).ok())
        .map(vlie_common::JavaVersion)
}

/// Add `companion`, a boot JAR beside a JDK 8 `rt.jar`, to `jars` as
/// platform classes, or mark it so where a dependency already listed it.
fn push_jdk_companion(jars: &mut Vec<JarEntry>, companion: PathBuf) {
    match jars.iter_mut().find(|jar| jar.path == companion) {
        Some(jar) => jar.jdk_platform = true,
        None => {
            let hash = compute_file_hash(&companion);
            jars.push(JarEntry::jdk_companion(companion, hash));
        }
    }
}

fn compute_file_hash(path: &Path) -> [u8; 16] {
    vlie_project::compute_jar_hash(path).unwrap_or([0u8; 16])
}

/// The workspace's default JDK platform release, or `None` for the
/// runtime image. Dependency JARs use each compilation's own release.
///
/// It is the platform of a file no compilation holds; each JVM compilation
/// chooses its own platform via `java_compilation_platform` or
/// `kotlin_compilation_platform`. Any Java compilation compiling without
/// `--release` (or with `--enable-preview` on the compiling JDK) keeps the
/// runtime image as the workspace view; otherwise the highest `--release`
/// across Java compilations wins.
fn jdk_view_release(config: &vlie_project::ProjectConfig) -> Option<u16> {
    let mut release = None;
    let host = detected_compiler();
    for module in &config.modules {
        let java_roots: FxHashSet<&str> = module
            .source_roots
            .iter()
            .filter(|r| r.language.as_deref() == Some("java"))
            .map(|r| r.path.as_str())
            .collect();
        if java_roots.is_empty() {
            continue;
        }
        let mut saw_java_compilation = false;
        for compilation in module.effective_compilations() {
            if !compilation.target_platform.uses_jvm()
                || !compilation
                    .source_roots
                    .iter()
                    .any(|r| java_roots.contains(r.as_str()))
            {
                continue;
            }
            saw_java_compilation = true;
            let comp_args = compilation
                .java_compiler_args
                .as_ref()
                .or(module.compiler.as_ref().map(|c| &c.java_compiler_args));
            let preview = comp_args
                .is_some_and(|args| vlie_salsa::JavacOptions::parse(args).enable_preview);
            let compiler = compilation
                .java_home
                .as_deref()
                .and_then(toolchain_compiler)
                .unwrap_or(host);
            let comp_release = module
                .release_of(&compilation)
                .filter(|&r| !(preview && compiler.0 == r))?;
            release = release.max(Some(u16::from(comp_release)));
        }
        if !saw_java_compilation {
            let module_release = module.compiler.as_ref()?.java_release?;
            release = release.max(Some(u16::from(module_release)));
        }
    }
    release
}

/// JEP 238 follows --release or the compiler JDK, independent of -source.
fn jar_release(
    module: &vlie_project::ModuleConfig,
    compilation: &vlie_project::CompilationConfig,
    host: vlie_common::JavaVersion,
) -> u16 {
    u16::from(module.release_of(compilation).unwrap_or_else(|| {
        compilation
            .java_home
            .as_deref()
            .and_then(toolchain_compiler)
            .unwrap_or(host)
            .0
    }))
}

/// Creates the `SourceFile` Salsa input of a `vfs` file whose content the
/// VFS already holds: a scanned file's, installed from its read, or a
/// view's, which shares its file's. Nothing here reads the disk, so the
/// language server applies a scan on its main loop without blocking on I/O.
pub(crate) fn intern_into_db_with_shared<D: Db>(
    db: &mut D,
    vfs: &mut Vfs,
    file_id: FileId,
    shared: Option<vlie_salsa::SharedContent>,
) -> bool {
    let content = vfs.content(file_id);
    let language = map_language(vfs.language(file_id));
    let path = vlie_common::logical_path(vfs.file_path(file_id));
    // A saved file's text is held at MEDIUM, and an editor's text, which a
    // document opened while the workspace was read has, at LOW (REQ-1033).
    let has_overlay = vfs.has_overlay(file_id);
    let durability = if has_overlay {
        salsa::Durability::LOW
    } else {
        salsa::Durability::MEDIUM
    };
    let undecodable = vfs.undecodable(file_id);
    let shared = (!has_overlay).then_some(shared).flatten();
    if db.lookup_file(file_id).is_none() {
        let hash = vfs.content_hash(file_id);
        let hash = if hash.is_unknown() {
            ContentHash::of(&content)
        } else {
            hash
        };
        let sf = vlie_salsa::SourceFile::builder(file_id, content, hash, language, path)
            .undecodable(undecodable)
            .shared(shared)
            .durability(durability)
            .new(db);
        db.insert_file(file_id, sf);
        db.set_file_durability(file_id, durability);
        return true;
    }
    // `apply_vfs_changes` updates the input a file already has, so an open
    // document or a folder that several roots reach keeps one `SourceFile`
    // (REQ-1032).
    apply_vfs_changes(
        db,
        &[
            VfsChange::create(file_id, content, language, path, durability)
                .decoded_from_disk(undecodable),
        ],
    );
    if let (Some(shared), Some(sf)) = (shared, db.lookup_file(file_id)) {
        sf.set_shared(db)
            .with_durability(durability)
            .to(Some(shared));
    }
    true
}

/// Whether this file's *content* has not been indexed already.
///
/// Hashes the decoded text rather than comparing it: a collision would drop a real
/// file, but at 64 bits over a corpus of tens of thousands of files that is
/// vanishingly unlikely, and the alternative — holding every source file in
/// memory to compare — costs more than the duplicates do.
///
/// Unreadable files are treated as new, so a permissions error surfaces as a
/// read failure downstream rather than as a silently missing file here.
///
/// Identical bytes are the same work only where the file means the same: a
/// module descriptor declares the module of the directory it sits in, and a
/// file placed in a module of a module source path, or patched into one,
/// belongs to that module. So the key holds a descriptor's directory and the
/// file's `placement` beside its bytes, and two directories of a module
/// source path that declare one module both stay (JLS 7.7, javac's
/// `duplicate.module`).
///
/// Target language versions for a file discovered under `root` of `module`.
fn root_target_versions(
    module: &ModuleRoots,
    root: &ModuleRoot,
    default: TargetVersions,
) -> Option<TargetVersions> {
    let mut versions = match root.java {
        Some((java, java_release)) => TargetVersions {
            java,
            java_release,
            ..module.versions
        },
        None => module.versions,
    };
    if let Some(preview) = root.java_preview {
        versions.java_preview = preview;
    }
    versions.java_compiler = root.java_compiler.unwrap_or(default.java_compiler);
    // Decide whether the build supplied an override before raising an unpinned
    // compiler to its target. Otherwise an undetected root looks explicit.
    if versions == default
        && !module.version_detected
        && root.java.is_none()
        && root.java_compiler.is_none()
    {
        return None;
    }
    if root.java_compiler.is_none() {
        versions.java_compiler = versions.java_compiler.max(versions.java);
    }
    Some(versions)
}

/// The unpinned compiler and target of a module's source-path files.
fn source_path_target_versions(
    module: &ModuleRoots,
    default: TargetVersions,
) -> Option<TargetVersions> {
    let mut versions = TargetVersions {
        java_compiler: default.java_compiler,
        ..module.versions
    };
    if versions == default && !module.version_detected {
        return None;
    }
    versions.java_compiler = versions.java_compiler.max(versions.java);
    Some(versions)
}

/// Module placement (`SourcePath` or `--patch-module`) for `path` under `root`.
fn root_module_placement(
    module: &ModuleRoots,
    root: &ModuleRoot,
    root_javac: Option<&Arc<vlie_salsa::JavacOptions>>,
    path: &Path,
    workspace_root: &Path,
) -> Option<vlie_salsa::ModulePlacement> {
    if let Some(java_module) = &module.java_module {
        Some(file_placement(java_module, &root.path))
    } else {
        // ADR-0547: javac compiles a file under a directory of
        // `--patch-module` into that module.
        root_javac
            .and_then(|javac| javac.patched_module(path, workspace_root))
            .map(|name| vlie_salsa::ModulePlacement::Patch { name: name.clone() })
    }
}

/// Whether `from` reaches `target` in the compilation dependency graph.
fn compilation_reaches(
    edges: &BTreeMap<vlie_salsa::CompilationId, Vec<vlie_salsa::CompilationId>>,
    from: &vlie_salsa::CompilationId,
    target: &vlie_salsa::CompilationId,
) -> bool {
    let mut stack = vec![from];
    let mut visited: FxHashSet<&vlie_salsa::CompilationId> = FxHashSet::default();
    while let Some(current) = stack.pop() {
        if current == target {
            return true;
        }
        if visited.insert(current) {
            stack.extend(edges.get(current).into_iter().flatten());
        }
    }
    false
}

/// Whether `current` may analyze `keeper`'s byte-identical copy of a file in
/// place of its own: either has no compilation (catch-all or unstated edges),
/// or `current` reaches `keeper` through compilation-scoped edges AND every
/// compilation depending on `current` also reaches `keeper` (so dropping
/// `current`'s copy never hides the type from its downstream dependents).
fn shares_copy(
    stated: &BTreeMap<vlie_salsa::CompilationId, Vec<vlie_salsa::CompilationId>>,
    current: &Option<vlie_salsa::CompilationId>,
    keeper: Option<&vlie_salsa::CompilationId>,
) -> bool {
    let (Some(current), Some(keeper)) = (current, keeper) else {
        return true;
    };
    if current == keeper || !stated.contains_key(current) {
        return true;
    }
    if !compilation_reaches(stated, current, keeper) {
        return false;
    }
    // Every direct dependent of `current` must also directly list `keeper` on
    // its own compilation classpath (`ModuleVisibility` is 1-hop direct per
    // ADR-0387); otherwise dropping `current`'s copy hides types `current`
    // compiles from modules that depend only on `current`.
    for (dependent, deps) in stated {
        if dependent != current && deps.contains(current) && !deps.contains(keeper) {
            return false;
        }
    }
    true
}

/// The first file discovery found with some content, which it keeps, and
/// the compilation that compiles it.
#[derive(Clone)]
struct CopyKeeper {
    path: PathBuf,
    compilation: Option<vlie_salsa::CompilationId>,
}

/// The file that kept an earlier copy of `path` that decodes to the same text, or `None`
/// when `path` is the first file with its content, which `compilation` now
/// keeps.
fn earlier_copy_owner(
    fingerprint: &crate::layout::SourceFingerprint,
    path: &Path,
    placement: Option<&vlie_project::JavaModulePlacement>,
    seen: &mut FxHashMap<u64, CopyKeeper>,
    compilation: &Option<vlie_salsa::CompilationId>,
) -> Option<CopyKeeper> {
    use std::collections::hash_map::Entry;
    use std::hash::{Hash, Hasher};
    let crate::layout::SourceFingerprint::Loaded { hash, undecodable } = fingerprint else {
        return None;
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hash.hash(&mut hasher);
    // Different undecodable bytes decode to the same replacement text.
    undecodable.hash(&mut hasher);
    if path.file_name().is_some_and(|n| n == "module-info.java") {
        path.parent().hash(&mut hasher);
    }
    match placement {
        Some(vlie_project::JavaModulePlacement::SourcePath { name }) => {
            ("source-path", name).hash(&mut hasher);
        }
        Some(vlie_project::JavaModulePlacement::Patch { name }) => {
            ("patch", name).hash(&mut hasher);
        }
        None => {}
    }
    match seen.entry(hasher.finish()) {
        Entry::Occupied(keeper) => Some(keeper.get().clone()),
        Entry::Vacant(slot) => {
            slot.insert(CopyKeeper {
                path: path.to_path_buf(),
                compilation: compilation.clone(),
            });
            None
        }
    }
}

/// What reading a workspace root's synced project model gave.
struct SyncedModel {
    /// The model, read from `.vlie/project.json` without running any build
    /// tool (REQ-8722); `None` where no sync wrote one or it doesn't load.
    config: Option<vlie_project::ProjectConfig>,
    /// What the user is told when the model doesn't load, as the load then
    /// falls back to convention detection, when a newer sync wrote it, as
    /// the load then ignores the fields it doesn't know (REQ-1127), or when
    /// it is incomplete (REQ-8661).
    warning: Option<String>,
}

/// The synced project model at `workspace_root`, with the warning reading
/// it gave for the caller to report.
fn synced_model(workspace_root: &Path) -> SyncedModel {
    let reads = vlie_project::sync::PROJECT_CONFIG_VERSION;
    let (config, warning) = match vlie_project::load_project_config(workspace_root) {
        Ok(Some(config)) => {
            let warning = config.from_newer_schema().then(|| {
                format!(
                    "the project model in {} was written by a newer Vlie (schema version {}, \
                     this one reads {reads}); fields this one doesn't know are ignored",
                    workspace_root.display(),
                    config.version,
                )
            });
            let incomplete = config
                .incomplete_report()
                .map(|report| format!("the synced model is incomplete:\n{report}"));
            let warnings: Vec<String> = warning.into_iter().chain(incomplete).collect();
            let warning = (!warnings.is_empty()).then(|| warnings.join("\n"));
            (Some(config), warning)
        }
        Ok(None) => (None, None),
        Err(error) => (
            None,
            Some(format!(
                "{error}, so source roots come from convention detection; run \
                     `vlie sync --resync` to rebuild it"
            )),
        ),
    };
    SyncedModel { config, warning }
}

/// [`synced_modules`] of the model at `workspace_root`, when it loads.
#[cfg(test)]
fn resolve_synced_modules(workspace_root: &Path) -> Option<Vec<ModuleRoots>> {
    let config = synced_model(workspace_root).config?;
    synced_modules(workspace_root, &config, None)
}

/// Modules from an already-synced project model (`.vlie/project.json`,
/// written by `vlie sync` or the check-corpus tooling), when one exists —
/// the build tool's own resolved source sets, correct even for a
/// non-standard layout (custom Gradle `sourceSets`, per-module Java-release
/// variants like `src/main/java21`, generated-code directories, ...) that
/// the directory-existence convention heuristic below has no way to see.
/// `SourceRootConfig::path` is relative to the synced project's own root
/// (the Gradle init script relativizes against `rootProject.projectDir`),
/// unlike `ConventionModule::source_roots`'s already-absolute paths, so
/// this is the one place in this file that joins against `workspace_root`.
/// `None` when the synced model names no source roots in any module (falls
/// through to convention detection).
fn synced_modules(
    workspace_root: &Path,
    config: &vlie_project::ProjectConfig,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> Option<Vec<ModuleRoots>> {
    let descriptor_root = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    let host = detected_compiler();
    let synced_build = matches!(
        config.build_system.as_deref(),
        Some("maven" | "gradle" | "bazel")
    );
    let host_platform =
        platform_view(None).map(|(path, release)| vlie_salsa::PlatformArchive { path, release });
    // ADR-0645: `ct.sym` at each release a compilation names, as
    // `scan_classpath` puts it in the pool.
    let mut release_views: FxHashMap<(u8, Option<String>), Option<vlie_salsa::PlatformArchive>> =
        FxHashMap::default();
    let mut release_view = |release: u8, java_home: Option<&str>| {
        let key = (release, java_home.map(str::to_owned));
        release_views
            .entry(key)
            .or_insert_with(|| {
                release_ct_sym(release.into(), java_home).map(|path| vlie_salsa::PlatformArchive {
                    path,
                    release: Some(release.into()),
                })
            })
            .clone()
    };
    let incomplete_compilations = config.incomplete_compilations();
    let failed_nested_builds = config.failed_nested_build_paths();
    let under_failed_nested = |path: &str| {
        failed_nested_builds
            .iter()
            .any(|failed| vlie_project::ProjectConfig::path_is_within(path, failed))
    };
    let mut composites = crate::kmp_metadata::CompositeArchives::default();
    let modules: Vec<ModuleRoots> = config
        .modules
        .iter()
        .filter_map(|m| {
            if m.source_roots.is_empty() {
                return None;
            }
            let module_incomplete = !m.unresolved_dependencies.is_empty()
                || m.path.as_deref().is_some_and(&under_failed_nested);
            let mut seen = FxHashSet::default();
            // Skip `kind: "resource"`/`"test-resource"` entries (no
            // `language`) — the Gradle init script reports a source set's
            // resource directories alongside its real Java/Kotlin ones (see
            // `bundled_gradle_init_script`), but a resource directory is not
            // source to analyze. Walking one anyway would index any `.java`
            // file placed there (e.g. a real-world sample fixture another
            // module's test suite parses as literal input) as if it were
            // real project code — see `resolve_convention_modules`'s
            // matching filter for the concrete case this fixed.
            // ADR-0437: a root is walked once for each compilation that
            // lists it, so a root several compilations share gives its files
            // one view per compilation after the first.
            let mut derived = m.effective_compilations();
            // The owning source set is the canonical file. Other views inherit
            // its roots even when the language versions happen to agree.
            let sets: BTreeMap<_, _> = derived
                .iter()
                .map(|c| {
                    (
                        c.name.clone(),
                        (c.source_roots.clone(), c.kmp_depends_on.clone()),
                    )
                })
                .collect();
            for c in &mut derived {
                let mut pending = c.kmp_depends_on.clone();
                let mut seen = FxHashSet::default();
                while let Some(parent) = pending.pop() {
                    if seen.insert(parent.clone())
                        && let Some((paths, parents)) = sets.get(&parent)
                    {
                        pending.extend(parents.iter().cloned());
                        for path in paths {
                            if !c.source_roots.contains(path) {
                                c.source_roots.push(path.clone());
                            }
                        }
                    }
                }
            }
            let mut roots: Vec<ModuleRoot> = Vec::new();
            for r in m.source_roots.iter().filter(|r| r.language.is_some()) {
                let path = vlie_common::join_path(workspace_root, Path::new(&r.path));
                let mut listing = derived
                    .iter()
                    .filter(|c| c.source_roots.contains(&r.path))
                    .collect::<Vec<_>>();
                listing.sort_by_key(|c| !sets[&c.name].0.contains(&r.path));
                let mut listing = listing.into_iter().peekable();
                if listing.peek().is_none() {
                    if seen.insert((path.clone(), None)) {
                        let mut root = ModuleRoot::new(path, None);
                        root.generated = r.generated;
                        root.filter = SourceFilter::excluding(&r.excludes);
                        root.classpath_incomplete =
                            module_incomplete || under_failed_nested(&r.path);
                        roots.push(root);
                    }
                    continue;
                }
                for c in listing {
                    if seen.insert((path.clone(), Some(smol_str::SmolStr::new(&c.name)))) {
                        let mut root = ModuleRoot::new(path.clone(), Some(&c.name));
                        root.generated = r.generated;
                        root.filter = c.filter_for(r);
                        root.classpath_incomplete = module_incomplete
                            || incomplete_compilations.contains(&(m.id.clone(), c.name.clone()));
                        root.java = c
                            .java_release
                            .map(|r| (vlie_common::JavaVersion(r), true))
                            .or(c.java_source.map(|s| (vlie_common::JavaVersion(s), false)));
                        root.java_preview = c
                            .java_compiler_args
                            .as_ref()
                            .map(|args| vlie_salsa::JavacOptions::parse(args).enable_preview);
                        // The build's toolchain javac compiles it, whatever
                        // `--release` it reads the platform at.
                        root.java_compiler = c.java_home.as_deref().and_then(toolchain_compiler);
                        roots.push(root);
                    }
                }
            }
            let module_archives = m.module_archives(config);
            let coordinates = Arc::new(
                m.dependency_refs
                    .iter()
                    .filter_map(|r| config.jar_pool.get(r.index))
                    .chain(&m.dependencies)
                    .filter_map(|dep| {
                        Some((
                            PathBuf::from(&dep.path),
                            vlie_salsa::MavenCoordinates {
                                gav: dep.maven_coordinates()?.into(),
                                classifier: dep.classifier.as_deref().map(smol_str::SmolStr::new),
                            },
                        ))
                    })
                    .collect::<BTreeMap<_, _>>(),
            );
            let module_dir =
                vlie_common::join_path(workspace_root, Path::new(m.path.as_deref().unwrap_or("")));
            let compilations: BTreeMap<smol_str::SmolStr, vlie_salsa::Compilation> = derived
                .iter()
                .map(|c| {
                    let args = c
                        .java_compiler_args
                        .as_ref()
                        .or(m.compiler.as_ref().map(|c| &c.java_compiler_args));
                    let options = args.map(|args| vlie_salsa::JavacOptions::parse(args));
                    let module_path = options
                        .as_ref()
                        .map(|o| o.module_path.as_slice())
                        .unwrap_or_default();
                    let patches: Arc<[vlie_salsa::PatchArchive]> = options
                        .as_ref()
                        .map(|o| patch_archives(o, &module_dir))
                        .unwrap_or_default()
                        .into();
                    let mut archives = module_path_archives(&module_archives, module_path);
                    for archive in m.compilation_archives(config, c) {
                        if !archives.contains(&archive) {
                            archives.push(archive);
                        }
                    }
                    archives.extend(m.unanalyzed_outputs(config, c));
                    let compiler = m.compiler.as_ref();
                    let kotlinc = c
                        .kotlin_compiler_args
                        .as_ref()
                        .or_else(|| compiler.map(|o| &o.kotlin_compiler_args))
                        .map(|args| {
                            let mut options = vlie_salsa::KotlincOptions::parse(args);
                            if let Some(base) = compiler {
                                for id in &base.kotlin_plugin_ids {
                                    options.activate_plugin(id);
                                }
                                options.language_version = options.language_version.or_else(|| {
                                    base.kotlin_language_version
                                        .as_deref()
                                        .or(base.kotlin_version.as_deref())
                                        .and_then(vlie_common::KotlinVersion::of_release)
                                });
                                options.api_version = options.api_version.or_else(|| {
                                    base.kotlin_api_version
                                        .as_deref()
                                        .and_then(vlie_common::KotlinVersion::of_release)
                                });
                            }
                            Arc::new(options)
                        });
                    let preview = options.as_ref().is_some_and(|o| o.enable_preview);
                    let platform = java_compilation_platform(
                        m,
                        c,
                        preview,
                        host,
                        host_platform.as_ref(),
                        &mut release_view,
                    )
                    .0;
                    let kotlin_platform = kotlin_compilation_platform(
                        m,
                        c,
                        kotlinc.as_deref().and_then(|o| o.jdk_release),
                        host_platform.as_ref(),
                    )
                    .0
                    .filter(|kp| Some(kp) != platform.as_ref());
                    if let Some(ref plat) = platform {
                        archives = after_boot_companions(
                            vlie_stubs::jdk_boot_companion_jars(&plat.path),
                            archives,
                        );
                    }
                    if let Some(ref plat) = kotlin_platform {
                        archives = after_boot_companions(
                            vlie_stubs::jdk_boot_companion_jars(&plat.path),
                            archives,
                        );
                    }
                    let kmp_source_sets = Arc::new(crate::kmp_metadata::kmp_source_sets(
                        config,
                        m,
                        &derived,
                        c,
                        &archives,
                        &mut composites,
                    ));
                    let archives: Arc<[PathBuf]> = archives.into();
                    let local = |name: &String| vlie_salsa::CompilationId {
                        module: smol_str::SmolStr::new(&m.id),
                        name: smol_str::SmolStr::new(name),
                    };
                    let depends_on = c
                        .depends_on
                        .iter()
                        .map(|name| vlie_salsa::CompilationId {
                            module: smol_str::SmolStr::new(&m.id),
                            name: smol_str::SmolStr::new(name),
                        })
                        .collect();
                    let class_output_dir = options
                        .as_ref()
                        .and_then(|o| o.output_dir.as_deref())
                        .or_else(|| c.java_output.as_deref().map(Path::new))
                        .map(|dir| module_dir.join(dir));
                    (
                        smol_str::SmolStr::new(&c.name),
                        vlie_salsa::Compilation {
                            archives: Some(archives),
                            kmp_source_sets,
                            target_platform: c.target_platform,
                            friend_compilations: c
                                .friend_compilations
                                .iter()
                                .map(local)
                                .chain(c.friend_module_compilations.iter().map(|friend| {
                                    vlie_salsa::CompilationId {
                                        module: smol_str::SmolStr::new(&friend.module),
                                        name: smol_str::SmolStr::new(&friend.compilation),
                                    }
                                }))
                                .collect(),
                            kmp_depends_on: c.kmp_depends_on.iter().map(local).collect(),
                            coordinates: Arc::clone(&coordinates),
                            kotlinc,
                            depends_on,
                            platform,
                            kotlin_platform,
                            patches,
                            class_output_dir,
                        },
                    )
                })
                .collect();
            // javac takes `--system` only from target 9 (`Arguments`), so a
            // compilation at a level below runs on javac's own image.
            let module_level = m
                .compiler
                .as_ref()
                .and_then(|c| c.java_release.or(c.java_source));
            let takes_system = |c: &vlie_project::CompilationConfig| {
                c.java_release
                    .or(c.java_source)
                    .or(module_level)
                    .is_none_or(|level| level >= 9)
            };
            let platform_of = |name: &str| {
                compilations
                    .get(name)
                    .and_then(|c: &vlie_salsa::Compilation| c.platform.as_ref())
            };
            let all_take_system = derived.iter().all(&takes_system);
            // Every module of the model is a build module javac compiles
            // with options of its own, none where the model records no
            // arguments, so its compilations keep their own level, compiler
            // and build descriptor.
            let module_args = m
                .compiler
                .as_ref()
                .map_or(&[][..], |c| &c.java_compiler_args);
            let javac = {
                let javac = parse_javac(module_args, &module_dir);
                Some(Arc::new(if all_take_system {
                    toolchain_system(
                        javac,
                        derived.iter().map(|c| platform_of(&c.name)),
                        host_platform.as_ref(),
                    )
                } else {
                    javac
                }))
            };
            // ADR-0615: a compilation whose compile task the model records
            // arguments of its own for compiles with them, on its own
            // toolchain's `--system` as the module's options take theirs.
            // ADR-0678: a Gradle compilation of a named module takes the
            // module path Gradle infers, and REQ-6966: a compilation's
            // options name the manifest class path entries javac doesn't
            // find; either needs options of the compilation's own.
            let gradle = config.build_system.as_deref() == Some("gradle");
            let compilation_javac: BTreeMap<smol_str::SmolStr, Arc<vlie_salsa::JavacOptions>> =
                derived
                    .iter()
                    .filter_map(|c| {
                        let own = c.java_compiler_args.as_ref();
                        let args = own.map_or(module_args, Vec::as_slice);
                        let mut javac = parse_javac(args, &module_dir);
                        let class_path = m.compilation_archives(config, c);
                        let mut own_options = own.is_some();
                        let modular = gradle
                            && c.source_roots.iter().any(|r| {
                                overlay_file_exists(
                                    &vlie_common::join_path(workspace_root, Path::new(r))
                                        .join("module-info.java"),
                                    overlay,
                                )
                            });
                        if modular && javac.module_path.is_empty() {
                            javac.module_path = gradle_module_path(&class_path);
                            own_options |= !javac.module_path.is_empty();
                        }
                        let class_path: Vec<PathBuf> = class_path
                            .into_iter()
                            .filter(|entry| !javac.module_path.contains(entry))
                            .collect();
                        let missing = missing_manifest_class_path(&class_path);
                        own_options |= !missing.is_empty();
                        javac.missing_path_elements.extend(missing);
                        if !own_options {
                            return None;
                        }
                        let javac = if takes_system(c) {
                            toolchain_system(
                                javac,
                                [platform_of(&c.name)],
                                host_platform.as_ref(),
                            )
                        } else {
                            javac
                        };
                        Some((smol_str::SmolStr::new(&c.name), Arc::new(javac)))
                    })
                    .collect();
            // kotlinc's `-language-version` decides the language rules. The
            // compiler release stands in when the build gives none.
            let detected_kotlin = m.compiler.as_ref().and_then(|c| {
                c.kotlin_language_version
                    .as_deref()
                    .and_then(vlie_common::KotlinVersion::of_release)
                    .or_else(|| {
                        vlie_common::KotlinVersion::from_compiler_args(&c.kotlin_compiler_args)
                    })
                    .or_else(|| {
                        c.kotlin_version
                            .as_deref()
                            .and_then(vlie_common::KotlinVersion::of_release)
                    })
            });
            let versions = m
                .compiler
                .as_ref()
                .map(|c| vlie_common::TargetVersions {
                    java: module_level
                        .map(vlie_common::JavaVersion)
                        .unwrap_or_default(),
                    kotlin: detected_kotlin.unwrap_or_default(),
                    // REQ-3418: the features the module's kotlinc arguments
                    // turn on or off decide a feature-gated level.
                    kotlin_features: vlie_common::KotlinFeatures::from_compiler_args(
                        &c.kotlin_compiler_args,
                    ),
                    // ADR-0392: the build's own `--enable-preview` decides
                    // whether a preview feature is legal in the module.
                    java_preview: javac.as_ref().is_some_and(|j| j.enable_preview),
                    // ADR-0550: `-XDforcePreview` makes every feature a
                    // preview in the module.
                    java_force_preview: javac.as_ref().is_some_and(|j| j.hidden.force_preview),
                    java_release: c.java_release.is_some(),
                    // Each root sets the JDK that compiles it.
                    ..vlie_common::TargetVersions::default()
                })
                .unwrap_or_default();
            let source_path_of = |javac: &vlie_salsa::JavacOptions| -> Option<Vec<PathBuf>> {
                let entries = javac.source_path.as_ref()?;
                Some(entries.iter().map(|e| module_dir.join(e)).collect())
            };
            let source_path = javac.as_deref().and_then(source_path_of);
            let compilation_source_paths = compilation_javac
                .iter()
                .map(|(name, javac)| (name.clone(), source_path_of(javac)))
                .filter(|(_, own)| *own != source_path)
                .collect();
            let compilation_deps: BTreeMap<smol_str::SmolStr, Vec<vlie_salsa::CompilationId>> =
                derived
                    .iter()
                    .map(|c| {
                        let mut deps: Vec<vlie_salsa::CompilationId> = c
                            .depends_on
                            .iter()
                            .map(|name| vlie_salsa::CompilationId {
                                module: smol_str::SmolStr::new(&m.id),
                                name: smol_str::SmolStr::new(name),
                            })
                            .collect();
                        for item in &c.classpath {
                            if let vlie_project::sync::ClasspathItem::Compilation {
                                module,
                                compilation,
                            } = item
                            {
                                let dep = vlie_salsa::CompilationId {
                                    module: smol_str::SmolStr::new(module),
                                    name: smol_str::SmolStr::new(compilation),
                                };
                                if !deps.contains(&dep) {
                                    deps.push(dep);
                                }
                            }
                        }
                        for d in &m.module_deps {
                            if c.scopes.iter().any(|s| s == &d.scope) {
                                let dep = vlie_salsa::CompilationId {
                                    module: smol_str::SmolStr::new(&d.id),
                                    name: smol_str::SmolStr::new(
                                        d.compilation.as_deref().unwrap_or("main"),
                                    ),
                                };
                                if !deps.contains(&dep) {
                                    deps.push(dep);
                                }
                            }
                        }
                        (smol_str::SmolStr::new(&c.name), deps)
                    })
                    .collect();
            // A compilation sees another module's compilation only by an
            // edge of its own, so `main` never sees what only `test` reads.
            let mut compilations = compilations;
            for (name, deps) in &compilation_deps {
                let own: Vec<_> = compilations.keys().cloned().collect();
                if let Some(compilation) = compilations.get_mut(name) {
                    // A dependency on the module's own project is its `main`
                    // (or the named compilation) unless that is this one.
                    let reads = |dep: &&vlie_salsa::CompilationId| {
                        dep.module != m.id.as_str()
                            || (dep.name != *name && own.contains(&dep.name))
                    };
                    for dep in deps.iter().filter(reads) {
                        if !compilation.depends_on.contains(dep) {
                            compilation.depends_on.push(dep.clone());
                        }
                    }
                }
            }
            Some(ModuleRoots {
                classpath_incomplete: module_incomplete,
                id: Some(smol_str::SmolStr::new(&m.id)),
                source_path,
                compilation_source_paths,
                roots,
                versions,
                version_detected: module_level.is_some() || detected_kotlin.is_some(),
                deps: config.module_deps_complete().then(|| {
                    let mut deps: Vec<smol_str::SmolStr> = m
                        .module_deps
                        .iter()
                        .map(|d| smol_str::SmolStr::new(&d.id))
                        .collect();
                    // Compilations (e.g., Gradle `internalClusterTest`) can
                    // depend on another module's compilation via
                    // `ClasspathItem::Compilation` without that module
                    // appearing in `m.module_deps`; include those modules so
                    // module-level visibility matches compilation-level edges.
                    for comp_deps in compilation_deps.values() {
                        for dep in comp_deps {
                            if dep.module != m.id.as_str() && !deps.contains(&dep.module) {
                                deps.push(dep.module.clone());
                            }
                        }
                    }
                    deps
                }),
                compilation_deps,
                compilations,
                jar_releases: derived
                    .iter()
                    .map(|c| (c.name.as_str().into(), jar_release(m, c, host)))
                    .collect(),
                unpinned: derived
                    .iter()
                    .filter(|c| synced_build && c.java_home.is_none())
                    .map(|c| c.name.as_str().into())
                    .collect(),
                unpinned_module: synced_build && derived.is_empty(),
                tests: derived
                    .iter()
                    .filter(|c| c.compiles_tests())
                    .map(|c| smol_str::SmolStr::new(&c.name))
                    .collect(),
                java_module: m.java_module.clone(),
                declared_java_module: m
                    .declared_java_module
                    .as_deref()
                    .map(smol_str::SmolStr::new),
                javac,
                compilation_javac,
                descriptor: Some(config.descriptor_of(&descriptor_root, m)),
            })
        })
        .collect();
    (!modules.is_empty()).then_some(modules)
}

/// A compilation's `archives` with the JDK 8 boot class path archives
/// beside its platform's `rt.jar`, `companions`, read first, because javac 8
/// reads the whole boot class path before the class path: a dependency that
/// repackages `javax.crypto` doesn't shadow `jce.jar`'s. An archive both
/// name keeps its boot position.
fn after_boot_companions(companions: Vec<PathBuf>, archives: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut ordered = companions;
    for archive in archives {
        if !ordered.contains(&archive) {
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
fn module_path_archives(module_archives: &[PathBuf], module_path: &[PathBuf]) -> Vec<PathBuf> {
    let mut archives = Vec::new();
    for entry in module_path {
        for archive in module_archives {
            if (archive == entry || archive.parent() == Some(entry.as_path()))
                && !archives.contains(archive)
            {
                archives.push(archive.clone());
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
fn missing_manifest_class_path(class_path: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen: FxHashSet<PathBuf> = class_path.iter().cloned().collect();
    let mut next: Vec<PathBuf> = class_path.iter().rev().cloned().collect();
    let mut missing = Vec::new();
    while let Some(archive) = next.pop() {
        if vlie_common::filesystem::check_read(&archive).is_err() || !archive.is_file() {
            continue;
        }
        let mut found = Vec::new();
        for entry in vlie_stubs::manifest_class_path(&archive) {
            if vlie_common::filesystem::check_read(&entry).is_err() {
                tracing::warn!(path = %entry.display(), "manifest classpath entry is outside the authorized roots");
                continue;
            }
            if !seen.insert(entry.clone()) {
                continue;
            }
            if entry.exists() {
                found.push(entry);
            } else {
                missing.push(entry);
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
fn gradle_module_path(class_path: &[PathBuf]) -> Vec<PathBuf> {
    class_path
        .iter()
        .filter(|entry| vlie_stubs::declared_archive_module(entry).is_some())
        .cloned()
        .collect()
}

/// The archives `options`' `--patch-module` puts into a module, each with
/// that module and read against `module_dir`, where the build runs javac: an
/// archive file, never a directory, which names source the compilation
/// compiles into the module (ADR-0645). elasticsearch patches `java.base`
/// with a jar of Java 21's foreign memory API compiled without its preview
/// marking.
fn patch_archives(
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
        .filter(|patch| patch.path.is_file())
        .collect()
}

/// The build descriptor visible before syncing, when the build has one.
fn build_descriptor(root: &Path) -> Option<PathBuf> {
    vlie_project::ProjectConfig::build_descriptor(root, None).or_else(|| {
        let model = root.join(".vlie/project.json");
        model.is_file().then_some(model)
    })
}

/// Modules from convention-based detection (source roots + target versions):
/// a directory-existence heuristic (`src/main/java` exists ⇒ it's a source
/// root) that requires no successful build-tool invocation at all — so it
/// still finds a module a partial or failed sync missed. Empty when no
/// Gradle/Maven build system is found, or detection found one but named no
/// source roots anywhere.
fn resolve_convention_modules(
    conventions: Option<&vlie_project::ConventionModel>,
    unsynced: bool,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> Vec<ModuleRoots> {
    const CONVENTION_SOURCE_DIRS: &[(&str, &str)] = &[
        ("src/main/java", "main"),
        ("src/main/kotlin", "main"),
        ("src/test/java", "test"),
        ("src/test/kotlin", "test"),
    ];
    match conventions {
        Some(model) => model
            .modules
            .iter()
            .filter_map(|m| {
                // `detect_source_roots`'s convention list also reports
                // `src/main/resources`/`src/test/resources` (tagged
                // `Resource`/`TestResource`, `language: None`) alongside real
                // Java/Kotlin roots — kept for callers that want the full
                // module layout, but a resource directory is not source to
                // analyze. `walk_source_files` finds files by extension
                // alone, so an unfiltered resource root gets walked the same
                // as a real one: a `.java` file sitting in
                // `src/test/resources` as literal test-fixture data (a
                // real-world sample another module's test suite parses to
                // exercise the parser, not code meant to compile) gets
                // indexed and analyzed as if it were real project source.
                // Only roots with a detected language are real source.
                let mut roots: Vec<ModuleRoot> = m
                    .source_roots
                    .iter()
                    .filter(|r| r.language.is_some())
                    .map(|r| {
                        let test = r.kind == vlie_project::SourceRootKind::Test;
                        ModuleRoot::new(r.path.clone(), Some(if test { "test" } else { "main" }))
                    })
                    .collect();
                if let Some(overlay) = overlay {
                    let mut existing: FxHashSet<PathBuf> = roots
                        .iter()
                        .map(|root| Vfs::canonical_path(&root.path))
                        .collect();
                    let module_canon = Vfs::canonical_path(&m.path);
                    for &(dir, compilation) in CONVENTION_SOURCE_DIRS {
                        let candidate_canon = vlie_common::join_path(&module_canon, Path::new(dir));
                        if !existing.contains(&candidate_canon)
                            && overlay
                                .files
                                .keys()
                                .any(|path| path.starts_with(&candidate_canon))
                        {
                            existing.insert(candidate_canon);
                            roots.push(ModuleRoot::new(
                                vlie_common::join_path(&m.path, Path::new(dir)),
                                Some(compilation),
                            ));
                        }
                    }
                }
                if roots.is_empty() {
                    return None;
                }
                // A convention module has no build-tool id; its own root
                // directory is the only identity it has, and it is stable
                // and unique across the workspace.
                let id = smol_str::SmolStr::new(m.path.to_string_lossy());
                Some(ModuleRoots {
                    classpath_incomplete: unsynced,
                    compilations: convention_compilations(&id),
                    tests: BTreeSet::from([smol_str::SmolStr::new_static("test")]),
                    id: Some(id),
                    roots,
                    version_detected: m.java_version.is_some() || m.kotlin_version.is_some(),
                    versions: TargetVersions {
                        java: m.java_version.unwrap_or_default(),
                        kotlin: m.kotlin_version.unwrap_or_default(),
                        java_preview: false,
                        java_force_preview: false,
                        // A text scan can't tell `--release` from a source
                        // level, so it restricts no JDK class.
                        java_release: false,
                        // Each file is set to the JDK that compiles it.
                        ..TargetVersions::default()
                    },
                    deps: None,
                    compilation_deps: BTreeMap::new(),
                    java_module: None,
                    declared_java_module: None,
                    javac: None,
                    compilation_javac: BTreeMap::new(),
                    descriptor: build_descriptor(&m.path),
                    jar_releases: BTreeMap::new(),
                    unpinned: BTreeSet::new(),
                    unpinned_module: false,
                    source_path: None,
                    compilation_source_paths: BTreeMap::new(),
                })
            })
            .collect(),
        None => Vec::new(),
    }
}

/// The modules to walk for source files: the synced project model's modules
/// (see [`resolve_synced_modules`]) first, then convention-detected modules,
/// then an unconditional whole-`workspace_root` catch-all last.
///
/// All three sources are *unioned*, not one preferred over the others
/// wholesale, and the catch-all is not merely a fallback for when the other
/// two find *nothing* — it always runs, because either source can be only
/// *partially* complete without ever looking empty:
///
/// - A sync that only partially resolved (e.g. a large multi-module Maven
///   reactor where most submodules failed dependency resolution and the
///   synced model names only the few that succeeded) still returns a
///   non-empty, real-looking module list.
/// - A build that overrides its source directory to a non-standard path
///   (`<sourceDirectory>` pointing at a bare `guava/src` instead of the
///   conventional `src/main/java`) makes every convention-detected module
///   resolve to zero source roots — silently, not as an error.
///
/// Either case previously produced a module list that looked non-empty (or,
/// pre-union, *was* non-empty) and so never triggered the old
/// only-when-totally-empty fallback, permanently losing real source
/// coverage. `bootstrap_workspace`'s own file-level dedup (first module to
/// discover a given canonical path wins, including for its per-file
/// target-version tag) makes the unconditional catch-all free of precision
/// cost: every file the synced model or convention detection already found
/// keeps that source's more accurate target-version attribution, and the
/// catch-all only ever contributes the files neither source saw at all.
/// `resolve_modules`'s result, plus how many of the leading entries came
/// from an explicitly synced project model (`.vlie/project.json`) — those
/// roots are authoritative (a real Maven/Gradle build told us this exact
/// directory is source) and should not be second-guessed by the generic
/// `target/`/`build/` exclusion heuristic `walk_source_files`'s caller
/// applies to everything else. See `bootstrap_workspace`'s use of
/// `synced_root_count`.
pub(crate) struct ResolvedModules {
    pub(crate) model_fingerprint: u64,
    pub(crate) modules: Vec<ModuleRoots>,
    pub(crate) synced_root_count: usize,
    pub(crate) workspace_descriptor: Option<PathBuf>,
    /// What reading the synced model warned of.
    pub(crate) model_warning: Option<String>,
    /// The working-set selection captured from the validated model.
    pub(crate) working_set: WorkingSet,
}

pub(crate) fn resolve_modules(workspace_root: &Path) -> ResolvedModules {
    resolve_modules_with_overlay(workspace_root, None)
}

fn overlay_file_exists(path: &Path, overlay: Option<&VirtualRefOverlay<'_>>) -> bool {
    let Some(overlay) = overlay else {
        return path.is_file();
    };
    let canonical = Vfs::canonical_path(path);
    !overlay.removed.contains(&canonical)
        && (overlay.files.contains_key(&canonical) || path.is_file())
}

fn resolve_modules_with_overlay(
    workspace_root: &Path,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> ResolvedModules {
    let SyncedModel { config, warning } = synced_model(workspace_root);
    let working_set = config
        .as_ref()
        .map(WorkingSet::from_config)
        .unwrap_or_default();
    let unsynced = config.is_none();
    let workspace_descriptor = config.as_ref().map_or_else(
        || build_descriptor(workspace_root),
        |config| {
            vlie_project::ProjectConfig::build_descriptor(
                workspace_root,
                config.build_system.as_deref(),
            )
            .or_else(|| {
                Some(vlie_common::join_path(
                    workspace_root,
                    Path::new(".vlie/project.json"),
                ))
            })
        },
    );
    let conventions = vlie_project::detect_project(workspace_root);
    let model_fingerprint = vlie_project::workspace_model_fingerprint(
        workspace_root,
        config.as_ref(),
        conventions.as_ref(),
    );
    let mut modules = config
        .and_then(|config| synced_modules(workspace_root, &config, overlay))
        .unwrap_or_default();
    let synced_root_count = modules.len();
    modules.extend(resolve_convention_modules(
        conventions.as_ref(),
        unsynced,
        overlay,
    ));
    modules.push(ModuleRoots {
        classpath_incomplete: true,
        id: None,
        roots: vec![ModuleRoot::new(workspace_root.to_path_buf(), None)],
        versions: TargetVersions::default(),
        version_detected: false,
        deps: None,
        compilation_deps: BTreeMap::new(),
        compilations: BTreeMap::new(),
        tests: BTreeSet::new(),
        java_module: None,
        declared_java_module: None,
        javac: None,
        compilation_javac: BTreeMap::new(),
        descriptor: None,
        jar_releases: BTreeMap::new(),
        unpinned: BTreeSet::new(),
        unpinned_module: false,
        source_path: None,
        compilation_source_paths: BTreeMap::new(),
    });
    ResolvedModules {
        model_fingerprint,
        modules,
        synced_root_count,
        workspace_descriptor,
        model_warning: warning,
        working_set,
    }
}

/// Recursively walks `root`, returning every file recognized as Java/Kotlin source.
/// Mirrors `vlie_vfs::scanner`'s walk pattern; exclusions are applied later by
/// [`Vfs::populate_from_walk`].
///
/// Prunes a directory sitting directly under `src/main/` or `src/test/` whose
/// name is not a real Java/Kotlin source-set name (`java`, `kotlin`) — this
/// only ever matters when `root` is broad enough to *contain* a
/// `src/main`/`src/test` (the workspace-root catch-all; a module's own
/// already-scoped root, e.g. `.../src/main/java` itself, is never broad
/// enough to reach a sibling this way). Two cases this excludes:
///
/// - A `resources`/`test-resources` directory: no build tool ever compiles
///   anything found there, even a `.java` file placed inside by mistake or
///   as deliberate test-fixture data (this repo's `PROJECTS`-corpus
///   projects use it for exactly that — see the `test_sourcecode` case
///   below for the general pattern).
/// - Any other non-standard sibling directory: a project can place
///   arbitrary extra data next to its real source sets under `src/main`/
///   `src/test`, and no standard tool would ever treat it as a source,
///   resource, or module root either. javaparser's own
///   `src/test/test_sourcecode/` — a tree of real-world sample `.java`
///   files used as literal parser-test input — is the concrete case that
///   surfaced this.
///
/// Without this, the catch-all indexed either kind as if it were real
/// project code: full classpath expectations, and (before the
/// `ClasspathCompleteness` two-pass fix in `workspace_type_index`) even a
/// chance of a same-named fixture class shadowing the real one it was
/// copied from.
///
/// A directory the walk can't read, for a reason other than its absence,
/// is added to `unread`: the files under it are unknown, not gone, so a
/// reconciliation keeps the members it holds (REQ-8266).
pub(crate) fn walk_source_files(
    root: &Path,
    unread: &mut Vec<PathBuf>,
) -> Vec<(PathBuf, FileLanguage)> {
    let span = tracing::debug_span!(
        "walk_source_files",
        stage = "vfs_scan",
        root = %root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let files: Vec<_> = WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            vlie_common::cancellation::checkpoint();
            // Only a `src/main` or `src/test` the walk reaches below its
            // own root counts: the root is a directory the build or the
            // convention named as sources, and a synced module can itself
            // *be* `src/main` or `src/test`, as
            // `<sourceDirectory>src/main/</sourceDirectory>` makes it, or
            // `src`, where every directory below is a package the build
            // compiles. So the entry must sit at least three levels down,
            // with both `src` and `main` or `test` strictly inside the root
            // (`bootstrap_walks_a_synced_root_that_is_src_main_itself` and
            // `bootstrap_uses_an_already_synced_project_models_non_standard_source_root`).
            if entry.depth() < 3 || !entry.file_type().is_dir() {
                return true;
            }
            let mut ancestors = entry.path().components().rev().skip(1);
            let (Some(parent), Some(grandparent)) = (ancestors.next(), ancestors.next()) else {
                return true;
            };
            crate::layout::walked_dir(
                entry.file_name(),
                parent.as_os_str(),
                grandparent.as_os_str(),
            )
        })
        .filter_map(|entry| match entry {
            Ok(entry) => Some(entry),
            Err(error) => {
                let gone = error
                    .io_error()
                    .is_some_and(|io| vlie_vfs::is_confirmed_absent(io.kind()));
                if !gone {
                    unread.push(error.path().unwrap_or(root).to_path_buf());
                }
                None
            }
        })
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| {
            // A `.gradle`/`.gradle.kts` file is a build script by
            // definition, never ordinary source, regardless of which root
            // reported it — unlike the generic `target/`/`build/` exclusion
            // heuristic below it in the pipeline (which an explicitly
            // synced root is right to override, since a real build tool
            // just named that directory as source), this is a narrow,
            // structural exclusion by exact naming convention, so it holds
            // even for a root the sync step trusts. Without it, a Gradle
            // "precompiled script plugin" reached through `buildSrc`'s own
            // synced `src/main/kotlin` source root (merged in so
            // `buildSrc`'s *real* Kotlin sources get a classpath) bypassed
            // `ExclusionSet::is_excluded`'s ordinary walk-time check
            // entirely — a trusted path skips it by design — and was
            // analyzed as if it were ordinary Kotlin, whose top-level
            // statements are not valid outside Gradle's own script-plugin
            // compilation mode.
            let language = crate::layout::walked_language(entry.path())?;
            // The caller resolves the root once. WalkDir follows no links
            // below it, so each descendant already has its canonical path.
            Some((entry.into_path(), language))
        })
        .collect();
    span.record("file_count", files.len());
    files
}

/// Like [`walk_source_files`], merging virtual ref-overlay additions and
/// omitting paths absent at the ref when `overlay` is present.
fn walk_source_files_with_overlay(
    root: &Path,
    unread: &mut Vec<PathBuf>,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> Vec<(PathBuf, FileLanguage)> {
    let Some(overlay) = overlay else {
        return walk_source_files(root, unread);
    };
    let mut files = if root.is_dir() {
        walk_source_files(root, unread)
    } else {
        Vec::new()
    };
    files.retain(|(path, _)| !overlay.removed.contains(path));
    let present: FxHashSet<PathBuf> = files.iter().map(|(path, _)| path.clone()).collect();
    for path in overlay.files.keys() {
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        if present.contains(path) || !crate::layout::walked_below(relative) {
            continue;
        }
        if let Some(language) = crate::layout::walked_language(path) {
            files.push((path.clone(), language));
        }
    }
    files.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    files
}

pub(crate) fn map_language(language: FileLanguage) -> vlie_salsa::Language {
    match language {
        FileLanguage::Unknown => vlie_salsa::Language::Unknown,
        FileLanguage::Java => vlie_salsa::Language::Java,
        FileLanguage::Kotlin => vlie_salsa::Language::Kotlin,
        FileLanguage::KotlinScript => vlie_salsa::Language::KotlinScript,
        FileLanguage::Groovy => vlie_salsa::Language::Groovy,
    }
}

#[cfg(test)]
mod model_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::VlieDatabase;

    #[test]
    fn undetected_root_inherits_configured_target_on_an_older_jdk() {
        use vlie_common::JavaVersion;
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("A.java"), "class A {}").unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        std::fs::write(tmp.path().join("settings.gradle"), "").unwrap();
        let root_src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&root_src).unwrap();
        std::fs::write(root_src.join("Root.java"), "class Root {}").unwrap();
        let submodule = tmp.path().join("pinned");
        let sub_src = submodule.join("src/main/java");
        std::fs::create_dir_all(&sub_src).unwrap();
        std::fs::write(
            submodule.join("build.gradle"),
            "sourceCompatibility = \"27\"\n",
        )
        .unwrap();
        std::fs::write(sub_src.join("Pinned.java"), "class Pinned {}").unwrap();
        for detected in [JavaVersion::V21, JavaVersion::V25, JavaVersion::V27] {
            let mut vfs = Vfs::new();
            let reader = vfs.disk_reader();
            let mut db = VlieDatabase::new();
            let discovered = discover_modules(
                tmp.path(),
                &reader,
                resolve_modules(tmp.path()),
                &FxHashMap::default(),
                None,
                None,
                detected,
            );
            let report = apply_workspace_scan(&mut db, &mut vfs, discovered.read(&reader, || {}));
            let java_files: Vec<_> = report
                .files_indexed
                .into_iter()
                .filter(|&file| {
                    vfs.file_path(file)
                        .extension()
                        .is_some_and(|ext| ext == "java")
                })
                .collect();
            assert_eq!(java_files.len(), 3);
            let mut config = vlie_project::Config::default();
            for target in [None, Some(JavaVersion(11)), Some(JavaVersion::V26), None] {
                config.project.java_version = target;
                crate::apply_language_versions(&mut db, &config);
                for &file in &java_files {
                    let pinned = vfs.file_path(file).file_name().unwrap() == "Pinned.java";
                    let expected = if pinned {
                        JavaVersion::V27
                    } else {
                        target.unwrap_or(JavaVersion::LATEST)
                    };
                    let versions = vlie_salsa::resolve_target_versions(&db, file);
                    assert_eq!(versions.java, expected, "{:?}", vfs.file_path(file));
                    assert_eq!(versions.java_compiler, detected.max(expected));
                    assert_eq!(
                        db.language_versions()
                            .unwrap()
                            .overrides(&db)
                            .contains_key(&file),
                        pinned
                    );
                }
            }
        }
    }

    #[test]
    fn applying_a_replaced_archive_evicts_its_old_classpath_entries() {
        use vlie_store::{Store, Table};
        let root = tempfile::tempdir().unwrap();
        let jar = root.path().join("dependency.jar");
        let shared_cache_dir = root.path().join("shared-cache");
        let apply = |bytes: &[u8]| {
            std::fs::write(&jar, bytes).unwrap();
            let hash = compute_file_hash(&jar);
            let mut db = VlieDatabase::new();
            let warnings = apply_classpath(
                &mut db,
                ClasspathScan::reconciled(
                    vec![JarEntry::new(jar.clone(), hash)],
                    Vec::new(),
                    &[root.path().into()],
                    &shared_cache_dir,
                ),
            );
            assert!(warnings.is_empty());
            hash
        };
        // The fixture owns both the archive and its shared cache, so a peer's
        // write lock cannot turn reconciliation into a read-only scan.
        let old = apply(b"archive a");
        let store = Store::shared(&shared_cache_dir).unwrap();
        let key = vlie_store::archive_key(&old, "p/A.class");
        store
            .write(|w| {
                w.put(
                    Table::DeclIndex,
                    &old,
                    &vlie_stubs::JarClassIndex::default(),
                )?;
                w.put(
                    Table::Stubs,
                    &key,
                    &vlie_stubs::ClassStub::new("p.A".into()),
                )
            })
            .unwrap();
        let present = || {
            store.present_masks(
                &[old.to_vec(), key.clone()],
                &[Table::Stubs, Table::DeclIndex],
            )
        };
        assert_eq!(present(), [Table::DeclIndex.bit(), Table::Stubs.bit()]);
        assert_ne!(apply(b"archive b"), old);
        assert_eq!(present(), [0, 0]);
    }

    #[test]
    fn a_toolchain_platform_is_the_modules_system() {
        let archive = |path: &str, release: Option<u16>| vlie_salsa::PlatformArchive {
            path: PathBuf::from(path),
            release,
        };
        let workspace = archive("/jdk25/lib/modules", None);
        let parse = |args: &[&str]| {
            vlie_salsa::JavacOptions::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
        };
        let jdk21_image = archive("/jdk21/lib/modules", None);
        let jdk21 = Some(&jdk21_image);
        let jdk25 = Some(&workspace);
        let toolchain = [jdk21, jdk21];
        assert_eq!(
            toolchain_system(parse(&["-source", "11"]), toolchain, Some(&workspace))
                .system
                .as_deref(),
            Some("/jdk21/lib/modules")
        );
        assert_eq!(
            toolchain_system(parse(&["-source", "11"]), [jdk25], Some(&workspace)).system,
            None
        );
        assert_eq!(
            toolchain_system(parse(&[]), [jdk21, jdk25], Some(&workspace)).system,
            None
        );
        assert_eq!(
            toolchain_system(parse(&["--system", "none"]), toolchain, Some(&workspace))
                .system
                .as_deref(),
            Some("none")
        );
        // ADR-0645: `ct.sym` at a release is `--release`'s view, no system.
        let release_17 = archive("/jdk25/lib/ct.sym", Some(17));
        assert_eq!(
            toolchain_system(parse(&[]), [Some(&release_17)], Some(&workspace)).system,
            None
        );
    }

    /// REQ-9471: a compilation whose toolchain JDK has an image Vlie can't
    /// read compiles against the detected JDK's view at its level, never
    /// against the unreadable image as an empty platform.
    #[test]
    fn an_unreadable_toolchain_image_falls_back_to_the_detected_jdk() {
        let detected = platform_view(Some(11));
        if vlie_common::testing::lacks("a JDK (JAVA_HOME)", detected.is_some()) {
            return;
        }
        let (view, view_release) = detected.unwrap();
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Main.java"), "class Main {}").unwrap();
        // A feature version no detected JDK has, so the toolchain's own
        // image is the one its compilation would read.
        let home = tmp.path().join("jdk-99");
        std::fs::create_dir_all(home.join("lib")).unwrap();
        std::fs::write(home.join("release"), "JAVA_VERSION=\"99\"\n").unwrap();
        let image = home.join("lib/modules");
        std::fs::write(&image, b"not a runtime image").unwrap();
        let config = vlie_project::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some("maven".to_string()),
            modules: vec![vlie_project::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":".to_string(),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project::sync::SourceRootConfig {
                    path: "src/main/java".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: None,
                compilations: vec![vlie_project::sync::CompilationConfig {
                    name: "main".to_string(),
                    source_roots: vec!["src/main/java".to_string()],
                    scopes: vec!["main".to_string()],
                    depends_on: Vec::new(),
                    target_platform: Default::default(),
                    kmp_depends_on: Vec::new(),
                    kmp_variants: None,
                    kmp_metadata_visibility: None,
                    kmp_default_source_set: false,
                    friend_module_compilations: Vec::new(),
                    friend_compilations: Vec::new(),
                    kotlin_compiler_args: None,
                    java_release: None,
                    java_source: Some(11),
                    java_compiler_args: None,
                    java_compiler_command_line: false,
                    java_home: Some(home.to_string_lossy().into_owned()),
                    java_output: None,
                    other_outputs: Vec::new(),
                    classpath: Vec::new(),
                    source_filter: None,
                    classpath_incomplete: false,
                    generated_sources_incomplete: false,
                }],
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let scan = scan_classpath(&[tmp.path().to_path_buf()]);
        assert!(
            scan.0.iter().all(|jar| jar.path != image),
            "the unreadable image joined the classpath"
        );
        assert!(
            scan.0
                .iter()
                .any(|jar| jar.path == view && jar.release == view_release),
            "the detected JDK's view at 11 is missing from the classpath"
        );
        let [ClasspathWarning::UnreadableToolchain(warning)] = scan.1.as_slice() else {
            panic!("one warning for the toolchain JDK, got {:?}", scan.1);
        };
        assert_eq!(warning.home, home);
        assert!(
            warning.reason.contains("isn't a jimage runtime image"),
            "{}",
            warning.reason
        );

        let modules = resolve_synced_modules(tmp.path()).expect("the synced module");
        let platform = modules[0].compilations["main"].platform.clone();
        assert_eq!(
            platform,
            Some(vlie_salsa::PlatformArchive {
                path: view,
                release: view_release,
            })
        );
    }

    #[test]
    fn bootstrap_populates_workspace_from_plain_directory() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
        std::fs::write(tmp.path().join("Bar.kt"), "class Bar").unwrap();
        std::fs::write(tmp.path().join("README.md"), "not source").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        assert_eq!(report.files_indexed.len(), 2);
        assert_eq!(report.source_roots, vec![tmp.path().to_path_buf()]);

        let workspace = db.workspace().expect("workspace should be set");
        assert_eq!(workspace.files(&db).len(), 2);

        for &file_id in &report.files_indexed {
            let sf = db.lookup_file(file_id).expect("file should be interned");
            assert!(!sf.content(&db).is_empty());
        }
        assert_eq!(
            db.availability(),
            vlie_salsa::AvailabilityLevel::FullyParsed
        );
    }

    /// REQ-1032: reaching a file the database already holds, as a rescan of
    /// overlapping roots or of a root with an open document does, updates
    /// its one `SourceFile` in place instead of minting a second input.
    #[test]
    fn reinterning_a_held_file_keeps_its_one_source_file() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("Foo.java");
        std::fs::write(&path, "class Foo {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let file_id = vfs.lookup(&path).expect("the file is interned");
        let first = db.lookup_file(file_id).expect("the file has an input");

        std::fs::write(&path, "class Foo { int x; }").unwrap();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let second = db.lookup_file(file_id).expect("the file keeps its input");
        assert!(first == second, "the file keeps one input");
        assert_eq!(&*second.content(&db).to_string(), "class Foo { int x; }");
    }

    /// REQ-1008, REQ-7029: deduplication compares what the VFS reader
    /// decodes, with the byte sequences it couldn't map: identical bytes
    /// that two encodings decode differently are two files, so are
    /// different undecodable bytes that leave the same text, and different
    /// bytes that decode alike, a BOM and none, are one.
    #[test]
    fn deduplication_compares_decoded_text_and_undecodable_bytes() {
        let tmp = tempfile::TempDir::new().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = tmp.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let owner = |reader: &vlie_vfs::DiskReader, first: &Path, second: &Path| {
            let mut seen = FxHashMap::default();
            assert!(
                earlier_copy_owner(
                    &crate::layout::SourceFingerprint::read(reader, first),
                    first,
                    None,
                    &mut seen,
                    &None
                )
                .is_none()
            );
            earlier_copy_owner(
                &crate::layout::SourceFingerprint::read(reader, second),
                second,
                None,
                &mut seen,
                &None,
            )
            .is_some()
        };

        let latin = tmp.path().join("latin");
        std::fs::create_dir(&latin).unwrap();
        let mut reader = Vfs::new().disk_reader();
        reader.set_source_encodings([(
            latin.clone(),
            vlie_vfs::SourceEncoding::javac(Some("ISO-8859-1")),
        )]);
        let bytes = b"class A { String s = \"\xe9\"; }";
        let (plain, in_latin) = (write("A.java", bytes), latin.join("A.java"));
        std::fs::write(&in_latin, bytes).unwrap();
        assert!(
            !owner(&reader, &plain, &in_latin),
            "two encodings, two files"
        );

        let reader = Vfs::new().disk_reader();
        let (ff, fe) = (
            write("Ff.java", b"class A { String s = \"\xff\"; }"),
            write("Fe.java", b"class A { String s = \"\xfe\"; }"),
        );
        assert!(!owner(&reader, &ff, &fe), "different undecodable bytes");

        let (bare, bom) = (
            write("Bare.java", b"class B {}"),
            write("Bom.java", b"\xef\xbb\xbfclass B {}"),
        );
        assert!(owner(&reader, &bare, &bom), "a BOM decodes away");
    }

    /// REQ-1032, REQ-1033: a scan that reaches a document an editor holds
    /// open, as the language server's install does, updates the document's
    /// one input in place with the editor's text, at the editor's `LOW`.
    #[test]
    fn rescanning_an_open_document_keeps_its_input_and_text() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("Foo.java");
        std::fs::write(&path, "class Foo {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let file_id = vfs.lookup(&path).expect("the file is interned");
        let first = db.lookup_file(file_id).expect("the file has an input");
        assert_eq!(db.file_durability(file_id), Some(salsa::Durability::MEDIUM));

        vfs.set_overlay(file_id, "class Foo { int open; }");
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let second = db.lookup_file(file_id).expect("the file keeps its input");
        assert!(first == second, "the document keeps one input");
        assert_eq!(second.content(&db).to_string(), "class Foo { int open; }");
        assert_eq!(db.file_durability(file_id), Some(salsa::Durability::LOW));
    }

    /// REQ-8540, issue #508: `Workspace.files` keeps the order the walk
    /// discovered the files in, so when two files declare the same type the
    /// one that wins is the same on every run.
    #[test]
    fn bootstrap_keeps_workspace_files_in_discovery_order() {
        let tmp = tempfile::TempDir::new().unwrap();
        let names: Vec<String> = (0..12).map(|i| format!("F{i:02}.java")).collect();
        for (i, name) in names.iter().enumerate().rev() {
            std::fs::write(tmp.path().join(name), format!("class F{i:02} {{}}")).unwrap();
        }

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let workspace = db.workspace().expect("workspace should be set");
        let found: Vec<String> = workspace
            .files(&db)
            .iter()
            .map(|&id| {
                vfs.file_path(id)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(found, names);
    }

    #[cfg(unix)]
    #[test]
    fn discovery_resolves_the_root_without_following_nested_links() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("real");
        let alias = tmp.path().join("alias");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("A.java"), "class A {}").unwrap();
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        std::os::unix::fs::symlink(root.join("A.java"), root.join("B.java")).unwrap();
        let scan = discover_workspace(&alias, &Vfs::new().disk_reader());
        assert_eq!(
            scan.files,
            [(
                root.canonicalize().unwrap().join("A.java"),
                FileLanguage::Java
            )]
        );
    }

    /// Regression: a Gradle "precompiled script plugin" — an arbitrarily
    /// named `*.gradle.kts` file under `buildSrc/src/main/kotlin/` — is a
    /// build script, not application source, even when that directory is an
    /// explicitly *synced* source root (as `buildSrc`'s own merged model
    /// reports it, so its real hand-written sources get a classpath). The
    /// generic `target/`/`build/` exclusion heuristic a synced root
    /// deliberately overrides (see the comment above `walk_source_files`'s
    /// call site) does not apply here — a `.gradle.kts` file is never
    /// legitimate Kotlin application source, regardless of which root
    /// reported it — so `walk_source_files` must filter it out directly.
    #[test]
    fn walk_source_files_excludes_build_scripts_even_under_a_trusted_root() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(tmp.path().join("src/main/kotlin")).unwrap();
        std::fs::write(
            tmp.path().join("src/main/kotlin/Common.kt"),
            "fun helper() {}",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("src/main/kotlin/my-plugin.gradle.kts"),
            "plugins { `kotlin-dsl` }",
        )
        .unwrap();

        let files = walk_source_files(tmp.path(), &mut Vec::new());
        let names: Vec<String> = files
            .iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();

        assert!(names.contains(&"Common.kt".to_string()));
        assert!(
            !names.contains(&"my-plugin.gradle.kts".to_string()),
            "a precompiled script plugin must never be walked as source, got {names:?}"
        );
    }

    /// Regression test: a `.java` file sitting under `src/test/resources`
    /// (or `src/main/resources`) is real-world fixture data — a sample file
    /// another module's test suite parses as literal input, not code meant
    /// to compile — but `detect_source_roots`'s convention list still
    /// reports the resource directory itself (tagged `Resource`/
    /// `TestResource`, no `language`) alongside the real Java/Kotlin roots.
    /// Before this fix, `resolve_convention_modules` walked it unfiltered,
    /// treating it as a genuine convention-detected module source root — so
    /// the file was analyzed as real project code, with a full classpath
    /// expectation, rather than falling only to the workspace-root catch-all
    /// (and being marked classpath-incomplete there, same as any other
    /// catch-all-only file).
    #[test]
    fn bootstrap_excludes_resource_directories_from_convention_source_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        let src_main_java = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src_main_java).unwrap();
        std::fs::write(src_main_java.join("Main.java"), "class Main {}").unwrap();
        let test_resources = tmp.path().join("src/test/resources");
        std::fs::create_dir_all(&test_resources).unwrap();
        std::fs::write(test_resources.join("Fixture.java"), "class Fixture {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let contents: FxHashSet<String> = report
            .files_indexed
            .iter()
            .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
            .collect();
        assert!(contents.contains("class Main {}"));
        assert!(
            !contents.contains("class Fixture {}"),
            "a .java file under a resource directory must not be indexed at all — no \
             build tool ever compiles anything found there"
        );
    }

    /// Regression test: same outcome as the resource-directory test above,
    /// for a non-standard sibling directory under
    /// `src/main`/`src/test` — javaparser's own `src/test/test_sourcecode/`,
    /// a tree of real-world sample files used as literal parser-test input —
    /// is not a source, resource, or module root by any Maven/Gradle
    /// convention. `walk_source_files` prunes it entirely, so it is never
    /// indexed at all, not even via the catch-all.
    #[test]
    fn bootstrap_excludes_non_standard_src_subdirectories_entirely() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        let src_main_java = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src_main_java).unwrap();
        std::fs::write(src_main_java.join("Main.java"), "class Main {}").unwrap();
        let test_sourcecode = tmp.path().join("src/test/test_sourcecode");
        std::fs::create_dir_all(&test_sourcecode).unwrap();
        std::fs::write(test_sourcecode.join("Sample.java"), "class Sample {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let contents: FxHashSet<String> = report
            .files_indexed
            .iter()
            .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
            .collect();
        assert!(contents.contains("class Main {}"));
        assert!(
            !contents.contains("class Sample {}"),
            "a file under a non-standard src/test subdirectory must not be indexed at all"
        );
    }

    #[test]
    fn bootstrap_indexes_convention_source_roots_and_the_wider_catch_all() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        let src_main_java = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src_main_java).unwrap();
        std::fs::write(src_main_java.join("Main.java"), "class Main {}").unwrap();
        // Outside any convention source root — still indexed via the
        // unconditional whole-workspace-root catch-all (see
        // `resolve_modules`'s doc comment), just without a resolved target
        // version tag (default, not the module's own Java 8 in a real
        // Gradle project without version info here).
        std::fs::write(tmp.path().join("Scratch.java"), "class Scratch {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        // The catch-all also picks up the (empty) `build.gradle` itself
        // (recognized as Groovy source) — this test only cares about the
        // two Java files.
        let java_contents: FxHashSet<String> = report
            .files_indexed
            .iter()
            .filter(|&&id| vfs.language(id) == FileLanguage::Java)
            .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
            .collect();
        assert_eq!(
            java_contents,
            ["class Main {}".to_string(), "class Scratch {}".to_string()]
                .into_iter()
                .collect::<FxHashSet<_>>()
        );
    }

    #[test]
    fn bootstrap_marks_unsynced_build_sources_and_catch_all_incomplete() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        let src_main_java = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&src_main_java).unwrap();
        std::fs::write(src_main_java.join("Main.java"), "class Main {}").unwrap();
        // Only reached via the catch-all, unlike Main.java above — must be
        // marked classpath-incomplete so classpath-dependent diagnostics get
        // suppressed for it downstream (see `vlie-analysis::all_diagnostics`).
        std::fs::write(tmp.path().join("Scratch.java"), "class Scratch {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let main = vfs.lookup(&src_main_java.join("Main.java")).unwrap();
        let scratch = vfs.lookup(&tmp.path().join("Scratch.java")).unwrap();
        let completeness = db.classpath_completeness().unwrap();
        assert!(completeness.is_incomplete(&db, main));
        assert!(completeness.is_incomplete(&db, scratch));

        let model = project(vec![module_with_roots(
            "app",
            &[("src/main/java", false)],
            &[],
        )]);
        vlie_project::write_project_config(tmp.path(), &model).unwrap();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let completeness = db.classpath_completeness().unwrap();
        assert!(!completeness.is_incomplete(&db, main));
        assert!(completeness.is_incomplete(&db, scratch));
    }

    /// Regression test: an already-synced project model (`.vlie/project.json`,
    /// written by `vlie sync` or the check-corpus tooling) must be consulted
    /// alongside convention-based guessing — a non-standard source directory
    /// (a custom Gradle `sourceSets` layout like `src/main/java21`, which the
    /// directory-existence convention heuristic has no way to discover)
    /// resolves correctly when the sync already named it.
    #[test]
    fn workspace_descriptor_follows_the_synced_build_system() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
        std::fs::write(root.join("build.gradle.kts"), "").unwrap();
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(root.join(".vlie/project.json"), serde_json::json!({"version": 2, "build_system": "maven", "modules": [{"id": ":app", "path": ".", "source_roots": [{"path": "src/main/java", "kind": "source", "language": "java"}], "dependencies": []}]}).to_string()).unwrap();
        write_java(root, "src/main/java/A.java", "class A {}");
        let mut db = vlie_salsa::VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, root);
        let root_id = vlie_common::logical_path(&root.canonicalize().unwrap());
        let descriptors = db.compiler_options().unwrap().descriptors(&db);
        assert_eq!(descriptors.get(&root_id), Some(&root.join("pom.xml")));
    }

    #[test]
    fn bootstrap_uses_an_already_synced_project_models_non_standard_source_root() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        let custom_src = tmp.path().join("src/main/java21");
        std::fs::create_dir_all(&custom_src).unwrap();
        std::fs::write(custom_src.join("Main.java"), "class Main {}").unwrap();
        // The conventional location exists too, but is empty — it must not
        // manufacture a duplicate or spurious second file.
        let conventional_src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&conventional_src).unwrap();

        let config = vlie_project::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some("gradle".to_string()),
            modules: vec![vlie_project::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":".to_string(),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project::sync::SourceRootConfig {
                    path: "src/main/java21".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        // The whole-workspace-root catch-all (see `resolve_modules`'s doc
        // comment) also picks up `build.gradle` itself (recognized as
        // Groovy source) — this test only cares that the synced module's
        // own non-standard source root resolved its one real Java file,
        // and that it was not duplicated with the (empty) conventional one.
        let java_contents: Vec<String> = report
            .files_indexed
            .iter()
            .filter(|&&id| vfs.language(id) == FileLanguage::Java)
            .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
            .collect();
        assert_eq!(java_contents, vec!["class Main {}".to_string()]);
    }

    /// REQ-3418: a synced module's kotlinc arguments turn on the Kotlin
    /// language features its files' feature-gated levels follow, and its
    /// language version, given as a patch release, is read as its major and
    /// minor numbers.
    #[test]
    fn a_modules_kotlinc_arguments_reach_its_files_language_features() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        let src = tmp.path().join("src/main/kotlin");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Main.kt"), "fun main() {}").unwrap();

        let config = vlie_project::ProjectConfig {
            build_files: None,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some("gradle".to_string()),
            modules: vec![vlie_project::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":".to_string(),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project::sync::SourceRootConfig {
                    path: "src/main/kotlin".to_string(),
                    kind: "source".to_string(),
                    language: Some("kotlin".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: Some(vlie_project::sync::CompilerConfig {
                    java_release: None,
                    java_source: None,
                    java_target: None,
                    kotlin_version: Some("2.1.20".to_string()),
                    kotlin_api_version: None,
                    kotlin_language_version: Some("1.9.0".to_string()),
                    kotlin_plugin_ids: Vec::new(),
                    annotation_processors: Vec::new(),
                    java_compiler_args: Vec::new(),
                    java_compiler_command_line: false,
                    kotlin_compiler_args: vec![
                        "-XXLanguage:+ForbidParenthesizedLhsInAssignments".to_string(),
                    ],
                }),
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let main = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).file_name().unwrap() == "Main.kt")
            .unwrap();
        let versions = vlie_salsa::resolve_target_versions(&db, main);
        assert_eq!(versions.kotlin, vlie_common::KotlinVersion::V1_9);
        assert!(versions.kotlin_feature_enabled("ForbidParenthesizedLhsInAssignments"));
        assert_eq!(
            vlie_salsa::diagnostic_level(
                &db,
                main,
                vlie_common::DiagnosticKind::KWrappedLhsInAssignment
            ),
            vlie_common::Severity::Error
        );
    }

    /// REQ-9502: a synced module's declared Kotlin language version is its
    /// `TargetVersions::kotlin`. Gradle sync records a declared
    /// `languageVersion` as a `-language-version` argument of the module or
    /// of a compilation and the plugin release, as three numbers, as
    /// `kotlin_version`; Maven sync records `kotlin_language_version`. A
    /// `-language-version` argument wins over `kotlin_language_version`, and
    /// the plugin release stands in as its major and minor numbers.
    #[test]
    fn a_synced_modules_declared_kotlin_version_is_its_target() {
        struct Declared<'a> {
            version: Option<&'a str>,
            language: Option<&'a str>,
            module_args: &'a [&'a str],
            compilation_args: Option<&'a [&'a str]>,
        }
        let target = |build_system: &str, declared: Declared| {
            let args = |args: &[&str]| args.iter().map(|a| (*a).to_string()).collect::<Vec<_>>();
            let tmp = tempfile::TempDir::new().unwrap();
            let src = tmp.path().join("src/main/kotlin");
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("Main.kt"), "fun main() {}").unwrap();
            let compiler = vlie_project::sync::CompilerConfig {
                java_release: Some(17),
                java_source: None,
                java_target: None,
                kotlin_version: declared.version.map(str::to_string),
                kotlin_api_version: None,
                kotlin_language_version: declared.language.map(str::to_string),
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: Vec::new(),
                java_compiler_args: Vec::new(),
                java_compiler_command_line: false,
                kotlin_compiler_args: args(declared.module_args),
            };
            let config = vlie_project::ProjectConfig {
                build_files: None,
                module_edges_complete: None,
                included_builds: Vec::new(),
                failed_builds: Vec::new(),
                jar_pool: Vec::new(),
                working_set: Vec::new(),
                version: 1,
                synced_at: None,
                build_system: Some(build_system.to_string()),
                modules: vec![vlie_project::ModuleConfig {
                    dependency_refs: Vec::new(),
                    id: ":".to_string(),
                    display_name: None,
                    path: None,
                    source_roots: vec![vlie_project::sync::SourceRootConfig {
                        path: "src/main/kotlin".to_string(),
                        kind: "source".to_string(),
                        language: Some("kotlin".to_string()),
                        generated: false,
                        package_prefix: None,
                        excludes: Vec::new(),
                    }],
                    dependencies: Vec::new(),
                    module_deps: Vec::new(),
                    compiler: Some(compiler),
                    compilations: declared
                        .compilation_args
                        .map(|compilation_args| vlie_project::sync::CompilationConfig {
                            name: "main".to_string(),
                            source_roots: vec!["src/main/kotlin".to_string()],
                            scopes: vec!["compile".to_string()],
                            kotlin_compiler_args: Some(args(compilation_args)),
                            ..Default::default()
                        })
                        .into_iter()
                        .collect(),
                    java_module: None,
                    declared_java_module: None,
                    coordinates: None,
                    exported_classpath: Vec::new(),
                    exported_classpath_incomplete: false,
                    unresolved_dependencies: Vec::new(),
                }],
            };
            vlie_project::write_project_config(tmp.path(), &config).unwrap();
            let mut db = VlieDatabase::new();
            let mut vfs = Vfs::new();
            let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
            assert_eq!(report.files_indexed.len(), 1);
            vlie_salsa::resolve_target_versions(&db, report.files_indexed[0]).kotlin
        };
        let none = Declared {
            version: None,
            language: None,
            module_args: &[],
            compilation_args: None,
        };
        let cases = [
            // The plugin release stands in as its major and minor numbers.
            (
                "gradle",
                Declared {
                    version: Some("2.0.0"),
                    ..none
                },
                vlie_common::KotlinVersion::new(2, 0),
            ),
            // A declared `languageVersion`, as Gradle sync writes it.
            (
                "gradle",
                Declared {
                    version: Some("2.0.0"),
                    module_args: &["-language-version", "1.9"],
                    ..none
                },
                vlie_common::KotlinVersion::V1_9,
            ),
            (
                "gradle",
                Declared {
                    version: Some("2.0.0"),
                    compilation_args: Some(&["-language-version", "1.9"]),
                    ..none
                },
                vlie_common::KotlinVersion::V1_9,
            ),
            // The arguments win over `kotlin_language_version`.
            (
                "maven",
                Declared {
                    version: Some("2.1.20"),
                    language: Some("1.9"),
                    module_args: &["-language-version=2.0"],
                    ..none
                },
                vlie_common::KotlinVersion::new(2, 0),
            ),
            (
                "maven",
                Declared {
                    version: Some("2.1.20"),
                    language: Some("1.9"),
                    ..none
                },
                vlie_common::KotlinVersion::V1_9,
            ),
            ("maven", none, vlie_common::KotlinVersion::default()),
        ];
        for (build_system, declared, expected) in cases {
            assert_eq!(target(build_system, declared), expected);
        }
    }

    /// REQ-9721: a module whose kotlinc arguments carry `-Wextra` runs the
    /// K29 `-Wextra` checks on its files, a module with
    /// `-Xuse-fir-experimental-checkers` runs EMPTY_RANGE, and a module with
    /// neither leaves them off.
    #[test]
    fn a_modules_wextra_turns_on_the_k29_checks() {
        let check = |args: &[&str], off: &[&str], levels: &[(&str, vlie_common::Severity)]| {
            let tmp = tempfile::TempDir::new().unwrap();
            std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
            let src = tmp.path().join("src/main/kotlin");
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("Main.kt"), "fun main() { val x = 1 }").unwrap();
            let config = vlie_project::ProjectConfig {
                build_files: None,
                module_edges_complete: None,
                included_builds: Vec::new(),
                failed_builds: Vec::new(),
                jar_pool: Vec::new(),
                working_set: Vec::new(),
                version: 1,
                synced_at: None,
                build_system: Some("gradle".to_string()),
                modules: vec![vlie_project::ModuleConfig {
                    dependency_refs: Vec::new(),
                    id: ":".to_string(),
                    display_name: None,
                    path: None,
                    source_roots: vec![vlie_project::sync::SourceRootConfig {
                        path: "src/main/kotlin".to_string(),
                        kind: "source".to_string(),
                        language: Some("kotlin".to_string()),
                        generated: false,
                        package_prefix: None,
                        excludes: Vec::new(),
                    }],
                    dependencies: Vec::new(),
                    module_deps: Vec::new(),
                    compiler: Some(vlie_project::sync::CompilerConfig {
                        java_release: None,
                        java_source: None,
                        java_target: None,
                        kotlin_version: Some("2.1.20".to_string()),
                        kotlin_api_version: None,
                        kotlin_language_version: None,
                        kotlin_plugin_ids: Vec::new(),
                        annotation_processors: Vec::new(),
                        java_compiler_args: Vec::new(),
                        java_compiler_command_line: false,
                        kotlin_compiler_args: args.iter().map(|a| a.to_string()).collect(),
                    }),
                    compilations: Vec::new(),
                    java_module: None,
                    declared_java_module: None,
                    coordinates: None,
                    exported_classpath: Vec::new(),
                    exported_classpath_incomplete: false,
                    unresolved_dependencies: Vec::new(),
                }],
            };
            vlie_project::write_project_config(tmp.path(), &config).unwrap();
            let mut db = VlieDatabase::new();
            let mut vfs = Vfs::new();
            let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
            let main = report
                .files_indexed
                .iter()
                .copied()
                .find(|&id| vfs.file_path(id).file_name().unwrap() == "Main.kt")
                .unwrap();
            let config = vlie_salsa::DiagnosticsConfig::new(
                &db,
                off.iter().map(|c| c.to_string()).collect(),
                Default::default(),
                levels.iter().map(|(c, s)| (c.to_string(), *s)).collect(),
                Default::default(),
                true,
                None,
                None,
            );
            vlie_salsa::Db::set_diagnostics_config(&mut db, config);
            vlie_common::DiagnosticKind::ALL
                .iter()
                .copied()
                .filter(|kind| kind.kotlinc_extra_warning() || kind.kotlinc_experimental_checker())
                .map(|kind| vlie_salsa::check_enabled(&db, main, kind))
                .collect::<Vec<_>>()
        };
        use vlie_common::Severity;
        let (on, off) = (true, false);
        assert_eq!(
            check(&["-Wextra"], &[], &[]),
            [on, on, on, on, on, on, off],
            "`-Wextra` turns on the theme-29 warnings and not EMPTY_RANGE"
        );
        assert_eq!(
            check(&["-Xuse-fir-experimental-checkers"], &[], &[]),
            [off, off, off, off, off, off, on]
        );
        assert_eq!(check(&["-progressive"], &[], &[]), [off; 7]);
        assert_eq!(check(&[], &[], &[]), [off; 7]);
        // kotlinc prints no warning under `-nowarn`, the flags included.
        assert_eq!(
            check(
                &["-Wextra", "-Xuse-fir-experimental-checkers", "-nowarn"],
                &[],
                &[]
            ),
            [off; 7]
        );
        // A `[lint.rules]` entry decides per code: `"off"` silences one
        // code and leaves the others on, and a level turns a code on in a
        // module without `-Wextra`.
        assert_eq!(
            check(&["-Wextra"], &["K29001"], &[]),
            [off, on, on, on, on, on, off]
        );
        assert_eq!(
            check(&["-Wextra"], &[], &[("K29002", Severity::Error)]),
            [on, on, on, on, on, on, off]
        );
        assert_eq!(
            check(&[], &[], &[("K29002", Severity::Error)]),
            [off, on, off, off, off, off, off]
        );
        assert_eq!(
            check(&[], &[], &[("K32002", Severity::Warning)]),
            [off, off, off, off, off, off, on]
        );
    }

    /// REQ-8268, REQ-8269, REQ-8271: a Java file decodes with its module's
    /// `-encoding`, a module that states none decodes as UTF-8 and records
    /// the byte it can't map, and a file read again decodes the same way.
    #[test]
    fn each_module_decodes_its_files_with_its_own_encoding() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
        // The two files differ, as byte-identical files are one file.
        for (dir, text) in [
            ("latin/src", b"class A { String s = \"\xe9\"; }"),
            ("plain/src", b"class B { String s = \"\xe9\"; }"),
        ] {
            let src = tmp.path().join(dir);
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("A.java"), text).unwrap();
        }
        let module = |id: &str, args: &[&str]| vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: id.to_string(),
            display_name: None,
            path: Some(id.trim_start_matches(':').to_string()),
            source_roots: vec![vlie_project::sync::SourceRootConfig {
                path: format!("{}/src", id.trim_start_matches(':')),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: Some(vlie_project::sync::CompilerConfig {
                java_release: None,
                java_source: None,
                java_target: None,
                kotlin_version: None,
                kotlin_api_version: None,
                kotlin_language_version: None,
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: Vec::new(),
                java_compiler_args: args.iter().map(|a| a.to_string()).collect(),
                java_compiler_command_line: false,
                kotlin_compiler_args: Vec::new(),
            }),
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        let config = vlie_project::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some("maven".to_string()),
            modules: vec![
                module(":latin", &["-encoding", "ISO-8859-1"]),
                module(":plain", &[]),
            ],
        };
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let file = |vfs: &Vfs, dir: &str| vfs.lookup(&tmp.path().join(dir).join("A.java")).unwrap();
        let latin = file(&vfs, "latin/src");
        let plain = file(&vfs, "plain/src");
        let source = |id| db.lookup_file(id).unwrap();
        assert_eq!(
            source(latin).content(&db).as_ref(),
            "class A { String s = \"\u{e9}\"; }"
        );
        assert_eq!(source(latin).undecodable(&db), None);
        assert_eq!(
            source(plain).content(&db).as_ref(),
            "class B { String s = \"\u{fffd}\"; }"
        );
        let undecodable = source(plain).undecodable(&db).unwrap();
        assert_eq!(undecodable.encoding, "UTF-8");
        assert_eq!(undecodable.sequences[0].hex(), "E9");

        std::fs::write(
            tmp.path().join("latin/src/A.java"),
            b"class A { String s = \"\xfe\"; }",
        )
        .unwrap();
        vfs.load_file(latin).unwrap();
        assert_eq!(
            vfs.content(latin).as_ref(),
            "class A { String s = \"\u{fe}\"; }"
        );
        assert_eq!(vfs.undecodable(latin), None);
    }

    /// REQ-9760: with a synced model, a file only convention detection finds,
    /// as in a module only an inactive profile lists, is outside the default
    /// build, and a synced module's file is in it.
    #[test]
    fn a_file_no_synced_module_claims_is_outside_the_default_build() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
        for (dir, class) in [
            ("core/src/main/java", "Core"),
            ("fuzz/src/main/java", "Fuzz"),
        ] {
            let src = tmp.path().join(dir);
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(
                src.join(format!("{class}.java")),
                format!("class {class} {{}}"),
            )
            .unwrap();
        }
        std::fs::write(tmp.path().join("fuzz/pom.xml"), "<project/>").unwrap();
        let config = project(vec![vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":core".to_string(),
            display_name: None,
            path: Some("core".to_string()),
            source_roots: vec![vlie_project::sync::SourceRootConfig {
                path: "core/src/main/java".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }]);
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let build = db
            .default_build()
            .expect("the bootstrap sets the default build");
        let mut seen = Vec::new();
        for &id in &report.files_indexed {
            let text = db.lookup_file(id).unwrap().content(&db).to_string();
            if text.starts_with("class ") {
                seen.push((text, build.builds(&db, id)));
            }
        }
        seen.sort();
        assert_eq!(
            seen,
            [
                ("class Core {}".to_string(), true),
                ("class Fuzz {}".to_string(), false)
            ]
        );
    }

    /// REQ-9903: a file its root's excludes name, which the build's compiler
    /// skips, is outside the default build, and its siblings are in it.
    #[test]
    fn a_file_its_root_excludes_is_outside_the_default_build() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
        let src = tmp.path().join("src");
        std::fs::create_dir_all(src.join("p")).unwrap();
        std::fs::write(src.join("module-info.java"), "module m {}").unwrap();
        std::fs::write(src.join("p/Kept.java"), "class Kept {}").unwrap();
        let config = project(vec![vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":m".to_string(),
            display_name: None,
            path: Some(".".to_string()),
            source_roots: vec![vlie_project::sync::SourceRootConfig {
                path: "src".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: vec!["module-info.java".to_string()],
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }]);
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let build = db
            .default_build()
            .expect("the bootstrap sets the default build");
        let mut seen = Vec::new();
        for &id in &report.files_indexed {
            let text = db.lookup_file(id).unwrap().content(&db).to_string();
            if text.starts_with("class ") || text.starts_with("module ") {
                seen.push((text, build.builds(&db, id)));
            }
        }
        seen.sort();
        assert_eq!(
            seen,
            [
                ("class Kept {}".to_string(), true),
                ("module m {}".to_string(), false)
            ]
        );
    }

    /// REQ-9760: a re-index after a sync that newly claims a file puts it in
    /// the default build, as the new model states.
    #[test]
    fn a_file_a_new_sync_claims_joins_the_default_build() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
        for (dir, class) in [
            ("core/src/main/java", "Core"),
            ("fuzz/src/main/java", "Fuzz"),
        ] {
            let src = tmp.path().join(dir);
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(
                src.join(format!("{class}.java")),
                format!("class {class} {{}}"),
            )
            .unwrap();
        }
        std::fs::write(tmp.path().join("fuzz/pom.xml"), "<project/>").unwrap();
        let module = |name: &str| vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: format!(":{name}"),
            display_name: None,
            path: Some(name.to_string()),
            source_roots: vec![vlie_project::sync::SourceRootConfig {
                path: format!("{name}/src/main/java"),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        vlie_project::write_project_config(tmp.path(), &project(vec![module("core")])).unwrap();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        vlie_project::write_project_config(
            tmp.path(),
            &project(vec![module("core"), module("fuzz")]),
        )
        .unwrap();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let build = db
            .default_build()
            .expect("the bootstrap sets the default build");
        let mut seen = Vec::new();
        for &id in &report.files_indexed {
            let text = db.lookup_file(id).unwrap().content(&db).to_string();
            if text.starts_with("class ") {
                seen.push((text, build.builds(&db, id)));
            }
        }
        seen.sort();
        assert_eq!(
            seen,
            [
                ("class Core {}".to_string(), true),
                ("class Fuzz {}".to_string(), true)
            ]
        );
    }

    /// ADR-0437: a synced module's source and test roots put their files in
    /// its `main` and `test` compilations, `main` without the test-scoped
    /// dependency, and the catch-all's files in no compilation.
    #[test]
    fn bootstrap_records_each_files_compilation() {
        let tmp = tempfile::TempDir::new().unwrap();
        for (dir, class) in [("src/main/java", "Main"), ("src/test/java", "MainTest")] {
            let src = tmp.path().join(dir);
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(
                src.join(format!("{class}.java")),
                format!("class {class} {{}}"),
            )
            .unwrap();
        }
        std::fs::write(tmp.path().join("Loose.java"), "class Loose {}").unwrap();
        let root = |path: &str, kind: &str| vlie_project::sync::SourceRootConfig {
            path: path.to_string(),
            kind: kind.to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        };
        let dependency = |path: &str, scope: &str| vlie_project::sync::DependencyConfig {
            id: path.to_string(),
            group: "g".to_string(),
            artifact: path.to_string(),
            version: "1".to_string(),
            classifier: None,
            path: path.to_string(),
            source_path: None,
            scope: scope.to_string(),
            direct: true,
        };
        let module = vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":app".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![
                root("src/main/java", "source"),
                root("src/test/java", "test"),
            ],
            dependencies: vec![
                dependency("/libs/guava.jar", "compile"),
                dependency("/libs/junit.jar", "test"),
            ],
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        vlie_project::write_project_config(tmp.path(), &project(vec![module])).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let compilations = db.file_compilations().expect("compilations are recorded");
        let of = |name: &str| {
            let id = report
                .files_indexed
                .iter()
                .copied()
                .find(|&id| vfs.file_path(id).ends_with(name))
                .unwrap();
            compilations
                .compilation_of(&db, id)
                .map(|c| (c.module.to_string(), c.name.to_string()))
        };
        assert_eq!(of("Main.java"), Some((":app".into(), "main".into())));
        assert_eq!(of("MainTest.java"), Some((":app".into(), "test".into())));
        assert_eq!(of("Loose.java"), None);

        let main = vlie_salsa::CompilationId {
            module: ":app".into(),
            name: "main".into(),
        };
        let test = vlie_salsa::CompilationId {
            module: ":app".into(),
            name: "test".into(),
        };
        let table = compilations.compilations(&db);
        assert_eq!(
            table[&main].archives.as_deref(),
            Some(&[PathBuf::from("/libs/guava.jar")][..])
        );
        assert_eq!(
            table[&test].archives.as_deref(),
            Some(
                &[
                    PathBuf::from("/libs/guava.jar"),
                    PathBuf::from("/libs/junit.jar")
                ][..]
            )
        );
        assert_eq!(table[&test].depends_on, [main]);
    }

    /// A compilation whose module depends on its own project, as a Gradle
    /// test suite's `implementation(project(project.path))` does, reads that
    /// module's `main`, though its model records no `depends_on`.
    #[test]
    fn a_module_dependency_on_itself_is_its_main_compilation() {
        let tmp = tempfile::TempDir::new().unwrap();
        for (dir, class) in [
            ("src/main/java", "Main"),
            ("src/demo/java", "Demo"),
            ("src/fixtures/java", "Fixture"),
        ] {
            let src = tmp.path().join(dir);
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(
                src.join(format!("{class}.java")),
                format!("class {class} {{}}"),
            )
            .unwrap();
        }
        let compilation =
            |name: &str, root: &str, scope: &str| vlie_project::sync::CompilationConfig {
                name: name.to_string(),
                source_roots: vec![root.to_string()],
                scopes: vec![scope.to_string()],
                depends_on: Vec::new(),
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_module_compilations: Vec::new(),
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release: None,
                java_source: None,
                java_compiler_args: None,
                java_compiler_command_line: false,
                java_home: None,
                java_output: None,
                other_outputs: Vec::new(),
                classpath: Vec::new(),
                source_filter: None,
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            };
        let root = |path: &str| vlie_project::sync::SourceRootConfig {
            path: path.to_string(),
            kind: "source".to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        };
        let module = vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![
                root("src/main/java"),
                root("src/demo/java"),
                root("src/fixtures/java"),
            ],
            dependencies: Vec::new(),
            module_deps: [
                // `main` reading its own project is no edge to itself.
                ("compile", None),
                ("demoTests", None),
                ("demoTests", Some("fixtures")),
                // A compilation the module doesn't have is no edge.
                ("demoTests", Some("absent")),
            ]
            .into_iter()
            .map(|(scope, compilation)| vlie_project::sync::ModuleDepConfig {
                id: ":".to_string(),
                scope: scope.to_string(),
                exported: false,
                compilation: compilation.map(str::to_string),
            })
            .collect(),
            compiler: None,
            compilations: vec![
                compilation("main", "src/main/java", "compile"),
                compilation("demoTests", "src/demo/java", "demoTests"),
                compilation("fixtures", "src/fixtures/java", "fixtures"),
            ],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        vlie_project::write_project_config(tmp.path(), &project(vec![module])).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let compilations = db.file_compilations().expect("compilations are recorded");
        let id = |name: &str| vlie_salsa::CompilationId {
            module: ":".into(),
            name: name.into(),
        };
        let table = compilations.compilations(&db);
        assert_eq!(
            table[&id("demoTests")].depends_on,
            [id("main"), id("fixtures")]
        );
        assert!(table[&id("main")].depends_on.is_empty());
        assert!(table[&id("fixtures")].depends_on.is_empty());
    }

    /// REQ-7930: a compilation whose build passes its dependencies to javac on the
    /// module path, as elasticsearch's x-pack plugins do for `main` alone,
    /// reads those archives, though its recorded class path names none of
    /// them and its module's test compilation lists them.
    #[test]
    fn a_compilation_reads_the_archives_its_module_path_names() {
        let tmp = tempfile::TempDir::new().unwrap();
        for (dir, class) in [("src/main/java", "Main"), ("src/test/java", "MainTest")] {
            let src = tmp.path().join(dir);
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(
                src.join(format!("{class}.java")),
                format!("class {class} {{}}"),
            )
            .unwrap();
        }
        let root = |path: &str, kind: &str| vlie_project::sync::SourceRootConfig {
            path: path.to_string(),
            kind: kind.to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        };
        let dependency = |path: &str, scope: &str| vlie_project::sync::DependencyConfig {
            id: path.to_string(),
            group: "g".to_string(),
            artifact: path.to_string(),
            version: "1".to_string(),
            classifier: None,
            path: path.to_string(),
            source_path: None,
            scope: scope.to_string(),
            direct: true,
        };
        let compilation = |name: &str,
                           roots: &[&str],
                           classpath: Vec<vlie_project::sync::ClasspathItem>,
                           args: Option<Vec<String>>| {
            vlie_project::sync::CompilationConfig {
                name: name.to_string(),
                source_roots: roots.iter().map(|r| r.to_string()).collect(),
                scopes: vec![name.to_string()],
                depends_on: Vec::new(),
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_module_compilations: Vec::new(),
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release: None,
                java_source: None,
                java_compiler_args: args,
                java_compiler_command_line: false,
                java_home: None,
                java_output: None,
                other_outputs: Vec::new(),
                classpath,
                source_filter: None,
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            }
        };
        let archive = |index| vlie_project::sync::ClasspathItem::Archive { index };
        let module = vlie_project::ModuleConfig {
            dependency_refs: (0..3)
                .map(|index| vlie_project::sync::DependencyRef {
                    index,
                    scope: "test".to_string(),
                })
                .collect(),
            id: ":esql".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![
                root("src/main/java", "source"),
                root("src/test/java", "test"),
            ],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: vec![
                compilation(
                    "main",
                    &["src/main/java"],
                    vec![archive(0)],
                    Some(vec![
                        "--add-modules=ALL-MODULE-PATH".to_string(),
                        "--module-path=/libs/lucene-core.jar:/libs/mods".to_string(),
                    ]),
                ),
                compilation(
                    "test",
                    &["src/test/java"],
                    vec![archive(0), archive(1), archive(2)],
                    None,
                ),
            ],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        let mut config = project(vec![module]);
        config.jar_pool = vec![
            dependency("/libs/jts.jar", "compile"),
            dependency("/libs/lucene-core.jar", "test"),
            dependency("/libs/mods/hppc.jar", "test"),
        ];
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let compilations = db.file_compilations().expect("compilations are recorded");
        let main = vlie_salsa::CompilationId {
            module: ":esql".into(),
            name: "main".into(),
        };
        assert_eq!(
            compilations.compilations(&db)[&main].archives.as_deref(),
            Some(
                &[
                    PathBuf::from("/libs/lucene-core.jar"),
                    PathBuf::from("/libs/mods/hppc.jar"),
                    PathBuf::from("/libs/jts.jar"),
                ][..]
            )
        );
    }

    /// Two directories of a module source path whose descriptors are byte
    /// for byte the same both stay in the workspace, because each declares
    /// the module of its own directory, while two identical sources with no
    /// placement are still read once.
    #[test]
    fn identical_descriptors_of_two_module_directories_both_stay() {
        let tmp = tempfile::TempDir::new().unwrap();
        for dir in ["m1x", "m2x"] {
            let src = tmp.path().join(dir);
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("module-info.java"), "module blah {}").unwrap();
        }
        for dir in ["a", "b"] {
            let src = tmp.path().join(dir).join("p");
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("C.java"), "package p; class C {}").unwrap();
        }
        let module = |name: &str, placed: bool| vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: format!(":{name}"),
            display_name: None,
            path: None,
            source_roots: vec![vlie_project::sync::SourceRootConfig {
                path: name.to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: placed.then(|| vlie_project::JavaModulePlacement::SourcePath {
                name: name.to_string(),
            }),
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        vlie_project::write_project_config(
            tmp.path(),
            &project(vec![
                module("m1x", true),
                module("m2x", true),
                module("a", false),
                module("b", false),
            ]),
        )
        .unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let count = |suffix: &str| {
            report
                .files_indexed
                .iter()
                .filter(|&&id| vfs.file_path(id).ends_with(suffix))
                .count()
        };
        assert_eq!(count("module-info.java"), 2);
        assert_eq!(count("C.java"), 1);
    }

    /// A byte-identical source is read once only by a module that compiles
    /// against the module keeping it, as guava-gwt republishes `:guava`'s
    /// sources. Two module sets the model keeps apart, as guava's main and
    /// `android/` reactors, each keep their copy, because each copy's names
    /// mean its own module's classes.
    #[test]
    fn an_identical_source_is_shared_only_along_a_stated_edge() {
        let tmp = tempfile::TempDir::new().unwrap();
        for dir in ["a", "b", "c"] {
            let src = tmp.path().join(dir).join("p");
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(src.join("C.java"), "package p; class C {}").unwrap();
        }
        let module = |name: &str, deps: &[&str]| vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: format!(":{name}"),
            display_name: None,
            path: None,
            source_roots: vec![vlie_project::sync::SourceRootConfig {
                path: name.to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: deps
                .iter()
                .map(|d| vlie_project::sync::ModuleDepConfig {
                    id: d.to_string(),
                    scope: "compile".to_string(),
                    exported: false,
                    compilation: None,
                })
                .collect(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        let mut config = project(vec![
            module("a", &[]),
            module("b", &[]),
            module("c", &[":a"]),
        ]);
        config.module_edges_complete = Some(true);
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let kept: Vec<String> = report
            .files_indexed
            .iter()
            .map(|&id| vfs.file_path(id).to_string_lossy().into_owned())
            .filter(|p| p.ends_with("C.java"))
            .collect();
        assert_eq!(
            kept.len(),
            2,
            "a and b each keep a copy, c shares a's: {kept:?}"
        );
        assert!(kept.iter().any(|p| p.contains("/a/")));
        assert!(kept.iter().any(|p| p.contains("/b/")));
    }

    /// A second workspace root adds its modules to the first's, instead of
    /// replacing them, so a multi-root workspace keeps every file's module.
    #[test]
    fn a_second_root_keeps_the_first_roots_modules() {
        let synced = |dir: &Path, module: &str| {
            let src = dir.join("src");
            std::fs::create_dir_all(&src).unwrap();
            std::fs::write(
                src.join(format!("{module}.java")),
                format!("class {module} {{}}"),
            )
            .unwrap();
            let config = vlie_project::ProjectConfig {
                module_edges_complete: None,
                included_builds: Vec::new(),
                failed_builds: Vec::new(),
                build_files: None,
                jar_pool: Vec::new(),
                working_set: Vec::new(),
                version: 1,
                synced_at: None,
                build_system: None,
                modules: vec![vlie_project::ModuleConfig {
                    dependency_refs: Vec::new(),
                    id: format!(":{module}"),
                    display_name: None,
                    path: None,
                    source_roots: vec![vlie_project::sync::SourceRootConfig {
                        path: "src".to_string(),
                        kind: "source".to_string(),
                        language: Some("java".to_string()),
                        generated: false,
                        package_prefix: None,
                        excludes: Vec::new(),
                    }],
                    dependencies: Vec::new(),
                    module_deps: Vec::new(),
                    compiler: None,
                    compilations: Vec::new(),
                    java_module: None,
                    declared_java_module: None,
                    coordinates: None,
                    exported_classpath: Vec::new(),
                    exported_classpath_incomplete: false,
                    unresolved_dependencies: Vec::new(),
                }],
            };
            vlie_project::write_project_config(dir, &config).unwrap();
        };
        let first = tempfile::TempDir::new().unwrap();
        let second = tempfile::TempDir::new().unwrap();
        synced(first.path(), "A");
        synced(second.path(), "B");

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let a = bootstrap_workspace(&mut db, &mut vfs, first.path()).files_indexed;
        let b = bootstrap_workspace(&mut db, &mut vfs, second.path()).files_indexed;

        let assignments = db.module_assignments().unwrap();
        let module = |ids: &[FileId]| {
            ids.iter()
                .find(|&&id| vfs.language(id) == FileLanguage::Java)
                .and_then(|&id| assignments.module_of(&db, id))
        };
        assert_eq!(module(&a).as_deref(), Some(":A"));
        assert_eq!(module(&b).as_deref(), Some(":B"));
        let files = db.workspace().unwrap().files(&db).len();
        assert!(files >= 2, "both roots' files stay in the workspace");
    }

    /// Regression test: a synced source root whose path happens to sit
    /// under a `target/`-named directory (Maven's build-output convention —
    /// `target/generated-sources/annotations`, where an annotation
    /// processor's own generated code lands) must still be indexed. The
    /// generic `target/`/`build/` exclusion patterns
    /// (`vlie_vfs::exclusion::ExclusionSet`) exist to keep an *unconfigured*
    /// recursive scan from indexing raw build output — they must not
    /// override an explicit source root a real synced project model
    /// (`.vlie/project.json`) deliberately named as such. Before this fix, a
    /// call to a method a real annotation-processor-generated class declared
    /// (vavr's `io.vavr.Patterns`, generated from `@Patterns`-annotated
    /// classes into `target/generated-sources/annotations`) read as
    /// unresolved even though the generated file genuinely existed on disk
    /// and was correctly listed in `project.json` — the file was silently
    /// dropped by `Vfs::populate_from_walk`'s exclusion check before ever
    /// reaching the Salsa workspace.
    #[test]
    fn bootstrap_indexes_a_synced_source_root_under_a_build_output_directory_name() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("pom.xml"), "<project></project>").unwrap();
        let generated = tmp
            .path()
            .join("target/generated-sources/annotations/io/vavr");
        std::fs::create_dir_all(&generated).unwrap();
        std::fs::write(
            generated.join("Patterns.java"),
            "package io.vavr; public final class Patterns {}",
        )
        .unwrap();

        let config = vlie_project::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some("maven".to_string()),
            modules: vec![vlie_project::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":".to_string(),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project::sync::SourceRootConfig {
                    path: "target/generated-sources/annotations".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: true,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let java_contents: Vec<String> = report
            .files_indexed
            .iter()
            .filter(|&&id| vfs.language(id) == FileLanguage::Java)
            .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
            .collect();
        assert_eq!(
            java_contents,
            vec!["package io.vavr; public final class Patterns {}".to_string()],
            "a synced source root under a target/ directory must still be indexed"
        );
        let source = db.lookup_file(report.files_indexed[0]).unwrap();
        assert!(
            db.module_assignments()
                .unwrap()
                .is_declared_generated(&db, source)
        );
    }

    /// Regression test: a *partial* sync — a large multi-module reactor
    /// where most submodules failed dependency resolution and the synced
    /// project model names only the few that succeeded — must not *lose*
    /// source coverage the convention heuristic would still have found by
    /// simply walking the directory tree. Preferring the synced model
    /// wholesale (rather than union-ing it with convention detection) once
    /// dropped the vast majority of a real multi-module Maven project's own
    /// submodules this way, since only two of dozens had resolved.
    #[test]
    fn bootstrap_unions_a_partial_sync_with_convention_detected_modules() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("pom.xml"), "<project></project>").unwrap();

        // The module a partial sync *did* resolve.
        let synced_module = tmp.path().join("module-a");
        std::fs::create_dir_all(synced_module.join("src/main/java")).unwrap();
        std::fs::write(synced_module.join("src/main/java/A.java"), "class A {}").unwrap();

        // A sibling module the sync never resolved at all (absent from
        // project.json), but which convention detection can still find via
        // its own `pom.xml` + standard layout.
        let unsynced_module = tmp.path().join("module-b");
        std::fs::create_dir_all(unsynced_module.join("src/main/java")).unwrap();
        std::fs::write(unsynced_module.join("pom.xml"), "<project></project>").unwrap();
        std::fs::write(unsynced_module.join("src/main/java/B.java"), "class B {}").unwrap();

        let config = vlie_project::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some("maven".to_string()),
            modules: vec![vlie_project::ModuleConfig {
                dependency_refs: Vec::new(),
                id: "module-a".to_string(),
                display_name: None,
                path: Some("module-a".to_string()),
                source_roots: vec![vlie_project::sync::SourceRootConfig {
                    path: "module-a/src/main/java".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let contents: FxHashSet<String> = report
            .files_indexed
            .iter()
            .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
            .collect();
        assert_eq!(
            contents,
            ["class A {}".to_string(), "class B {}".to_string()]
                .into_iter()
                .collect::<FxHashSet<_>>(),
            "both the synced module and the convention-only module must be indexed"
        );
    }

    #[test]
    fn bootstrap_resolves_per_module_java_version_in_multi_module_workspace() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        std::fs::write(tmp.path().join("settings.gradle"), "").unwrap();
        let root_src = tmp.path().join("src/main/java");
        std::fs::create_dir_all(&root_src).unwrap();
        std::fs::write(root_src.join("Root.java"), "class Root {}").unwrap();

        let submodule = tmp.path().join("submodule");
        std::fs::create_dir_all(&submodule).unwrap();
        std::fs::write(
            submodule.join("build.gradle"),
            "sourceCompatibility = \"11\"\n",
        )
        .unwrap();
        let sub_src = submodule.join("src/main/java");
        std::fs::create_dir_all(&sub_src).unwrap();
        std::fs::write(sub_src.join("Sub.java"), "class Sub {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let root_file = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).file_name().unwrap() == "Root.java")
            .unwrap();
        let sub_file = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).file_name().unwrap() == "Sub.java")
            .unwrap();

        let language_versions = db.language_versions().expect("versions should be set");
        // The root module declared no sourceCompatibility, so it falls back to latest.
        assert_eq!(
            language_versions.resolve(&db, root_file).java,
            vlie_common::JavaVersion::default()
        );
        // The submodule's own sourceCompatibility must win for its own files.
        assert_eq!(
            language_versions.resolve(&db, sub_file).java,
            vlie_common::JavaVersion(11)
        );
    }

    #[test]
    fn bootstrap_resolves_per_module_kotlin_version_in_multi_module_workspace() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        std::fs::write(tmp.path().join("settings.gradle"), "").unwrap();
        let root_src = tmp.path().join("src/main/kotlin");
        std::fs::create_dir_all(&root_src).unwrap();
        std::fs::write(root_src.join("Root.kt"), "class Root").unwrap();

        let submodule = tmp.path().join("submodule");
        std::fs::create_dir_all(&submodule).unwrap();
        std::fs::write(
            submodule.join("build.gradle"),
            "kotlinOptions {\n    languageVersion = \"1.9\"\n}\n",
        )
        .unwrap();
        let sub_src = submodule.join("src/main/kotlin");
        std::fs::create_dir_all(&sub_src).unwrap();
        std::fs::write(sub_src.join("Sub.kt"), "class Sub").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let root_file = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).file_name().unwrap() == "Root.kt")
            .unwrap();
        let sub_file = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).file_name().unwrap() == "Sub.kt")
            .unwrap();

        let language_versions = db.language_versions().expect("versions should be set");
        // The root module declared no languageVersion, so it falls back to latest.
        assert_eq!(
            language_versions.resolve(&db, root_file).kotlin,
            vlie_common::KotlinVersion::default()
        );
        // The submodule's own languageVersion must win for its own files.
        assert_eq!(
            language_versions.resolve(&db, sub_file).kotlin,
            vlie_common::KotlinVersion::new(1, 9)
        );
    }

    #[test]
    fn bootstrap_resolves_maven_module_java_and_kotlin_version() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(
            tmp.path().join("pom.xml"),
            "<project><properties>\
             <maven.compiler.release>17</maven.compiler.release>\
             <kotlin.compiler.languageVersion>1.9</kotlin.compiler.languageVersion>\
             </properties></project>",
        )
        .unwrap();
        let src = tmp.path().join("src/main/kotlin");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Foo.kt"), "class Foo").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        assert_eq!(report.files_indexed.len(), 1);

        let language_versions = db.language_versions().expect("versions should be set");
        let target = language_versions.resolve(&db, report.files_indexed[0]);
        assert_eq!(target.java, vlie_common::JavaVersion(17));
        assert_eq!(target.kotlin, vlie_common::KotlinVersion::new(1, 9));
    }

    #[test]
    fn bootstrap_excludes_build_output_directories() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
        // Compiled output, not source. `build/generated` is deliberately *not*
        // used here — see the test below.
        let build_dir = tmp.path().join("build/classes/java/main");
        std::fs::create_dir_all(&build_dir).unwrap();
        std::fs::write(build_dir.join("Stale.java"), "class Stale {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        assert_eq!(report.files_indexed.len(), 1);
    }

    /// Generated *source* under a build-output root is indexed.
    ///
    /// `build/` and `target/` are excluded as build output, but
    /// `build/generated/` and `target/generated-sources/` hold source, not
    /// artifacts. A project using JavaCC, ANTLR, protobuf, JOOQ, or an
    /// annotation processor keeps a large part of its API there, and excluding
    /// it silently breaks completion, go-to-definition, and resolution against
    /// that code.
    #[test]
    fn bootstrap_includes_generated_sources_under_build_output() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("Foo.java"), "class Foo {}").unwrap();
        let generated = tmp
            .path()
            .join("build/generated/sources/annotationProcessor");
        std::fs::create_dir_all(&generated).unwrap();
        std::fs::write(generated.join("Generated.java"), "class Generated {}").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        assert_eq!(
            report.files_indexed.len(),
            2,
            "generated source under build/generated must be indexed"
        );
    }

    /// Confirms `bootstrap_classpath` adds a `kotlin-stdlib*.jar` entry when one is
    /// discoverable on this host. Skips locally, and fails on CI, when no stdlib
    /// is found.
    #[test]
    fn bootstrap_classpath_includes_kotlin_stdlib_when_available() {
        let Some(stdlib_path) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return;
        };

        let tmp = tempfile::TempDir::new().unwrap();
        let mut db = VlieDatabase::new();
        let warnings = bootstrap_classpath(&mut db, tmp.path());
        assert!(warnings.is_empty(), "{warnings:?}");

        let classpath = db.classpath().expect("classpath should be set");
        assert!(
            classpath
                .jars(&db)
                .iter()
                .any(|jar| jar.path == stdlib_path),
            "expected classpath to include the detected kotlin-stdlib jar at {stdlib_path:?}"
        );
        assert_eq!(
            db.availability(),
            vlie_salsa::AvailabilityLevel::FullSemantic
        );
    }

    /// ADR-0570: a file on the module's `-sourcepath` that no compiled root
    /// holds joins the workspace after the compiled files, in the module and
    /// in no compilation, and is recorded as a source path file; a file both
    /// hold stays compiled.
    #[test]
    fn a_source_path_file_joins_the_module_and_no_compilation() {
        let tmp = tempfile::TempDir::new().unwrap();
        let compiled = tmp.path().join("app/src/main/java");
        let source_path = tmp.path().join("app/sp/p");
        std::fs::create_dir_all(&compiled).unwrap();
        std::fs::create_dir_all(&source_path).unwrap();
        std::fs::write(compiled.join("Main.java"), "class Main { p.A a; }").unwrap();
        std::fs::write(source_path.join("A.java"), "package p; public class A {}").unwrap();
        let mut module = java_module("app", None, None);
        if let Some(compiler) = module.compiler.as_mut() {
            compiler.java_compiler_args = vec!["-sourcepath".into(), "sp".into()];
        }
        vlie_project::write_project_config(tmp.path(), &project(vec![module])).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let id_of = |name: &str| {
            report
                .files_indexed
                .iter()
                .copied()
                .find(|&id| vfs.file_path(id).ends_with(name))
                .unwrap()
        };
        let (main, a) = (id_of("Main.java"), id_of("A.java"));
        let paths = db.source_paths().expect("the source paths are recorded");
        assert!(paths.files(&db).contains(&a));
        assert!(!paths.files(&db).contains(&main));
        assert_eq!(paths.entries_of(&db, main).map(|e| e.len()), Some(1));
        let assignments = db.module_assignments().unwrap();
        assert_eq!(assignments.module_of(&db, a).as_deref(), Some("app"));
        let compilations = db.file_compilations().unwrap();
        assert!(compilations.compilation_of(&db, a).is_none());
        assert!(compilations.compilation_of(&db, main).is_some());
        let files = db.workspace().unwrap().files(&db).to_vec();
        let position = |id| files.iter().position(|&f| f == id).unwrap();
        assert!(position(main) < position(a));
    }

    /// A compilation whose own javac arguments name another source path than
    /// its module's looks its classes up on it, as a Maven execution that
    /// compiles the module descriptor alone does beside a default compilation
    /// whose `-sourcepath` names no directory.
    #[test]
    fn a_file_reads_its_compilations_own_source_path() {
        let tmp = tempfile::TempDir::new().unwrap();
        let sources = tmp.path().join("app/src");
        std::fs::create_dir_all(sources.join("p")).unwrap();
        std::fs::write(sources.join("p/Main.java"), "package p; class Main {}").unwrap();
        std::fs::write(sources.join("module-info.java"), "module m {}").unwrap();
        let args = |entry: &str| vec!["-sourcepath".to_string(), entry.to_string()];
        let mut module = java_module("app", None, None);
        module.source_roots[0].path = "app/src".into();
        if let Some(compiler) = module.compiler.as_mut() {
            compiler.java_compiler_args = args("none");
        }
        let compilation = |name: &str, own: Option<Vec<String>>, filter: (&[&str], &[&str])| {
            let patterns = |list: &[&str]| list.iter().map(|p| p.to_string()).collect();
            vlie_project::CompilationConfig {
                name: name.into(),
                source_roots: vec!["app/src".into()],
                scopes: vec!["main".into()],
                depends_on: Vec::new(),
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_module_compilations: Vec::new(),
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release: None,
                java_source: None,
                java_compiler_args: own,
                java_compiler_command_line: false,
                java_home: None,
                java_output: None,
                other_outputs: Vec::new(),
                classpath: Vec::new(),
                source_filter: Some(vlie_project::sync::SourceFilter {
                    includes: patterns(filter.0),
                    excludes: patterns(filter.1),
                }),
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            }
        };
        module.compilations = vec![
            compilation("main", None, (&[], &["module-info.java"])),
            compilation("java9", Some(args("src")), (&["module-info.java"], &[])),
        ];
        vlie_project::write_project_config(tmp.path(), &project(vec![module])).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let entries_of = |name: &str| {
            let file = report
                .files_indexed
                .iter()
                .copied()
                .find(|&id| vfs.file_path(id).ends_with(name))
                .unwrap();
            db.source_paths().unwrap().entries_of(&db, file).unwrap()
        };
        let ends = |entries: Vec<smol_str::SmolStr>, end: &str| {
            assert_eq!(entries.len(), 1);
            assert!(entries[0].ends_with(end), "{entries:?}");
        };
        ends(entries_of("Main.java"), "app/none");
        ends(entries_of("module-info.java"), "app/src");
    }

    /// ADR-0615: a file compiles with its compilation's own javac options
    /// where the model records them, so a test task that passes no
    /// `--module-path` gives its files none though `main`'s, which the module
    /// carries, passes one.
    #[test]
    fn a_file_compiles_with_its_compilations_own_options() {
        let tmp = tempfile::TempDir::new().unwrap();
        for (dir, file) in [("main", "Main.java"), ("test", "MainTest.java")] {
            let root = tmp.path().join(format!("app/src/{dir}/java"));
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join(file), format!("class {dir} {{}}")).unwrap();
        }
        let main_args = vec!["--module-path".to_string(), "m.jar".to_string()];
        let mut module = java_module("app", None, None);
        let mut test_root = module.source_roots[0].clone();
        test_root.path = "app/src/test/java".into();
        test_root.kind = "test".into();
        module.source_roots.push(test_root);
        if let Some(compiler) = module.compiler.as_mut() {
            compiler.java_compiler_args.clone_from(&main_args);
        }
        let compilation = |name: &str, args: Vec<String>| vlie_project::CompilationConfig {
            name: name.into(),
            source_roots: vec![format!("app/src/{name}/java")],
            scopes: vec![name.into()],
            depends_on: Vec::new(),
            target_platform: Default::default(),
            kmp_depends_on: Vec::new(),
            kmp_variants: None,
            kmp_metadata_visibility: None,
            kmp_default_source_set: false,
            friend_module_compilations: Vec::new(),
            friend_compilations: Vec::new(),
            kotlin_compiler_args: None,
            java_release: None,
            java_source: None,
            java_compiler_args: Some(args),
            java_compiler_command_line: false,
            java_home: None,
            java_output: None,
            other_outputs: Vec::new(),
            classpath: Vec::new(),
            source_filter: None,
            classpath_incomplete: false,
            generated_sources_incomplete: false,
        };
        // `test` alone runs processors, from a processor path the build
        // names relative to the module, where javac runs.
        let processors = tmp.path().join("app/procs");
        std::fs::create_dir_all(&processors).unwrap();
        let test_args = vec!["-processorpath".to_string(), "procs".to_string()];
        module.compilations = vec![
            compilation("main", main_args),
            compilation("test", test_args),
        ];
        vlie_project::write_project_config(tmp.path(), &project(vec![module])).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let id_of = |name: &str| {
            report
                .files_indexed
                .iter()
                .copied()
                .find(|&id| vfs.file_path(id).ends_with(name))
                .unwrap()
        };
        let module_path = |name: &str| {
            vlie_salsa::javac_options_of(&db, id_of(name))
                .module_path
                .clone()
        };
        assert_eq!(module_path("Main.java"), [tmp.path().join("app/m.jar")]);
        assert_eq!(
            vlie_salsa::javac_options_of(&db, id_of("Main.java")).missing_path_elements,
            [PathBuf::from("m.jar")]
        );
        assert!(module_path("MainTest.java").is_empty());
        let processor_path = |name: &str| {
            vlie_salsa::javac_options_of(&db, id_of(name))
                .processor_path
                .clone()
        };
        assert_eq!(processor_path("Main.java"), None);
        assert_eq!(
            processor_path("MainTest.java"),
            Some(vec![processors.clone()])
        );
        let options = db.compiler_options().unwrap();
        let archives: Vec<&Path> = options
            .processor_archives(&db)
            .iter()
            .map(|a| a.path.as_path())
            .collect();
        assert_eq!(archives, [processors.as_path()]);
    }

    fn java_module(
        id: &str,
        release: Option<u8>,
        source: Option<u8>,
    ) -> vlie_project::ModuleConfig {
        vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: id.to_string(),
            display_name: None,
            path: Some(id.to_string()),
            source_roots: vec![vlie_project::sync::SourceRootConfig {
                path: format!("{id}/src/main/java"),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: Some(vlie_project::sync::CompilerConfig {
                java_release: release,
                java_source: source,
                java_target: None,
                kotlin_version: None,
                kotlin_api_version: None,
                kotlin_language_version: None,
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: Vec::new(),
                java_compiler_args: Vec::new(),
                java_compiler_command_line: false,
                kotlin_compiler_args: Vec::new(),
            }),
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }
    }

    fn project(modules: Vec<vlie_project::ModuleConfig>) -> vlie_project::ProjectConfig {
        vlie_project::ProjectConfig {
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            jar_pool: Vec::new(),
            version: vlie_project::sync::PROJECT_CONFIG_VERSION,
            synced_at: None,
            build_system: Some("maven".to_string()),
            working_set: Vec::new(),
            modules,
        }
    }

    /// The JDK is read at a release only when every Java module compiles with
    /// `--release`, at the highest of them, because one classpath serves all.
    #[test]
    fn jdk_view_release_needs_a_release_on_every_java_module() {
        let both = project(vec![
            java_module("a", Some(11), None),
            java_module("b", Some(17), Some(17)),
        ]);
        assert_eq!(jdk_view_release(&both), Some(17));

        let one_source_only = project(vec![
            java_module("a", Some(17), None),
            java_module("b", None, Some(17)),
        ]);
        assert_eq!(jdk_view_release(&one_source_only), None);

        assert_eq!(jdk_view_release(&project(Vec::new())), None);
    }

    /// REQ-9985, REQ-9714: a compilation that omits `--release` against the
    /// same installed JDK as its release-8 siblings reads that JDK's full
    /// runtime image, while its release-8 siblings stay filtered by `ct.sym`.
    #[test]
    fn unrestricted_test_compilation_retains_full_toolchain_apis_beside_release_8_main() {
        let detected = vlie_stubs::detect_jdk();
        let detected_home = detected
            .path()
            .and_then(|p| p.ancestors().find(|dir| dir.join("release").is_file()))
            .map(Path::to_path_buf);
        let feature = detected_home
            .as_deref()
            .and_then(vlie_common::jdk_feature_version)
            .filter(|&v| v >= 16);
        let release_8_view = platform_view(Some(8));
        if vlie_common::testing::lacks(
            "a JDK 16+ with ct.sym release 8 (JAVA_HOME)",
            feature.is_some()
                && release_8_view
                    .as_ref()
                    .is_some_and(|(_, r)| *r == Some(8)),
        ) {
            return;
        }
        let detected_home = detected_home.unwrap();
        let feature = u8::try_from(feature.unwrap()).unwrap();
        let home_str = detected_home.to_string_lossy().into_owned();
        let (ct_sym_8, _) = release_8_view.unwrap();
        let (host_image, host_release) = platform_view(None).unwrap();
        assert_eq!(host_release, None);

        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        write_java(
            root,
            "src/main/java/Lib.java",
            "public class Lib { public static String label() { return \"a\"; } }",
        );
        write_java(
            root,
            "src/testJava8/java/Java8NearMiss.java",
            "import java.nio.ByteBuffer;\n\
             import java.util.List;\n\
             class Java8NearMiss {\n\
                 List<String> list() { return List.of(Lib.label()); }\n\
                 ByteBuffer flip(ByteBuffer b) { return b.flip(); }\n\
             }\n",
        );
        write_java(
            root,
            "src/test/java/Use.java",
            "import java.nio.ByteBuffer;\n\
             import java.util.List;\n\
             class Use {\n\
                 List<String> list() { return List.of(Lib.label()).stream().toList(); }\n\
                 ByteBuffer flip(ByteBuffer b) { return b.flip(); }\n\
             }\n",
        );

        let compilation = |name: &str,
                           src_root: &str,
                           scope: &str,
                           depends_on: Vec<String>,
                           java_release: Option<u8>,
                           java_source: Option<u8>| {
            vlie_project::sync::CompilationConfig {
                name: name.to_string(),
                source_roots: vec![src_root.to_string()],
                scopes: vec![scope.to_string()],
                depends_on,
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release,
                java_source,
                java_compiler_args: None,
                java_compiler_command_line: false,
                java_home: Some(home_str.clone()),
                java_output: None,
                other_outputs: Vec::new(),
                classpath: Vec::new(),
                source_filter: None,
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            }
        };

        let mut config = project(vec![vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![
                vlie_project::sync::SourceRootConfig {
                    path: "src/main/java".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                },
                vlie_project::sync::SourceRootConfig {
                    path: "src/testJava8/java".to_string(),
                    kind: "test".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                },
                vlie_project::sync::SourceRootConfig {
                    path: "src/test/java".to_string(),
                    kind: "test".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                },
            ],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: Some(vlie_project::sync::CompilerConfig {
                java_release: Some(8),
                java_source: None,
                java_target: None,
                kotlin_version: None,
                kotlin_api_version: None,
                kotlin_language_version: None,
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: Vec::new(),
                java_compiler_args: Vec::new(),
                java_compiler_command_line: false,
                kotlin_compiler_args: Vec::new(),
            }),
            compilations: vec![
                compilation("main", "src/main/java", "main", Vec::new(), Some(8), None),
                compilation(
                    "testJava8",
                    "src/testJava8/java",
                    "test",
                    vec!["main".to_string()],
                    Some(8),
                    None,
                ),
                compilation(
                    "test",
                    "src/test/java",
                    "test",
                    vec!["main".to_string()],
                    None,
                    Some(feature),
                ),
            ],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }]);
        config.build_system = Some("gradle".to_string());
        vlie_project::write_project_config(root, &config).unwrap();

        let scan = scan_classpath(&[root.to_path_buf()]);
        assert!(
            scan.0
                .iter()
                .any(|jar| jar.path == host_image && jar.release.is_none()),
            "unrestricted test compilation needs the full host runtime image in the classpath pool: {:?}",
            scan.0
        );
        assert!(
            scan.0
                .iter()
                .any(|jar| jar.path == ct_sym_8 && jar.release == Some(8)),
            "release-8 siblings still need ct.sym release 8 in the classpath pool: {:?}",
            scan.0
        );

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, root);
        let warnings = apply_classpath(&mut db, scan);
        assert!(warnings.is_empty(), "{warnings:?}");

        let fc = db.file_compilations().unwrap();
        let platform_of = |name: &str| {
            fc.compilations(&db)
                .get(&vlie_salsa::CompilationId {
                    module: smol_str::SmolStr::new(":"),
                    name: smol_str::SmolStr::new(name),
                })
                .and_then(|c| c.platform.clone())
        };
        assert_eq!(
            platform_of("main"),
            Some(vlie_salsa::PlatformArchive {
                path: ct_sym_8.clone(),
                release: Some(8),
            })
        );
        assert_eq!(
            platform_of("testJava8"),
            Some(vlie_salsa::PlatformArchive {
                path: ct_sym_8,
                release: Some(8),
            })
        );
        assert_eq!(
            platform_of("test"),
            Some(vlie_salsa::PlatformArchive {
                path: host_image,
                release: None,
            })
        );

        let errors_of = |suffix: &str| -> Vec<String> {
            let id = report
                .files_indexed
                .iter()
                .copied()
                .find(|&id| vfs.file_path(id).ends_with(suffix))
                .unwrap();
            vlie_analysis::all_diagnostics(&db, db.lookup_file(id).unwrap())
                .iter()
                .filter(|d| d.kind.default_severity() == vlie_common::Severity::Error)
                .map(|d| format!("{}: {}", d.kind.code(), d.message()))
                .collect()
        };

        assert!(
            errors_of("Lib.java").is_empty(),
            "release-8 main library should be clean: {:?}",
            errors_of("Lib.java")
        );
        assert!(
            errors_of("Use.java").is_empty(),
            "unrestricted test compilation should see modern JDK APIs and covariant ByteBuffer.flip(): {:?}",
            errors_of("Use.java")
        );
        let java8_errors = errors_of("Java8NearMiss.java");
        assert!(
            java8_errors.iter().any(|e| e.starts_with("J06005:")),
            "release-8 testJava8 near miss must still report J06005 for List.of: {java8_errors:?}"
        );
        assert!(
            java8_errors.len() >= 2,
            "release-8 testJava8 near miss must also reject covariant ByteBuffer.flip() return type: {java8_errors:?}"
        );
    }

    /// REQ-9714: an unrestricted sibling compilation without an explicit
    /// `java_home` still reads the detected JDK's full runtime image beside a
    /// release-8 sibling.
    #[test]
    fn unrestricted_compilation_without_java_home_retains_full_host_apis_beside_release_8_main() {
        let feature = detected_feature().filter(|&v| v >= 16);
        let release_8_view = platform_view(Some(8));
        if vlie_common::testing::lacks(
            "a JDK 16+ with ct.sym release 8 (JAVA_HOME)",
            feature.is_some()
                && release_8_view
                    .as_ref()
                    .is_some_and(|(_, r)| *r == Some(8)),
        ) {
            return;
        }
        let feature = u8::try_from(feature.unwrap()).unwrap();
        let (ct_sym_8, _) = release_8_view.unwrap();
        let (host_image, _) = platform_view(None).unwrap();

        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        write_java(
            root,
            "src/main/java/Java8NearMiss.java",
            "import java.util.List;\n\
             class Java8NearMiss { List<String> list() { return List.of(\"a\"); } }\n",
        );
        write_java(
            root,
            "src/test/java/Use.java",
            "import java.util.List;\n\
             class Use { List<String> list() { return List.of(\"a\").stream().toList(); } }\n",
        );

        let compilation = |name: &str,
                           src_root: &str,
                           scope: &str,
                           java_release: Option<u8>,
                           java_source: Option<u8>| {
            vlie_project::sync::CompilationConfig {
                name: name.to_string(),
                source_roots: vec![src_root.to_string()],
                scopes: vec![scope.to_string()],
                depends_on: Vec::new(),
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release,
                java_source,
                java_compiler_args: None,
                java_compiler_command_line: false,
                java_home: None,
                java_output: None,
                other_outputs: Vec::new(),
                classpath: Vec::new(),
                source_filter: None,
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            }
        };

        let config = project(vec![vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![
                vlie_project::sync::SourceRootConfig {
                    path: "src/main/java".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                },
                vlie_project::sync::SourceRootConfig {
                    path: "src/test/java".to_string(),
                    kind: "test".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                },
            ],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: Some(vlie_project::sync::CompilerConfig {
                java_release: Some(8),
                java_source: None,
                java_target: None,
                kotlin_version: None,
                kotlin_api_version: None,
                kotlin_language_version: None,
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: Vec::new(),
                java_compiler_args: Vec::new(),
                java_compiler_command_line: false,
                kotlin_compiler_args: Vec::new(),
            }),
            compilations: vec![
                compilation("main", "src/main/java", "main", Some(8), None),
                compilation("test", "src/test/java", "test", None, Some(feature)),
            ],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }]);
        vlie_project::write_project_config(root, &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, root);
        let warnings = bootstrap_classpath_roots(&mut db, &[root.to_path_buf()]);
        assert!(warnings.is_empty(), "{warnings:?}");

        let fc = db.file_compilations().unwrap();
        let platform_of = |name: &str| {
            fc.compilations(&db)
                .get(&vlie_salsa::CompilationId {
                    module: smol_str::SmolStr::new(":"),
                    name: smol_str::SmolStr::new(name),
                })
                .and_then(|c| c.platform.clone())
        };
        assert_eq!(
            platform_of("main"),
            Some(vlie_salsa::PlatformArchive {
                path: ct_sym_8,
                release: Some(8),
            })
        );
        assert_eq!(
            platform_of("test"),
            Some(vlie_salsa::PlatformArchive {
                path: host_image,
                release: None,
            })
        );

        let errors_of = |suffix: &str| -> Vec<String> {
            let id = report
                .files_indexed
                .iter()
                .copied()
                .find(|&id| vfs.file_path(id).ends_with(suffix))
                .unwrap();
            vlie_analysis::all_diagnostics(&db, db.lookup_file(id).unwrap())
                .iter()
                .filter(|d| d.kind.default_severity() == vlie_common::Severity::Error)
                .map(|d| format!("{}: {}", d.kind.code(), d.message()))
                .collect()
        };
        assert!(
            errors_of("Use.java").is_empty(),
            "unrestricted test compilation should see modern JDK APIs: {:?}",
            errors_of("Use.java")
        );
        assert!(
            errors_of("Java8NearMiss.java")
                .iter()
                .any(|e| e.starts_with("J06005:")),
            "release-8 main near miss must still report J06005 for List.of: {:?}",
            errors_of("Java8NearMiss.java")
        );
    }

    /// Sibling of REQ-9985: a compilation with `--release <host> --enable-preview`
    /// beside a release-8 sibling reads the host runtime image rather than
    /// `ct.sym`, and does not synthesize a foreign `--system` option.
    #[test]
    fn preview_compilation_on_host_jdk_uses_runtime_image_beside_release_8_sibling() {
        let feature = detected_feature().filter(|&v| v >= 16);
        let release_8_view = platform_view(Some(8));
        if vlie_common::testing::lacks(
            "a JDK 16+ with ct.sym release 8 (JAVA_HOME)",
            feature.is_some()
                && release_8_view
                    .as_ref()
                    .is_some_and(|(_, r)| *r == Some(8)),
        ) {
            return;
        }
        let feature = u8::try_from(feature.unwrap()).unwrap();
        let (ct_sym_8, _) = release_8_view.unwrap();
        let (host_image, _) = platform_view(None).unwrap();

        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        write_java(root, "src/main/java/Lib.java", "public class Lib {}");
        write_java(root, "src/preview/java/Preview.java", "class Preview {}");

        let compilation = |name: &str,
                           src_root: &str,
                           java_release: Option<u8>,
                           args: Option<Vec<String>>| {
            vlie_project::sync::CompilationConfig {
                name: name.to_string(),
                source_roots: vec![src_root.to_string()],
                scopes: vec!["main".to_string()],
                depends_on: Vec::new(),
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release,
                java_source: None,
                java_compiler_args: args,
                java_compiler_command_line: false,
                java_home: None,
                java_output: None,
                other_outputs: Vec::new(),
                classpath: Vec::new(),
                source_filter: None,
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            }
        };

        let config = project(vec![vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![
                vlie_project::sync::SourceRootConfig {
                    path: "src/main/java".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                },
                vlie_project::sync::SourceRootConfig {
                    path: "src/preview/java".to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                },
            ],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: Some(vlie_project::sync::CompilerConfig {
                java_release: Some(8),
                java_source: None,
                java_target: None,
                kotlin_version: None,
                kotlin_api_version: None,
                kotlin_language_version: None,
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: Vec::new(),
                java_compiler_args: Vec::new(),
                java_compiler_command_line: false,
                kotlin_compiler_args: Vec::new(),
            }),
            compilations: vec![
                compilation("main", "src/main/java", Some(8), None),
                compilation(
                    "preview",
                    "src/preview/java",
                    Some(feature),
                    Some(vec!["--enable-preview".to_string()]),
                ),
            ],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }]);
        assert_eq!(jdk_view_release(&config), None);
        vlie_project::write_project_config(root, &config).unwrap();

        let scan = scan_classpath(&[root.to_path_buf()]);
        assert!(
            scan.0
                .iter()
                .any(|jar| jar.path == host_image && jar.release.is_none()),
            "preview compilation on host JDK needs the host runtime image: {:?}",
            scan.0
        );
        assert!(
            scan.0
                .iter()
                .any(|jar| jar.path == ct_sym_8 && jar.release == Some(8)),
            "release-8 sibling needs ct.sym release 8: {:?}",
            scan.0
        );

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, root);
        let warnings = apply_classpath(&mut db, scan);
        assert!(warnings.is_empty(), "{warnings:?}");

        let fc = db.file_compilations().unwrap();
        let platform_of = |name: &str| {
            fc.compilations(&db)
                .get(&vlie_salsa::CompilationId {
                    module: smol_str::SmolStr::new(":"),
                    name: smol_str::SmolStr::new(name),
                })
                .and_then(|c| c.platform.clone())
        };
        assert_eq!(
            platform_of("main"),
            Some(vlie_salsa::PlatformArchive {
                path: ct_sym_8,
                release: Some(8),
            })
        );
        assert_eq!(
            platform_of("preview"),
            Some(vlie_salsa::PlatformArchive {
                path: host_image,
                release: None,
            })
        );

        let preview_file = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with("Preview.java"))
            .unwrap();
        assert_eq!(
            vlie_salsa::javac_options_of(&db, preview_file).system,
            None,
            "host runtime image must not synthesize a foreign --system option"
        );
    }

    #[test]
    fn multi_release_dependencies_follow_each_compiler_and_share_plain_jars() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut modules = Vec::new();
        let mut deps = Vec::new();
        for (name, mr) in [("socket.jar", true), ("plain.jar", false)] {
            let path = root.join(name);
            let mut jar = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            jar.start_file("META-INF/MANIFEST.MF", opts).unwrap();
            writeln!(jar, "Manifest-Version: 1.0\nMulti-Release: {mr}\n").unwrap();
            for (prefix, major) in [
                ("", 51),
                ("META-INF/versions/16/", 60),
                ("META-INF/versions/26/", 70),
            ] {
                jar.start_file(format!("{prefix}p/Socket.class"), opts)
                    .unwrap();
                jar.write_all(&[0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, major])
                    .unwrap();
            }
            jar.finish().unwrap();
            deps.push(vlie_project::sync::DependencyConfig {
                id: name.into(),
                group: "g".into(),
                artifact: name.into(),
                version: "1".into(),
                path: path.to_string_lossy().into_owned(),
                scope: "compile".into(),
                classifier: None,
                source_path: None,
                direct: true,
            });
        }
        for (name, release, feature) in [
            ("legacy", None, 8),
            ("modern", Some(17), 25),
            ("current", None, 25),
            ("shared", Some(17), 17),
        ] {
            let mut module = java_module(name, release, Some(8));
            let home = root.join(name);
            std::fs::create_dir_all(home.join("src/main/java")).unwrap();
            std::fs::write(home.join("release"), format!("JAVA_VERSION=\"{feature}\"")).unwrap();
            module.dependencies.clone_from(&deps);
            module.compilations = module.effective_compilations();
            module.compilations[0].java_home = Some(home.to_string_lossy().into_owned());
            modules.push(module);
        }
        vlie_project::write_project_config(root, &project(modules)).unwrap();
        let scan = scan_classpath(&[root.to_path_buf()]);
        let releases = |name: &str| {
            scan.0
                .iter()
                .filter(|j| j.path == root.join(name))
                .map(|j| j.release)
                .collect::<Vec<_>>()
        };
        assert_eq!(releases("socket.jar"), [Some(8), Some(17), Some(25)]);
        assert_eq!(releases("plain.jar"), [None]);
        let mut db = VlieDatabase::new();
        bootstrap_workspace(&mut db, &mut Vfs::new(), root);
        let fc = db.file_compilations().unwrap();
        assert_eq!(fc.compilations(&db).len(), 4);
        for (id, compilation) in fc.compilations(&db) {
            assert!(
                compilation
                    .archives
                    .as_ref()
                    .unwrap()
                    .contains(&root.join("socket.jar"))
            );
            let release = fc.jar_releases(&db)[id];
            let mut reader = vlie_stubs::JarReader::from_path(&root.join("socket.jar")).unwrap();
            let entry = &reader.class_entries(Some(release)).unwrap()[0];
            let bytes = reader.read_class_bytes(&entry.1).unwrap();
            assert_eq!(bytes[7], if id.module == "legacy" { 51 } else { 60 });
        }
    }

    /// javac 8 reads the whole boot class path before the class path, so the
    /// archives beside `rt.jar` come before every dependency, and one that a
    /// dependency list names as well keeps its boot position.
    #[test]
    fn jdk_8_boot_companions_come_before_the_class_path() {
        let jce = PathBuf::from("/jdk8/jre/lib/jce.jar");
        let jsse = PathBuf::from("/jdk8/jre/lib/jsse.jar");
        let dep = PathBuf::from("/m2/crypto.jar");
        let ordered = after_boot_companions(
            vec![jce.clone(), jsse.clone()],
            vec![dep.clone(), jce.clone()],
        );
        assert_eq!(ordered, [jce, jsse, dep]);
    }

    /// A synced module whose source directory is `src/main` itself, as
    /// `<sourceDirectory>src/main/</sourceDirectory>` makes it, compiles the
    /// packages directly below it, so the walk keeps them; the workspace
    /// root's catch-all walk still prunes a resource tree below its own
    /// `src/main`.
    #[test]
    fn bootstrap_walks_a_synced_root_that_is_src_main_itself() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
        let package = tmp.path().join("src/main/org/example");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            package.join("Main.java"),
            "package org.example; class Main {}",
        )
        .unwrap();
        let mut module = java_module(":", None, None);
        module.path = None;
        module.source_roots[0].path = "src/main/".to_string();
        vlie_project::write_project_config(tmp.path(), &project(vec![module])).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let java_contents: Vec<String> = report
            .files_indexed
            .iter()
            .filter(|&&id| vfs.language(id) == FileLanguage::Java)
            .map(|&id| db.lookup_file(id).unwrap().content(&db).to_string())
            .collect();
        assert_eq!(
            java_contents,
            ["package org.example; class Main {}".to_string()]
        );

        let resources = tmp.path().join("src/test/resources");
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::write(resources.join("Fixture.java"), "class Fixture {}").unwrap();
        let walked: Vec<PathBuf> = walk_source_files(tmp.path(), &mut Vec::new())
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        assert!(!walked.iter().any(|p| p.ends_with("Fixture.java")));
        let from_main: Vec<PathBuf> =
            walk_source_files(&tmp.path().join("src/main"), &mut Vec::new())
                .into_iter()
                .map(|(path, _)| path)
                .collect();
        assert!(from_main.iter().any(|p| p.ends_with("Main.java")));
    }

    #[test]
    fn shared_physical_source_root_across_modules_gives_each_module_a_view() {
        let tmp = tempfile::TempDir::new().unwrap();
        let shared = tmp.path().join("shared/p");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(
            shared.join("Shared.java"),
            "package p; public class Shared {}",
        )
        .unwrap();
        let plugin_src = tmp.path().join("plugin/p");
        std::fs::create_dir_all(&plugin_src).unwrap();
        std::fs::write(
            plugin_src.join("Plugin.java"),
            "package p; class Plugin { Shared s; }",
        )
        .unwrap();

        let mk_module = |id: &str, roots: &[&str], deps: &[&str]| vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: id.to_string(),
            display_name: None,
            path: None,
            source_roots: roots
                .iter()
                .map(|r| vlie_project::sync::SourceRootConfig {
                    path: (*r).to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                })
                .collect(),
            dependencies: Vec::new(),
            module_deps: deps
                .iter()
                .map(|d| vlie_project::sync::ModuleDepConfig {
                    id: (*d).to_string(),
                    scope: "compile".to_string(),
                    exported: false,
                    compilation: None,
                })
                .collect(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };

        let mut config = project(vec![
            mk_module(":gen", &["shared"], &[]),
            mk_module(":core", &["shared"], &[]),
            mk_module(":plugin", &["plugin"], &[":core"]),
        ]);
        config.module_edges_complete = Some(true);
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let assignments = db.module_assignments().unwrap();
        let shared_modules: Vec<String> = report
            .files_indexed
            .iter()
            .copied()
            .filter(|&id| vfs.file_path(id).ends_with("Shared.java"))
            .filter_map(|id| assignments.module_of(&db, id).map(|m| m.to_string()))
            .collect();
        assert_eq!(
            shared_modules,
            vec![":gen", ":core"],
            "each module compiling a shared physical source root must get its own view"
        );

        let compilations = db.file_compilations().unwrap();
        let shared_compilations: Vec<(String, String)> = report
            .files_indexed
            .iter()
            .copied()
            .filter(|&id| vfs.file_path(id).ends_with("Shared.java"))
            .filter_map(|id| {
                compilations
                    .compilation_of(&db, id)
                    .map(|c| (c.module.to_string(), c.name.to_string()))
            })
            .collect();
        assert_eq!(
            shared_compilations,
            vec![
                (":gen".to_string(), "main".to_string()),
                (":core".to_string(), "main".to_string()),
            ],
            "each module's view must carry its own CompilationId"
        );
    }

    #[test]
    fn identical_source_not_shared_across_test_only_edge_or_hidden_from_dependents() {
        let tmp = tempfile::TempDir::new().unwrap();
        for dir in ["j5/main", "j6/main", "j6/arch", "j6-engine/main"] {
            let p = tmp.path().join(dir).join("p");
            std::fs::create_dir_all(&p).unwrap();
        }
        std::fs::write(
            tmp.path().join("j5/main/p/AnalyzeClasses.java"),
            "package p; public @interface AnalyzeClasses {}",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("j6/main/p/AnalyzeClasses.java"),
            "package p; public @interface AnalyzeClasses {}",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("j6/arch/p/ArchRule.java"),
            "package p; class ArchRule {}",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("j6-engine/main/p/Engine.java"),
            "package p; class Engine {}",
        )
        .unwrap();

        let mk_comp = |name: &str, root: &str, scopes: &[&str], depends_on: &[&str]| {
            vlie_project::sync::CompilationConfig {
                name: name.to_string(),
                source_roots: vec![root.to_string()],
                scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
                depends_on: depends_on.iter().map(|s| (*s).to_string()).collect(),
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                friend_module_compilations: Vec::new(),
                friend_compilations: Vec::new(),
                kotlin_compiler_args: None,
                java_release: None,
                java_source: None,
                java_compiler_args: None,
                java_compiler_command_line: false,
                java_home: None,
                java_output: None,
                other_outputs: Vec::new(),
                classpath: Vec::new(),
                source_filter: None,
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            }
        };
        let mk_root = |path: &str, kind: &str| vlie_project::sync::SourceRootConfig {
            path: path.to_string(),
            kind: kind.to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        };

        let j5 = vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":junit5-api".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![mk_root("j5/main", "source")],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: None,
            compilations: vec![mk_comp("main", "j5/main", &["compile"], &[])],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        let j6 = vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":junit6-api".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![mk_root("j6/main", "source"), mk_root("j6/arch", "test")],
            dependencies: Vec::new(),
            // Only `archTest` depends on `:junit5-api`, NOT `main`.
            module_deps: vec![vlie_project::sync::ModuleDepConfig {
                id: ":junit5-api".to_string(),
                scope: "archTest".to_string(),
                exported: false,
                compilation: None,
            }],
            compiler: None,
            compilations: vec![
                mk_comp("main", "j6/main", &["compile"], &[]),
                mk_comp("archTest", "j6/arch", &["compile", "archTest"], &["main"]),
            ],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };
        let engine = vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":junit6-engine".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![mk_root("j6-engine/main", "source")],
            dependencies: Vec::new(),
            module_deps: vec![vlie_project::sync::ModuleDepConfig {
                id: ":junit6-api".to_string(),
                scope: "compile".to_string(),
                exported: false,
                compilation: None,
            }],
            compiler: None,
            compilations: vec![mk_comp("main", "j6-engine/main", &["compile"], &[])],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        };

        let mut config = project(vec![j5, j6, engine]);
        config.module_edges_complete = Some(true);
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let kept: Vec<String> = report
            .files_indexed
            .iter()
            .map(|&id| vfs.file_path(id).to_string_lossy().into_owned())
            .filter(|p| p.ends_with("AnalyzeClasses.java"))
            .collect();
        assert_eq!(
            kept.len(),
            2,
            "an archTest-only edge must not deduplicate :junit6-api's main copy onto :junit5-api: {kept:?}"
        );

        let assignments = db.module_assignments().unwrap();
        let kept_modules: Vec<String> = report
            .files_indexed
            .iter()
            .copied()
            .filter(|&id| vfs.file_path(id).ends_with("AnalyzeClasses.java"))
            .filter_map(|id| assignments.module_of(&db, id).map(|m| m.to_string()))
            .collect();
        assert_eq!(
            kept_modules,
            vec![":junit5-api", ":junit6-api"],
            ":junit6-api must own its own AnalyzeClasses.java so :junit6-engine sees it"
        );
    }

    /// REQ-3121: the classpath lists the JDK's platform archives first, the
    /// Kotlin stdlib next and the dependencies after them in a
    /// stable order, which is the order the prefetch warms them in.
    #[test]
    fn scan_classpath_lists_platform_then_stdlib_then_dependencies_in_order() {
        let root = tempfile::TempDir::new().unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
        let dependencies: Vec<PathBuf> = [
            "stdlib-slice.jar",
            "java-fixtures.jar",
            "kotlin-fixtures.jar",
        ]
        .into_iter()
        .map(|name| {
            let copy = root.path().join(format!("dep-{name}"));
            std::fs::copy(fixtures.join(name), &copy).unwrap();
            copy
        })
        .collect();
        let mut module = module_with_roots("a", &[], &[]);
        module.dependencies = dependencies
            .iter()
            .map(|path| vlie_project::sync::DependencyConfig {
                id: path.to_string_lossy().into_owned(),
                group: "g".into(),
                artifact: "a".into(),
                version: "1".into(),
                classifier: None,
                path: path.to_string_lossy().into_owned(),
                source_path: None,
                scope: "compile".into(),
                direct: true,
            })
            .collect();
        vlie_project::write_project_config(root.path(), &project(vec![module])).unwrap();

        let scanned = || scan_classpath(&[root.path().to_path_buf()]).0;
        let jars = scanned();
        let order = |jars: &[JarEntry]| -> Vec<PathBuf> {
            jars.iter().map(|jar| jar.path.clone()).collect()
        };
        assert_eq!(order(&jars), order(&scanned()), "the order is stable");
        let position = |path: &Path| jars.iter().position(|jar| jar.path == path);
        let first_dependency = dependencies
            .iter()
            .map(|path| position(path).expect("every dependency is listed"))
            .min()
            .unwrap();

        let last_platform = jars.iter().rposition(|jar| jar.jdk_platform);
        if vlie_common::testing::lacks("a JDK", last_platform.is_some()) {
            return;
        }
        let last_platform = last_platform.unwrap();
        assert!(
            jars[..=last_platform].iter().all(|jar| jar.jdk_platform),
            "platform archives come first"
        );
        assert!(last_platform < first_dependency);
        let stdlib = vlie_stubs::detect_kotlin_stdlib();
        if vlie_common::testing::lacks("the Kotlin standard library jar", stdlib.is_some()) {
            return;
        }
        let stdlib = position(&stdlib.unwrap()).expect("the stdlib is listed");
        assert!(last_platform < stdlib && stdlib < first_dependency);
    }

    #[test]
    fn scan_classpath_deduplicates_missing_archives_preserving_first_seen_order() {
        let root_a = tempfile::TempDir::new().unwrap();
        let root_b = tempfile::TempDir::new().unwrap();
        let dep = |path: PathBuf| vlie_project::sync::DependencyConfig {
            id: path.to_string_lossy().into_owned(),
            group: "g".into(),
            artifact: "a".into(),
            version: "1".into(),
            classifier: None,
            path: path.to_string_lossy().into_owned(),
            source_path: None,
            scope: "compile".into(),
            direct: true,
        };
        let shared = root_a.path().join("shared-missing.jar");
        let first = root_a.path().join("first-missing.jar");
        let third = root_b.path().join("third-missing.jar");

        let mod_with_deps = |id: &str, deps: Vec<vlie_project::sync::DependencyConfig>| {
            vlie_project::ModuleConfig {
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
                dependency_refs: Vec::new(),
                id: id.to_string(),
                display_name: None,
                path: None,
                source_roots: Vec::new(),
                dependencies: deps,
                module_deps: Vec::new(),
                compiler: None,
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
            }
        };
        vlie_project::write_project_config(
            root_a.path(),
            &project(vec![mod_with_deps(
                ":a",
                vec![dep(first.clone()), dep(shared.clone())],
            )]),
        )
        .unwrap();
        vlie_project::write_project_config(
            root_b.path(),
            &project(vec![mod_with_deps(
                ":b",
                vec![dep(shared.clone()), dep(third.clone()), dep(first.clone())],
            )]),
        )
        .unwrap();

        let scan = scan_classpath(&[root_a.path().to_path_buf(), root_b.path().to_path_buf()]);
        let unresolved: Vec<PathBuf> = scan
            .1
            .into_iter()
            .filter_map(|w| match w {
                ClasspathWarning::UnresolvedArchive(
                    vlie_project::UnresolvedArchive::NotFound { path },
                ) => Some(path),
                _ => None,
            })
            .collect();
        assert_eq!(unresolved, vec![first, shared, third]);
    }

    /// A module of the project model with one Java source root per entry of
    /// `roots`, as `(path, generated)`, depending on the modules `deps`.
    fn module_with_roots(
        name: &str,
        roots: &[(&str, bool)],
        deps: &[&str],
    ) -> vlie_project::ModuleConfig {
        vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: format!(":{name}"),
            display_name: None,
            path: None,
            source_roots: roots
                .iter()
                .map(|&(path, generated)| vlie_project::sync::SourceRootConfig {
                    path: path.to_string(),
                    kind: "source".to_string(),
                    language: Some("java".to_string()),
                    generated,
                    package_prefix: None,
                    excludes: Vec::new(),
                })
                .collect(),
            dependencies: Vec::new(),
            module_deps: deps
                .iter()
                .map(|d| vlie_project::sync::ModuleDepConfig {
                    id: d.to_string(),
                    scope: "compile".to_string(),
                    exported: false,
                    compilation: None,
                })
                .collect(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }
    }

    fn write_java(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Which of the indexed files the workspace treats as generated, by the
    /// file name's stem.
    fn generated_stems(db: &VlieDatabase, vfs: &Vfs, report: &BootstrapReport) -> Vec<String> {
        let mut stems: Vec<String> = report
            .files_indexed
            .iter()
            .filter(|&&id| vlie_salsa::is_generated(db, db.lookup_file(id).unwrap()))
            .map(|&id| {
                vfs.file_path(id)
                    .file_stem()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        stems.sort();
        stems
    }

    /// A source root the project model declares generated marks its files
    /// generated wherever it lies, and an ordinary synced root, trusted all
    /// the same, marks none.
    #[test]
    fn a_declared_generated_root_marks_its_files_generated() {
        let tmp = tempfile::TempDir::new().unwrap();
        write_java(tmp.path(), "src/main/java/Written.java", "class Written {}");
        write_java(tmp.path(), "gen/java/Emitted.java", "class Emitted {}");
        let config = project(vec![module_with_roots(
            "m",
            &[("src/main/java", false), ("gen/java", true)],
            &[],
        )]);
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        assert_eq!(report.files_indexed.len(), 2);
        assert_eq!(generated_stems(&db, &vfs, &report), ["Emitted"]);
    }

    /// With no project model, a file under any of the four conventional
    /// generated-source directories is generated, one under compiled output
    /// is not indexed.
    #[test]
    fn unsynced_generated_source_directories_mark_their_files_generated() {
        let tmp = tempfile::TempDir::new().unwrap();
        for (rel, class) in [
            ("src/Written.java", "Written"),
            (
                "target/generated-sources/annotations/p/MavenAnno.java",
                "MavenAnno",
            ),
            (
                "target/generated-test-sources/test-annotations/p/MavenTest.java",
                "MavenTest",
            ),
            (
                "build/generated/sources/annotationProcessor/p/GradleAnno.java",
                "GradleAnno",
            ),
            ("build/generated-src/p/GradleSrc.java", "GradleSrc"),
            ("target/classes/Stale.java", "Stale"),
        ] {
            write_java(tmp.path(), rel, &format!("class {class} {{}}"));
        }

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let indexed: Vec<String> = {
            let mut names: Vec<String> = report
                .files_indexed
                .iter()
                .map(|&id| {
                    vfs.file_path(id)
                        .file_stem()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            names.sort();
            names
        };
        assert_eq!(
            indexed,
            [
                "GradleAnno",
                "GradleSrc",
                "MavenAnno",
                "MavenTest",
                "Written"
            ]
        );
        assert_eq!(
            generated_stems(&db, &vfs, &report),
            ["GradleAnno", "GradleSrc", "MavenAnno", "MavenTest"]
        );
    }

    /// A workspace checked out under a generated-source directory is
    /// hand-written, and only the generated directories inside it aren't.
    #[test]
    fn a_workspace_under_a_generated_directory_is_hand_written() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().join("build/generated/proj");
        write_java(&root, "src/Written.java", "class Written {}");
        write_java(&root, "build/generated/Emitted.java", "class Emitted {}");

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, &root);

        assert_eq!(report.files_indexed.len(), 2);
        assert_eq!(generated_stems(&db, &vfs, &report), ["Emitted"]);
    }

    /// A generated file a module republishes byte for byte is one indexed
    /// file, owned by the first module in order, which the republishing
    /// module, depending on it, still sees. A republishing module that
    /// depends on nothing keeps its copy.
    #[test]
    fn a_republished_generated_file_is_indexed_once_for_a_dependent_module() {
        let tmp = tempfile::TempDir::new().unwrap();
        let text = "package p; public class Parser {}";
        write_java(tmp.path(), "core/gen/p/Parser.java", text);
        write_java(tmp.path(), "web/gen/p/Parser.java", text);
        write_java(tmp.path(), "solo/gen/p/Parser.java", text);
        write_java(
            tmp.path(),
            "web/src/p/Use.java",
            "package p; class Use { Parser parser; Absent absent; }",
        );
        let mut config = project(vec![
            module_with_roots("core", &[("core/gen", true)], &[]),
            module_with_roots("web", &[("web/src", false), ("web/gen", true)], &[":core"]),
            module_with_roots("solo", &[("solo/gen", true)], &[]),
        ]);
        config.module_edges_complete = Some(true);
        vlie_project::write_project_config(tmp.path(), &config).unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

        let mut kept: Vec<String> = report
            .files_indexed
            .iter()
            .map(|&id| vfs.file_path(id).to_string_lossy().into_owned())
            .filter(|p| p.ends_with("Parser.java"))
            .collect();
        kept.sort();
        assert_eq!(
            kept.len(),
            2,
            "core's copy serves web; solo keeps its own: {kept:?}"
        );
        assert!(
            kept[0].contains("/core/") && kept[1].contains("/solo/"),
            "{kept:?}"
        );
        assert_eq!(
            generated_stems(&db, &vfs, &report),
            ["Parser", "Parser"],
            "each kept copy is generated"
        );
        // `web` resolves the type through `core`'s copy: only the name no
        // file declares is unresolved.
        db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let user = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).ends_with("web/src/p/Use.java"))
            .unwrap();
        let unresolved: Vec<String> =
            vlie_analysis::all_diagnostics(&db, db.lookup_file(user).unwrap())
                .iter()
                .filter(|d| d.kind.default_severity() == vlie_common::Severity::Error)
                .map(|d| d.message().into_owned())
                .collect();
        assert_eq!(unresolved.len(), 1, "{unresolved:?}");
        assert!(unresolved[0].contains("Absent"), "{unresolved:?}");
    }
}
