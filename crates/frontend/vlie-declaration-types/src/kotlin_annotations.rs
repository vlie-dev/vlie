// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The imports relevant to recognizing Kotlin standard-library annotations.

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_item_tree::{ImportItem, Name};

/// The target of a named import in annotation lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NamedImport {
    /// A named import of a Kotlin standard-library classifier.
    KotlinStd(Name),
    /// An explicit import from another package.
    Other,
}

/// The first explicit import of each name, and distinct star-imported
/// packages that can shadow Kotlin standard-library annotations.
pub struct KotlinAnnotationImports {
    named_imports: FxHashMap<Name, NamedImport>,
    star_packages: SmallVec<[SmolStr; 4]>,
}

/// Whether a package path names `kotlin` itself.
pub fn is_kotlin_package(path: &[Name]) -> bool {
    path.len() == 1 && path[0].as_str() == "kotlin"
}

impl KotlinAnnotationImports {
    /// Reads each import once, preserving first bindings and package order.
    pub fn new<'a>(imports: impl IntoIterator<Item = &'a ImportItem>) -> Self {
        let mut named_imports: FxHashMap<Name, NamedImport> = FxHashMap::default();
        let mut star_packages: SmallVec<[SmolStr; 4]> = SmallVec::new();
        let mut seen_star_packages = FxHashSet::default();
        for import in imports {
            match import {
                ImportItem::Named { path, alias } if !path.is_empty() => {
                    if let Some(bound) = alias.as_ref().or_else(|| path.last()) {
                        let target = if path.len() == 2 && is_kotlin_package(&path[..1]) {
                            NamedImport::KotlinStd(path[1].clone())
                        } else {
                            NamedImport::Other
                        };
                        named_imports.entry(bound.clone()).or_insert(target);
                    }
                }
                ImportItem::Star { path } if !path.is_empty() && !is_kotlin_package(path) => {
                    let pkg: SmolStr = path
                        .iter()
                        .map(Name::as_str)
                        .collect::<Vec<_>>()
                        .join(".")
                        .into();
                    if seen_star_packages.insert(pkg.clone()) {
                        star_packages.push(pkg);
                    }
                }
                _ => {}
            }
        }
        Self {
            named_imports,
            star_packages,
        }
    }

    /// The first explicit import bound to `name`.
    pub fn named(&self, name: &Name) -> Option<&NamedImport> {
        self.named_imports.get(name)
    }

    /// Non-Kotlin star-imported packages, in source order.
    pub fn star_packages(&self) -> &[SmolStr] {
        &self.star_packages
    }
}
