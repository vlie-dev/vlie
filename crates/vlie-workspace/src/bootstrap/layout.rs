// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The claims each scanned module makes on its source roots, kept after a
//! scan so a source file created later belongs to the compilations, and
//! gets the views, versions and placement, the scan would have given it
//! (ADR-0437, REQ-9906).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::Setter;
use smol_str::SmolStr;
use vlie_common::TargetVersions;
use vlie_project::sync::SourceFilter;
use vlie_salsa::{CompilationId, Db, FileId, ModulePlacement};
use vlie_vfs::{FileLanguage, Vfs};

use super::{
    ModuleRoot, ModuleRoots, file_placement, root_target_versions, source_path_target_versions,
};

/// How the modules of every scanned root claim a source file, in the order
/// the scan walks them.
#[derive(Clone, Debug, Default)]
pub struct SourceLayout {
    claims: Vec<RootClaim>,
    order: crate::layout::SourceOrder,
    candidates: BTreeMap<PathBuf, crate::layout::SourceFingerprint>,
    unread: BTreeSet<PathBuf>,
}

/// One root's claim on the files under it.
#[derive(Clone, Debug)]
struct RootClaim {
    /// The root's canonical path, as the VFS names its files.
    root: PathBuf,
    /// The files under the root the build's compiler compiles.
    filter: SourceFilter,
    /// Whether the root is a module's source path, whose Java files only a
    /// compiled root's leave unclaimed.
    source_path: bool,
    /// Whether the root has no resolved dependency classpath.
    classpath_incomplete: bool,
    /// Whether a synced project model names the root as sources.
    trusted: bool,
    /// Whether the scan that walked the root read a synced project model,
    /// so a file no synced module claims is outside the default build.
    synced_scan: bool,
    module: Option<SmolStr>,
    compilation: Option<CompilationId>,
    /// The root's target versions where they differ from the scan's default.
    versions: Option<TargetVersions>,
    placement: RootPlacement,
}

/// Where the module system places a file under a root.
#[derive(Clone, Debug)]
enum RootPlacement {
    /// The class path, or the unnamed module.
    None,
    /// The module the project model places every file of the module in.
    Module(ModulePlacement),
    /// The module a `--patch-module` directory of the compilation's javac
    /// arguments names, if any covers the file.
    Patched {
        javac: Arc<vlie_salsa::JavacOptions>,
        workspace_root: PathBuf,
    },
}

/// What one compilation of a file records about it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Claimed {
    module: Option<SmolStr>,
    compilation: Option<CompilationId>,
    versions: Option<TargetVersions>,
    placement: Option<ModulePlacement>,
    classpath_incomplete: bool,
}

/// Where a file belongs: its first claim, the further compilations that
/// compile it as views, and the sets the scan puts its file in.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Placement {
    file: Claimed,
    views: Vec<Claimed>,
    trusted: bool,
    unbuilt: bool,
    on_source_path: bool,
}

/// What a scan knows of one module's roots, to build its claims.
pub(super) struct ScanContext<'a> {
    pub(super) workspace_root: &'a Path,
    pub(super) default_versions: TargetVersions,
    pub(super) synced: bool,
    pub(super) synced_root_count: usize,
}

impl SourceLayout {
    /// Whether every named source root still resolves to its bootstrapped
    /// location, including a symlink target changed on disk.
    pub fn roots_match(&self) -> bool {
        self.order.roots_match()
    }

    /// Whether a scanner pass found a change that can affect discovery.
    /// Indexed files have already been checked by the VFS scanner. Check
    /// omitted copies separately, since they have no VFS entry.
    pub fn discovery_changed(&self, snapshot: &vlie_vfs::ScanSnapshot) -> bool {
        if !self.unread.is_empty() {
            return true;
        }
        let mut unread = Vec::new();
        let paths = self.order.candidate_paths(&mut unread);
        if unread.iter().any(|path| !snapshot.reader.prunes(path)) {
            return true;
        }
        if paths.len() != self.candidates.len() || !paths.iter().eq(self.candidates.keys()) {
            return true;
        }
        let known: BTreeMap<_, _> = snapshot
            .files
            .iter()
            .filter_map(|file| {
                Some((
                    file.path.as_path(),
                    crate::layout::SourceFingerprint::from_known(file)?,
                ))
            })
            .collect();
        self.candidates.iter().any(|(path, fingerprint)| {
            if let Some(known) = known.get(path.as_path()) {
                known != fingerprint
            } else {
                &crate::layout::SourceFingerprint::read(&snapshot.reader, path) != fingerprint
            }
        })
    }

    /// The claims of `modules`, the last of which is the catch-all, in the
    /// order discovery walks them: every module's compiled roots, then each
    /// module's source path, then the catch-all's roots.
    pub(super) fn new(
        modules: &[ModuleRoots],
        scan: &ScanContext<'_>,
        order: crate::layout::SourceOrder,
        candidates: BTreeMap<PathBuf, crate::layout::SourceFingerprint>,
    ) -> Self {
        let catch_all_index = modules.len().saturating_sub(1);
        let synced_scan = scan.synced;
        let mut claims = Vec::new();
        for (idx, module) in modules.iter().enumerate() {
            if idx == catch_all_index {
                for module in modules {
                    let Some(id) = &module.id else {
                        continue;
                    };
                    let versions = source_path_target_versions(module, scan.default_versions);
                    for entry in module.source_path_entries() {
                        claims.push(RootClaim {
                            root: Vfs::canonical_path(entry),
                            filter: SourceFilter::default(),
                            source_path: true,
                            classpath_incomplete: false,
                            trusted: true,
                            synced_scan,
                            module: Some(id.clone()),
                            compilation: None,
                            versions,
                            placement: RootPlacement::None,
                        });
                    }
                }
            }
            for root in &module.roots {
                claims.push(RootClaim::compiled(
                    module,
                    root,
                    idx < scan.synced_root_count,
                    synced_scan,
                    scan,
                ));
            }
        }
        SourceLayout {
            claims,
            order,
            candidates,
            unread: BTreeSet::new(),
        }
    }

    /// Add `other`'s claims after this layout's, as a later workspace
    /// folder's scan adds its files after an earlier one's.
    pub fn extend(&mut self, other: SourceLayout) {
        self.claims.extend(other.claims);
        self.order.append(other.order);
        self.candidates.extend(other.candidates);
        self.unread.extend(other.unread);
    }

    /// Paths whose contents the scan could not establish.
    pub fn unread_paths(&self) -> impl Iterator<Item = &Path> {
        self.unread.iter().map(PathBuf::as_path)
    }

    /// Record paths whose reads failed while establishing this layout.
    pub fn record_unread(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.unread.extend(paths);
    }

    /// Whether a selected source could not be read for a reason other than absence.
    pub(super) fn unread_candidate(&self, path: &Path) -> bool {
        matches!(
            self.candidates.get(path),
            Some(crate::layout::SourceFingerprint::Unreadable(kind)) if !vlie_vfs::is_confirmed_absent(*kind)
        )
    }

    /// Whether a disk file would be admitted by the same scan.
    pub fn admits(&self, path: &Path, reader: &vlie_vfs::DiskReader) -> bool {
        self.order.admits(path, reader)
    }

    /// Whether walking this layout's roots finds any admitted source file not
    /// present in `known_rels` (relative to `workspace_root`).
    pub(crate) fn has_unlisted_source(
        &self,
        workspace_root: &Path,
        reader: &vlie_vfs::DiskReader,
        known_rels: &rustc_hash::FxHashSet<&Path>,
    ) -> bool {
        self.order
            .has_unlisted_source(workspace_root, reader, known_rels)
    }

    /// Number of candidate paths recorded during discovery.
    pub(crate) fn candidate_count(&self) -> usize {
        self.candidates.len()
    }

    /// Clone only the root claims and walk order, leaving `candidates` empty
    /// so callers that only need per-root claims hold no duplicate per-file
    /// path map.
    pub fn clone_header(&self) -> Self {
        Self {
            claims: self.claims.clone(),
            order: self.order.clone(),
            candidates: BTreeMap::new(),
            unread: BTreeSet::new(),
        }
    }

    /// Rebase this layout header (`claims` and `order`) from `from` to `to`
    /// and attach prebuilt `candidates`. Returns `None` if any root lies
    /// outside `from`.
    pub(crate) fn rebase_header(
        &self,
        from: &Path,
        to: &Path,
        candidates: BTreeMap<PathBuf, crate::layout::SourceFingerprint>,
    ) -> Option<Self> {
        let order = self.order.rebase(from, to)?;
        let claims = self
            .claims
            .iter()
            .map(|claim| {
                let rel = claim.root.strip_prefix(from).ok()?;
                let placement = match &claim.placement {
                    RootPlacement::None => RootPlacement::None,
                    RootPlacement::Module(module) => RootPlacement::Module(module.clone()),
                    RootPlacement::Patched {
                        javac,
                        workspace_root,
                    } => {
                        let rel_ws = workspace_root.strip_prefix(from).ok()?;
                        RootPlacement::Patched {
                            javac: Arc::clone(javac),
                            workspace_root: to.join(rel_ws),
                        }
                    }
                };
                Some(RootClaim {
                    root: to.join(rel),
                    filter: claim.filter.clone(),
                    source_path: claim.source_path,
                    classpath_incomplete: claim.classpath_incomplete,
                    trusted: claim.trusted,
                    synced_scan: claim.synced_scan,
                    module: claim.module.clone(),
                    compilation: claim.compilation.clone(),
                    versions: claim.versions,
                    placement,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            claims,
            order,
            candidates,
            unread: BTreeSet::new(),
        })
    }

    pub(crate) fn position(&self, vfs: &Vfs, files: &[FileId], file: FileId) -> usize {
        self.order.position(vfs, files, file)
    }

    /// The module this root's layout claims for `path` (a canonical path):
    /// - `Some(Some(id))` if a named module in this root claims `path`,
    /// - `Some(None)` if only this root's catch-all claims `path`,
    /// - `None` if no claim in this root holds `path`.
    pub fn module_at(&self, path: &Path, language: FileLanguage) -> Option<Option<&str>> {
        for claim in &self.claims {
            if !claim.holds(path) || (claim.source_path && language != FileLanguage::Java) {
                continue;
            }
            return Some(claim.module.as_deref());
        }
        None
    }

    /// Where the file at `path`, a canonical path, belongs, or `None` when
    /// no scanned root holds it.
    fn place(&self, path: &Path, language: FileLanguage) -> Option<Placement> {
        let mut placed: Option<Placement> = None;
        for claim in &self.claims {
            if !claim.holds(path) || (claim.source_path && language != FileLanguage::Java) {
                continue;
            }
            let Some(placement) = placed.as_mut() else {
                placed = Some(Placement {
                    file: claim.claimed(path),
                    views: Vec::new(),
                    trusted: claim.trusted,
                    unbuilt: claim.synced_scan && !claim.trusted,
                    on_source_path: claim.source_path,
                });
                continue;
            };
            // A further compilation of the module that claimed the file, or
            // of another synced module sharing its root, compiles it as a
            // view; any other claim loses the file to the first.
            let Some(compilation) = &claim.compilation else {
                continue;
            };
            let shares = placement.file.module.as_ref() == Some(&compilation.module)
                || (claim.trusted && placement.trusted);
            let new = placement.file.compilation.as_ref() != Some(compilation)
                && !placement
                    .views
                    .iter()
                    .any(|view| view.compilation.as_ref() == Some(compilation));
            if shares && new {
                placement.views.push(claim.claimed(path));
            }
        }
        placed
    }
}

impl RootClaim {
    fn compiled(
        module: &ModuleRoots,
        root: &ModuleRoot,
        trusted: bool,
        synced_scan: bool,
        scan: &ScanContext<'_>,
    ) -> Self {
        let compilation = match (&module.id, &root.compilation) {
            (Some(id), Some(name)) => Some(CompilationId {
                module: id.clone(),
                name: name.clone(),
            }),
            _ => None,
        };
        let javac = root
            .compilation
            .as_deref()
            .and_then(|name| module.compilation_javac.get(name))
            .or(module.javac.as_ref());
        let placement = match (&module.java_module, javac) {
            (Some(java_module), _) => {
                RootPlacement::Module(file_placement(java_module, &root.path))
            }
            (None, Some(javac)) => RootPlacement::Patched {
                javac: Arc::clone(javac),
                workspace_root: scan.workspace_root.to_path_buf(),
            },
            (None, None) => RootPlacement::None,
        };
        let versions = root_target_versions(module, root, scan.default_versions);
        RootClaim {
            root: Vfs::canonical_path(&root.path),
            filter: root.filter.clone(),
            source_path: false,
            classpath_incomplete: module.classpath_incomplete || root.classpath_incomplete,
            trusted,
            synced_scan,
            module: module.id.clone(),
            compilation,
            versions,
            placement,
        }
    }

    /// Whether the root holds `path` and its build compiles it.
    fn holds(&self, path: &Path) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return false;
        };
        self.filter.is_empty() || self.filter.admits(relative)
    }

    fn claimed(&self, path: &Path) -> Claimed {
        let placement = match &self.placement {
            RootPlacement::None => None,
            RootPlacement::Module(placement) => Some(placement.clone()),
            RootPlacement::Patched {
                javac,
                workspace_root,
            } => javac
                .patched_module(path, workspace_root)
                .map(|name| ModulePlacement::Patch { name: name.clone() }),
        };
        Claimed {
            module: self.module.clone(),
            compilation: self.compilation.clone(),
            versions: self.versions,
            placement,
            classpath_incomplete: self.classpath_incomplete,
        }
    }
}

/// Give `file`, a source file the workspace doesn't hold yet, the views
/// and the records the scan gives a file at its path: one view for each
/// further compilation that compiles it, and its module, compilation,
/// target versions, placement and default-build, classpath and source-path
/// sets. A file that already has views, as one recreated after a deletion
/// keeps, or that no scanned root holds, is left as it is.
pub(crate) fn place_new_file<D: Db>(
    db: &mut D,
    vfs: &mut Vfs,
    layout: &SourceLayout,
    file: FileId,
) {
    if vfs.ids_of(file).len() > 1 {
        return;
    }
    let Some(placement) = layout.place(vfs.file_path(file), vfs.language(file)) else {
        return;
    };
    let mut placed: Vec<(FileId, Claimed)> = vec![(file, placement.file.clone())];
    for view in &placement.views {
        placed.push((vfs.add_view(file), view.clone()));
    }
    let ids: Vec<FileId> = placed.iter().map(|(id, _)| *id).collect();
    record_compilations(db, &placed);
    record_modules(db, &placed);
    record_versions(db, &placed);
    record_placements(db, &placed);
    record_set(db, &placed, &ids, &placement);
}

/// Set `map`'s entry for `id` to `value`, or remove it for `None`.
fn put<K: Ord + Copy, V>(map: &mut BTreeMap<K, V>, id: K, value: Option<V>) {
    match value {
        Some(value) => {
            map.insert(id, value);
        }
        None => {
            map.remove(&id);
        }
    }
}

fn record_compilations<D: Db>(db: &mut D, placed: &[(FileId, Claimed)]) {
    let Some(input) = db.file_compilations() else {
        return;
    };
    let mut by_file = input.by_file(db).clone();
    for (id, claimed) in placed {
        put(&mut by_file, *id, claimed.compilation.clone());
    }
    if &by_file != input.by_file(db) {
        input.set_by_file(db).to(by_file);
    }
}

fn record_modules<D: Db>(db: &mut D, placed: &[(FileId, Claimed)]) {
    let Some(input) = db.module_assignments() else {
        return;
    };
    let mut by_file = input.by_file(db).clone();
    for (id, claimed) in placed {
        put(&mut by_file, *id, claimed.module.clone());
    }
    if &by_file != input.by_file(db) {
        input.set_by_file(db).to(by_file);
    }
}

fn record_versions<D: Db>(db: &mut D, placed: &[(FileId, Claimed)]) {
    let Some(input) = db.language_versions() else {
        return;
    };
    let mut overrides = input.overrides(db).clone();
    for (id, claimed) in placed {
        put(&mut overrides, *id, claimed.versions);
    }
    if &overrides != input.overrides(db) {
        input.set_overrides(db).to(overrides);
    }
}

fn record_placements<D: Db>(db: &mut D, placed: &[(FileId, Claimed)]) {
    let Some(input) = db.module_placements() else {
        return;
    };
    let mut by_file = input.by_file(db).clone();
    for (id, claimed) in placed {
        put(&mut by_file, *id, claimed.placement.clone());
    }
    if &by_file != input.by_file(db) {
        input.set_by_file(db).to(by_file);
    }
}

/// Put `ids` in, or take them out of, each set the scan decides per file.
fn record_set<D: Db>(
    db: &mut D,
    placed: &[(FileId, Claimed)],
    ids: &[FileId],
    placement: &Placement,
) {
    let file = &ids[..1];
    if let Some(input) = db.classpath_completeness() {
        let mut updated = input.incomplete(db).clone();
        for (id, claimed) in placed {
            if claimed.classpath_incomplete {
                updated.insert(*id);
            } else {
                updated.remove(id);
            }
        }
        if &updated != input.incomplete(db) {
            input.set_incomplete(db).to(updated);
        }
    }
    if let Some(input) = db.default_build() {
        let updated = toggled(input.unbuilt(db), ids, placement.unbuilt);
        if &updated != input.unbuilt(db) {
            input.set_unbuilt(db).to(updated);
        }
    }
    if let Some(input) = db.source_paths() {
        let updated = toggled(input.files(db), file, placement.on_source_path);
        if &updated != input.files(db) {
            input.set_files(db).to(updated);
        }
    }
}

/// `set` with `ids` in it when `member`, and without them otherwise.
fn toggled(set: &BTreeSet<FileId>, ids: &[FileId], member: bool) -> BTreeSet<FileId> {
    let mut updated = set.clone();
    for id in ids {
        if member {
            updated.insert(*id);
        } else {
            updated.remove(id);
        }
    }
    updated
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use vlie_salsa::{Db, FileId, VlieDatabase};
    use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};

    use crate::{apply_validated_changes, bootstrap_workspace};

    /// A module whose two compilations share `shared`, and each compile a
    /// root of their own.
    fn two_compilations(root: &Path) {
        for dir in [".vlie", "shared", "only_one", "only_two"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let model = r#"{"version": 2, "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [
                {"path": "shared", "kind": "source", "language": "java"},
                {"path": "only_one", "kind": "source", "language": "java"},
                {"path": "only_two", "kind": "source", "language": "java"}
            ],
            "compilations": [
                {"name": "one", "source_roots": ["shared", "only_one"], "scopes": ["compile"]},
                {"name": "two", "source_roots": ["shared", "only_two"], "scopes": ["compile"]}
            ],
            "dependencies": []
        }]}"#;
        std::fs::write(root.join(".vlie/project.json"), model).unwrap();
        std::fs::write(root.join("shared/Shared.java"), "class Shared {}\n").unwrap();
        std::fs::write(root.join("only_one/OnlyOne.java"), "class OnlyOne {}\n").unwrap();
    }

    /// The compilation and module the database records for each of `ids`.
    fn records(db: &VlieDatabase, ids: &[FileId]) -> Vec<(Option<String>, Option<String>)> {
        let compilations = db.file_compilations().unwrap();
        let modules = db.module_assignments().unwrap();
        ids.iter()
            .map(|id| {
                (
                    compilations.by_file(db).get(id).map(|c| c.name.to_string()),
                    modules.by_file(db).get(id).map(ToString::to_string),
                )
            })
            .collect()
    }

    /// The file at `path`, created on disk after the scan, as the change
    /// pipeline reports it.
    fn created(vfs: &mut Vfs, path: &Path, text: &str) -> ValidatedChange {
        std::fs::write(path, text).unwrap();
        let language = FileLanguage::from_path(path);
        let file = vfs.intern_file(path, language);
        vfs.load_file(file).unwrap();
        ValidatedChange {
            file,
            new_content: vfs.content(file),
            new_hash: vfs.content_hash(file),
            kind: ChangeKind::Created,
            language,
            path: vlie_common::logical_path(vfs.file_path(file)),
            durability: FileDurability::Medium,
            undecodable: None,
        }
    }

    /// An absent candidate is normal even when the file was listed before the read.
    #[test]
    fn only_genuine_fingerprint_read_failures_are_unreadable() {
        use std::io::ErrorKind;
        use std::path::PathBuf;

        use crate::layout::SourceFingerprint;

        use super::SourceLayout;

        let path = PathBuf::from("A.java");
        let mut layout = SourceLayout::default();
        for kind in [
            ErrorKind::NotFound,
            ErrorKind::NotADirectory,
            ErrorKind::PermissionDenied,
        ] {
            layout
                .candidates
                .insert(path.clone(), SourceFingerprint::Unreadable(kind));
            assert_eq!(
                layout.unread_candidate(&path),
                kind == ErrorKind::PermissionDenied
            );
        }
    }

    /// REQ-9903: a compilation whose build selects files with its own
    /// filter compiles those and no others of a root another compilation
    /// shares, and the other compilation keeps the rest.
    #[test]
    fn a_compilation_filter_selects_its_files_of_a_shared_root() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
        std::fs::create_dir_all(tmp.path().join("src/p")).unwrap();
        let model = r#"{"version": 2, "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [
                {"path": "src", "kind": "source", "language": "java",
                 "excludes": ["module-info.java"]}
            ],
            "compilations": [
                {"name": "main", "source_roots": ["src"], "scopes": ["compile"]},
                {"name": "compile-java9", "source_roots": ["src"], "scopes": ["compile"],
                 "depends_on": ["main"],
                 "source_filter": {"includes": ["module-info.java"]}}
            ],
            "dependencies": []
        }]}"#;
        std::fs::write(tmp.path().join(".vlie/project.json"), model).unwrap();
        std::fs::write(tmp.path().join("src/module-info.java"), "module m {}\n").unwrap();
        std::fs::write(tmp.path().join("src/p/A.java"), "package p; class A {}\n").unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let compiled_by = |path: &str| -> Vec<String> {
            let file = vfs.lookup(&tmp.path().join(path)).unwrap();
            let mut names: Vec<String> = records(&db, &vfs.ids_of(file))
                .into_iter()
                .filter_map(|(compilation, _)| compilation)
                .collect();
            names.sort();
            names
        };
        assert_eq!(compiled_by("src/module-info.java"), ["compile-java9"]);
        assert_eq!(compiled_by("src/p/A.java"), ["main"]);
    }

    /// The layout places a scanned file as the scan did.
    #[test]
    fn the_layout_places_a_scanned_file_as_the_scan_did() {
        let tmp = tempfile::tempdir().unwrap();
        two_compilations(tmp.path());
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let layout = bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
        for path in ["shared/Shared.java", "only_one/OnlyOne.java"] {
            let file = vfs.lookup(&tmp.path().join(path)).unwrap();
            let placement = layout
                .place(vfs.file_path(file), FileLanguage::Java)
                .unwrap();
            let placed: Vec<_> = std::iter::once(&placement.file)
                .chain(&placement.views)
                .map(|claim| {
                    (
                        claim.compilation.as_ref().map(|c| c.name.to_string()),
                        claim.module.as_ref().map(ToString::to_string),
                    )
                })
                .collect();
            assert_eq!(placed, records(&db, &vfs.ids_of(file)), "{path}");
        }
    }

    #[test]
    fn unsynced_convention_sources_created_after_the_scan_are_incomplete() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
        let source_root = tmp.path().join("src/main/kotlin");
        std::fs::create_dir_all(&source_root).unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let layout = bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
        let path = source_root.join("Fresh.kt");
        let text = "import external.Dependency\nclass Fresh(val value: Dependency)\n";
        let fresh = created(&mut vfs, &path, text);
        let file = fresh.file;
        apply_validated_changes(&mut db, &mut vfs, &layout, vec![fresh]);

        assert!(
            db.classpath_completeness()
                .unwrap()
                .is_incomplete(&db, file)
        );
        assert!(
            db.module_assignments()
                .unwrap()
                .module_of(&db, file)
                .is_some()
        );
    }

    /// REQ-9760: an aggregator-only reactor compiles no source. Javac
    /// 27.0.1.1 at release 8 reports cant.apply.symbols, and kotlinc 2.4.20
    /// at language level 2.0 reports CLASSIFIER_REDECLARATION at both
    /// classifiers when compiled explicitly. The files remain indexed,
    /// including those created after bootstrap.
    #[test]
    fn a_synced_aggregator_without_source_roots_has_no_default_build_sources() {
        for synced in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            std::fs::write(
                root.join("pom.xml"),
                "<project><packaging>pom</packaging><profiles>\
                 <profile><id>all</id><activation><activeByDefault>true</activeByDefault>\
                 </activation><modules><module>child</module></modules></profile>\
                 <profile><id>modern</id><activation><jdk>[11,)</jdk></activation></profile>\
                 </profiles></project>",
            )
            .unwrap();
            let java = root.join("child/src/main/java");
            let kotlin = root.join("child/src/main/kotlin");
            std::fs::create_dir_all(&java).unwrap();
            std::fs::create_dir_all(&kotlin).unwrap();
            std::fs::write(root.join("child/pom.xml"), "<project/>").unwrap();
            std::fs::write(
                java.join("Calls.java"),
                "class Calls { static void pick(int v) {} static void pick(long v) {} \
                 void run() { pick(true); } }",
            )
            .unwrap();
            std::fs::write(kotlin.join("First.kt"), "class Collision").unwrap();
            if synced {
                std::fs::create_dir_all(root.join(".vlie")).unwrap();
                std::fs::write(
                    root.join(".vlie/project.json"),
                    r#"{"version": 4, "build_system": "maven", "modules": [
                        {"id": ":", "path": ".", "source_roots": []}]}"#,
                )
                .unwrap();
            }

            let mut db = VlieDatabase::new();
            let mut vfs = Vfs::new();
            let report = bootstrap_workspace(&mut db, &mut vfs, &root);
            assert!(report.model_warning.is_none(), "{:?}", report.model_warning);
            db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
            let calls = vfs.lookup(&java.join("Calls.java")).unwrap();
            let first = vfs.lookup(&kotlin.join("First.kt")).unwrap();
            let fresh = created(
                &mut vfs,
                &kotlin.join("Second.kt"),
                "class Collision(val n: Int)",
            );
            let second = fresh.file;
            apply_validated_changes(&mut db, &mut vfs, &report.layout, vec![fresh]);

            let build = db.default_build().unwrap();
            for (file, code) in [(calls, "J11002"), (first, "K05002"), (second, "K05002")] {
                assert_eq!(
                    build.builds(&db, file),
                    !synced,
                    "{}",
                    vfs.file_path(file).display()
                );
                let source = db.lookup_file(file).unwrap();
                let diagnostics = vlie_analysis::all_diagnostics(&db, source);
                assert_eq!(
                    diagnostics.iter().any(|d| d.kind.code() == code),
                    !synced,
                    "{}: {diagnostics:?}",
                    vfs.file_path(file).display()
                );
            }
        }
    }

    /// REQ-9906: a file created after the scan in a root two compilations
    /// share gets a view for each, in `Workspace::files` and with the module
    /// and compilation the scan records for the scanned file beside it; one
    /// in a root a single compilation compiles gets no view.
    #[test]
    fn a_file_created_after_the_scan_belongs_to_each_compilation_of_its_root() {
        let tmp = tempfile::tempdir().unwrap();
        two_compilations(tmp.path());
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let layout = bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
        let scanned = vfs.lookup(&tmp.path().join("shared/Shared.java")).unwrap();
        let expected = records(&db, &vfs.ids_of(scanned));
        assert_eq!(expected.len(), 2);

        let fresh = created(
            &mut vfs,
            &tmp.path().join("shared/Fresh.java"),
            "class Fresh {}\n",
        );
        let file = fresh.file;
        let summary = apply_validated_changes(&mut db, &mut vfs, &layout, vec![fresh]);
        let ids = vfs.ids_of(file);
        assert_eq!(summary.added, ids);
        assert_eq!(records(&db, &ids), expected);
        let listed = db.workspace().unwrap().files(&db);
        assert!(ids.iter().all(|id| listed.contains(id)));
        for id in &ids {
            assert_eq!(
                db.lookup_file(*id).unwrap().content(&db).as_ref(),
                "class Fresh {}\n"
            );
        }

        let single = created(
            &mut vfs,
            &tmp.path().join("only_one/Single.java"),
            "class Single {}\n",
        );
        let file = single.file;
        apply_validated_changes(&mut db, &mut vfs, &layout, vec![single]);
        assert_eq!(
            records(&db, &vfs.ids_of(file)),
            vec![(Some("one".to_owned()), Some(":app".to_owned()))]
        );
    }
}
