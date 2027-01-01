// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a rename expects (REQ-3998): the edit SPC-0360 requires of the
//! server, not only the references javac bound to one symbol.

use rustc_hash::{FxHashMap, FxHashSet};

use super::Facts;
use super::positions::{Category, Location, RefIndex, Site, TYPE_KINDS, taken};
use super::schema::Decl;

/// The project's methods tied by overriding, as SPC-0360 renames them
/// together.
struct Families<'a> {
    /// Each project method by its symbol.
    methods: FxHashMap<&'a str, &'a Decl>,
    /// The methods each overrides or is overridden by, in the project.
    linked: FxHashMap<&'a str, Vec<&'a str>>,
    /// The methods whose family has one that overrides a JDK or library
    /// method, which SPC-0360 refuses to rename.
    library: FxHashSet<&'a str>,
}

impl<'a> Families<'a> {
    fn new(decls: &'a [Decl]) -> Self {
        let mut families = Families {
            methods: FxHashMap::default(),
            linked: FxHashMap::default(),
            library: FxHashSet::default(),
        };
        let mut work: Vec<&str> = Vec::new();
        for d in decls.iter().filter(|d| d.kind == "method") {
            families.methods.insert(d.sym.as_str(), d);
            for o in &d.overridden {
                if o.origin == "source" {
                    families.linked.entry(&d.sym).or_default().push(&o.sym);
                    families.linked.entry(&o.sym).or_default().push(&d.sym);
                } else {
                    work.push(&d.sym);
                }
            }
        }
        while let Some(at) = work.pop() {
            if families.library.insert(at) {
                work.extend(families.linked.get(at).into_iter().flatten());
            }
        }
        families
    }

    /// Whether SPC-0360 refuses to rename `decl`.
    fn refuse(&self, decl: &Decl) -> bool {
        decl.kind == "method" && self.library.contains(decl.sym.as_str())
    }

    /// The declarations of the family of `sym`.
    fn of(&self, sym: &'a str) -> Vec<&'a Decl> {
        let mut seen = FxHashSet::default();
        let mut work = vec![sym];
        let mut found = Vec::new();
        while let Some(at) = work.pop() {
            if !seen.insert(at) {
                continue;
            }
            if let Some(decl) = self.methods.get(at) {
                found.push(*decl);
            }
            work.extend(self.linked.get(at).into_iter().flatten().copied());
        }
        found
    }
}

impl Facts {
    /// The sites I1 and I2 rename at, of `category`, by the position rule
    /// for `count`, each expecting the edit SPC-0360 requires (REQ-3998): a
    /// method's whole override family, with no site whose family overrides
    /// a library method, and a type's imports and constructors beside its
    /// references.
    pub fn rename_positions(&self, category: Category, count: usize) -> Vec<Site> {
        let families = Families::new(&self.decls);
        let refs = self.ref_index();
        let mut candidates = self.candidates(category);
        candidates.retain(|c| !c.answer.declaration().is_some_and(|d| families.refuse(d)));
        taken(candidates, count)
            .into_iter()
            .map(|candidate| self.site(candidate, |decl| self.renamed(decl, &families, &refs)))
            .collect()
    }

    /// Every range a rename of `decl` changes.
    fn renamed<'a>(
        &'a self,
        decl: &'a Decl,
        families: &Families<'a>,
        refs: &RefIndex<'a>,
    ) -> Vec<Location> {
        let mut out = if decl.kind == "method" {
            families
                .of(&decl.sym)
                .iter()
                .flat_map(|d| self.occurrences(d, refs))
                .collect()
        } else {
            self.occurrences(decl, refs)
        };
        if TYPE_KINDS.contains(&decl.kind.as_str()) {
            for import in &self.imports {
                for name in import.types.iter().filter(|t| t.sym == decl.sym) {
                    out.push(self.location(&import.file, name.range));
                }
            }
            let constructor = format!("{}#<init>(", decl.sym);
            for c in self
                .decls
                .iter()
                .filter(|d| d.kind == "constructor" && d.sym.starts_with(&constructor))
            {
                out.push(self.location(&c.file, c.name_range));
            }
        }
        out.sort();
        out.dedup();
        out
    }
}
