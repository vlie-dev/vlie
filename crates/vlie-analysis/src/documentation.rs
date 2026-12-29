// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution of documentation declaration links in source files (SPC-0282).

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_def::{Name, TypeRef};
use vlie_hir::DefKind;
use vlie_parser::SyntaxToken;
use vlie_salsa::{Db, SourceFile, TypeId};

use crate::navigation;

/// A resolved documentation target, in its declaration view.
pub enum DocTarget<'db> {
    /// A declaration with a semantic symbol.
    Symbol(DefKind<'db>),
    /// A value parameter of the documented declaration.
    Parameter(navigation::NavTarget),
}

/// Tests a member's signature against an optional written parameter list.
pub type SignatureMatch =
    fn(&dyn Db, &vlie_def::TypeDecl, &vlie_def::MemberDecl, Option<&str>) -> bool;

/// Ranges of declaration links in a documentation comment.
pub fn references(token: &SyntaxToken, language: Language) -> impl Iterator<Item = TextRange> + '_ {
    let text = token.text();
    let marker = if language == Language::Java { '@' } else { '[' };
    text.match_indices(marker).filter_map(move |(at, _)| {
        let rest = &text[at + 1..];
        let (name, start) = if marker == '[' {
            let (name, tail) = rest.split_once(']')?;
            if tail.starts_with(['[', '(']) {
                return None;
            }
            (name, at + 1)
        } else {
            let (tag, rest) = rest.split_at(rest.find(char::is_whitespace)?);
            if !(tag == "see" || (matches!(tag, "link" | "linkplain") && text[..at].ends_with('{')))
            {
                return None;
            }
            let rest = rest.trim_start();
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '}' | '(' | '*'))
                .unwrap_or(rest.len());
            let name = if rest[end..].starts_with('(') {
                let close = rest[end..].find(')')?;
                &rest[..=end + close]
            } else {
                &rest[..end]
            };
            (name, text.len() - rest.len())
        };
        let path = name.split('(').next()?;
        if path.is_empty()
            || !path
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '#' | '$' | '_' | '`'))
        {
            return None;
        }
        Some(TextRange::at(
            token.text_range().start() + TextSize::try_from(start).ok()?,
            TextSize::of(name),
        ))
    })
}

/// Where the documentation reference `reference` of the doc comment `doc`
/// in `file` leads, read in the scope of the declaration `doc` documents.
pub fn resolve_reference<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    doc: &SyntaxToken,
    reference: &str,
    accepts: SignatureMatch,
) -> Option<DocTarget<'db>> {
    let token = doc.clone();
    let imports = vlie_resolve::file_import_map(db, file);
    let context = std::iter::successors(token.next_token(), SyntaxToken::next_token)
        .find(|t| !t.kind().is_trivia())
        .unwrap_or(token);
    let enclosing = navigation::enclosing_class_path(&context);
    let resolve = |path: &str| {
        let mut parts = path.split('.');
        let name = Name::new(parts.next_back()?);
        let ty = TypeRef::Named {
            name,
            qualifier: parts.map(Name::new).collect(),
            type_args: Box::new([]),
            qualifier_args: Box::new([]),
            nullable: vlie_types::Nullability::NotNull,
        };
        vlie_resolve::resolve_type_ref_to_id_in_class_scope(db, &imports, &ty, &enclosing)
    };
    let view = navigation::view_of(db, file);
    let scope = DocScope {
        db,
        file,
        view,
        context: &context,
        resolve: &resolve,
        accepts,
    };
    if let Some((path, member)) = reference.split_once('#') {
        return scope.member(path, member);
    }
    if !reference.contains(['.', '('])
        && let Some(target) = scope.parameter(reference)
    {
        return Some(DocTarget::Parameter(target));
    }
    if let Some(id) = resolve(reference) {
        return Some(DocTarget::Symbol(DefKind::Type(id)));
    }
    let (path, member) = reference.rsplit_once('.').unwrap_or(("", reference));
    scope.member(path, member)
}

/// Where a documentation reference is read: the file, the declaration the
/// comment documents and how its type names resolve.
struct DocScope<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    view: vlie_def::ClassViewKey<'db>,
    context: &'a SyntaxToken,
    resolve: &'a dyn Fn(&str) -> Option<TypeId<'db>>,
    accepts: SignatureMatch,
}

impl<'db> DocScope<'_, 'db> {
    /// The parameter of the documented declaration that `name` names.
    fn parameter(&self, name: &str) -> Option<navigation::NavTarget> {
        let declaration = self.context.parent_ancestors().find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::METHOD_DECL
                    | SyntaxKind::CONSTRUCTOR_DECL
                    | SyntaxKind::KT_FUN_DECL
                    | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
                    | SyntaxKind::KT_CLASS_DECL
                    | SyntaxKind::RECORD_DECL
            )
        })?;
        let parameter = declaration
            .descendants()
            .filter(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::PARAM
                        | SyntaxKind::KT_PARAM
                        | SyntaxKind::KT_CLASS_PARAM
                        | SyntaxKind::RECORD_COMPONENT
                )
            })
            .find(|n| {
                navigation::header_name(n).is_some_and(|t| t.text() == name)
                    && !n.ancestors().take_while(|a| a != &declaration).any(|a| {
                        matches!(
                            a.kind(),
                            SyntaxKind::BLOCK
                                | SyntaxKind::KT_BLOCK
                                | SyntaxKind::CLASS_BODY
                                | SyntaxKind::KT_CLASS_BODY
                                | SyntaxKind::LAMBDA_EXPR
                                | SyntaxKind::KT_LAMBDA_EXPR
                        )
                    })
            })?;
        Some(navigation::NavTarget {
            file: self.file.file_id(self.db),
            full_range: navigation::declaration_range(&parameter),
            focus_range: navigation::header_name(&parameter)?.text_range(),
        })
    }

    /// The member `member` of the type `path` names, or, with no path, of
    /// the types around the comment, their supertypes, then the Kotlin
    /// top-level functions and properties the file sees.
    fn member(&self, path: &str, member: &str) -> Option<DocTarget<'db>> {
        let (name, args) = member
            .split_once('(')
            .map_or((member, None), |(n, a)| (n, a.strip_suffix(')')));
        let owners: Vec<TypeId<'db>> = if path.is_empty() {
            self.context
                .parent_ancestors()
                .filter(|n| navigation::is_type_declaration(n.kind()))
                .filter_map(|n| navigation::source_type(self.db, self.file, &n))
                .collect()
        } else {
            (self.resolve)(path).into_iter().collect()
        };
        for owner in &owners {
            if let Some(symbol) = self.member_of(*owner, name, args) {
                return Some(DocTarget::Symbol(symbol));
            }
        }
        self.top_level(path, name).map(DocTarget::Symbol)
    }

    /// `name` among the members of `owner` and of its supertypes, or its
    /// constructor when `name` is the type's own name.
    fn member_of(
        &self,
        owner: TypeId<'db>,
        name: &str,
        args: Option<&str>,
    ) -> Option<DefKind<'db>> {
        let own_name = owner
            .fqn(self.db)
            .class_path
            .last()
            .is_some_and(|simple| simple.as_str() == name);
        let search = |candidate: TypeId<'db>, name: &str| {
            let decl = navigation::type_decl(self.db, self.view, candidate);
            let named = decl.members_by_name(self.db, &Name::new(name));
            let found = named
                .iter()
                .find(|m| (self.accepts)(self.db, &decl, m, args))?;
            Some(crate::symbol::member_symbol(candidate, found))
        };
        let symbol = if own_name {
            search(owner, vlie_def::CONSTRUCTOR_NAME)
        } else {
            std::iter::once(owner)
                .chain(crate::reference_types::all_supertypes(
                    self.db, self.view, owner,
                ))
                .find_map(|candidate| search(candidate, name))
        }?;
        Some(crate::symbol::declared_symbol(self.db, self.view, &symbol))
    }

    /// A Kotlin top-level function or property named `name` in package
    /// `path` (when given), the file's package or one of its imports.
    fn top_level(&self, path: &str, name: &str) -> Option<DefKind<'db>> {
        let mut candidates: Vec<(SmolStr, SmolStr)> = Vec::new();
        if path.is_empty() {
            candidates.push((navigation::file_package(self.db, self.file), name.into()));
            let tree = vlie_def::queries::item_tree(self.db, self.file);
            for import in tree.imports.iter() {
                match import {
                    vlie_def::ImportItem::Named { path, alias } => {
                        let last = alias.as_ref().or(path.last());
                        if last.is_some_and(|l| l.as_str() == name)
                            && let Some((declared, qualifier)) = path.split_last()
                            && !qualifier.is_empty()
                        {
                            candidates.push((join(qualifier), declared.as_str().into()));
                        }
                    }
                    vlie_def::ImportItem::Star { path } => {
                        candidates.push((join(path), name.into()));
                    }
                    _ => {}
                }
            }
        } else {
            candidates.push((path.into(), name.into()));
        }
        let from = self.file.file_id(self.db);
        candidates.iter().find_map(|(package, target_name)| {
            vlie_def::source_package_members(self.db, from, package, target_name)
                .into_iter()
                .find_map(|top| {
                    let decl = navigation::type_decl(self.db, self.view, top.facade);
                    let named = decl.members_by_name(self.db, &Name::new(target_name.as_str()));
                    let found = named.iter().find(|m| m.member_index == top.item_index)?;
                    let symbol = crate::symbol::member_symbol(top.facade, found);
                    Some(crate::symbol::declared_symbol(self.db, self.view, &symbol))
                })
        })
    }
}

fn join(names: &[Name]) -> SmolStr {
    names
        .iter()
        .map(|n| n.as_str())
        .collect::<Vec<_>>()
        .join(".")
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn malformed_javadoc_link_with_early_close_paren_yields_no_reference() {
        let (db, file) = TestDb::single_java("/** {@link foo)bar(int)} */\nclass A {}\n");
        let root = vlie_parser::queries::full_cst(db.db(), file).cst();
        let comment = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.text().contains("@link"))
            .expect("Javadoc comment");
        let refs: Vec<_> = references(&comment, Language::Java).collect();
        assert!(refs.is_empty());
    }

    #[test]
    fn kdoc_resolves_aliased_top_level_import() {
        let mut db = TestDb::new();
        db.add_kotlin("package lib\nfun helper() = 1\n");
        let (file, _) = db.add_kotlin(
            "package app\nimport lib.helper as h\n/** Calls [h]. */\nfun use() = h()\n",
        );
        db.seal_workspace();
        let root = vlie_parser::queries::full_cst(db.db(), file).cst();
        let comment = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.text().contains("[h]"))
            .expect("KDoc comment");
        let refs: Vec<_> = references(&comment, Language::Kotlin).collect();
        let text = file.content(db.db());
        let h_ref = refs
            .iter()
            .map(|r| &text[*r])
            .find(|r| *r == "h")
            .expect("[h] reference");
        let resolved = resolve_reference(db.db(), file, &comment, h_ref, |_, _, _, _| true);
        assert!(
            matches!(resolved, Some(DocTarget::Symbol(DefKind::Function(_)))),
            "expected aliased top-level function"
        );
    }
}
