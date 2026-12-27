// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Eager web addresses and lazy declaration links in source documentation.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxToken;
use vlie_salsa::{Db, SourceFile};

use crate::document::SyntaxDocument;
use crate::navigation::{self, Destination};
use vlie_analysis::documentation::{DocTarget, references};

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

/// Where a documentation reference in a source file leads.
pub(crate) fn resolve_reference(
    db: &dyn Db,
    file: SourceFile,
    doc: &SyntaxToken,
    reference: &str,
) -> Option<Destination> {
    match vlie_analysis::documentation::resolve_reference(db, file, doc, reference, accepts)? {
        DocTarget::Symbol(symbol) => navigation::destination(db, Some(file.file_id(db)), &symbol),
        DocTarget::Parameter(target) => Some(Destination::Workspace(target)),
    }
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
