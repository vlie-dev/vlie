// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS visibility of what one Java file names (theme `04`): `J04002` and
//! `J04003` from a named module, and `J04009` and `J04010` from the unnamed
//! module, over its imports and package-qualified names (JLS 7.7.1, 7.7.2,
//! 7.7.5). The members it reaches through an expression are
//! `member_access`'s.
//!
//! Every check first asks which module the file compiles into
//! ([`Membership`]): a named module, the unnamed module, or a module the
//! analysis doesn't know, which leaves the rules to the missing-fact rule
//! (REQ-9784).

use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile, TypeId};

use super::membership::{FileModules, Membership, NamedOwner};
use super::ownership::{
    ClassModule, ModuleKind, ModuleRef, WorkspaceOwners, class_module, jdk_owner, package_owners,
    unnamed_module_holds,
};
use super::sites::{VisibilitySite, collect_visibility_sites, file_bodies};

/// Types and package star-imports that already received a cross-module
/// visibility error in the current file, which suppress the follow-on
/// member diagnostics, as javac's error-type recovery does.
#[derive(Default)]
pub(super) struct ReportedVisibility<'db> {
    pub(super) types: FxHashSet<TypeId<'db>>,
    pub(super) star_packages: FxHashSet<SmolStr>,
}

/// Reports theme `04`'s module visibility codes over `file`, whose CST is
/// `root`, and returns the types and packages it reported as inaccessible,
/// which a later rule over the same names skips as javac skips an erroneous
/// type.
pub(super) fn emit_visibility<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    modules: &FileModules<'_>,
    out: &mut Vec<Diagnostic>,
) -> ReportedVisibility<'db> {
    let mut reported = ReportedVisibility::default();
    if !modules.has_module_system() {
        return reported;
    }
    let unnamed_resolved = match &modules.membership {
        Membership::Unknown => return reported,
        Membership::Unnamed if !modules.knows_modules() => return reported,
        Membership::Unnamed => Some(modules.unnamed_resolved()),
        Membership::Named(_) => None,
    };
    let fim = vlie_name_resolution::import_map::file_import_map(db, file);
    let bodies = file_bodies(db, file);
    let sites = collect_visibility_sites(db, file, root, &fim, &bodies);
    let checks = Checks {
        db,
        file,
        modules,
        unnamed_resolved: unnamed_resolved.as_ref(),
    };
    if let Membership::Named(own) = &modules.membership {
        checks.named_sites(own, sites, &mut reported, out);
    } else {
        checks.unnamed_sites(sites, &mut reported, out);
    }
    checks.member_sites(root, &bodies, &reported, out);
    reported
}

/// `module 'name'`, as the diagnostics name a module beside the unnamed one.
pub(super) fn labelled(name: &str) -> SmolStr {
    format_smolstr!("module '{name}'")
}

/// `J04002` at `span` for `type_name` of `package`, which module `owner`
/// doesn't export to the reader: the named module `reader`, or the unnamed
/// module for `None`.
pub(super) fn not_exported(
    type_name: &SmolStr,
    owner: &SmolStr,
    package: &SmolStr,
    reader: Option<&SmolStr>,
    span: rowan::TextRange,
) -> Diagnostic {
    let reader = reader
        .cloned()
        .unwrap_or_else(|| SmolStr::new_static("the unnamed module"));
    Diagnostic::with_args(
        DiagnosticKind::TypeNotVisibleAcrossModule,
        span,
        [type_name.clone(), owner.clone(), package.clone(), reader],
    )
}

/// The checks of one file, with what they share.
pub(super) struct Checks<'a, 'db> {
    pub(super) db: &'db dyn Db,
    pub(super) file: SourceFile,
    pub(super) modules: &'a FileModules<'a>,
    /// The modules the unnamed module resolves, for a file in it.
    unnamed_resolved: Option<&'a FxHashSet<SmolStr>>,
}

impl<'db> Checks<'_, 'db> {
    pub(super) fn file_id(&self) -> FileId {
        self.file.file_id(self.db)
    }

    pub(super) fn options(&self) -> &vlie_salsa::JavacOptions {
        &self.modules.options
    }

    /// Whether the file's unnamed module resolves `module`.
    pub(super) fn resolved(&self, module: &str) -> bool {
        self.unnamed_resolved.is_some_and(|r| r.contains(module))
    }

    /// `J04003` when the named module `own` doesn't read `owner`, else
    /// `J04002` when `owner` doesn't export `package` to it.
    fn named_access(
        &self,
        own: &NamedOwner,
        owner: ModuleRef<'_>,
        package: &SmolStr,
        type_name: &SmolStr,
        span: rowan::TextRange,
    ) -> Option<Diagnostic> {
        match vlie_jpms::named_module_access(self.modules, own, owner, package) {
            vlie_jpms::ClassModuleAccess::Unreadable => Some(Diagnostic::with_args(
                DiagnosticKind::PackageNotVisible,
                span,
                [package.clone(), own.name.clone(), owner.name.clone()],
            )),
            vlie_jpms::ClassModuleAccess::Unexported => Some(not_exported(
                type_name,
                owner.name,
                package,
                Some(&own.name),
                span,
            )),
            _ => None,
        }
    }

    /// `J04009` when the unnamed module doesn't resolve `owner`, else
    /// `J04010` when `owner` doesn't export `package` to it.
    fn unnamed_access(
        &self,
        owner: ModuleRef<'_>,
        package: &SmolStr,
        span: rowan::TextRange,
    ) -> Option<Diagnostic> {
        let kind = match vlie_jpms::unnamed_module_access(
            self.modules,
            owner,
            package,
            self.resolved(owner.name),
        ) {
            vlie_jpms::ClassModuleAccess::Unreadable => DiagnosticKind::PackageNotReadFromUnnamed,
            vlie_jpms::ClassModuleAccess::Unexported => DiagnosticKind::PackageNotExportedToUnnamed,
            _ => return None,
        };
        Some(Diagnostic::with_args(
            kind,
            span,
            [package.clone(), owner.name.clone()],
        ))
    }

    /// `J04002` and `J04003` over the imports and qualified names of a file
    /// of the named module `own`.
    fn named_sites(
        &self,
        own: &NamedOwner,
        sites: Vec<VisibilitySite<'db>>,
        reported: &mut ReportedVisibility<'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let db = self.db;
        for site in sites {
            match site {
                VisibilitySite::Type {
                    tid,
                    display_name,
                    span,
                } => {
                    let package = tid.fqn(db).package;
                    let owner = match class_module(db, self.file_id(), tid, self.modules) {
                        ClassModule::Named(owner) => owner,
                        // A class file no archive of the file's view holds
                        // is the JDK's, which the platform serves.
                        ClassModule::Unknown if matches!(tid.origin(db), DeclOrigin::Bytecode) => {
                            let Some(jdk) = jdk_owner(self.modules.graph, &package) else {
                                continue;
                            };
                            jdk
                        }
                        _ => continue,
                    };
                    if owner.name == &own.name {
                        continue;
                    }
                    if let Some(diagnostic) =
                        self.named_access(own, owner, &package, &display_name, span)
                    {
                        out.push(diagnostic);
                        reported.types.insert(tid);
                    }
                }
                VisibilitySite::PackageStar { package, span } => {
                    let graph = self.modules.graph;
                    let own_holds = graph
                        .by_name(&own.name)
                        .map(|m| &m.packages)
                        .or_else(|| graph.jdk_module(&own.name).map(|m| &m.packages))
                        .is_some_and(|packages| packages.contains(&package));
                    if own_holds {
                        continue;
                    }
                    let owners: Vec<ModuleRef<'_>> = package_owners(
                        db,
                        self.file,
                        self.modules,
                        &package,
                        WorkspaceOwners::Observed,
                    )
                    .into_iter()
                    .filter(|o| o.name != &own.name)
                    .collect();
                    // The package is visible when one module holding it is
                    // read and exports it to `own`, whichever the graph lists
                    // first (JLS 7.4.3).
                    let visible = owners.iter().any(|o| {
                        self.modules.reads(own, o.name)
                            && o.exports_to(&package, &own.name, self.options())
                    });
                    if visible {
                        continue;
                    }
                    let Some(owner) = owners
                        .iter()
                        .find(|o| self.modules.reads(own, o.name))
                        .or(owners.first())
                        .copied()
                    else {
                        continue;
                    };
                    let star = format_smolstr!("{package}.*");
                    if let Some(diagnostic) = self.named_access(own, owner, &package, &star, span) {
                        out.push(diagnostic);
                        reported.star_packages.insert(package);
                    }
                }
            }
        }
    }

    /// `J04009` and `J04010` over the imports and qualified names of a file
    /// of the unnamed module.
    fn unnamed_sites(
        &self,
        sites: Vec<VisibilitySite<'db>>,
        reported: &mut ReportedVisibility<'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let db = self.db;
        for site in sites {
            match site {
                VisibilitySite::Type { tid, span, .. } => {
                    // A workspace module is known to be a module of the
                    // unnamed module's view once it resolves; unresolved, it
                    // may be on the class path, as a build puts it there.
                    let owner = match class_module(db, self.file_id(), tid, self.modules) {
                        ClassModule::Named(owner)
                            if owner.kind != ModuleKind::Workspace || self.resolved(owner.name) =>
                        {
                            owner
                        }
                        _ => continue,
                    };
                    let package = tid.fqn(db).package;
                    if let Some(diagnostic) = self.unnamed_access(owner, &package, span) {
                        out.push(diagnostic);
                        reported.types.insert(tid);
                    }
                }
                VisibilitySite::PackageStar { package, span } => {
                    let owners =
                        package_owners(db, self.file, self.modules, &package, WorkspaceOwners::All);
                    let visible = owners.iter().any(|o| {
                        self.resolved(o.name) && o.exports_to_unnamed(&package, self.options())
                    });
                    let unknown = owners
                        .iter()
                        .any(|o| o.kind == ModuleKind::Workspace && !self.resolved(o.name));
                    if visible || unknown {
                        continue;
                    }
                    let Some(owner) = owners
                        .iter()
                        .find(|o| self.resolved(o.name))
                        .or(owners.first())
                        .copied()
                    else {
                        continue;
                    };
                    // A package the unnamed module's sources or its class
                    // path also hold is the unnamed module's own, whichever
                    // named module holds it beside them and whether or not
                    // that module is resolved: javac finds the package in
                    // the unnamed module first.
                    if unnamed_module_holds(db, self.file_id(), self.modules, &package) {
                        continue;
                    }
                    if let Some(diagnostic) = self.unnamed_access(owner, &package, span) {
                        out.push(diagnostic);
                        reported.star_packages.insert(package);
                    }
                }
            }
        }
    }
}
