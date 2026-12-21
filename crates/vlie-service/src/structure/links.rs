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
    let token = root.token_at_offset(range.start()).right_biased()?;
    if token.kind() != SyntaxKind::DOC_COMMENT
        || !references(&token, file.language(db)).any(|r| r == range)
    {
        return None;
    }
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
    let (path, member) = if let Some(pair) = reference.split_once('#') {
        pair
    } else if let Some(id) = resolve(reference) {
        return navigation::destination(db, from, &DefKind::Type(id));
    } else {
        reference.rsplit_once('.').unwrap_or(("", reference))
    };
    let owner = if path.is_empty() {
        context
            .parent_ancestors()
            .find(|n| navigation::is_type_declaration(n.kind()))
            .and_then(|node| navigation::source_type(db, file, &node))
            .or_else(|| vlie_def::source_facade(db, file))?
    } else {
        resolve(path)?
    };
    let view = navigation::view_of(db, file);
    let decl = navigation::type_decl(db, view, owner);
    let (name, args) = member
        .split_once('(')
        .map_or((member, None), |(n, a)| (n, a.strip_suffix(')')));
    let named = decl.members_by_name(db, &Name::new(name));
    let found = named.iter().find(|m| {
        let Some(args) = args else { return true };
        let vlie_def::MemberDeclKind::Method { params, .. } = &m.kind else {
            return false;
        };
        let written = args.split(',').map(str::trim).filter(|s| !s.is_empty());
        if params.len() != written.clone().count() {
            return false;
        }
        let types = decl.member_param_type_refs(db, m.member_index);
        types.iter().zip(written).all(|(ty, expected)| {
            let actual = crate::hover::type_ref_text(ty, false);
            let simple = expected.rsplit('.').next().unwrap_or(expected);
            actual.split('<').next() == Some(simple)
        })
    })?;
    let symbol = crate::symbol::member_symbol(owner, found);
    navigation::destination(db, from, &crate::symbol::declared_symbol(db, view, &symbol))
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
}
