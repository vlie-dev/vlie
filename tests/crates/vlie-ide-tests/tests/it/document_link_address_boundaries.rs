// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[test]
fn urls_end_where_the_address_does() {
    use vlie_ide_navigation_targets::structure_links::{LinkTarget, document_links};
    use vlie_ide_symbol_queries::document::SyntaxDocument;
    use vlie_test_mocks::TestDb;
    let urls = |text: &str| {
        let source = format!("// {text}\nclass A {{}}");
        let (db, file) = TestDb::single_java(&source);
        document_links(db.db(), &SyntaxDocument::File(file))
            .into_iter()
            .filter_map(|(range, target)| match target {
                LinkTarget::Url(url) => Some((usize::from(range.start()) - 3, url.to_string())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let text = "// see https://example.com/a?b=1, and (http://x.org/p).";
    let found: Vec<String> = urls(text).into_iter().map(|(_, u)| u).collect();
    assert_eq!(found, ["https://example.com/a?b=1", "http://x.org/p"]);
    assert!(urls("https://").is_empty());
    // An escape sequence of a string literal ends the address.
    let escaped: Vec<String> = urls(r"at http://x.org/a\nor https://y.org\t")
        .into_iter()
        .map(|(_, u)| u)
        .collect();
    assert_eq!(escaped, ["http://x.org/a", "https://y.org"]);
    assert_eq!(
        urls("http http:/ httpshttp://a.b"),
        [(17, "http://a.b".to_owned())]
    );
}
