// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The access that a move ends: Java code uses the package-private and the
//! protected declarations of its own package (JLS 6.6.1), and a move can put
//! the code and the declaration in different ones.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use salsa::Database as _;
use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefKind, FunctionLoc, MemberId};
use vlie_item_tree::Visibility;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::packages::Plan;
use super::{is_type, package_of};
use crate::access::Access;
use crate::implementation::{all_supertypes, class_of, overridden};
use crate::navigation::{file_bodies, symbol_view, type_decl};
use crate::references::ReferenceKind;
use crate::rename::RenameError;
use crate::workspace_symbols::file_symbols;

const OUT_OF_REACH: RenameError = RenameError::NotRenamable {
    reason: "a declaration that code in another package would then have no access to",
};

/// One file that a move touches or that uses what it touches, with its
/// package before and after the move.
pub(super) struct User<'p, 'db> {
    pub(super) plan: &'p Plan<'p, 'db>,
    pub(super) file: SourceFile,
    pub(super) view: ClassViewKey<'db>,
    pub(super) package: SmolStr,
    pub(super) lands: SmolStr,
}

impl<'db> Plan<'_, 'db> {
    /// Refuse a move that parts a file of a package from a declaration of the
    /// package that only the package gives it access to.
    pub(super) fn check_access(&self) -> Result<(), RenameError> {
        let db = self.db;
        let packages: FxHashSet<&SmolStr> = self.old_packages.values().collect();
        // A file that stays uses only what spells one of these.
        let leaving: FxHashSet<SmolStr> = self
            .old_packages
            .keys()
            .filter_map(|&id| db.lookup_file(id))
            .flat_map(|file| {
                let symbols = file_symbols(db, file);
                symbols.iter().map(|s| s.name.clone()).collect::<Vec<_>>()
            })
            .collect();
        let leaving: Vec<SmolStr> = leaving.into_iter().collect();
        for &id in &self.files {
            let Some(file) = db.lookup_file(id) else {
                continue;
            };
            let package = package_of(db, file);
            if !packages.contains(&package)
                || !self.old_packages.contains_key(&id) && !crate::may_spell(db, file, &leaving)
            {
                continue;
            }
            db.unwind_if_revision_cancelled();
            let user = User::of(self, file);
            if !(user.names_in_reach() && user.constructors_in_reach() && user.overrides_in_reach())
            {
                return Err(OUT_OF_REACH);
            }
        }
        Ok(())
    }
}

impl<'p, 'db> User<'p, 'db> {
    pub(super) fn of(plan: &'p Plan<'p, 'db>, file: SourceFile) -> Self {
        let db = plan.db;
        User {
            plan,
            file,
            view: symbol_view(db, file),
            package: package_of(db, file),
            lands: plan.lands(file.file_id(db), file),
        }
    }

    /// Whether the move puts the file and the class `owner`, of the file's
    /// package so far, in different packages.
    fn parts_from(&self, owner: TypeId<'db>) -> bool {
        let db = self.plan.db;
        let lands = match owner.origin(db) {
            DeclOrigin::Source(id) => match db.lookup_file(id) {
                Some(file) => self.plan.lands(id, file),
                None => return false,
            },
            DeclOrigin::Bytecode => self.package.clone(),
            _ => return false,
        };
        owner.fqn(db).package == self.package && lands != self.lands
    }

    /// The access `symbol` of the class `owner` is declared with, if the
    /// package alone can give it. A class file states Kotlin's `internal` as
    /// package access.
    pub(super) fn declared(&self, owner: TypeId<'db>, member: Option<u32>) -> Option<Visibility> {
        let db = self.plan.db;
        let decl = type_decl(db, self.view, owner);
        let visibility = match member {
            Some(index) => decl.member(db, index)?.visibility,
            None => decl.visibility(db),
        };
        match visibility {
            Visibility::PackagePrivate if !decl.is_kotlin_class(db) => Some(visibility),
            Visibility::Protected => Some(visibility),
            _ => None,
        }
    }

    /// Whether every name in the file still reaches what it names.
    fn names_in_reach(&self) -> bool {
        let db = self.plan.db;
        let index = crate::references::file_references(db, self.file);
        index.iter().all(|(symbol, uses)| {
            let (owner, member) = match *symbol {
                DefKind::Type(owner) => (owner, None),
                DefKind::Function(m)
                | DefKind::Field(m)
                | DefKind::Property(m)
                | DefKind::Constructor(m) => (m.owner, Some(m)),
                _ => return true,
            };
            if !self.parts_from(owner) {
                return true;
            }
            match self.declared(owner, member.map(|m| m.index)) {
                Some(Visibility::Protected) => uses
                    .iter()
                    .filter(|(_, kind)| *kind != ReferenceKind::Import)
                    .all(|&(range, _)| self.inherits(owner, symbol, range)),
                Some(_) => uses.is_empty(),
                None => true,
            }
        })
    }

    /// Whether the use at `range` of `symbol`, a protected declaration of
    /// `owner`, is one that a subclass can make in another package.
    fn inherits(&self, owner: TypeId<'db>, symbol: &DefKind<'db>, range: TextRange) -> bool {
        let db = self.plan.db;
        let root = vlie_parse_queries::queries::full_cst(db, self.file).cst();
        let Some(name) =
            vlie_parse_queries::positioning::token_at_offset(&root, range.start()).right_biased()
        else {
            return true;
        };
        if matches!(symbol, DefKind::Constructor(_)) {
            return !creates(&name);
        }
        let instance = match *symbol {
            DefKind::Function(m) | DefKind::Field(m) | DefKind::Property(m) => {
                type_decl(db, self.view, owner)
                    .member(db, m.index)
                    .is_some_and(|m| !m.modifiers.contains(vlie_item_tree::Modifiers::STATIC))
            }
            _ => false,
        };
        let receiver = receiver(&name)
            .filter(|_| instance)
            .and_then(|receiver| {
                let range = vlie_parse_queries::positioning::significant_range(
                    &root,
                    receiver.text_range(),
                );
                crate::expression_types::expression_type(db, self.file, range)
            })
            .and_then(|ty| class_of(db, ty));
        Access::at(db, self.file, &root, range.end()).inherited(owner, receiver)
    }

    /// Whether the constructors the file calls without naming them, by
    /// `super(...)` or by leaving it out, stay in reach. `super(...)` reaches
    /// a protected one of any package.
    fn constructors_in_reach(&self) -> bool {
        let db = self.plan.db;
        file_bodies(db, self.file).into_iter().all(|body| {
            let inference = vlie_inference_bodies::inference(db, body);
            let created = inference.constructor_resolutions().iter();
            let mut called = inference
                .call_resolutions
                .values()
                .chain(created.map(|(_, constructor)| constructor));
            called.all(|called| {
                let DefKind::Constructor(m) = called.kind else {
                    return true;
                };
                !self.parts_from(m.owner)
                    || self.declared(m.owner, Some(m.index)) != Some(Visibility::PackagePrivate)
            })
        })
    }

    /// Whether the methods of the file's classes still override the
    /// package-private ones they override (JLS 8.4.8.1), those of the classes
    /// in its bodies too.
    fn overrides_in_reach(&self) -> bool {
        let db = self.plan.db;
        self.classes().into_iter().all(|class| {
            !all_supertypes(db, self.view, class)
                .iter()
                .any(|&base| self.parts_from(base))
                || self.class_overrides_in_reach(class)
        })
    }

    /// The classes the file declares, those in its bodies too.
    pub(super) fn classes(&self) -> Vec<TypeId<'db>> {
        let db = self.plan.db;
        let symbols = file_symbols(db, self.file);
        let named = symbols
            .iter()
            .filter(|symbol| is_type(symbol.kind))
            .filter_map(|symbol| {
                let at = symbol.selection_range.start();
                match crate::navigation::symbol_at(db, self.file, at)? {
                    DefKind::Type(class) => Some(class),
                    _ => None,
                }
            });
        let in_bodies = file_bodies(db, self.file)
            .into_iter()
            .flat_map(|body| body_classes(db, body));
        named.chain(in_bodies).collect()
    }

    /// The methods and the properties that `class` declares.
    pub(super) fn members(&self, class: TypeId<'db>) -> Vec<DefKind<'db>> {
        let db = self.plan.db;
        if let Some(items) = vlie_hir_queries::local_or_anon_members(db, class) {
            return (0u32..)
                .zip(items.iter())
                .filter_map(|(index, item)| {
                    let member = MemberId::new(class, index);
                    match item {
                        vlie_item_tree::MemberItem::Method(_) => Some(DefKind::Function(member)),
                        vlie_item_tree::MemberItem::Property(_) => Some(DefKind::Property(member)),
                        _ => None,
                    }
                })
                .collect();
        }
        type_decl(db, self.view, class)
            .members(db)
            .iter()
            .map(|member| crate::symbol::member_symbol(class, member))
            .filter(|symbol| matches!(symbol, DefKind::Function(_) | DefKind::Property(_)))
            .collect()
    }

    fn class_overrides_in_reach(&self, class: TypeId<'db>) -> bool {
        let db = self.plan.db;
        self.members(class).into_iter().all(|member| {
            overridden(db, self.view, member).into_iter().all(|above| {
                let DefKind::Function(above) = above else {
                    return true;
                };
                !self.parts_from(above.owner)
                    || self.declared(above.owner, Some(above.index))
                        != Some(Visibility::PackagePrivate)
            })
        })
    }
}

/// The anonymous and local classes that `body` declares.
fn body_classes<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> Vec<TypeId<'db>> {
    let lowered = vlie_hir_queries::function_body(db, body);
    let anonymous = (0_u32..)
        .zip(&lowered.body.anonymous_classes)
        .map(|(index, _)| vlie_hir_queries::anonymous_class_type_id(db, body, index));
    let local = (0_u32..)
        .zip(&lowered.body.local_classes)
        .filter_map(|(index, _)| {
            vlie_hir_queries::local_class_type_id(db, &lowered.body, body, index)
        });
    anonymous.chain(local).collect()
}

/// Whether the constructor use `name` creates an instance of the class
/// itself, which no subclass may do through a protected constructor (JLS
/// 6.6.2.2). A subclass calls it from its own constructor, and an anonymous
/// class is a subclass.
fn creates(name: &SyntaxToken) -> bool {
    name.parent_ancestors()
        .find_map(|node| match node.kind() {
            SyntaxKind::NEW_EXPR => {
                Some(!node.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY))
            }
            SyntaxKind::KT_DELEGATION_SPECIFIER => Some(false),
            SyntaxKind::METHOD_REF_EXPR
            | SyntaxKind::KT_CALL_EXPR
            | SyntaxKind::KT_CALLABLE_REF => Some(true),
            _ => None,
        })
        .unwrap_or(false)
}

/// The expression that the member `name` is selected from, `super` left out,
/// which [`Access`] reads itself.
fn receiver(name: &SyntaxToken) -> Option<SyntaxNode> {
    let mut node = name.parent()?;
    loop {
        if matches!(
            node.kind(),
            SyntaxKind::FIELD_ACCESS_EXPR
                | SyntaxKind::METHOD_REF_EXPR
                | SyntaxKind::CALL_EXPR
                | SyntaxKind::KT_DOT_EXPR
                | SyntaxKind::KT_SAFE_ACCESS_EXPR
                | SyntaxKind::KT_CALLABLE_REF
        ) {
            let first = node.first_child()?;
            let selected = !first.text_range().contains_range(name.text_range())
                && !matches!(
                    first.kind(),
                    SyntaxKind::SUPER_EXPR | SyntaxKind::KT_SUPER_EXPR | SyntaxKind::TYPE_ARG_LIST
                );
            return selected.then_some(first);
        }
        // The name of a Kotlin call, `f` in `x.f(1)`, is below the call that
        // the dot selects.
        if !matches!(
            node.kind(),
            SyntaxKind::NAME_EXPR
                | SyntaxKind::NAME_REF
                | SyntaxKind::KT_NAME_EXPR
                | SyntaxKind::KT_NAME_REF
                | SyntaxKind::KT_CALL_EXPR
        ) {
            return None;
        }
        let parent = node.parent()?;
        // An argument is no part of what the call around it selects.
        if parent.kind() == SyntaxKind::KT_CALL_EXPR && parent.first_child().as_ref() != Some(&node)
        {
            return None;
        }
        node = parent;
    }
}
