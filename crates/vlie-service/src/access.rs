// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member access at a completion or call site.
use rowan::TextSize;
use smol_str::SmolStr;
use vlie_common::Language;
use vlie_def::{ClassViewKey, MemberDecl, MemberDeclKind, Modifiers, Visibility};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use crate::implementation::all_supertypes;
use crate::navigation::{file_package, is_type_declaration, source_type, type_decl, view_of};

pub(crate) struct Access<'db> {
    pub(crate) db: &'db dyn Db,
    pub(crate) file: SourceFile,
    pub(crate) view: ClassViewKey<'db>,
    pub(crate) classes: Vec<TypeId<'db>>,
    package: SmolStr,
    through_super: bool,
}

impl<'db> Access<'db> {
    pub(crate) fn at(
        db: &'db dyn Db,
        file: SourceFile,
        root: &SyntaxNode,
        offset: TextSize,
    ) -> Self {
        let token = root.token_at_offset(offset).left_biased();
        let classes = token
            .iter()
            .flat_map(|t| t.parent_ancestors())
            .filter(|n| is_type_declaration(n.kind()))
            .filter_map(|n| source_type(db, file, &n))
            .collect();
        let through_super = token
            .into_iter()
            .flat_map(|t| std::iter::successors(Some(t), |t| t.prev_token()))
            .filter(|t| !t.kind().is_trivia())
            .take(3)
            .any(|t| t.text() == "super");
        Self {
            db,
            file,
            view: view_of(db, file),
            classes,
            package: file_package(db, file),
            through_super,
        }
    }

    pub(crate) fn member(
        &self,
        receiver: TypeId<'db>,
        owner: TypeId<'db>,
        member: &MemberDecl,
    ) -> bool {
        if owner != receiver
            && (!vlie_resolve::is_inherited_by(self.db, receiver, owner, member)
                || member.visibility == Visibility::Private
                || member.visibility == Visibility::PackagePrivate
                    && receiver.fqn(self.db).package != owner.fqn(self.db).package)
        {
            return false;
        }
        let instance = !member.modifiers.contains(Modifiers::STATIC)
            && !matches!(member.kind, MemberDeclKind::EnumConstant { .. });
        self.visible(owner, member.visibility, instance.then_some(receiver))
    }

    pub(crate) fn visible(
        &self,
        owner: TypeId<'db>,
        visibility: Visibility,
        receiver: Option<TypeId<'db>>,
    ) -> bool {
        let db = self.db;
        let here = self.file.file_id(db);
        let kotlin = self.file.language(db) != Language::Java;
        match visibility {
            Visibility::Public => true,
            // Class-file stubs encode Kotlin internal visibility as package
            // visibility. A dependency is outside the declaring module.
            Visibility::PackagePrivate => {
                owner.fqn(db).package == self.package
                    && !(kotlin && type_decl(db, self.view, owner).is_kotlin_class(db))
            }
            Visibility::Internal => {
                let DeclOrigin::Source(source) = owner.origin(db) else {
                    return false;
                };
                let module = |file| {
                    db.file_compilations()
                        .and_then(|fc| fc.compilation_of(db, file))
                        .map(|id| id.module)
                        .or_else(|| db.module_assignments().and_then(|a| a.module_of(db, file)))
                };
                module(source) == module(here)
            }
            Visibility::Private => {
                if !matches!(owner.origin(db), DeclOrigin::Source(f)
                    if vlie_salsa::same_declaring_file(db, f, here))
                {
                    return false;
                }
                if kotlin {
                    type_decl(db, self.view, owner).is_kotlin_file_facade(db)
                        || self.classes.contains(&owner)
                } else {
                    self.classes.last().is_some_and(|outer| {
                        outer.fqn(db).class_path.first() == owner.fqn(db).class_path.first()
                    })
                }
            }
            Visibility::Protected => {
                if owner.fqn(db).package == self.package && (!kotlin || !self.is_kotlin(owner)) {
                    return true;
                }
                // Outside the package a subclass may access an instance member
                // only on itself or a subtype, including through super (JLS 6.6.2).
                self.classes.iter().any(|&class| {
                    self.subtype(class, owner)
                        && (self.through_super || receiver.is_none_or(|r| self.subtype(r, class)))
                })
            }
        }
    }

    fn is_kotlin(&self, owner: TypeId<'db>) -> bool {
        match owner.origin(self.db) {
            DeclOrigin::Source(f) => self
                .db
                .lookup_file(f)
                .is_some_and(|file| file.language(self.db) != Language::Java),
            _ => type_decl(self.db, self.view, owner).is_kotlin_class(self.db),
        }
    }

    fn subtype(&self, ty: TypeId<'db>, base: TypeId<'db>) -> bool {
        ty == base || all_supertypes(self.db, self.view, ty).contains(&base)
    }
}
