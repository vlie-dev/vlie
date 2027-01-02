// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests of `imports::header_end` and `imports/lines.rs` invariants.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_source_generation::formatting::ImportLayout;
use vlie_ide_source_generation::imports::{ImportBlock, header_end};
use vlie_parse_queries::{ParseMode, SyntaxNode};

fn parse_root(text: &str, language: Language) -> SyntaxNode {
    let parse = vlie_parse_queries::parse_text("", text, language, ParseMode::Full);
    SyntaxNode::new_root(parse.green().clone())
}

fn applied(text: &str, edit: Option<(TextRange, String)>) -> String {
    let Some((range, insert)) = edit else {
        return text.to_owned();
    };
    let mut out = text.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), &insert);
    out
}

#[test]
fn header_end_finds_kotlin_shebang_alone_and_with_code() {
    let shebang_only = "#!/usr/bin/env kotlin\n";
    let root = parse_root(shebang_only, Language::KotlinScript);
    assert_eq!(
        header_end(&root, shebang_only),
        Some(TextSize::of("#!/usr/bin/env kotlin"))
    );

    let shebang_and_code = "#!/usr/bin/env kotlin\nval x = 1\n";
    let root = parse_root(shebang_and_code, Language::KotlinScript);
    assert_eq!(
        header_end(&root, shebang_and_code),
        Some(TextSize::of("#!/usr/bin/env kotlin"))
    );

    let block = ImportBlock::from_text("script.kts", shebang_and_code, Language::KotlinScript);
    assert_eq!(
        applied(
            shebang_and_code,
            block.edit(
                shebang_and_code,
                &[],
                &["java.util.List".into()],
                ImportLayout::default()
            )
        ),
        "#!/usr/bin/env kotlin\n\nimport java.util.List\nval x = 1\n"
    );
}

#[test]
fn header_end_recognizes_multiline_spdx_line_comment_header_with_blank_line() {
    let java = "// SPDX-FileCopyrightText: 2027 Vlie Development Team\n\
                // SPDX-License-Identifier: Apache-2.0\n\n\
                class A {}\n";
    let root = parse_root(java, Language::Java);
    let expected = TextSize::of(
        "// SPDX-FileCopyrightText: 2027 Vlie Development Team\n// SPDX-License-Identifier: Apache-2.0",
    );
    assert_eq!(header_end(&root, java), Some(expected));

    let block = ImportBlock::from_text("A.java", java, Language::Java);
    assert_eq!(
        applied(
            java,
            block.edit(
                java,
                &[],
                &["java.util.List".into()],
                ImportLayout::default()
            )
        ),
        "// SPDX-FileCopyrightText: 2027 Vlie Development Team\n\
         // SPDX-License-Identifier: Apache-2.0\n\n\
         import java.util.List;\n\n\
         class A {}\n"
    );

    // Same in Kotlin with CRLF.
    let kt = "// SPDX-FileCopyrightText: 2027 Vlie Development Team\r\n\
              // SPDX-License-Identifier: Apache-2.0\r\n\r\n\
              class K\r\n";
    let root_kt = parse_root(kt, Language::Kotlin);
    let expected_kt = TextSize::of(
        "// SPDX-FileCopyrightText: 2027 Vlie Development Team\r\n// SPDX-License-Identifier: Apache-2.0",
    );
    assert_eq!(header_end(&root_kt, kt), Some(expected_kt));
}

#[test]
fn header_end_returns_none_for_line_comments_attached_directly_to_class() {
    let java = "// Comment line 1\n// Comment line 2\nclass A {}\n";
    let root = parse_root(java, Language::Java);
    assert_eq!(header_end(&root, java), None);

    let block = ImportBlock::from_text("A.java", java, Language::Java);
    assert_eq!(
        applied(
            java,
            block.edit(
                java,
                &[],
                &["java.util.List".into()],
                ImportLayout::default()
            )
        ),
        "import java.util.List;\n\n// Comment line 1\n// Comment line 2\nclass A {}\n"
    );

    let kt = "// Attached to K\n// Still attached\nclass K\n";
    let root_kt = parse_root(kt, Language::Kotlin);
    assert_eq!(header_end(&root_kt, kt), None);
}

#[test]
fn header_end_handles_block_comments_and_doc_comments_before_declarations() {
    // Doc comment immediately before class belongs to the class -> None.
    let doc_java = "/** Class doc. */\nclass A {}\n";
    assert_eq!(
        header_end(&parse_root(doc_java, Language::Java), doc_java),
        None
    );

    // Doc comment separated by blank line is still DOC_COMMENT -> None.
    let doc_spaced = "/** Class doc. */\n\nclass A {}\n";
    assert_eq!(
        header_end(&parse_root(doc_spaced, Language::Java), doc_spaced),
        None
    );

    // Line comment followed by doc comment with no blank line -> None.
    let line_then_doc = "// Note\n/** Doc */\nclass A {}\n";
    assert_eq!(
        header_end(&parse_root(line_then_doc, Language::Java), line_then_doc),
        None
    );

    // Non-doc block comment followed by blank line -> header end.
    let block_hdr = "/* License */\n\n/** Doc */\nclass A {}\n";
    assert_eq!(
        header_end(&parse_root(block_hdr, Language::Java), block_hdr),
        Some(TextSize::of("/* License */"))
    );

    // Non-doc block comment directly before class -> None.
    let block_attached = "/* About A */\nclass A {}\n";
    assert_eq!(
        header_end(&parse_root(block_attached, Language::Java), block_attached),
        None
    );

    // Mixed line + non-doc block comment followed by blank line.
    let mixed = "// Line 1\n/* Line 2 */\n\nclass A {}\n";
    assert_eq!(
        header_end(&parse_root(mixed, Language::Java), mixed),
        Some(TextSize::of("// Line 1\n/* Line 2 */"))
    );
}

#[test]
fn header_end_handles_comment_at_eof_and_empty_file() {
    let empty = "";
    assert_eq!(header_end(&parse_root(empty, Language::Java), empty), None);

    let only_line = "// lonely comment";
    assert_eq!(
        header_end(&parse_root(only_line, Language::Java), only_line),
        Some(TextSize::of(only_line))
    );

    let only_block = "/* lonely block */";
    assert_eq!(
        header_end(&parse_root(only_block, Language::Java), only_block),
        Some(TextSize::of(only_block))
    );

    let two_lines_eof = "// line 1\n// line 2\n";
    assert_eq!(
        header_end(&parse_root(two_lines_eof, Language::Java), two_lines_eof),
        Some(TextSize::of("// line 1\n// line 2"))
    );
}

#[test]
fn header_end_distinguishes_kotlin_file_annotations_from_declaration_annotations() {
    let file_anno = "@file:JvmName(\"Utils\")\n@file:Suppress(\"UNUSED\")\nclass K\n";
    let root = parse_root(file_anno, Language::Kotlin);
    assert_eq!(
        header_end(&root, file_anno),
        Some(TextSize::of(
            "@file:JvmName(\"Utils\")\n@file:Suppress(\"UNUSED\")"
        ))
    );

    // Non-@file annotation belongs to the class -> None.
    let class_anno = "@Suppress(\"UNUSED\")\nclass K\n";
    assert_eq!(
        header_end(&parse_root(class_anno, Language::Kotlin), class_anno),
        None
    );

    // Header comment before a class annotation stops at the header comment.
    let hdr_then_anno = "// License\n\n@Deprecated(\"old\")\nclass K\n";
    assert_eq!(
        header_end(&parse_root(hdr_then_anno, Language::Kotlin), hdr_then_anno),
        Some(TextSize::of("// License"))
    );

    // Shebang + header comment + @file annotation.
    let full = "#!/usr/bin/env kotlin\n// License\n\n@file:JvmName(\"S\")\n\nval x = 1\n";
    assert_eq!(
        header_end(&parse_root(full, Language::KotlinScript), full),
        Some(TextSize::of(
            "#!/usr/bin/env kotlin\n// License\n\n@file:JvmName(\"S\")"
        ))
    );
}

#[test]
fn import_sharing_line_with_code_deletes_only_the_statement() {
    let text = "import a.A; class X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(block.imports()[0].line, block.imports()[0].statement);
    assert_eq!(
        applied(text, block.edit(text, &[0], &[], ImportLayout::default())),
        " class X {}\n"
    );

    let after_pkg = "package p; import a.A;\nclass X {}\n";
    let block_pkg = ImportBlock::from_text("X.java", after_pkg, Language::Java);
    assert_eq!(
        block_pkg.imports()[0].line,
        block_pkg.imports()[0].statement
    );
    assert_eq!(
        applied(
            after_pkg,
            block_pkg.edit(after_pkg, &[0], &[], ImportLayout::default())
        ),
        "package p; class X {}\n"
    );
}

#[test]
fn import_on_last_line_without_trailing_newline() {
    let java = "import b.B;\nimport a.A;";
    let block = ImportBlock::from_text("X.java", java, Language::Java);
    assert_eq!(
        applied(java, block.organize(java, &[], ImportLayout::default())),
        "import a.A;\nimport b.B;"
    );
    assert_eq!(
        applied(java, block.edit(java, &[1], &[], ImportLayout::default())),
        "import b.B;\n"
    );
    assert_eq!(
        applied(
            java,
            block.edit(java, &[], &["c.C".into()], ImportLayout::default())
        ),
        "import b.B;\nimport a.A;\nimport c.C;"
    );

    let kt = "import b.B\nimport a.A";
    let block_kt = ImportBlock::from_text("X.kt", kt, Language::Kotlin);
    assert_eq!(
        applied(kt, block_kt.organize(kt, &[], ImportLayout::default())),
        "import a.A\nimport b.B"
    );
}

#[test]
fn indented_imports_keep_space_and_tab_indentation_across_edits() {
    let spaces = "    import b.B;\n    import d.D;\nclass X {}\n";
    let block_sp = ImportBlock::from_text("X.java", spaces, Language::Java);
    assert_eq!(
        applied(
            spaces,
            block_sp.edit(
                spaces,
                &[],
                &["a.A".into(), "c.C".into(), "e.E".into()],
                ImportLayout::default()
            )
        ),
        "    import a.A;\n    import b.B;\n    import c.C;\n    import d.D;\n    import e.E;\nclass X {}\n"
    );

    let tabs = "\timport d.D;\n\timport b.B;\n\timport static z.Z.z;\nclass X {}\n";
    let block_tab = ImportBlock::from_text("X.java", tabs, Language::Java);
    assert_eq!(
        applied(tabs, block_tab.organize(tabs, &[], ImportLayout::default())),
        "\timport b.B;\n\timport d.D;\n\n\timport static z.Z.z;\nclass X {}\n"
    );

    // Indented BeforeSection and AfterSection.
    let only_static = "\timport static z.Z.z;\nclass X {}\n";
    let block_st = ImportBlock::from_text("X.java", only_static, Language::Java);
    assert_eq!(
        applied(
            only_static,
            block_st.edit(only_static, &[], &["a.A".into()], ImportLayout::default())
        ),
        "\timport a.A;\n\n\timport static z.Z.z;\nclass X {}\n"
    );
}

#[test]
fn kotlin_semicolon_and_code_on_same_line_keeps_code_separated() {
    let text = "import b.B; val x = 1\n";
    let block = ImportBlock::from_text("X.kt", text, Language::Kotlin);
    assert_eq!(
        applied(
            text,
            block.edit(text, &[], &["c.C".into()], ImportLayout::default())
        ),
        "import b.B;\nimport c.C\n val x = 1\n"
    );

    let repath_text = "import a.A // note\nimport b.B; val x = 1\n";
    let block_rp = ImportBlock::from_text("X.kt", repath_text, Language::Kotlin);
    assert_eq!(
        applied(
            repath_text,
            block_rp.edit_repathing(
                repath_text,
                &[],
                &[],
                &[(0, "c.C".into())],
                ImportLayout::default()
            )
        ),
        "import b.B;\nimport c.C // note\n val x = 1\n"
    );
}

#[test]
fn multiple_inner_comments_in_repathed_import_follow_statement_in_order() {
    let text = "import a./* one */b./* two */C; // tail\nimport d.D;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(
        applied(
            text,
            block.edit_repathing(
                text,
                &[],
                &[],
                &[(0, "z.Z".into())],
                ImportLayout::default()
            )
        ),
        "import d.D;\nimport z.Z; /* one */ /* two */ // tail\nclass X {}\n"
    );
}

#[test]
fn extra_semicolons_between_imports_do_not_mark_block_interleaved() {
    let text = "import b.B;;\nimport a.A;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(
        applied(text, block.organize(text, &[], ImportLayout::default())),
        "import a.A;\nimport b.B;\nclass X {}\n"
    );
}

#[test]
fn crlf_is_preserved_for_all_edit_and_organize_operations() {
    let text = "package p;\r\n\r\nimport c.C;\r\nimport a.A;\r\n\r\nclass X {}\r\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let organized = applied(text, block.organize(text, &[], ImportLayout::default()));
    assert_eq!(
        organized,
        "package p;\r\n\r\nimport a.A;\r\nimport c.C;\r\n\r\nclass X {}\r\n"
    );
    assert!(!organized.replace("\r\n", "").contains('\n'));

    let added = applied(
        text,
        block.edit(
            text,
            &[0],
            &["b.B".into(), "d.D".into()],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        added,
        "package p;\r\n\r\nimport a.A;\r\nimport b.B;\r\nimport d.D;\r\n\r\nclass X {}\r\n"
    );
    assert!(!added.replace("\r\n", "").contains('\n'));
}
