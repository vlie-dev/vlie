// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_test_mocks::TestDb;
use {
    vlie_ide_symbol_queries::document::SyntaxDocument,
    vlie_ide_symbol_queries::structure::{FoldKind, folding_ranges},
};

#[test]
fn folding_covers_bodies_imports_and_comments() {
    for (language, imports, method) in [
        (
            Language::Java,
            "import a.B;\nimport a.C;",
            "void f() {\n    int x;\n  }",
        ),
        (
            Language::Kotlin,
            "import a.B\nimport a.C",
            "fun f() {\n    val x = 1\n  }",
        ),
    ] {
        let body = format!("{{\n  {method}\n}}");
        let text = format!(
            "{imports}\n// one\n// two\n/* multi\nline */\n\
             class A {body}\n// last\n// tail"
        );
        let mut db = TestDb::new();
        let file = SyntaxDocument::File(db.add_file_lang(&text, language).0);
        let folds = folding_ranges(db.db(), &file);
        let folded: Vec<_> = folds
            .iter()
            .map(|fold| (fold.kind, &text[fold.range]))
            .collect();
        assert_eq!(
            folded,
            [
                (FoldKind::Imports, imports),
                (FoldKind::Comment, "// one\n// two"),
                (FoldKind::Comment, "/* multi\nline */"),
                (FoldKind::Block, body.as_str()),
                (FoldKind::Block, &method[method.find('{').unwrap()..]),
                (FoldKind::Comment, "// last\n// tail"),
            ],
            "{language:?}"
        );
    }
}

/// BUG-0925: a `switch` body, a `when` body and a Kotlin lambda fold,
/// the lambda with its braces (REQ-8802).
#[test]
fn switches_whens_and_lambdas_fold() {
    let text = concat!(
        "class A {\n  int f(int x) {\n    switch (x) {\n",
        "      case 1:\n        return 1;\n    }\n    return 0;\n  }\n}\n"
    );
    let mut db = TestDb::new();
    let file = SyntaxDocument::File(db.add_java(text).0);
    let folded: Vec<&str> = folding_ranges(db.db(), &file)
        .iter()
        .map(|f| &text[f.range])
        .collect();
    assert_eq!(folded.len(), 3, "{folded:?}");
    assert!(
        folded.iter().any(|f| f.starts_with("{\n      case 1")),
        "{folded:?}"
    );

    let kotlin = concat!(
        "fun f(x: Int) = buildString {\n    when (x) {\n",
        "        1 -> append(\"one\")\n        else -> append(\"other\")\n    }\n}\n"
    );
    let mut db = TestDb::new();
    let file = SyntaxDocument::File(db.add_file_at("F.kt", kotlin, Language::Kotlin).0);
    let folded: Vec<&str> = folding_ranges(db.db(), &file)
        .iter()
        .map(|f| &kotlin[f.range])
        .collect();
    assert_eq!(folded.len(), 2, "{folded:?}");
    assert!(
        folded
            .iter()
            .any(|f| f.starts_with("{\n    when") && f.ends_with('}')),
        "{folded:?}"
    );
    assert!(
        folded.iter().any(|f| f.starts_with("{\n        1 ->")),
        "{folded:?}"
    );
}
