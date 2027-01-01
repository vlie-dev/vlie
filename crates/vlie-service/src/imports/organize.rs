// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The on-demand thresholds of Java organize imports (SPC-0370): single
//! imports of one package or type collapse into `.*` at the threshold, and
//! an on-demand import that supplies fewer names expands, each only when no
//! name of the file changes meaning.

use std::num::NonZeroU16;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_resolve::{FileImportMap, ImportTarget};
use vlie_salsa::{Db, SourceFile};

use super::resolution::{
    Decl, Supplier, declarations, looked_up_names, map_of, root_of, same_meaning, used_names,
};
use super::{ImportBlock, ImportGroup};
use crate::formatting::ImportLayout;

/// What organizing does to a block besides ordering it.
#[derive(Default)]
pub(crate) struct Changes<'a> {
    /// The indices of the imports to remove.
    pub(crate) remove: &'a [usize],
    /// The types to import.
    pub(crate) add: &'a [SmolStr],
    /// Whether to apply the layout's on-demand thresholds, which a file with
    /// a name left unresolved doesn't get, because the import the analysis
    /// can't read may be the one that supplies it.
    pub(crate) thresholds: bool,
}

/// The one edit that organizes `block` with `changes`, or `None` when the
/// block is organized already.
pub(crate) fn organized_edit(
    db: &dyn Db,
    file: SourceFile,
    block: &ImportBlock,
    changes: &Changes<'_>,
    layout: ImportLayout,
) -> Option<(TextRange, String)> {
    let mut remove = changes.remove.to_vec();
    let mut add: Vec<Decl> = changes
        .add
        .iter()
        .map(|fqn| Decl::new(ImportGroup::Type, fqn.clone()))
        .collect();
    let configured =
        layout.on_demand_threshold.is_some() || layout.static_on_demand_threshold.is_some();
    // A block that holds more than its imports is not rewritten, so it takes
    // only the added imports.
    if changes.thresholds && configured && !block.interleaved && !file.language(db).is_kotlin() {
        let removed: FxHashSet<usize> = changes.remove.iter().copied().collect();
        let written = declarations(block);
        let mut decls: Vec<Decl> = written
            .iter()
            .enumerate()
            .filter(|(i, _)| !removed.contains(i))
            .map(|(_, decl)| decl.clone())
            .collect();
        decls.append(&mut add);
        let mut seen = FxHashSet::default();
        decls.retain(|decl| seen.insert(decl.clone()));
        apply_thresholds(db, file, &mut decls, changes.add, layout);
        let wanted: FxHashSet<&Decl> = decls.iter().collect();
        remove = (0..written.len())
            .filter(|&i| removed.contains(&i) || !wanted.contains(&written[i]))
            .collect();
        let had: FxHashSet<&Decl> = written.iter().collect();
        add = decls
            .iter()
            .filter(|decl| !had.contains(decl))
            .cloned()
            .collect();
    }
    block.organize_adding(file.content(db), &remove, &add, layout)
}

/// Collapses and expands the imports of `decls` in place. `added` are the
/// types `decls` newly imports.
fn apply_thresholds(
    db: &dyn Db,
    file: SourceFile,
    decls: &mut Vec<Decl>,
    added: &[SmolStr],
    layout: ImportLayout,
) {
    let root = root_of(db, file);
    let names = looked_up_names(&root);
    let mut used = used_names(db, file, &root);
    // The analysis of the current text resolves no use of an added type, and
    // its names count now, or a second run would collapse them.
    used.extend(
        added
            .iter()
            .map(|fqn| SmolStr::new(Decl::new(ImportGroup::Type, fqn.clone()).simple())),
    );
    // Every expansion comes first: an on-demand import that goes can be what
    // kept a collapse from being safe, which a second run would then make.
    let mut map = map_of(db, file, decls);
    for step in [Step::Expand, Step::Collapse] {
        for (group, threshold) in [
            (ImportGroup::Type, layout.on_demand_threshold),
            (ImportGroup::Static, layout.static_on_demand_threshold),
        ] {
            let Some(threshold) = threshold else {
                continue;
            };
            let mut qualifiers: Vec<SmolStr> = decls
                .iter()
                .filter(|decl| decl.group == group)
                .map(|decl| SmolStr::new(decl.qualifier()))
                .collect();
            qualifiers.sort_unstable();
            qualifiers.dedup();
            for qualifier in qualifiers {
                let pass = Pass {
                    db,
                    file,
                    group,
                    qualifier: &qualifier,
                    threshold,
                    used: &used,
                };
                let candidate = match step {
                    Step::Expand => pass.expanded(decls, &map),
                    Step::Collapse => pass.collapsed(decls, &map),
                };
                let Some(candidate) = candidate else {
                    continue;
                };
                let after = map_of(db, file, &candidate);
                if same_meaning(db, &names, &map, &after) {
                    *decls = candidate;
                    map = after;
                }
            }
        }
    }
}

/// What a threshold does to the imports below or at it.
#[derive(Clone, Copy)]
enum Step {
    Expand,
    Collapse,
}

/// The threshold of one package's or type's imports.
struct Pass<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    group: ImportGroup,
    qualifier: &'a str,
    threshold: NonZeroU16,
    used: &'a FxHashSet<SmolStr>,
}

impl<'db> Pass<'_, 'db> {
    /// The single imports and the on-demand import of this qualifier in
    /// `decls`, and the names of the singles the file uses.
    fn imports<'d>(&self, decls: &'d [Decl]) -> Imports<'d> {
        let mine = |decl: &&Decl| decl.group == self.group && decl.qualifier() == self.qualifier;
        let singles: Vec<&Decl> = decls
            .iter()
            .filter(mine)
            .filter(|d| !d.is_on_demand())
            .collect();
        let used = singles
            .iter()
            .map(|d| d.simple())
            .filter(|name| self.used.contains(*name))
            .collect();
        Imports {
            wildcard: decls.iter().filter(mine).find(|d| d.is_on_demand()),
            singles,
            used,
        }
    }

    /// `decls`, whose import map is `map`, with this qualifier's on-demand
    /// import spelled out, or `None` when it has none or supplies enough to
    /// stay.
    fn expanded(&self, decls: &[Decl], map: &FileImportMap<'db>) -> Option<Vec<Decl>> {
        let imports = self.imports(decls);
        let wildcard = imports.wildcard?;
        let supplier = Supplier::new(self.db, self.file, wildcard)?;
        let mut supplied: Vec<&str> = self
            .used
            .iter()
            .map(SmolStr::as_str)
            .filter(|name| supplier.supplies(self.db, map, name))
            .collect();
        supplied.sort_unstable();
        let mut all = imports.used;
        all.extend(&supplied);
        if all.len() >= usize::from(self.threshold.get()) {
            return None;
        }
        let mut out: Vec<Decl> = decls.iter().filter(|d| *d != wildcard).cloned().collect();
        for name in supplied {
            let single = Decl::new(self.group, format_smolstr!("{}.{name}", self.qualifier));
            if !out.contains(&single) {
                out.push(single);
            }
        }
        Some(out)
    }

    /// `decls`, whose import map is `map`, with this qualifier's single
    /// imports replaced by `.*`, or `None` when there are too few of them.
    fn collapsed(&self, decls: &[Decl], map: &FileImportMap<'db>) -> Option<Vec<Decl>> {
        let imports = self.imports(decls);
        if imports.used.len() < usize::from(self.threshold.get()) {
            return None;
        }
        // An import that resolves nothing says nothing about what `.*`
        // would bring in.
        let resolves = |name: &str| {
            map.explicit.get(name).is_some_and(|targets| {
                targets
                    .iter()
                    .any(|target| !matches!(target, ImportTarget::Unresolved))
            })
        };
        if !imports.singles.iter().all(|d| resolves(d.simple())) {
            return None;
        }
        let singles: FxHashSet<&Decl> = imports.singles.iter().copied().collect();
        let mut out: Vec<Decl> = decls
            .iter()
            .filter(|d| !singles.contains(d))
            .cloned()
            .collect();
        if imports.wildcard.is_none() {
            out.push(Decl::new(
                self.group,
                format_smolstr!("{}.*", self.qualifier),
            ));
        }
        Some(out)
    }
}

/// One qualifier's imports.
struct Imports<'a> {
    wildcard: Option<&'a Decl>,
    singles: Vec<&'a Decl>,
    /// The names of `singles` the file uses.
    used: FxHashSet<&'a str>,
}
