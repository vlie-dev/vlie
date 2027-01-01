// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Keeps the workspace's membership what a fresh bootstrap would give it
//! once files arrive or leave after bootstrap: each source file a discovery
//! of the roots indexes is a member, under the module, compilation,
//! versions, placement and build membership the discovery gives it, with a
//! view for each further compilation that compiles it, and no other file
//! is.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::{Durability, Setter};
use vlie_core::TargetVersions;
use vlie_salsa::{Db, FileId, VfsChange, VlieDatabase};
use vlie_vfs::{DiskRead, DiskReader, FileLanguage, Vfs};

use crate::bootstrap::{DiscoveredWorkspace, WorkspaceScan, discover_workspace, map_language};
use crate::changes::ChangeSummary;

mod temporary;
pub use temporary::{
    TemporarySource, TemporarySourceError, stage_temporary_sources, with_temporary_sources,
};

/// The discovery a [`vlie_vfs::BackgroundScanner`] walks with: each call
/// discovers every root of `roots` as bootstrap does and returns the source
/// files it would index, so a scanner pass reports as new only what a fresh
/// bootstrap would add, never a file under a pruned resources directory or
/// a byte-identical copy of an indexed file (REQ-9760). `reader` decides
/// which paths exclusions keep, as the VFS's own reader does.
pub fn discover_sources(
    roots: Vec<PathBuf>,
    reader: DiskReader,
) -> impl FnMut() -> Vec<PathBuf> + Send + 'static {
    move || {
        Discovery::of(&roots, &reader)
            .selected()
            .map(|(_, path)| path.to_path_buf())
            .collect()
    }
}

/// What discovering every workspace root found: the source files a fresh
/// bootstrap indexes, in its order, with what each belongs to.
///
/// It holds no database and no VFS, so the language server discovers on a
/// background job and reconciles on its main loop.
pub struct Discovery {
    roots: Vec<DiscoveredWorkspace>,
    /// The directories some root's walk couldn't read, by canonical path.
    unread: Vec<PathBuf>,
    /// Canonical paths of kept files that displaced copies, computed off-loop.
    copy_keepers: Vec<PathBuf>,
    /// Canonical paths parallel to each root's `source_files()`, computed off-loop.
    canonical_sources: Vec<Vec<PathBuf>>,
    /// Canonical paths parallel to each root's `scan.views`, computed off-loop.
    canonical_views: Vec<Vec<PathBuf>>,
}

impl Discovery {
    /// Consume the discovery and merge every folder's layout in discovery order.
    pub fn into_layout(self) -> crate::SourceLayout {
        let mut layouts = self.roots.into_iter().map(|root| root.scan.layout);
        let mut layout = layouts.next().unwrap_or_default();
        for next in layouts {
            layout.extend(next);
        }
        layout
    }

    /// Discover each root of `roots` as bootstrap does, with `reader`'s
    /// exclusions and size limit. This walks every root and reads each
    /// source file once to find byte-identical copies, so a caller with
    /// requests to answer runs it off its main loop.
    pub fn of(roots: &[PathBuf], reader: &DiskReader) -> Self {
        Self::from_roots(
            roots
                .iter()
                .map(|root| discover_workspace(root, reader))
                .collect(),
        )
    }

    /// Reconcile after a synchronous scan, reusing its validated source hashes.
    pub fn from_snapshot(root: &Path, snapshot: &vlie_vfs::ScanSnapshot) -> Self {
        Self::from_roots(vec![crate::bootstrap::discover_workspace_with_snapshot(
            root,
            &snapshot.reader,
            Some(snapshot),
        )])
    }

    fn from_roots(roots: Vec<DiscoveredWorkspace>) -> Self {
        let unread = roots
            .iter()
            .flat_map(|root| &root.scan.unread)
            .map(|dir| Vfs::canonical_path(dir))
            .collect();
        let copy_keepers = roots
            .iter()
            .flat_map(|root| &root.scan.copy_keepers)
            .map(|path| Vfs::canonical_path(path))
            .collect();
        let canonical_sources = roots
            .iter()
            .map(|root| root.source_files().map(Vfs::canonical_path).collect())
            .collect();
        let canonical_views = roots
            .iter()
            .map(|root| {
                root.scan
                    .views
                    .iter()
                    .map(|view| Vfs::canonical_path(&view.path))
                    .collect()
            })
            .collect();
        Self {
            roots,
            unread,
            copy_keepers,
            canonical_sources,
            canonical_views,
        }
    }

    /// Whether leaving `file` unselected is no evidence that it is gone: the
    /// walk couldn't read a directory that holds it, or the VFS couldn't read
    /// the file itself when its editor closed it.
    fn leaves_unknown(&self, vfs: &Vfs, file: FileId) -> bool {
        let path = vfs.file_path(file);
        vfs.is_unread(file) || self.unread.iter().any(|dir| path.starts_with(dir))
    }

    /// The canonical path of every kept file a byte-identical copy was left
    /// out for.
    fn copy_keepers(&self) -> &[PathBuf] {
        &self.copy_keepers
    }

    /// Every selected source file, by the index of the root that selects it
    /// and the path the walk found it at, in bootstrap's order.
    fn selected(&self) -> impl Iterator<Item = (usize, &Path)> {
        self.roots
            .iter()
            .enumerate()
            .flat_map(|(index, root)| root.source_files().map(move |path| (index, path)))
    }

    /// Every selected source file with its pre-canonicalized path, in bootstrap's order.
    fn selected_canonical(&self) -> impl Iterator<Item = (usize, &Path, &Path)> {
        self.roots
            .iter()
            .zip(&self.canonical_sources)
            .enumerate()
            .flat_map(|(index, (root, canon))| {
                root.source_files()
                    .zip(canon.iter().map(PathBuf::as_path))
                    .map(move |(walked, canonical)| (index, walked, canonical))
            })
    }
}

/// The metadata maps a placement merges into, read from `db` once and
/// written back once, when the placement changed one.
#[derive(Clone, PartialEq, Default)]
struct Inputs {
    overrides: BTreeMap<FileId, TargetVersions>,
    modules: BTreeMap<FileId, smol_str::SmolStr>,
    compilations: BTreeMap<FileId, vlie_salsa::CompilationId>,
    placements: BTreeMap<FileId, vlie_salsa::ModulePlacement>,
    incomplete: BTreeSet<FileId>,
    unbuilt: BTreeSet<FileId>,
    on_source_path: BTreeSet<FileId>,
}

impl Inputs {
    fn read(db: &VlieDatabase) -> Self {
        Self {
            overrides: db
                .language_versions()
                .map(|lv| lv.overrides(db).clone())
                .unwrap_or_default(),
            modules: db
                .module_assignments()
                .map(|ma| ma.by_file(db).clone())
                .unwrap_or_default(),
            compilations: db
                .file_compilations()
                .map(|fc| fc.by_file(db).clone())
                .unwrap_or_default(),
            placements: db
                .module_placements()
                .map(|p| p.by_file(db).clone())
                .unwrap_or_default(),
            incomplete: db
                .classpath_completeness()
                .map(|cc| cc.incomplete(db).clone())
                .unwrap_or_default(),
            unbuilt: db
                .default_build()
                .map(|b| b.unbuilt(db).clone())
                .unwrap_or_default(),
            on_source_path: db
                .source_paths()
                .map(|p| p.files(db).clone())
                .unwrap_or_default(),
        }
    }

    /// Set `file`'s entry in `map` to `value`, or remove it for `None`.
    fn put<V>(map: &mut BTreeMap<FileId, V>, file: FileId, value: Option<V>) {
        match value {
            Some(value) => {
                map.insert(file, value);
            }
            None => {
                map.remove(&file);
            }
        }
    }

    fn flag(set: &mut BTreeSet<FileId>, file: FileId, on: bool) {
        if on {
            set.insert(file);
        } else {
            set.remove(&file);
        }
    }

    /// Remove provisional neighbor entries for a file rejected by discovery.
    fn clear_provisional(&mut self, file: FileId) {
        self.overrides.remove(&file);
        self.modules.remove(&file);
        self.compilations.remove(&file);
        self.placements.remove(&file);
        self.incomplete.remove(&file);
        self.unbuilt.remove(&file);
        self.on_source_path.remove(&file);
    }

    /// Give `file` every entry `from` has, and none it lacks.
    fn copy(&mut self, from: FileId, file: FileId) {
        let versions = self.overrides.get(&from).copied();
        Self::put(&mut self.overrides, file, versions);
        let module = self.modules.get(&from).cloned();
        Self::put(&mut self.modules, file, module);
        let compilation = self.compilations.get(&from).cloned();
        Self::put(&mut self.compilations, file, compilation);
        let placement = self.placements.get(&from).cloned();
        Self::put(&mut self.placements, file, placement);
        let incomplete = self.incomplete.contains(&from);
        Self::flag(&mut self.incomplete, file, incomplete);
        let unbuilt = self.unbuilt.contains(&from);
        Self::flag(&mut self.unbuilt, file, unbuilt);
        let on_source_path = self.on_source_path.contains(&from);
        Self::flag(&mut self.on_source_path, file, on_source_path);
    }

    /// Gives `file`, which no discovery lists, the entries of the member of
    /// the default build nearest above it, or else of the first one of
    /// `language`. The default build compiles it.
    fn place_beside_neighbor(
        &mut self,
        vfs: &Vfs,
        members: &[FileId],
        file: FileId,
        language: FileLanguage,
    ) {
        // A file outside the default build has no module, classpath or level
        // to give.
        let built: Vec<FileId> = members
            .iter()
            .copied()
            .filter(|&id| id != file && !self.unbuilt.contains(&id))
            .collect();
        let neighbor = nearest_members(vfs, &built, &[file])
            .pop()
            .flatten()
            .or_else(|| {
                built
                    .iter()
                    .copied()
                    .find(|&id| vfs.file_of(id) == id && vfs.language(id) == language)
            });
        if let Some(neighbor) = neighbor {
            self.copy(neighbor, file);
        }
        Self::flag(&mut self.unbuilt, file, false);
        Self::flag(&mut self.on_source_path, file, false);
    }

    /// Record what `scan` gives the file found at `walked` as `file`.
    fn place(&mut self, file: FileId, walked: &Path, scan: &WorkspaceScan) {
        Self::put(
            &mut self.overrides,
            file,
            scan.path_versions.get(walked).copied(),
        );
        Self::put(
            &mut self.modules,
            file,
            scan.path_modules.get(walked).cloned(),
        );
        Self::put(
            &mut self.compilations,
            file,
            scan.path_compilations.get(walked).cloned(),
        );
        Self::put(
            &mut self.placements,
            file,
            scan.path_placements.get(walked).cloned(),
        );
        Self::flag(
            &mut self.incomplete,
            file,
            scan.classpath_incomplete.contains(walked),
        );
        Self::flag(
            &mut self.unbuilt,
            file,
            scan.synced && !scan.trusted.contains(walked),
        );
        Self::flag(
            &mut self.on_source_path,
            file,
            scan.source_path_files.contains(walked),
        );
    }

    /// Write every map back into its input, creating an input bootstrap
    /// left unset.
    fn write(self, db: &mut VlieDatabase) {
        match db.language_versions() {
            Some(lv) => {
                lv.set_overrides(db).to(self.overrides);
            }
            None => {
                let lv = vlie_salsa::LanguageVersions::builder(
                    self.overrides,
                    TargetVersions::default(),
                )
                .durability(vlie_salsa::Durability::HIGH)
                .new(db);
                db.set_language_versions(lv);
            }
        }
        match db.module_assignments() {
            Some(ma) => {
                ma.set_by_file(db).to(self.modules);
            }
            None => {
                let ma = vlie_salsa::ModuleAssignments::builder(self.modules, BTreeMap::new())
                    .durability(vlie_salsa::Durability::HIGH)
                    .new(db);
                db.set_module_assignments(ma);
            }
        }
        match db.file_compilations() {
            Some(fc) => {
                fc.set_by_file(db).to(self.compilations);
            }
            None => {
                let fc = vlie_salsa::FileCompilations::builder(self.compilations, BTreeMap::new())
                    .durability(vlie_salsa::Durability::HIGH)
                    .new(db);
                db.set_file_compilations(fc);
            }
        }
        match db.module_placements() {
            Some(p) => {
                p.set_by_file(db).to(self.placements);
            }
            None => {
                let p = vlie_salsa::ModulePlacements::builder(self.placements)
                    .durability(vlie_salsa::Durability::HIGH)
                    .new(db);
                db.set_module_placements(p);
            }
        }
        match db.classpath_completeness() {
            Some(cc) => {
                cc.set_incomplete(db).to(self.incomplete);
            }
            None => {
                let cc = vlie_salsa::ClasspathCompleteness::builder(self.incomplete)
                    .durability(vlie_salsa::Durability::HIGH)
                    .new(db);
                db.set_classpath_completeness(cc);
            }
        }
        match db.default_build() {
            Some(b) => {
                b.set_unbuilt(db).to(self.unbuilt);
            }
            None => {
                let b = vlie_salsa::DefaultBuild::builder(self.unbuilt)
                    .durability(vlie_salsa::Durability::HIGH)
                    .new(db);
                db.set_default_build(b);
            }
        }
        match db.source_paths() {
            Some(p) => {
                p.set_files(db).to(self.on_source_path);
            }
            None => {
                let p =
                    vlie_salsa::SourcePaths::builder(BTreeMap::new(), None, self.on_source_path)
                        .durability(vlie_salsa::Durability::HIGH)
                        .new(db);
                db.set_source_paths(p);
            }
        }
    }
}

/// Place each of `arrived` in the workspace at once, before a discovery of
/// the folders confirms it, for a caller that must reflect a new file in
/// every result it computes next but discovers off its main loop
/// (REQ-9868, REQ-6049).
///
/// Each file joins the end of the workspace's list with the text the VFS
/// holds and the metadata of the first member in the nearest directory
/// that holds one, its own or an enclosing one, and with no views:
/// [`reconcile_membership`], given the same files as arrivals, then places
/// each one the discovery selects as a fresh bootstrap does and retires
/// each one it leaves out. A file an editor holds, or one the workspace
/// already lists, is left to that reconciliation. Returns the files placed.
pub fn place_arrivals(db: &mut VlieDatabase, vfs: &mut Vfs, arrived: &[FileId]) -> Vec<FileId> {
    let Some(workspace) = db.workspace() else {
        return Vec::new();
    };
    let current = workspace.files(db).clone();
    let mut members: FxHashSet<FileId> = current.iter().copied().collect();
    let placed: Vec<FileId> = arrived
        .iter()
        .map(|&file| vfs.file_of(file))
        .filter(|&file| {
            !vfs.has_overlay(file) && !vfs.is_deleted(file) && vfs.has_loaded_text(file)
        })
        .filter(|&file| members.insert(file))
        .collect();
    if placed.is_empty() {
        return placed;
    }

    let neighbors = nearest_members(vfs, &current, &placed);

    let mut inputs = Inputs::read(db);
    let mut creations = Vec::with_capacity(placed.len());
    for (&file, neighbor) in placed.iter().zip(neighbors) {
        if let Some(neighbor) = neighbor {
            inputs.copy(neighbor, file);
        }
        creations.push(create(vfs, file));
    }
    let files: Arc<[FileId]> = current.iter().chain(&placed).copied().collect();
    vlie_salsa::apply_vfs_changes(db, &creations);
    inputs.write(db);
    workspace.set_files(db).to(files);
    placed
}

/// For each file of `arriving`, the first member of its nearest directory
/// that holds one, in the workspace's order.
fn nearest_members(vfs: &Vfs, members: &[FileId], arriving: &[FileId]) -> Vec<Option<FileId>> {
    let mut by_directory: FxHashMap<&Path, FileId> = FxHashMap::default();
    for &id in members.iter().filter(|&&id| vfs.file_of(id) == id) {
        if let Some(directory) = vfs.file_path(id).parent() {
            by_directory.entry(directory).or_insert(id);
        }
    }
    arriving
        .iter()
        .map(|&file| {
            vfs.file_path(file)
                .ancestors()
                .skip(1)
                .find_map(|directory| by_directory.get(directory).copied())
        })
        .collect()
}

/// Add `content`, a source text no file holds, to the workspace as the member
/// at `path`, and return its id.
///
/// Among the members the default build compiles, it compiles with the module,
/// compilation, language versions and placement of the nearest one above
/// `path`, or else of the first one of `language`. The default build compiles
/// it, so its errors count.
///
/// Returns `None` when `db` holds no workspace.
pub fn add_text_file(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    path: &Path,
    language: FileLanguage,
    content: Arc<str>,
) -> Option<FileId> {
    let workspace = db.workspace()?;
    let members = workspace.files(db).clone();
    let file = vfs.intern_file(path, language);
    vfs.set_overlay(file, content);

    let mut inputs = Inputs::read(db);
    inputs.place_beside_neighbor(vfs, &members, file, language);
    let creation = create(vfs, file);
    vlie_salsa::apply_vfs_changes(db, &[creation]);
    inputs.write(db);
    if !members.contains(&file) {
        let files: Arc<[FileId]> = members.iter().copied().chain([file]).collect();
        workspace.set_files(db).to(files);
    }
    Some(file)
}

/// Bring the workspace's membership into line with `discovery`, as a fresh
/// bootstrap of the same disk would give it.
///
/// - A selected source file the workspace doesn't hold joins it, read from
///   disk where the VFS holds no current text, with the metadata the
///   discovery gives it and a view for each further compilation that
///   compiles it; a file that comes back keeps its id and the views it had,
///   each matched to its compilation again.
/// - A member the discovery no longer selects, such as a file a
///   byte-identical copy earlier in discovery order now displaces, leaves
///   with its views and is marked deleted in the VFS, so the background
///   scanner reports it once it is selected again.
/// - Each of `arrived` that [`place_arrivals`] already placed and the
///   discovery selects is placed again, under the metadata and with the
///   views the discovery gives it.
/// - Each of `arrived` that the discovery doesn't select, such as a `.java`
///   file under `src/test/resources`, is rejected and marked deleted the
///   same way, whether [`place_arrivals`] placed it or not.
/// - The workspace's file list then takes bootstrap's order: each root's
///   files in discovery order, then their views (REQ-8540), and the
///   workspace records the files the discovery kept a copy out for.
///   [`ChangeSummary::rearranged`] tells whether the order or a file's
///   metadata changed.
///
/// A file an editor overlay holds is left as it is, member or not, unless
/// [`place_arrivals`] already placed it ahead of the overlay: otherwise it is
/// placed or retired once the editor closes it, and until then it waits in
/// [`ChangeSummary::arrived`], whether it is an arrival or a member the
/// discovery no longer selects.
///
/// A file under a directory the discovery couldn't read is never retired or
/// rejected, because an unreadable directory is no evidence that its files
/// are gone (REQ-8266): a member there stays, and an arrival there waits. The
/// same holds for a file that itself couldn't be read when its editor closed
/// it (REQ-8799).
pub fn reconcile_membership(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    discovery: &Discovery,
    arrived: &[FileId],
) -> ChangeSummary {
    let mut summary = ChangeSummary {
        unread: discovery
            .roots
            .iter()
            .flat_map(|root| root.scan.layout.unread_paths().map(Path::to_path_buf))
            .collect(),
        ..ChangeSummary::default()
    };
    let Some(workspace) = db.workspace() else {
        return summary;
    };
    let before: Arc<[FileId]> = workspace.files(db).clone();
    let mut members: FxHashSet<FileId> = before.iter().copied().collect();
    let arrived: Vec<FileId> = arrived.iter().map(|&file| vfs.file_of(file)).collect();
    // The arrivals `place_arrivals` placed ahead of this discovery.
    let provisional: FxHashSet<FileId> = arrived
        .iter()
        .copied()
        .filter(|file| members.contains(file))
        .collect();
    let mut resolved: FxHashSet<FileId> = FxHashSet::default();
    let mut arrived_seen: FxHashSet<FileId> = FxHashSet::default();
    let mut rejected_seen: FxHashSet<FileId> = FxHashSet::default();

    // Each selected file by pre-canonicalized path, which the VFS keys files
    // by, with the root and path the walk found it at, which the scan keys
    // metadata by.
    let mut selected: FxHashMap<&Path, (usize, &Path)> = FxHashMap::default();
    let mut order_by_root: Vec<Vec<&Path>> = vec![Vec::new(); discovery.roots.len()];
    let mut order: Vec<(usize, &Path)> = Vec::new();
    for (index, walked, canonical) in discovery.selected_canonical() {
        if !selected.contains_key(canonical) {
            selected.insert(canonical, (index, walked));
            order_by_root[index].push(canonical);
            order.push((index, canonical));
        }
    }

    // The members the discovery reliably leaves out, in the list's order.
    // One an editor holds stays until the editor closes it, and waits for
    // the reconciliation that follows the close.
    let mut deletions = Vec::new();
    let mut rejected_provisional = Vec::new();
    let unselected: Vec<FileId> = before
        .iter()
        .copied()
        .filter(|&id| vfs.file_of(id) == id)
        .filter(|&id| {
            !selected.contains_key(vfs.file_path(id)) && !discovery.leaves_unknown(vfs, id)
        })
        .collect();
    for file in unselected {
        if vfs.has_overlay(file) {
            if arrived_seen.insert(file) {
                summary.arrived.push(file);
            }
            continue;
        }
        let was_provisional = provisional.contains(&file);
        for id in vfs.ids_of(file) {
            if members.remove(&id) {
                summary.removed.push(id);
                deletions.push(VfsChange::delete(id));
            }
        }
        if was_provisional {
            rejected_provisional.push(file);
        }
        vfs.mark_deleted(file);
    }
    vlie_salsa::apply_vfs_changes(db, &deletions);

    // Pre-index secondary compilation views by walked path so `place_views`
    // is O(1) per placed file instead of O(A * V).
    let views_by_root: Vec<FxHashMap<&Path, Vec<&crate::bootstrap::FileView>>> = discovery
        .roots
        .iter()
        .map(|root| {
            let mut by_path: FxHashMap<&Path, Vec<&crate::bootstrap::FileView>> =
                FxHashMap::default();
            for view in &root.scan.views {
                by_path.entry(view.path.as_path()).or_default().push(view);
            }
            by_path
        })
        .collect();

    let read = Inputs::read(db);
    let mut inputs = read.clone();
    for file in rejected_provisional {
        inputs.clear_provisional(file);
    }
    let mut creations = Vec::new();
    for &(_, canonical) in &order {
        let known = vfs.lookup_canonical(canonical);
        let placed_ahead = known.is_some_and(|file| provisional.contains(&file));
        if !placed_ahead
            && known.is_some_and(|file| members.contains(&file) || vfs.has_overlay(file))
        {
            continue;
        }
        let file = match known {
            Some(file) if placed_ahead => file,
            _ => match with_current_text(vfs, canonical) {
                Ok(Some(file)) => file,
                Ok(None) => continue,
                Err(error) if vlie_vfs::is_confirmed_absent(error.kind()) => continue,
                Err(_) => {
                    summary.unread.push(canonical.to_path_buf());
                    continue;
                }
            },
        };
        let (index, walked) = selected[canonical];
        let scan = &discovery.roots[index].scan;
        inputs.place(file, walked, scan);
        let mut ids = vec![file];
        let views = views_by_root[index]
            .get(walked)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        ids.extend(place_views(vfs, &mut inputs, file, views));
        for id in ids {
            if members.insert(id) {
                creations.push(create(vfs, id));
                summary.added.push(id);
            }
        }
        resolved.insert(file);
    }
    vlie_salsa::apply_vfs_changes(db, &creations);
    let placed_anew = inputs != read;
    if placed_anew {
        inputs.write(db);
    }

    // An arrival discovery leaves out stays out, and loses the input of its
    // own it has when an editor opened it and has closed it since.
    let mut rejections = Vec::new();
    for &file in &arrived {
        let waits = if members.contains(&file) || selected.contains_key(vfs.file_path(file)) {
            // An editor holds it, so it waits for the editor to close it.
            vfs.has_overlay(file) && !resolved.contains(&file)
        } else if vfs.has_overlay(file) || discovery.leaves_unknown(vfs, file) {
            true
        } else {
            rejections.extend(
                vfs.ids_of(file)
                    .into_iter()
                    .filter(|&id| db.lookup_file(id).is_some())
                    .map(VfsChange::delete),
            );
            vfs.mark_deleted(file);
            if rejected_seen.insert(file) {
                summary.rejected.push(file);
            }
            false
        };
        if waits && arrived_seen.insert(file) {
            summary.arrived.push(file);
        }
    }
    vlie_salsa::apply_vfs_changes(db, &rejections);

    let reordered = set_bootstrap_order(db, vfs, discovery, &order_by_root, &members);
    record_copy_keepers(db, vfs, discovery, &members);
    summary.rearranged = placed_anew || reordered;
    summary
}

/// The file at `canonical` once the VFS holds its current text from disk,
/// reading it when the VFS holds none or holds the file as deleted. A file
/// that can't be read stays out, as bootstrap leaves out a file it can't
/// read, and one over the size limit is never interned (REQ-1089).
fn with_current_text(vfs: &mut Vfs, canonical: &Path) -> std::io::Result<Option<FileId>> {
    let known = vfs.lookup_canonical(canonical);
    if let Some(file) = known
        && !vfs.is_deleted(file)
        && vfs.has_loaded_text(file)
    {
        return Ok(Some(file));
    }
    let read = vfs.disk_reader().read(canonical)?;
    if read == DiskRead::TooLarge {
        return Ok(None);
    }
    let file = known.unwrap_or_else(|| {
        vfs.intern_known_canonical(
            canonical.to_path_buf(),
            FileLanguage::from_path(canonical),
            None,
        )
    });
    vfs.install(file, read);
    Ok(Some(file))
}

/// Record the members `discovery` kept a byte-identical copy out for, so a
/// later disk change to one discovers the membership again (REQ-7029).
fn record_copy_keepers(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    discovery: &Discovery,
    members: &FxHashSet<FileId>,
) {
    let Some(workspace) = db.workspace() else {
        return;
    };
    let keepers: BTreeSet<FileId> = discovery
        .copy_keepers()
        .iter()
        .filter_map(|path| vfs.lookup_canonical(path))
        .filter(|file| members.contains(file))
        .collect();
    if *workspace.copy_keepers(db) != keepers {
        workspace.set_copy_keepers(db).to(keepers);
    }
}

/// List `members` in bootstrap's order: each root's files in discovery
/// order, then their views in the order the scan gives them, then any
/// member no discovered root holds, in the order it had. Returns whether
/// the list changed.
fn set_bootstrap_order(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    discovery: &Discovery,
    order_by_root: &[Vec<&Path>],
    members: &FxHashSet<FileId>,
) -> bool {
    let Some(workspace) = db.workspace() else {
        return false;
    };
    let compilations = db
        .file_compilations()
        .map(|fc| fc.by_file(db).clone())
        .unwrap_or_default();
    let mut listed: FxHashSet<FileId> = FxHashSet::default();
    let mut files: Vec<FileId> = Vec::with_capacity(members.len());
    for ((root, root_paths), view_canonicals) in discovery
        .roots
        .iter()
        .zip(order_by_root)
        .zip(&discovery.canonical_views)
    {
        for &path in root_paths {
            if let Some(file) = vfs.lookup_canonical(path).filter(|f| members.contains(f))
                && listed.insert(file)
            {
                files.push(file);
            }
        }
        for (view, canonical) in root.scan.views.iter().zip(view_canonicals) {
            let Some(file) = vfs.lookup_canonical(canonical) else {
                continue;
            };
            let id =
                vfs.ids_of(file).into_iter().skip(1).find(|id| {
                    members.contains(id) && compilations.get(id) == Some(&view.compilation)
                });
            if let Some(id) = id
                && listed.insert(id)
            {
                files.push(id);
            }
        }
    }
    let current = workspace.files(db);
    files.extend(
        current
            .iter()
            .copied()
            .filter(|id| members.contains(id) && !listed.contains(id)),
    );
    let changed = current.as_ref() != files.as_slice();
    if changed {
        workspace.set_files(db).to(Arc::from(files));
    }
    changed
}

/// The views `file` needs, one for each further compilation the scan says
/// compiles it, reusing a view it had for the same compilation, each with
/// its metadata recorded in `inputs`.
fn place_views(
    vfs: &mut Vfs,
    inputs: &mut Inputs,
    file: FileId,
    file_views: &[&crate::bootstrap::FileView],
) -> Vec<FileId> {
    if file_views.is_empty() {
        return Vec::new();
    }
    let mut spare: Vec<FileId> = vfs.ids_of(file).into_iter().skip(1).collect();
    let mut views = Vec::with_capacity(file_views.len());
    for file_view in file_views {
        let reused = spare
            .iter()
            .position(|view| inputs.compilations.get(view) == Some(&file_view.compilation))
            .map(|at| spare.remove(at));
        let view = reused.unwrap_or_else(|| vfs.add_view(file));
        Inputs::put(&mut inputs.overrides, view, file_view.versions);
        inputs
            .modules
            .insert(view, file_view.compilation.module.clone());
        inputs
            .compilations
            .insert(view, file_view.compilation.clone());
        Inputs::put(&mut inputs.placements, view, file_view.placement.clone());
        Inputs::flag(&mut inputs.incomplete, view, file_view.classpath_incomplete);
        views.push(view);
    }
    views
}

/// The Salsa input that gives `id` the text the VFS holds for its file.
fn create(vfs: &mut Vfs, id: FileId) -> VfsChange {
    let durability = if vfs.has_overlay(id) {
        Durability::LOW
    } else {
        Durability::MEDIUM
    };
    VfsChange::create(
        id,
        vfs.content(id),
        map_language(vfs.language(id)),
        vlie_core::logical_path(vfs.file_path(id)),
        durability,
    )
    .decoded_from_disk(vfs.undecodable(id))
}
