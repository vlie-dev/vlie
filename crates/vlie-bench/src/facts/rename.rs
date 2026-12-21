// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a rename expects (REQ-3998): the edit SPC-0360 requires of the
//! server, not only the references javac bound to one symbol.

use std::collections::BTreeMap;

use rustc_hash::{FxHashMap, FxHashSet};

use super::Facts;
use super::positions::{Candidate, Category, Expected, Location, Site, TYPE_KINDS};
use super::schema::{Decl, Ref};

/// The project's methods tied by overriding, as SPC-0360 renames them
/// together.
struct Families<'a> {
    /// Each project method by its symbol.
    methods: FxHashMap<&'a str, &'a Decl>,
    /// The methods each overrides or is overridden by, in the project.
    linked: FxHashMap<&'a str, Vec<&'a str>>,
    /// The methods that override a JDK or library method.
    library: FxHashSet<&'a str>,
}

impl<'a> Families<'a> {
    fn new(decls: &'a [Decl]) -> Self {
        let mut families = Families {
            methods: FxHashMap::default(),
            linked: FxHashMap::default(),
            library: FxHashSet::default(),
        };
        for d in decls.iter().filter(|d| d.kind == "method") {
            families.methods.insert(d.sym.as_str(), d);
            for o in &d.overridden {
                if o.origin == "source" {
                    families.linked.entry(&d.sym).or_default().push(&o.sym);
                    families.linked.entry(&o.sym).or_default().push(&d.sym);
                } else {
                    families.library.insert(&d.sym);
                }
            }
        }
        families
    }

    /// The declarations of the family of `sym`, or `None` when one of them
    /// overrides a library method, which SPC-0360 refuses to rename.
    fn of(&self, sym: &'a str) -> Option<Vec<&'a Decl>> {
        let mut seen = FxHashSet::default();
        let mut work = vec![sym];
        let mut found = Vec::new();
        while let Some(at) = work.pop() {
            if !seen.insert(at) {
                continue;
            }
            if self.library.contains(at) {
                return None;
            }
            if let Some(decl) = self.methods.get(at) {
                found.push(*decl);
            }
            work.extend(self.linked.get(at).into_iter().flatten().copied());
        }
        Some(found)
    }
}

impl Facts {
    /// The sites I1 and I2 rename at, of `category`, by the position rule
    /// for `count`, each expecting the edit SPC-0360 requires (REQ-3998): a
    /// method's whole override family, with no site whose family overrides
    /// a library method, and a type's imports and constructors beside its
    /// references.
    pub(crate) fn rename_positions(&self, category: Category, count: usize) -> Vec<Site> {
        let declared: BTreeMap<Location, &Decl> = self
            .decls
            .iter()
            .map(|d| (self.location(&d.file, d.name_range), d))
            .collect();
        let families = Families::new(&self.decls);
        let refs = self.ref_index();
        let candidates: Vec<Candidate> = self
            .candidates(category)
            .into_iter()
            .filter_map(|(file, at, expected)| {
                let Expected::Target(mut target) = expected else {
                    return Some((file, at, expected));
                };
                let decl = target.location.as_ref().and_then(|l| declared.get(l));
                if let Some(decl) = decl {
                    target.occurrences = self.renamed(decl, &families, &refs)?;
                }
                Some((file, at, Expected::Target(target)))
            })
            .collect();
        self.sites(candidates, count)
    }

    /// Every range a rename of `decl` changes, or `None` when SPC-0360
    /// refuses it.
    fn renamed<'a>(
        &'a self,
        decl: &'a Decl,
        families: &Families<'a>,
        refs: &FxHashMap<(&'a str, &'a str), Vec<&'a Ref>>,
    ) -> Option<Vec<Location>> {
        let mut out = if decl.kind == "method" {
            let family = families.of(&decl.sym)?;
            family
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
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::facts::positions::{Expected, Location};
    use crate::facts::schema::{Pos, Span};

    /// `p.Base` in `A.java` declares a constructor, `run` and `toString`;
    /// `p.Sub` in `B.java` overrides `run`; `C.java`, in another package,
    /// imports `Base` and uses each.
    const FAMILY: &str = r#"{"k":"file","file":"A.java","module":":","compilation":"main","lines":9,"chars":90}
{"k":"decl","file":"A.java","kind":"class","name":"Base","owner":"p","sym":"p.Base","name_range":[1,13,1,17],"range":[1,0,8,1],"access":"public","static":false,"top":true}
{"k":"decl","file":"A.java","kind":"constructor","name":"Base","owner":"p.Base","sym":"p.Base#<init>()","name_range":[2,11,2,15],"range":[2,4,2,20],"access":"public","static":false,"top":false}
{"k":"decl","file":"A.java","kind":"method","name":"run","owner":"p.Base","sym":"p.Base#run()","name_range":[3,16,3,19],"range":[3,4,3,24],"access":"public","static":false,"top":false,"type":"void"}
{"k":"decl","file":"A.java","kind":"method","name":"toString","owner":"p.Base","sym":"p.Base#toString()","name_range":[4,18,4,26],"range":[4,4,4,40],"access":"public","static":false,"top":false,"type":"java.lang.String","overrides":true,"overridden":[{"sym":"java.lang.Object#toString()","origin":"jdk"}]}
{"k":"file","file":"B.java","module":":","compilation":"main","lines":4,"chars":60}
{"k":"decl","file":"B.java","kind":"method","name":"run","owner":"p.Sub","sym":"p.Sub#run()","name_range":[2,16,2,19],"range":[2,4,2,24],"access":"public","static":false,"top":false,"type":"void","overrides":true,"overridden":[{"sym":"p.Base#run()","origin":"source"}]}
{"k":"file","file":"C.java","module":":","compilation":"main","lines":9,"chars":120}
{"k":"import","file":"C.java","name":"p.Base","static":false,"range":[1,9,1,13],"sym":"p.Base","types":[{"sym":"p.Base","range":[1,9,1,13]}]}
{"k":"ref","file":"C.java","range":[4,8,4,12],"name":"Base","sym":"p.Base","target_kind":"class","origin":"source","target_file":"A.java","class":"p.Base","qualified":false,"ctx":"other"}
{"k":"ref","file":"C.java","range":[5,10,5,13],"name":"run","sym":"p.Base#run()","target_kind":"method","origin":"source","target_file":"A.java","class":"p.Base","type":"void","qualified":true,"ctx":"other"}
{"k":"ref","file":"C.java","range":[6,10,6,13],"name":"run","sym":"p.Sub#run()","target_kind":"method","origin":"source","target_file":"B.java","class":"p.Sub","type":"void","qualified":true,"ctx":"other"}
{"k":"ref","file":"C.java","range":[7,10,7,18],"name":"toString","sym":"p.Base#toString()","target_kind":"method","origin":"source","target_file":"A.java","class":"p.Base","type":"java.lang.String","qualified":true,"ctx":"other"}
{"k":"summary","project":"p","jdk":"25","files":3,"errors":0,"unresolved":0,"max_unresolved":0}"#;

    fn facts() -> Facts {
        Facts::parse(Path::new("/p"), FAMILY).unwrap()
    }

    fn at(file: &str, range: Span) -> Location {
        Location {
            file: PathBuf::from("/p").join(file),
            range,
        }
    }

    fn expected(site: &Site) -> Vec<Location> {
        let Expected::Target(target) = &site.expected else {
            panic!("{site:?}")
        };
        target.occurrences.clone()
    }

    /// SPC-0360 refuses to rename a method that overrides a library method,
    /// which must keep the library's name, so no site names one.
    #[test]
    fn a_rename_picks_no_method_overriding_a_library_method() {
        let facts = facts();
        for category in [Category::PublicMember, Category::DeclarationName] {
            let sites = facts.rename_positions(category, usize::MAX);
            assert!(!sites.is_empty(), "{category:?}");
            for site in &sites {
                let named = expected(site)
                    .iter()
                    .any(|o| o.range == Span(4, 18, 4, 26) || o.range == Span(7, 10, 7, 18));
                assert!(!named, "{category:?} picked toString: {site:?}");
            }
        }
    }

    /// A method's rename renames its whole override family: each
    /// declaration and every reference to any of them.
    #[test]
    fn a_method_rename_expects_its_whole_override_family() {
        let facts = facts();
        let family = vec![
            at("A.java", Span(3, 16, 3, 19)),
            at("B.java", Span(2, 16, 2, 19)),
            at("C.java", Span(5, 10, 5, 13)),
            at("C.java", Span(6, 10, 6, 13)),
        ];
        let sites = facts.rename_positions(Category::PublicMember, usize::MAX);
        let positions: Vec<Pos> = sites.iter().map(|s| s.position).collect();
        assert_eq!(positions, [Pos(5, 10), Pos(6, 10)]);
        for site in &sites {
            assert_eq!(expected(site), family, "{site:?}");
        }
    }

    /// A type's rename renames its imports and its constructors' names too.
    #[test]
    fn a_type_rename_expects_its_imports_and_constructors() {
        let facts = facts();
        let sites = facts.rename_positions(Category::DeclarationName, usize::MAX);
        let base = sites.iter().find(|s| s.position == Pos(1, 13)).unwrap();
        assert_eq!(
            expected(base),
            [
                at("A.java", Span(1, 13, 1, 17)),
                at("A.java", Span(2, 11, 2, 15)),
                at("C.java", Span(1, 9, 1, 13)),
                at("C.java", Span(4, 8, 4, 12)),
            ]
        );
    }
}
