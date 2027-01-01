// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level Kotlin functions a call can mean: those in scope by the
//! name it writes, and for a call on a value the extensions that take it.

use smol_str::SmolStr;
use vlie_hir_queries::MemberId;
use vlie_salsa::{Db, SourceFile};
use vlie_type_model::Type;

use vlie_ide_symbol_queries::access::Access;
use vlie_ide_symbol_queries::callables::{CallableLookup, CallableTarget, kotlin_callables};

/// The packages whose top-level declarations a Kotlin file reaches by the
/// simple name `name`, each with the name it declares there: the file's own
/// package, its imports and the packages Kotlin imports into every file.
fn packages_in_scope(db: &dyn Db, file: SourceFile, name: &str) -> Vec<(SmolStr, SmolStr)> {
    let dotted = |path: &[vlie_item_tree::Name]| {
        let segments: Vec<&str> = path.iter().map(|n| n.as_str()).collect();
        SmolStr::from(segments.join("."))
    };
    let mut scope = vec![(
        vlie_ide_symbol_queries::navigation::file_package(db, file),
        name.into(),
    )];
    for import in &vlie_item_tree::queries::item_tree(db, file).imports {
        match import {
            vlie_item_tree::ImportItem::Named { path, alias, .. } => {
                if let Some((declared, package)) = path.split_last()
                    && alias.as_ref().unwrap_or(declared).as_str() == name
                {
                    scope.push((dotted(package), declared.as_str().into()));
                }
            }
            vlie_item_tree::ImportItem::Star { path, .. } => {
                scope.push((dotted(path), name.into()));
            }
            _ => {}
        }
    }
    let platform = vlie_salsa::target_platform_of(db, file.file_id(db));
    let default = platform.kotlin_imports().iter();
    scope.extend(default.map(|&package| (SmolStr::new_static(package), name.into())));
    scope
}

/// The top-level functions in scope as `name` that are no extension.
pub(super) fn functions_in_scope<'db>(access: &Access<'db>, name: &str) -> Vec<MemberId<'db>> {
    let scope = packages_in_scope(access.db, access.file, name);
    find(access, &scope, false, CallableLookup::Name)
}

/// The extension functions in scope as `name` that a class of a value of type
/// `receiver` has. Whether they take the value is for
/// [`vlie_inference_bodies::extension_overloads`] to tell.
pub(super) fn extensions_in_scope<'db>(
    access: &Access<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Vec<MemberId<'db>> {
    let scope = packages_in_scope(access.db, access.file, name);
    find(access, &scope, true, |name| CallableLookup::Extension {
        receiver,
        name,
    })
}

/// The top-level functions `name` of `package` that are no extension, which a
/// call `package.name()` can mean without an import.
pub(super) fn functions_of_package<'db>(
    access: &Access<'db>,
    package: &str,
    name: &str,
) -> Vec<MemberId<'db>> {
    find(
        access,
        &[(package.into(), name.into())],
        false,
        CallableLookup::Name,
    )
}

/// The functions, extensions or not, that `lookup` finds by one of the names
/// `scope` lists in the package it lists the name with.
fn find<'a, 'db>(
    access: &Access<'db>,
    scope: &'a [(SmolStr, SmolStr)],
    extensions: bool,
    lookup: impl Fn(&'a str) -> CallableLookup<'a, 'db>,
) -> Vec<MemberId<'db>> {
    let mut names: Vec<&str> = scope.iter().map(|(_, declared)| &**declared).collect();
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .flat_map(|name| kotlin_callables(access.db, access.file, lookup(name)))
        .filter(|callable| {
            callable.is_extension == extensions
                && scope.iter().any(|(package, declared)| {
                    *package == callable.package && *declared == callable.name
                })
        })
        .filter_map(|callable| match callable.target {
            CallableTarget::Function(id) => Some(id),
            CallableTarget::Property(_) | CallableTarget::TypeAlias(_) => None,
        })
        .collect()
}
