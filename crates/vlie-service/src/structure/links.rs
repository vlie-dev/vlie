// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Eager web addresses and lazy declaration links in source documentation.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_def::{Name, TypeRef};
use vlie_hir::DefKind;
use vlie_parser::SyntaxToken;
use vlie_salsa::{Db, SourceFile};

use crate::document::SyntaxDocument;
use crate::navigation::{self, Destination};
use vlie_salsa::TypeId;

/// Where a document link leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A web address.
    Url(SmolStr),
    /// A documentation reference resolved on demand in this file's scope.
    Declaration,
}

/// Web addresses and documentation references (REQ-9842, REQ-9843).
pub fn document_links(db: &dyn Db, document: &SyntaxDocument) -> Vec<(TextRange, LinkTarget)> {
    let root = document.root(db);
    let mut links = Vec::new();
    for token in root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
    {
        let carries_text = matches!(
            token.kind(),
            SyntaxKind::LINE_COMMENT
                | SyntaxKind::BLOCK_COMMENT
                | SyntaxKind::DOC_COMMENT
                | SyntaxKind::TEXT_BLOCK
                | SyntaxKind::STRING_LITERAL
                | SyntaxKind::STRING_TEMPLATE_PART
        );
        if !carries_text {
            continue;
        }
        let base = token.text_range().start();
        if token.kind() == SyntaxKind::DOC_COMMENT && matches!(document, SyntaxDocument::File(_)) {
            links.extend(
                references(&token, document.language(db))
                    .map(|range| (range, LinkTarget::Declaration)),
            );
        }
        for (start, url) in urls(token.text()) {
            let start = base + TextSize::from(start as u32);
            let range = TextRange::at(start, TextSize::from(url.len() as u32));
            links.push((range, LinkTarget::Url(url.into())));
        }
    }
    links.sort_by_key(|(range, _)| range.start());
    links
}

/// Every `http://` or `https://` address in `text`, with its byte offset,
/// ending at whitespace, a quote, or a closing bracket or trailing
/// punctuation that ends a sentence.
pub(super) fn urls(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some((at, scheme_len)) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| text[from..].find(scheme).map(|i| (from + i, scheme.len())))
        .min()
    {
        let rest = &text[at..];
        let mut end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '}'))
            .unwrap_or(rest.len());
        while end > 0 && rest[..end].ends_with(['.', ',', ';', ':', ')', ']', '*']) {
            end -= 1;
        }
        if end > scheme_len {
            found.push((at, &rest[..end]));
        }
        from = at + end.max(1);
    }
    found
}

fn references(token: &SyntaxToken, language: Language) -> impl Iterator<Item = TextRange> + '_ {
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
                &rest[..=rest.find(')')?]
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

/// Resolve only the requested doc link against the source file's imports,
/// enclosing types and compilation. Stale and malformed ranges name nothing.
pub fn document_link_destination(
    db: &dyn Db,
    file: SourceFile,
    range: TextRange,
) -> Option<Destination> {
    let reference = file
        .content(db)
        .get(usize::from(range.start())..usize::from(range.end()))?;
    let root = SyntaxDocument::File(file).root(db);
    let token = vlie_parser::positioning::token_at_offset(&root, range.start()).right_biased()?;
    if token.kind() != SyntaxKind::DOC_COMMENT
        || !references(&token, file.language(db)).any(|r| r == range)
    {
        return None;
    }
    resolve_reference(db, file, &token, reference)
}

/// Where the documentation reference `reference` of the doc comment `doc`
/// in `file` leads, read in the scope of the declaration `doc` documents.
pub(crate) fn resolve_reference(
    db: &dyn Db,
    file: SourceFile,
    doc: &SyntaxToken,
    reference: &str,
) -> Option<Destination> {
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
    let from = Some(file.file_id(db));
    let view = navigation::view_of(db, file);
    let scope = DocScope {
        db,
        file,
        view,
        context: &context,
        resolve: &resolve,
    };
    if let Some((path, member)) = reference.split_once('#') {
        return scope.member(path, member);
    }
    if !reference.contains(['.', '('])
        && let Some(target) = scope.parameter(reference)
    {
        return Some(Destination::Workspace(target));
    }
    if let Some(id) = resolve(reference) {
        return navigation::destination(db, from, &DefKind::Type(id));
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
            full_range: crate::structure::declaration_range(&parameter),
            focus_range: navigation::header_name(&parameter)?.text_range(),
        })
    }

    /// The member `member` of the type `path` names, or, with no path, of
    /// the types around the comment, their supertypes, then the Kotlin
    /// top-level functions and properties the file sees.
    fn member(&self, path: &str, member: &str) -> Option<Destination> {
        let (name, args) = member
            .split_once('(')
            .map_or((member, None), |(n, a)| (n, a.strip_suffix(')')));
        let from = Some(self.file.file_id(self.db));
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
                return navigation::destination(self.db, from, &symbol);
            }
        }
        let top_level = self.top_level(path, name)?;
        navigation::destination(self.db, from, &top_level)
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
            let found = named.iter().find(|m| accepts(self.db, &decl, m, args))?;
            Some(crate::symbol::member_symbol(candidate, found))
        };
        let symbol = if own_name {
            search(owner, vlie_def::CONSTRUCTOR_NAME)
        } else {
            std::iter::once(owner)
                .chain(crate::implementation::all_supertypes(
                    self.db, self.view, owner,
                ))
                .find_map(|candidate| search(candidate, name))
        }?;
        Some(crate::symbol::declared_symbol(self.db, self.view, &symbol))
    }

    /// A Kotlin top-level function or property named `name` in package
    /// `path` (when given), the file's package or one of its imports.
    fn top_level(&self, path: &str, name: &str) -> Option<DefKind<'db>> {
        let mut packages: Vec<SmolStr> = Vec::new();
        if path.is_empty() {
            packages.push(navigation::file_package(self.db, self.file));
            let tree = vlie_def::queries::item_tree(self.db, self.file);
            for import in tree.imports.iter() {
                match import {
                    vlie_def::ImportItem::Named { path, alias } => {
                        let last = alias.as_ref().or(path.last());
                        if last.is_some_and(|l| l.as_str() == name) && path.len() > 1 {
                            packages.push(join(&path[..path.len() - 1]));
                        }
                    }
                    vlie_def::ImportItem::Star { path } => packages.push(join(path)),
                    _ => {}
                }
            }
        } else {
            packages.push(path.into());
        }
        let from = self.file.file_id(self.db);
        packages.iter().find_map(|package| {
            vlie_def::source_package_members(self.db, from, package, name)
                .into_iter()
                .find_map(|top| {
                    let decl = navigation::type_decl(self.db, self.view, top.facade);
                    let named = decl.members_by_name(self.db, &Name::new(name));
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

/// Whether member `m` takes the parameter types `args` writes, or any when
/// none are written.
fn accepts(
    db: &dyn Db,
    decl: &vlie_def::TypeDecl,
    m: &vlie_def::MemberDecl,
    args: Option<&str>,
) -> bool {
    let Some(args) = args else { return true };
    let (vlie_def::MemberDeclKind::Method { params, .. }
    | vlie_def::MemberDeclKind::Constructor { params, .. }) = &m.kind
    else {
        return false;
    };
    let written = args.split(',').map(str::trim).filter(|s| !s.is_empty());
    if params.len() != written.clone().count() {
        return false;
    }
    let types = decl.member_param_type_refs(db, m.member_index);
    types.iter().zip(written).all(|(ty, expected)| {
        let actual = crate::render::type_ref_text(ty, false);
        let simple = expected.rsplit('.').next().unwrap_or(expected);
        actual.split('<').next() == Some(simple)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    #[test]
    fn text_blocks_and_doc_comments_have_distinct_links() {
        let text = "class A { String s = \"\"\"\nhttp://x\n\"\"\"; /** {@link A} {@linkplain A#f()} @see A */ void f() {} }";
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_java(text).0);
        db.seal_workspace();
        let links = document_links(db.db(), &file);
        let names: Vec<_> = links.iter().map(|(range, _)| &text[*range]).collect();
        assert_eq!(names, ["http://x", "A", "A#f()", "A"]);
        let SyntaxDocument::File(file) = file else {
            unreachable!()
        };
        for ((range, _), name) in links.iter().skip(1).zip(["A", "f", "A"]) {
            let Some(crate::Destination::Workspace(target)) =
                document_link_destination(db.db(), file, *range)
            else {
                panic!("no declaration for {:?}", &text[*range])
            };
            assert_eq!(&text[target.focus_range], name);
        }
        let text = "/** {@link #f()} */ class A { void f() {} }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let links = document_links(db.db(), &SyntaxDocument::File(file));
        let Some(Destination::Workspace(target)) =
            document_link_destination(db.db(), file, links[0].0)
        else {
            panic!("missing method")
        };
        assert_eq!(&text[target.focus_range], "f");

        let text = "/** See [K] */ class K";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let links = document_links(db.db(), &SyntaxDocument::File(file));
        assert_eq!(links.len(), 1);
        assert!(document_link_destination(db.db(), file, links[0].0).is_some());
    }

    /// The text each document link at `needle`-prefixed references leads to.
    fn targets(db: &vlie_salsa::TestDb, file: SourceFile, text: &str) -> Vec<String> {
        document_links(db.db(), &SyntaxDocument::File(file))
            .into_iter()
            .map(
                |(range, _)| match document_link_destination(db.db(), file, range) {
                    Some(Destination::Workspace(t)) => text_of(db, t.file, t.focus_range, text),
                    _ => format!("<none {}>", &text[range]),
                },
            )
            .collect()
    }

    fn text_of(
        db: &vlie_salsa::TestDb,
        file: vlie_common::FileId,
        range: TextRange,
        own: &str,
    ) -> String {
        let source = db
            .db()
            .lookup_file(file)
            .map(|f| f.content(db.db()).to_string());
        source.as_deref().unwrap_or(own)[range].to_owned()
    }

    #[test]
    fn javadoc_links_reach_constructors_inherited_and_outer_members() {
        let text = "class Base { void inh() {} }\nclass J extends Base {\n  J(int x) {}\n  static void of() {}\n  static class N {\n    /** {@link J#J(int)} {@link J#inh()} {@link #of()} */\n    void g() {}\n  }\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(targets(&db, file, text), ["J", "inh", "of"]);
    }

    #[test]
    fn kdoc_links_reach_parameters_members_and_top_level_callables() {
        let text = "package p\nimport q.imported\nfun top() {}\nopen class Base { fun inh() {} }\nclass K : Base() {\n  fun of() {}\n  class N {\n    /** [of] [inh] [top] [imported] [arg] [K.of] */\n    fun g(arg: Int) {}\n  }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.add_file_at(
            "Q.kt",
            "package q\nfun imported() {}\n",
            vlie_common::Language::Kotlin,
        );
        db.seal_workspace();
        assert_eq!(
            targets(&db, file, text),
            ["of", "inh", "top", "imported", "arg", "of"]
        );
    }
}
