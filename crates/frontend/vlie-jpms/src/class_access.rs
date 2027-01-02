// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS access of written types, shared by type resolution and diagnostics.

use vlie_core::{JavaVersion, Language};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use crate::membership::{FileModules, Membership, NamedOwner};
use crate::ownership::{ClassModule, ModuleKind, ModuleRef, class_module, jdk_owner};
use crate::projection::file_graph;

/// The accessibility of a class or package across a module boundary.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ClassModuleAccess {
    /// A module graph read and export permits the access.
    Visible,
    /// The reader cannot read the declaring module.
    Unreadable,
    /// The reader reads the module, which does not export the package to it.
    Unexported,
    /// No concrete module facts establish an access restriction.
    Unknown,
}

impl ClassModuleAccess {
    /// Whether a written declaration has a proven module-access error.
    pub fn inaccessible(self) -> bool {
        matches!(self, Self::Unreadable | Self::Unexported)
    }
}

/// Access of a package of `owner` from the named reader `own`.
pub fn named_module_access(
    modules: &FileModules<'_>,
    own: &NamedOwner,
    owner: ModuleRef<'_>,
    package: &str,
) -> ClassModuleAccess {
    if owner.name == &own.name {
        ClassModuleAccess::Visible
    } else if !modules.reads(own, owner.name) {
        ClassModuleAccess::Unreadable
    } else if !owner.exports_to(package, &own.name, &modules.options) {
        ClassModuleAccess::Unexported
    } else {
        ClassModuleAccess::Visible
    }
}

/// Access of a package of `owner` from an unnamed reader.
pub fn unnamed_module_access(
    modules: &FileModules<'_>,
    owner: ModuleRef<'_>,
    package: &str,
    resolved: bool,
) -> ClassModuleAccess {
    if !resolved {
        ClassModuleAccess::Unreadable
    } else if !owner.exports_to_unnamed(package, &modules.options) {
        ClassModuleAccess::Unexported
    } else {
        ClassModuleAccess::Visible
    }
}

/// Access to a class named by a written Java type in `file`. A class's
/// identity remains available to name resolution and diagnostics even when
/// module access makes that type erroneous. Class file signatures are not
/// written references of the consuming compilation and are read separately.
#[salsa::tracked(returns(copy))]
pub fn class_module_access<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    class: TypeId<'db>,
) -> ClassModuleAccess {
    let file_id = file.file_id(db);
    if file.language(db) != Language::Java
        || vlie_salsa::resolve_target_versions(db, file_id).java < JavaVersion(9)
        || class.origin(db) == DeclOrigin::Source(file_id)
    {
        return ClassModuleAccess::Visible;
    }
    let graph = file_graph(db, file);
    let modules = FileModules::new(db, file, &graph);
    let package = &class.fqn(db).package;
    let owner = match class_module(db, file_id, class, &modules) {
        ClassModule::Named(owner) => owner,
        ClassModule::Unknown
            if matches!(modules.membership, Membership::Named(_))
                && matches!(class.origin(db), DeclOrigin::Bytecode) =>
        {
            let Some(jdk) = jdk_owner(&graph, package) else {
                return ClassModuleAccess::Unknown;
            };
            jdk
        }
        _ => return ClassModuleAccess::Unknown,
    };
    match &modules.membership {
        Membership::Named(own) => named_module_access(&modules, own, owner, package),
        Membership::Unnamed if modules.knows_modules() => {
            let resolved = modules.unnamed_resolved().contains(owner.name);
            if owner.kind == ModuleKind::Workspace && !resolved {
                // A workspace module absent from the unnamed reader's
                // resolution may be compiled onto its class path.
                ClassModuleAccess::Unknown
            } else {
                unnamed_module_access(&modules, owner, package, resolved)
            }
        }
        _ => ClassModuleAccess::Unknown,
    }
}
