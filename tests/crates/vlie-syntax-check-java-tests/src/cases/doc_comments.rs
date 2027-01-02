// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{FileId, Language, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_parser_java::parse_java_raw;
use vlie_syntax::analysis::{ParentMap, run_checks};
use vlie_syntax::parser::{ParseMode, SyntaxNode};
use vlie_syntax_check_java::all_checks;
use vlie_syntax_kind::SyntaxKind;

fn assert_dangling(source: &str, expected: &[&str]) {
    let diagnostics = super::check(
        source,
        "JDanglingDocComment",
        DiagnosticKind::DanglingDocComment,
        TargetVersions::default(),
    );
    let actual: Vec<_> = diagnostics.iter().map(|d| &source[d.range]).collect();
    assert_eq!(actual, expected, "{source}");
}

#[test]
fn enum_comment_queue_depends_on_annotation_and_name_position() {
    assert_dangling("enum E { A /** discarded */, B }", &[]);
    assert_dangling(
        "enum E { @Deprecated A /** saved */, B }",
        &["/** saved */"],
    );
    assert_dangling("enum E { /** old */ /** current */ A, B }", &["/** old */"]);
    assert_dangling("enum E { /** current */ A, B }", &[]);
}

#[test]
fn foreach_saves_inside_its_header_and_drops_before_the_keyword() {
    assert_dangling(
        "class A { void m(int[] a) { for (int x /** saved */ : a) {} } }",
        &["/** saved */"],
    );
    assert_dangling(
        "class A { void m(int[] a) { /** discarded */ for (int x : a) {} } }",
        &[],
    );
}

#[test]
fn switch_statement_groups_drop_after_empty_and_nonempty_groups() {
    let source = concat!(
        "class A { void m(int n) { switch (n) { ",
        "case 1: /** after empty */ case 2: int a=1; ",
        "/** after statement */ case 3: int /** in header */ b=2; } } }"
    );
    assert_dangling(source, &["/** in header */"]);
    assert_dangling(
        "class A { void m(int n) { switch (n) { case 1: /** primary */ int b=2; } } }",
        &[],
    );
}

#[test]
fn initializer_and_anonymous_body_drop_the_pending_queue() {
    assert_dangling("class A { /** discarded */ { int x=0; } }", &[]);
    assert_dangling(
        "class A { Object x = new Object() /** discarded */ {}; int y; }",
        &[],
    );
    assert_dangling(
        "class A { Object x = new Object() /** saved */; int y; }",
        &["/** saved */"],
    );
}

#[test]
fn only_a_single_markdown_line_at_file_start_is_a_shebang() {
    assert_dangling("/// skipped\n/** primary */ class A {}", &[]);
    assert_dangling(
        "/// first\n/// second\n/** primary */ class A {}",
        &["/// first"],
    );
    assert_dangling("\n/// saved\n/** primary */ class A {}", &["/// saved"]);
    assert_dangling("/// skipped\n\n/// primary\nclass A {}", &[]);
}

#[test]
fn empty_doc_comment_does_not_hide_the_next_declaration() {
    let source = "class A { /**/ int a; /** &! */ int b; /** &amp; */ int c; }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    let owner = all_checks()
        .iter()
        .find(|check| check.name() == "JavaDocCommentSyntax")
        .expect("registered documentation syntax check");
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Java,
        std::slice::from_ref(owner),
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DocBadEntity);
    assert_eq!(&source[diagnostics[0].range], "&");
}

#[test]
fn overlapping_recovered_declarations_report_a_shared_comment_once() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::SOURCE_FILE));
    builder.start_node(raw(SyntaxKind::FIELD_DECL));
    builder.start_node(raw(SyntaxKind::FIELD_DECL));
    builder.token(raw(SyntaxKind::DOC_COMMENT), "/** &! */");
    builder.token(raw(SyntaxKind::IDENT), "x");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let owner = all_checks()
        .iter()
        .find(|check| check.name() == "JavaDocCommentSyntax")
        .expect("registered documentation syntax check");
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Java,
        std::slice::from_ref(owner),
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DocBadEntity);
    assert_eq!(&root.text().to_string()[diagnostics[0].range], "&");
}

#[test]
fn documentation_checks_require_a_file_root_for_direct_visits() {
    let source = "class A { /** old */ /** &! */ int a; }";
    let root = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    let declaration = root
        .children()
        .find(|node| node.kind() == SyntaxKind::CLASS_DECL)
        .expect("class declaration");
    let parents = ParentMap::build(&root);
    for (name, kind) in [
        ("JDanglingDocComment", DiagnosticKind::DanglingDocComment),
        ("JavaDocCommentSyntax", DiagnosticKind::DocBadEntity),
    ] {
        let owner = all_checks()
            .iter()
            .find(|check| check.name() == name)
            .unwrap();
        let mut diagnostics = Vec::new();
        owner.visit(
            &declaration,
            &parents,
            FileId::new(0),
            Language::Java,
            &mut diagnostics,
        );
        assert!(diagnostics.is_empty(), "{name}: {source}: {diagnostics:?}");
        owner.visit(
            &root,
            &parents,
            FileId::new(0),
            Language::Java,
            &mut diagnostics,
        );
        assert_eq!(diagnostics.len(), 1, "{name}: {source}: {diagnostics:?}");
        assert_eq!(diagnostics[0].kind, kind, "{name}: {source}");
    }
}

#[test]
fn empty_recovery_nodes_do_not_consume_the_comment_queue() {
    let source = "/** old */ /** primary */ class A {}";
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let parsed = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
    let mut children = Vec::new();
    for kind in [
        SyntaxKind::CLASS_DECL,
        SyntaxKind::METHOD_DECL,
        SyntaxKind::ENUM_CONSTANT,
        SyntaxKind::DECLARATOR,
        SyntaxKind::FOR_EACH_STMT,
        SyntaxKind::LOCAL_VAR_DECL,
        SyntaxKind::BLOCK,
        SyntaxKind::SWITCH_CASE,
        SyntaxKind::CLASS_BODY,
    ] {
        children.push(rowan::NodeOrToken::Node(rowan::GreenNode::new(
            raw(kind),
            [],
        )));
    }
    children.extend(parsed.children_with_tokens().map(|element| match element {
        rowan::NodeOrToken::Node(node) => rowan::NodeOrToken::Node(node.green().to_owned()),
        rowan::NodeOrToken::Token(token) => rowan::NodeOrToken::Token(token.green().to_owned()),
    }));
    let root = SyntaxNode::new_root(rowan::GreenNode::new(
        raw(SyntaxKind::SOURCE_FILE),
        children,
    ));
    let owner = all_checks()
        .iter()
        .find(|check| check.name() == "JDanglingDocComment")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Java,
        std::slice::from_ref(owner),
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::DanglingDocComment);
    assert_eq!(&source[diagnostics[0].range], "/** old */");
}
