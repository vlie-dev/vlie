// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Selection of the named modules of a javac module path. Shared by
//! declaration imports and module analysis.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_binary_archives::JarModule;
use vlie_salsa::Db;

/// A required module and its transitive-readability flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiresDir {
    /// The required module name.
    pub name: SmolStr,
    /// `requires transitive`: a module reading this one reads `name` too.
    pub transitive: bool,
}

/// A package exported to all modules or to named target modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDir {
    /// The dot-separated package name.
    pub package: SmolStr,
    /// Named target modules; an empty list denotes an unqualified export.
    pub targets: Vec<SmolStr>,
}

/// A module of the module path a file's javac options name: an
/// archive holding a `module-info.class`, or an automatic module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathModule {
    /// The module name.
    pub name: SmolStr,
    /// The archive descriptor, including annotations and the module name.
    pub archive: Arc<JarModule>,
    /// Where the module path names it: the index of its entry, then, for a
    /// directory entry's child, the child's path. Of two modules of one
    /// name, javac's module finder takes the one first in this order.
    position: (usize, PathBuf),
    /// The modules its descriptor requires (with `transitive` preserved);
    /// none for an automatic module.
    pub requires: Vec<RequiresDir>,
    /// Its descriptor's exports; `None` for an automatic module, which
    /// exports every package.
    pub exports: Option<Vec<PackageDir>>,
    /// Every package the archive holds, dot-separated.
    pub packages: Vec<SmolStr>,
}

impl PathModule {
    /// Whether it is an automatic module, which exports every package.
    pub fn is_automatic(&self) -> bool {
        self.exports.is_none()
    }
}

/// The modules of one module path, by the classpath index of the archive
/// each one is, and in the order the module path names them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModulePath {
    by_archive: BTreeMap<u32, PathModule>,
    /// The archive indexes of `by_archive` in module-path order.
    order: Vec<u32>,
    by_name: FxHashMap<SmolStr, u32>,
    selected_order: Vec<u32>,
}

impl ModulePath {
    /// The module the classpath archive at `index` is, when the module path
    /// names it.
    pub fn of_archive(&self, index: u32) -> Option<&PathModule> {
        self.by_archive.get(&index)
    }

    /// The modules in the order the module path names them, which decides
    /// the module of a name two of them share.
    pub fn in_order(&self) -> impl Iterator<Item = &PathModule> {
        self.order
            .iter()
            .filter_map(|index| self.by_archive.get(index))
    }

    /// The first module of each name, in module-path order.
    pub fn selected(&self) -> impl Iterator<Item = &PathModule> {
        self.selected_order
            .iter()
            .map(|index| &self.by_archive[index])
    }

    /// The module named `name` javac's module finder takes: the first of
    /// that name on the module path.
    pub fn named(&self, name: &str) -> Option<&PathModule> {
        self.by_name
            .get(name)
            .and_then(|index| self.by_archive.get(index))
    }

    /// Whether the module path holds no module.
    pub fn is_empty(&self) -> bool {
        self.by_archive.is_empty()
    }
}

/// A module path, interned so the modules of each distinct one are read
/// once.
#[salsa::interned]
struct ModulePathKey {
    #[returns(ref)]
    entries: Arc<[PathBuf]>,
}

/// The modules of `module_path`, shared by every file whose compilation
/// names it.
pub fn path_modules(db: &dyn Db, module_path: &[PathBuf]) -> Arc<ModulePath> {
    if module_path.is_empty() {
        return Arc::default();
    }
    module_path_modules(db, ModulePathKey::new(db, Arc::from(module_path)))
}

/// The module-path module of each classpath archive the module path names,
/// by the archive's index on the classpath. An entry names an archive itself,
/// or a directory whose children are modules.
#[salsa::tracked(returns(clone))]
fn module_path_modules<'db>(db: &'db dyn Db, key: ModulePathKey<'db>) -> Arc<ModulePath> {
    let Some(classpath) = db.classpath() else {
        return Arc::default();
    };
    let module_path = key.entries(db);
    let position_on_module_path = |path: &Path| {
        module_path
            .iter()
            .position(|entry| path == entry || path.parent() == Some(entry.as_path()))
            .map(|entry| (entry, path.to_path_buf()))
    };
    let mut by_archive = BTreeMap::new();
    for (index, entry) in classpath.jars(db).iter().enumerate() {
        let Some(position) = position_on_module_path(&entry.path) else {
            continue;
        };
        if entry.jdk_platform {
            continue;
        }
        let Some(module) = vlie_library_index::jar_module(db, entry.jar_id(db)) else {
            continue;
        };
        let (requires, exports, mut packages) = match &module.descriptor {
            Some(descriptor) => (
                descriptor
                    .requires
                    .iter()
                    .map(|r| RequiresDir {
                        name: r.name.clone(),
                        transitive: r.transitive,
                    })
                    .collect(),
                Some(
                    descriptor
                        .exports
                        .iter()
                        .map(|e| PackageDir {
                            package: e.package.clone(),
                            targets: e.targets.clone(),
                        })
                        .collect::<Vec<_>>(),
                ),
                descriptor.packages.clone(),
            ),
            None => (Vec::new(), None, Vec::new()),
        };
        if packages.is_empty() {
            let class_index = vlie_library_index::jar_class_index(db, entry.jar_id(db));
            let mut pkgs: FxHashSet<SmolStr> = class_index
                .iter()
                .filter_map(|(fqn, _)| fqn.rsplit_once('.').map(|(pkg, _)| pkg))
                .filter(|pkg| !pkg.starts_with("META-INF"))
                .map(SmolStr::new)
                .collect();
            pkgs.extend(exports.iter().flatten().map(|e| e.package.clone()));
            packages = pkgs.into_iter().collect();
            packages.sort();
        }
        by_archive.insert(
            index as u32,
            PathModule {
                name: module.name.clone(),
                archive: module,
                position,
                requires,
                exports,
                packages,
            },
        );
    }
    let mut order: Vec<u32> = by_archive.keys().copied().collect();
    order.sort_by(|a, b| by_archive[a].position.cmp(&by_archive[b].position));
    let mut by_name = FxHashMap::default();
    let mut selected_order = Vec::new();
    for &index in &order {
        let name = &by_archive[&index].name;
        if let std::collections::hash_map::Entry::Vacant(slot) = by_name.entry(name.clone()) {
            slot.insert(index);
            selected_order.push(index);
        }
    }
    Arc::new(ModulePath {
        by_archive,
        order,
        by_name,
        selected_order,
    })
}
