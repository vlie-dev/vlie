// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Packages made visible by a compilation's concrete module reads.

use std::ops::ControlFlow;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::JavaVersion;
use vlie_salsa::{Db, JavacOptions, SourceFile};

use super::membership::{FileModules, NamedOwner};
use super::module_path::{ModulePath, unnamed_module_resolved};
use super::ownership::{ModuleKind, ModuleRef, external_module_named, module_named};
use super::{ModuleGraph, ReadBranch, module_exists};

/// A visible package and the module exporting it.
pub(super) struct VisiblePackage<'a> {
    pub(super) package: &'a SmolStr,
    pub(super) module: &'a SmolStr,
}

/// The known concrete exporters of one named or unnamed compilation.
/// Missing descriptors cannot establish a package conflict.
pub(super) struct VisibleExports<'a> {
    exporters: Vec<ModuleRef<'a>>,
    path: &'a ModulePath,
    options: &'a JavacOptions,
    reader: Option<&'a str>,
    release: Option<u16>,
}

impl<'a> VisibleExports<'a> {
    /// Collect the named reader's direct and transitive reads in declaration
    /// order, using the descriptor of the file's own compilation.
    pub(super) fn named(
        db: &dyn Db,
        file: SourceFile,
        modules: &'a FileModules<'_>,
        own: &'a NamedOwner,
    ) -> Self {
        let graph = modules.graph;
        let path = &*modules.path;
        let options = &*modules.options;
        let mut exporters = Vec::new();
        let mut seen = FxHashSet::default();
        // An incomplete walk may still have concrete readable exporters.
        // Consume them all without using the missing-fact fallback.
        let _ =
            graph.walk_readable_modules(&own.name, &own.requires, Some(options), path, |name| {
                let Some(module) = module_named(graph, path, name) else {
                    return ControlFlow::Continue(ReadBranch::Skip);
                };
                if module.kind == ModuleKind::Workspace && !module_exists(db, graph, file, name) {
                    return ControlFlow::Continue(ReadBranch::Skip);
                }
                if seen.insert(module.name) {
                    exporters.push(module);
                }
                ControlFlow::Continue(ReadBranch::Follow)
            });
        let versions = vlie_salsa::resolve_target_versions(db, file.file_id(db));
        Self {
            exporters,
            path,
            options,
            reader: Some(&own.name),
            release: versions.java_release.then_some(u16::from(versions.java.0)),
        }
    }

    /// Collect the external modules the unnamed compilation resolves. The
    /// module path, rather than unrelated workspace source roots, supplies
    /// the descriptors of the compiled archives.
    pub(super) fn unnamed(
        graph: &'a ModuleGraph,
        path: &'a ModulePath,
        options: &'a JavacOptions,
        target: JavaVersion,
        release: Option<u16>,
    ) -> Self {
        let resolved = unnamed_module_resolved(graph, options, path, target);
        let mut exporters: Vec<_> = resolved
            .iter()
            .filter_map(|name| external_module_named(graph, path, name))
            .collect();
        exporters.sort_by(|a, b| a.name.cmp(b.name));
        Self {
            exporters,
            path,
            options,
            reader: None,
            release,
        }
    }

    /// Iterate descriptor exports visible to the reader, including the
    /// packages of automatic modules, then applicable --add-exports
    /// directives in option order, as javac's initVisiblePackages does.
    pub(super) fn packages(&self) -> impl Iterator<Item = VisiblePackage<'_>> {
        self.packages_visible_to(self.reader)
    }

    fn packages_visible_to<'b>(
        &'b self,
        reader: Option<&'b str>,
    ) -> impl Iterator<Item = VisiblePackage<'b>> {
        let target = reader.unwrap_or("ALL-UNNAMED");
        let declared = self.exporters.iter().flat_map(move |module| {
            let automatic_packages = if module.exports.is_none() {
                self.path
                    .named(module.name)
                    .map_or(&[][..], |m| m.packages.as_slice())
            } else {
                &[]
            };
            let declared_packages = module
                .exports
                .unwrap_or_default()
                .iter()
                .filter(move |export| {
                    export.targets.is_empty()
                        || reader.is_some_and(|reader| export.targets.iter().any(|t| t == reader))
                })
                .map(|export| &export.package);
            declared_packages
                .chain(automatic_packages)
                .map(move |package| VisiblePackage {
                    package,
                    module: module.name,
                })
        });
        let extra = self.options.add_exports.iter().filter_map(move |export| {
            let module = self.exporters.iter().find(|m| *m.name == export.module)?;
            if (self.release.is_some() && module.kind == ModuleKind::Jdk)
                || !vlie_salsa::is_java_name(&export.package)
                || !export.targets.iter().any(|t| t == target)
            {
                return None;
            }
            Some(VisiblePackage {
                package: &export.package,
                module: module.name,
            })
        });
        declared.chain(extra)
    }

    /// The first and each distinct later exporter of an already visible
    /// package, in visible-export order.
    pub(super) fn clashes(&self) -> Vec<(SmolStr, SmolStr, SmolStr)> {
        self.clashes_visible_to(self.reader)
    }

    /// Each resolved automatic module reads the unnamed module, whose
    /// transitive closure includes every resolved module. javac completes
    /// each automatic reader's visible package map, including its own
    /// export, before completing the unnamed module's map.
    pub(super) fn automatic_clashes(&self) -> Vec<(SmolStr, SmolStr, SmolStr, SmolStr)> {
        self.exporters
            .iter()
            .filter(|module| module.kind == ModuleKind::ModulePath && module.exports.is_none())
            .flat_map(|reader| {
                self.clashes_visible_to(Some(reader.name)).into_iter().map(
                    move |(package, first, second)| (package, first, second, reader.name.clone()),
                )
            })
            .collect()
    }

    fn clashes_visible_to(&self, reader: Option<&str>) -> Vec<(SmolStr, SmolStr, SmolStr)> {
        let mut first: FxHashMap<&SmolStr, &SmolStr> = FxHashMap::default();
        let mut reported = FxHashSet::default();
        let mut clashes = Vec::new();
        for VisiblePackage { package, module } in self.packages_visible_to(reader) {
            let previous = first.entry(package).or_insert(module);
            if *previous != module && reported.insert((package, module)) {
                clashes.push((package.clone(), (*previous).clone(), module.clone()));
            }
        }
        clashes
    }
}
