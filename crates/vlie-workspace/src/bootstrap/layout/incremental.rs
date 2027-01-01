// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Install the compilation claims for a newly discovered physical source.

use std::collections::{BTreeMap, BTreeSet};

use salsa::Setter;
use vlie_salsa::{FileId, VlieDatabase};
use vlie_vfs::Vfs;

use super::{Claimed, Placement, SourceLayout};

/// Give `file`, a source file the workspace doesn't hold yet, the views
/// and the records the scan gives a file at its path: one view for each
/// further compilation that compiles it, and its module, compilation,
/// target versions, placement and default-build, classpath and source-path
/// sets. A file that already has views, as one recreated after a deletion
/// keeps, or that no scanned root holds, is left as it is.
pub(crate) fn place_new_file(
    db: &mut VlieDatabase,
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

fn record_compilations(db: &mut VlieDatabase, placed: &[(FileId, Claimed)]) {
    let Some(input) = db.file_compilations() else {
        return;
    };
    let current = input.by_file(db);
    if placed
        .iter()
        .all(|(id, claimed)| current.get(id) == claimed.compilation.as_ref())
    {
        return;
    }
    let mut by_file = current.clone();
    for (id, claimed) in placed {
        put(&mut by_file, *id, claimed.compilation.clone());
    }
    input.set_by_file(db).to(by_file);
}

fn record_modules(db: &mut VlieDatabase, placed: &[(FileId, Claimed)]) {
    let Some(input) = db.module_assignments() else {
        return;
    };
    let current = input.by_file(db);
    if placed
        .iter()
        .all(|(id, claimed)| current.get(id) == claimed.module.as_ref())
    {
        return;
    }
    let mut by_file = current.clone();
    for (id, claimed) in placed {
        put(&mut by_file, *id, claimed.module.clone());
    }
    input.set_by_file(db).to(by_file);
}

fn record_versions(db: &mut VlieDatabase, placed: &[(FileId, Claimed)]) {
    let Some(input) = db.language_versions() else {
        return;
    };
    let current = input.overrides(db);
    if placed
        .iter()
        .all(|(id, claimed)| current.get(id) == claimed.versions.as_ref())
    {
        return;
    }
    let mut overrides = current.clone();
    for (id, claimed) in placed {
        put(&mut overrides, *id, claimed.versions);
    }
    input.set_overrides(db).to(overrides);
}

fn record_placements(db: &mut VlieDatabase, placed: &[(FileId, Claimed)]) {
    let Some(input) = db.module_placements() else {
        return;
    };
    let current = input.by_file(db);
    if placed
        .iter()
        .all(|(id, claimed)| current.get(id) == claimed.placement.as_ref())
    {
        return;
    }
    let mut by_file = current.clone();
    for (id, claimed) in placed {
        put(&mut by_file, *id, claimed.placement.clone());
    }
    input.set_by_file(db).to(by_file);
}

/// Put `ids` in, or take them out of, each set the scan decides per file.
fn record_set(
    db: &mut VlieDatabase,
    placed: &[(FileId, Claimed)],
    ids: &[FileId],
    placement: &Placement,
) {
    let file = &ids[..1];
    if let Some(input) = db.classpath_completeness() {
        let current = input.incomplete(db);
        if placed
            .iter()
            .any(|(id, claimed)| current.contains(id) != claimed.classpath_incomplete)
        {
            let mut updated = current.clone();
            for (id, claimed) in placed {
                if claimed.classpath_incomplete {
                    updated.insert(*id);
                } else {
                    updated.remove(id);
                }
            }
            input.set_incomplete(db).to(updated);
        }
    }
    if let Some(input) = db.default_build()
        && let Some(updated) = toggled_if_changed(input.unbuilt(db), ids, placement.unbuilt)
    {
        input.set_unbuilt(db).to(updated);
    }
    if let Some(input) = db.source_paths()
        && let Some(updated) = toggled_if_changed(input.files(db), file, placement.on_source_path)
    {
        input.set_files(db).to(updated);
    }
}

/// `Some(updated)` when toggling `ids` changes `set`, or `None` when already
/// in the desired state.
fn toggled_if_changed(
    set: &BTreeSet<FileId>,
    ids: &[FileId],
    member: bool,
) -> Option<BTreeSet<FileId>> {
    if ids.iter().all(|id| set.contains(id) == member) {
        return None;
    }
    let mut updated = set.clone();
    for id in ids {
        if member {
            updated.insert(*id);
        } else {
            updated.remove(id);
        }
    }
    Some(updated)
}
