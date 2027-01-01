// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Eager web addresses and lazy declaration links in source documentation.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_parse_queries::SyntaxToken;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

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
        db.unwind_if_revision_cancelled();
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
        if matches!(document, SyntaxDocument::File(_)) {
            links.extend(
                references(&token, document.language(db))
                    .into_iter()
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
/// ending at whitespace, a quote, the backslash of an escape sequence, or a
/// closing bracket or trailing punctuation that ends a sentence.
pub(super) fn urls(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    // One search for what both schemes start with, because a search for a
    // scheme the text doesn't hold reads the rest of it at each address.
    while let Some(at) = text[from..].find("http").map(|i| from + i) {
        let rest = &text[at..];
        let Some(scheme_len) = ["https://", "http://"]
            .into_iter()
            .find(|scheme| rest.starts_with(scheme))
            .map(str::len)
        else {
            from = at + "http".len();
            continue;
        };
        let mut end = rest
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '}' | '\\')
            })
            .unwrap_or(rest.len());
        while end > 0 && rest[..end].ends_with(['.', ',', ';', ':', ')', ']', '*']) {
            end -= 1;
        }
        if end > scheme_len {
            found.push((at, &rest[..end]));
        }
        from = at + end;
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
    if file.language(db) == vlie_core::Language::Java {
        let target = vlie_analysis::documentation::java_reference_at(db, file, range)?;
        return destination_of(db, file, target);
    }
    let reference = file
        .content(db)
        .get(usize::from(range.start())..usize::from(range.end()))?;
    let root = SyntaxDocument::File(file).root(db);
    let token = vlie_parse_queries::positioning::token_at_offset(&root, range.start()).right_biased()?;
    if token.kind() != SyntaxKind::DOC_COMMENT
        || !references(&token, file.language(db)).contains(&range)
    {
        return None;
    }
    resolve_reference(db, file, &token, reference)
}

/// Where a documentation reference in a source file leads.
pub fn resolve_reference(
    db: &dyn Db,
    file: SourceFile,
    doc: &SyntaxToken,
    reference: &str,
) -> Option<Destination> {
    let target =
        vlie_analysis::documentation::resolve_reference(db, file, doc, reference, accepts)?;
    destination_of(db, file, target)
}

fn destination_of(db: &dyn Db, file: SourceFile, target: DocTarget<'_>) -> Option<Destination> {
    match target {
        DocTarget::Symbol(symbol) => navigation::destination(db, Some(file.file_id(db)), &symbol),
        DocTarget::Local(target) => Some(Destination::Workspace(target)),
    }
}

/// Whether member `m` takes the parameter types `args` writes, or any when
/// none are written.
fn accepts(
    db: &dyn Db,
    decl: &vlie_declaration_index::TypeDecl,
    m: &vlie_declaration_types::MemberDecl,
    args: Option<&str>,
) -> bool {
    let Some(args) = args else { return true };
    let (vlie_declaration_types::MemberDeclKind::Method { params, .. }
    | vlie_declaration_types::MemberDeclKind::Constructor { params, .. }) = &m.kind
    else {
        return false;
    };
    let written = args.split(',').map(str::trim).filter(|s| !s.is_empty());
    if params.len() != written.clone().count() {
        return false;
    }
    let types = decl.member_param_type_refs(db, m.member_index);
    types.iter().zip(written).all(|(ty, expected)| {
        let actual = crate::type_text::type_ref_text(ty, false);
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
        let text = "class A { String s = \"\"\"\nhttp://x\n\"\"\"; /** {@link A} {@linkplain A#f()}\n@see A */ void f() {} }";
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
        file: vlie_core::FileId,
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
    fn javadoc_links_pick_the_overload_the_signature_names() {
        let text = "class J {\n  void take(int first) {}\n  void take(boolean second) {}\n  /** {@link #take(boolean)} {@link #take(int)} */\n  void g() {}\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let lines: Vec<usize> = document_links(db.db(), &SyntaxDocument::File(file))
            .into_iter()
            .filter_map(|(range, _)| document_link_destination(db.db(), file, range))
            .filter_map(|destination| match destination {
                Destination::Workspace(t) => {
                    Some(text[..t.focus_range.start().into()].matches('\n').count())
                }
                _ => None,
            })
            .collect();
        assert_eq!(lines, [2, 1]);
    }

    /// The references are the parsed ones: of `///` comments too, past type
    /// arguments, and never in code or for a parameter's name alone.
    #[test]
    fn javadoc_links_are_the_references_javac_reads() {
        let text = "class Box<T> {\n  void put(T item) {}\n  /// [the put][Box#put] and `[#put]`\n  /// {@link Box<T>#put}\n  int a;\n  /** {@code {@link #put}} {@link item} */\n  void g(int item) {}\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(targets(&db, file, text), ["put", "put", "<none item>"]);
    }

    /// javac reads a block tag only where it starts a line.
    #[test]
    fn a_block_tag_in_the_middle_of_a_line_links_nothing() {
        let text = "class A { /** {@link A} and @see A */ void f() {} }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(targets(&db, file, text), ["A"]);
    }

    #[test]
    fn javadoc_links_reach_anonymous_class_members() {
        let text = "class J {\n  Object o = new Object() {\n    void take() {}\n    /** {@link #take()} */\n    int q;\n  };\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(targets(&db, file, text), ["take"]);
    }

    #[test]
    fn kdoc_links_reach_parameters_members_and_top_level_callables() {
        let text = "package p\nimport q.imported\nfun top() {}\nopen class Base { fun inh() {} }\nclass K : Base() {\n  fun of() {}\n  class N {\n    /** [of] [inh] [top] [imported] [arg] [K.of] */\n    fun g(arg: Int) {}\n  }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.add_file_at(
            "Q.kt",
            "package q\nfun imported() {}\n",
            vlie_core::Language::Kotlin,
        );
        db.seal_workspace();
        assert_eq!(
            targets(&db, file, text),
            ["of", "inh", "top", "imported", "arg", "of"]
        );
    }

    #[test]
    fn urls_end_where_the_address_does() {
        use super::urls;
        let text = "// see https://example.com/a?b=1, and (http://x.org/p).";
        let found: Vec<&str> = urls(text).into_iter().map(|(_, u)| u).collect();
        assert_eq!(found, ["https://example.com/a?b=1", "http://x.org/p"]);
        assert!(urls("https://").is_empty());
        // An escape sequence of a string literal ends the address.
        let escaped: Vec<&str> = urls(r"at http://x.org/a\nor https://y.org\t")
            .into_iter()
            .map(|(_, u)| u)
            .collect();
        assert_eq!(escaped, ["http://x.org/a", "https://y.org"]);
        assert_eq!(urls("http http:/ httpshttp://a.b"), [(17, "http://a.b")]);
    }
}
