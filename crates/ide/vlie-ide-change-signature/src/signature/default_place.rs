// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the place that a default argument expression is written to has to
//! offer: the language and the class library of its release, access to the
//! members, and names that the expression can declare.

use rowan::{TextRange, TextSize};
use smol_str::{SmolStr, format_smolstr};
use vlie_core::{JavaFeature, Language};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::MemberDecl;
use vlie_diagnostics::Severity;
use vlie_hir_queries::MemberId;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::analysis::{ParentMap, builtin_syntax_checks, run_checks};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeKind};

use super::default_expr::refused;
use crate::access::Access;
use crate::cursor_scope::cursor_scope;
use crate::implementation::all_supertypes;
use crate::moniker::param_type_refs;
use crate::navigation::type_decl;
use crate::refactor::change_signature::Refusal;

/// What an expression asks of the place it is written to.
#[derive(Clone, Debug)]
pub(super) struct Needs<'db> {
    /// The tree of a file that has nothing but the expression in a method.
    pub(super) tree: SyntaxNode,
    /// The view that the members were found in.
    pub(super) view: ClassViewKey<'db>,
    /// The features that the types of its `instanceof` tests ask for.
    pub(super) features: Vec<JavaFeature>,
    /// The members it names.
    pub(super) members: Vec<MemberId<'db>>,
    /// The types it names.
    pub(super) types: Vec<Type<'db>>,
    /// The variables it declares, as a lambda does with its parameters.
    pub(super) declared: Vec<SmolStr>,
}

impl<'db> Needs<'db> {
    /// Checks that `file` can have the expression `source` at `at`.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] saying what the place lacks.
    pub(super) fn check(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        at: TextSize,
        source: &str,
    ) -> Result<(), Refusal> {
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        self.check_members(db, file, &root, at, source)?;
        if file.language(db).is_kotlin() {
            return Ok(());
        }
        self.check_language(db, file, source)?;
        self.check_names(db, file, &root, at, source)
    }

    fn check_members(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        root: &SyntaxNode,
        at: TextSize,
        source: &str,
    ) -> Result<(), Refusal> {
        let access = Access::at(db, file, root, at);
        let missing = |name: &str| {
            refused(format_smolstr!(
                "default expression `{source}` needs `{name}`, which the class library of `{}` \
                 doesn't have",
                file.path(db)
            ))
        };
        for class in self.types.iter().flat_map(|&ty| classes(db, ty)) {
            if !is_visible(db, access.view, class) {
                return Err(missing(&class.fqn(db).class_path.join(".")));
            }
        }
        for &member in &self.members {
            let class = member.owner.fqn(db).class_path.join(".");
            let declared = type_decl(db, self.view, member.owner)
                .member(db, member.index)
                .ok_or_else(|| missing(&class))?;
            let Some((owner, found)) = self.same_member(db, access.view, member, &declared) else {
                return Err(missing(&format!("{class}.{}", declared.name.as_str())));
            };
            if !access.member(owner, owner, &found) {
                return Err(refused(format_smolstr!(
                    "default expression `{source}` names a member that `{}` can't access",
                    file.path(db)
                )));
            }
        }
        Ok(())
    }

    /// `member`, declared as `declared`, as `view` reads its class: another
    /// release of a library can declare it in a superclass or not at all.
    fn same_member(
        &self,
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        member: MemberId<'db>,
        declared: &MemberDecl,
    ) -> Option<(TypeId<'db>, MemberDecl)> {
        if member.owner.origin(db) != DeclOrigin::Bytecode {
            return Some((member.owner, declared.clone()));
        }
        let parameters = param_type_refs(db, self.view, member.owner, member.index);
        std::iter::once(member.owner)
            .chain(all_supertypes(db, view, member.owner))
            .filter(|&class| is_visible(db, view, class))
            .find_map(|class| {
                type_decl(db, view, class)
                    .members_by_name(db, &declared.name)
                    .iter()
                    .find(|found| {
                        std::mem::discriminant(&found.kind)
                            == std::mem::discriminant(&declared.kind)
                            && param_type_refs(db, view, class, found.member_index) == parameters
                    })
                    .map(|found| (class, found.clone()))
            })
    }

    /// The version gates of `file` over the expression alone.
    fn check_language(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        source: &str,
    ) -> Result<(), Refusal> {
        let id = file.file_id(db);
        let versions = vlie_salsa::resolve_target_versions(db, id);
        let refusal = |what: &str| {
            refused(format_smolstr!(
                "default expression `{source}` can't be written in `{}` at Java {}: {what}",
                file.path(db),
                versions.java.0
            ))
        };
        if let Some(feature) = self
            .features
            .iter()
            .find(|feature| !feature.allowed_in(&versions))
        {
            let row = feature.row();
            return Err(refusal(&format!(
                "{} came with Java {}",
                row.name, row.release.0
            )));
        }
        // Before the release that restricts it, `var` names a class.
        if !versions.java.restricts_type_name("var")
            && self
                .tree
                .descendants()
                .any(|n| n.kind() == SyntaxKind::VAR_TYPE)
        {
            return Err(refusal("`var` is the name of a class there"));
        }
        let gated = run_checks(
            &self.tree,
            &ParentMap::build(&self.tree),
            id,
            Language::Java,
            builtin_syntax_checks(Language::Java),
            versions,
        );
        match gated
            .iter()
            .find(|found| found.kind.default_severity() == Severity::Error)
        {
            Some(found) => Err(refusal(&found.message())),
            None => Ok(()),
        }
    }

    /// A lambda parameter or a local can't have the name of a local or
    /// parameter in whose scope it stands (JLS 6.4).
    fn check_names(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        root: &SyntaxNode,
        at: TextSize,
        source: &str,
    ) -> Result<(), Refusal> {
        if self.declared.is_empty() {
            return Ok(());
        }
        // Code outside a body has no variables around it.
        let Some(cursor) = cursor_scope(db, file, root, TextRange::empty(at)) else {
            return Ok(());
        };
        let taken = |name: &str| {
            let mut variables = cursor.body.scopes.variables_named(cursor.scope, name);
            variables.next().is_some()
        };
        self.check_free(source, taken)
    }

    /// Checks that none of the variables that `source` declares is `taken`.
    ///
    /// # Errors
    /// Returns [`Refusal::InvalidOption`] naming one that is.
    pub(super) fn check_free(
        &self,
        source: &str,
        taken: impl Fn(&str) -> bool,
    ) -> Result<(), Refusal> {
        match self.declared.iter().find(|name| taken(name)) {
            Some(name) => Err(refused(format_smolstr!(
                "default expression `{source}` is needed where the code already has a variable \
                 `{name}`; use another name in it"
            ))),
            None => Ok(()),
        }
    }
}

/// Whether the code of `view` can read the library class `class`.
fn is_visible<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, class: TypeId<'db>) -> bool {
    class.origin(db) != DeclOrigin::Bytecode
        || vlie_declaration_index::class_copies(db, class).is_empty()
        || vlie_declaration_index::class_copy_in(db, view, class).is_some()
}

/// The classes that `ty` names.
fn classes<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<TypeId<'db>> {
    let mut found = Vec::new();
    let mut pending = vec![ty];
    while let Some(ty) = pending.pop() {
        match ty.kind(db) {
            TypeKind::Applied { base, args, outer } => {
                found.push(*base);
                pending.extend(args.iter().filter_map(|arg| arg.inner()));
                pending.extend(outer.iter().copied());
            }
            TypeKind::Array(element) => pending.push(*element),
            _ => {}
        }
    }
    found
}
