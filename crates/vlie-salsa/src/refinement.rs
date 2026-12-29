// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin multiplatform refinement graph of the compilation table.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::TargetPlatform;

use crate::{CompilationId, Db, FileCompilations};

/// Which source sets refine which, closed over `kmp_depends_on`. A
/// compilation that neither refines another nor is refined isn't in it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Refinement {
    sets: FxHashMap<CompilationId, RefinedSet>,
    /// The source sets of each module that nothing refines, which are the
    /// ones its targets are compiled from, in the table's order.
    targets: FxHashMap<SmolStr, Vec<(CompilationId, TargetPlatform)>>,
}

/// One source set's place in the graph.
#[derive(Debug, Default, PartialEq, Eq)]
struct RefinedSet {
    /// The sets it refines, directly or through another.
    ancestors: Arc<[CompilationId]>,
    /// The target source sets it is compiled into: the ones that refine it
    /// and that nothing refines, or itself when nothing refines it.
    targets: FxHashSet<CompilationId>,
}

impl Refinement {
    /// Whether no compilation refines another.
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// Whether `id` refines another compilation or is refined by one.
    pub fn contains(&self, id: &CompilationId) -> bool {
        self.sets.contains_key(id)
    }

    /// Whether `id` refines `ancestor`, directly or through another set. No
    /// compilation refines itself.
    pub fn refines(&self, id: &CompilationId, ancestor: &CompilationId) -> bool {
        self.sets
            .get(id)
            .is_some_and(|set| set.ancestors.contains(ancestor))
    }

    /// The source sets `id` refines, directly or through another, sorted.
    pub fn ancestors(&self, id: &CompilationId) -> Arc<[CompilationId]> {
        self.sets
            .get(id)
            .map(|set| Arc::clone(&set.ancestors))
            .unwrap_or_default()
    }

    /// Whether another compilation refines `id`.
    pub fn is_shared(&self, id: &CompilationId) -> bool {
        self.sets
            .get(id)
            .is_some_and(|set| !set.targets.contains(id))
    }

    /// Whether the shared source set `declaring` is compiled for every
    /// target the source set `reader` of another module is, which is when
    /// kotlinc shows `reader` its declarations out of the module's metadata.
    /// A target of `reader` is the declaring module's target of the same
    /// name, else one of the same platform, else, for a JVM one, any JVM
    /// target. A target the module has no counterpart of, which its build
    /// couldn't have resolved, restricts nothing.
    pub fn covers(
        &self,
        reader: (&CompilationId, TargetPlatform),
        declaring: &CompilationId,
    ) -> bool {
        let (Some(set), Some(offered)) = (
            self.sets.get(declaring),
            self.targets.get(&declaring.module),
        ) else {
            return false;
        };
        let covers = |target: &CompilationId, platform: TargetPlatform| {
            // How close a counterpart of `target` one of the module's
            // targets is, the closest first.
            let closeness = |(id, offers): &(CompilationId, TargetPlatform)| {
                if target_name(&id.name) == target_name(&target.name) {
                    Some(0)
                } else if *offers == platform {
                    Some(1)
                } else {
                    (offers.uses_jvm() && platform.uses_jvm()).then_some(2)
                }
            };
            let closest = offered.iter().filter_map(closeness).min();
            closest.is_none()
                || offered
                    .iter()
                    .any(|offer| closeness(offer) == closest && set.targets.contains(&offer.0))
        };
        match self.sets.get(reader.0) {
            Some(own) => self
                .targets
                .get(&reader.0.module)
                .into_iter()
                .flatten()
                .filter(|(id, _)| own.targets.contains(id))
                .all(|(id, platform)| covers(id, *platform)),
            None => covers(reader.0, reader.1),
        }
    }
}

/// The target a source set's name gives, as the Kotlin plugin names a
/// target's `<target>Main` and `<target>Test`.
fn target_name(set: &str) -> &str {
    set.strip_suffix("Main")
        .or_else(|| set.strip_suffix("Test"))
        .unwrap_or(set)
}

#[salsa::tracked]
impl FileCompilations {
    /// The refinement graph the table's `kmp_depends_on` edges give.
    #[salsa::tracked(returns(ref))]
    pub fn refinement(self, db: &dyn Db) -> Refinement {
        let table = self.compilations(db);
        let refined: FxHashSet<&CompilationId> = table
            .values()
            .flat_map(|compilation| &compilation.kmp_depends_on)
            .collect();
        let mut graph = Refinement::default();
        for (id, compilation) in table {
            if compilation.kmp_depends_on.is_empty() && !refined.contains(id) {
                continue;
            }
            let mut ancestors = FxHashSet::default();
            let mut pending: Vec<&CompilationId> = compilation.kmp_depends_on.iter().collect();
            while let Some(next) = pending.pop() {
                if next != id && ancestors.insert(next.clone()) {
                    pending.extend(table.get(next).into_iter().flat_map(|c| &c.kmp_depends_on));
                }
            }
            if !refined.contains(id) {
                for set in ancestors.iter().chain([id]) {
                    let set = graph.sets.entry(set.clone()).or_default();
                    set.targets.insert(id.clone());
                }
                graph
                    .targets
                    .entry(id.module.clone())
                    .or_default()
                    .push((id.clone(), compilation.target_platform));
            }
            let mut ancestors: Vec<_> = ancestors.into_iter().collect();
            ancestors.sort_unstable();
            graph.sets.entry(id.clone()).or_default().ancestors = ancestors.into();
        }
        graph
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{Compilation, TestDb};

    fn id(module: &str, name: &str) -> CompilationId {
        CompilationId {
            module: module.into(),
            name: name.into(),
        }
    }

    /// A source set's name, its platform and the sets it refines.
    type Set<'a> = (&'a str, TargetPlatform, &'a [&'a str]);

    /// The compilation table of modules, each a name and its source sets.
    fn graph(fixture: &TestDb, modules: &[(&str, &[Set<'_>])]) -> FileCompilations {
        let mut table = BTreeMap::new();
        for (module, sets) in modules {
            for (name, platform, parents) in *sets {
                let compilation = Compilation {
                    target_platform: *platform,
                    kmp_depends_on: parents.iter().map(|parent| id(module, parent)).collect(),
                    ..Compilation::default()
                };
                table.insert(id(module, name), compilation);
            }
        }
        FileCompilations::new(fixture.db(), BTreeMap::new(), table)
    }

    use TargetPlatform::{Android, Common, Js, Jvm, Native};

    const LIB: &[Set<'_>] = &[
        ("commonMain", Common, &[]),
        ("nativeMain", Common, &["commonMain"]),
        ("appleMain", Common, &["nativeMain"]),
        ("iosMain", Native, &["appleMain"]),
        ("linuxMain", Native, &["nativeMain"]),
        ("jvmMain", Jvm, &["commonMain"]),
    ];

    #[test]
    fn ancestors_are_transitive_and_plain_compilations_stay_out() {
        let fixture = TestDb::new();
        let table = graph(&fixture, &[("lib", LIB), ("app", &[("main", Jvm, &[])])]);
        let refinement = table.refinement(fixture.db());
        assert!(refinement.refines(&id("lib", "iosMain"), &id("lib", "commonMain")));
        assert!(!refinement.refines(&id("lib", "jvmMain"), &id("lib", "nativeMain")));
        assert!(!refinement.refines(&id("lib", "commonMain"), &id("lib", "commonMain")));
        assert!(refinement.is_shared(&id("lib", "appleMain")));
        assert!(!refinement.is_shared(&id("lib", "iosMain")));
        assert!(!refinement.contains(&id("app", "main")));
    }

    /// kotlinc shows a source set the dependency's shared sets compiled for
    /// all of its own targets.
    #[test]
    fn a_reader_is_covered_by_the_shared_sets_compiled_for_all_its_targets() {
        let app: &[Set<'_>] = &[
            ("commonMain", Common, &[]),
            ("darwinMain", Common, &["commonMain"]),
            ("iosMain", Native, &["darwinMain"]),
            ("desktopMain", Jvm, &["commonMain"]),
            ("androidMain", Android, &["commonMain"]),
        ];
        let web: &[Set<'_>] = &[("commonMain", Common, &[]), ("jsMain", Js, &["commonMain"])];
        let fixture = TestDb::new();
        let table = graph(&fixture, &[("lib", LIB), ("app", app), ("web", web)]);
        let refinement = table.refinement(fixture.db());
        let covers = |module: &str, reader: &str, declaring: &str| {
            let reader = id(module, reader);
            let platform = table.compilations(fixture.db())[&reader].target_platform;
            refinement.covers((&reader, platform), &id("lib", declaring))
        };
        for (module, reader, declaring, expected) in [
            ("app", "commonMain", "commonMain", true),
            ("app", "commonMain", "nativeMain", false),
            ("app", "darwinMain", "appleMain", true),
            // A renamed or Android target reads the library's JVM one.
            ("app", "desktopMain", "commonMain", true),
            ("app", "androidMain", "nativeMain", false),
            // The library has no counterpart of a JavaScript target.
            ("web", "commonMain", "commonMain", true),
        ] {
            assert_eq!(
                covers(module, reader, declaring),
                expected,
                "{module}:{reader} reads {declaring}"
            );
        }
    }

    #[test]
    fn cyclic_kmp_depends_on_terminates_and_empty_graph_stays_empty() {
        let fixture = TestDb::new();
        let plain = graph(&fixture, &[("app", &[("main", Jvm, &[])])]);
        let empty = plain.refinement(fixture.db());
        assert!(empty.is_empty());
        assert!(empty.ancestors(&id("app", "main")).is_empty());
        assert!(!empty.covers((&id("app", "main"), Jvm), &id("lib", "commonMain")));

        let cyclic = graph(
            &fixture,
            &[(
                "bad",
                &[("a", Common, &["b"]), ("b", Common, &["a"])],
            )],
        );
        let refinement = cyclic.refinement(fixture.db());
        assert!(!refinement.is_empty());
        assert_eq!(
            refinement.ancestors(&id("bad", "a")).as_ref(),
            &[id("bad", "b")]
        );
        assert_eq!(
            refinement.ancestors(&id("bad", "b")).as_ref(),
            &[id("bad", "a")]
        );
    }
}
