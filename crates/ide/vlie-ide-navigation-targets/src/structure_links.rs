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
