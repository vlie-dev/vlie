// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `RefactoringTransaction::splice` and `create` (`REQ-8359`, `REQ-1442`):
//! what a splice changes comes out formatted, and nothing else changes.

use vlie_core::{JavaVersion, Language};
use vlie_ide_edit::formatting::{FormatOptions, IndentStyle};
use vlie_ide_edit::transaction::{Layout, RefactoringTransaction, Splice, TransactionError, apply};
use vlie_parse_queries::ast::java::make as java;
use vlie_parse_queries::ast::kotlin::make as kotlin;
use vlie_parse_queries::{AstNode, SyntaxElement, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::TestDb;

/// The first node of `kind` spelled `text`.
fn node(root: &SyntaxNode, kind: SyntaxKind, text: &str) -> SyntaxNode {
    root.descendants()
        .find(|node| node.kind() == kind && node.text().to_string().trim().ends_with(text))
        .unwrap_or_else(|| panic!("no {kind:?} {text:?} in {root:#?}"))
}

fn anchor(root: &SyntaxNode, kind: SyntaxKind, text: &str) -> SyntaxElement {
    node(root, kind, text).into()
}

/// `text` after the splices `build` picks in its tree, which the formatter
/// must have laid out. A second run gives the same edits (REQ-1441).
fn spliced_with(
    text: &str,
    language: Language,
    options: &FormatOptions,
    build: impl Fn(&SyntaxNode) -> Vec<Splice>,
) -> String {
    let mut db = TestDb::new();
    let (source, id) = db.add_file_lang(text, language);
    let parse = vlie_parse_queries::queries::full_cst(db.db(), source);
    let root = SyntaxNode::new_root(parse.green().clone());
    let run = || {
        let mut tx = RefactoringTransaction::new("splice");
        let layout = tx
            .splice(db.db(), id, &build(&root), options)
            .expect("valid test input");
        assert_eq!(layout, Layout::Formatted, "{text}");
        tx.validate(db.db()).expect("valid test input")
    };
    let tx = run();
    assert_eq!(tx, run());
    tx.file_edits
        .first()
        .map_or_else(|| text.to_owned(), |file| apply(text, &file.edits))
}

fn spliced(text: &str, language: Language, build: impl Fn(&SyntaxNode) -> Vec<Splice>) -> String {
    spliced_with(text, language, &FormatOptions::default(), build)
}

fn assert_formatted(text: &str, language: Language) {
    let printed = vlie_formatter::format_source(text, language, &FormatOptions::default())
        .expect("valid test input");
    assert_eq!(printed.code, text);
}

fn java_name(text: &str) -> java::Identifier {
    java::Identifier::new(text, JavaVersion(21), java::NameContext::Ordinary)
        .expect("valid test input")
}

/// `text(a, b)` as a Java expression statement's call, from a parsed file.
fn java_node(source: &str, kind: SyntaxKind) -> SyntaxNode {
    let root = vlie_parse_queries::parse_text(
        "N.java",
        source,
        Language::Java,
        vlie_parse_queries::ParseMode::Full,
    )
    .cst();
    root.descendants()
        .find(|node| node.kind() == kind)
        .expect("valid test input")
}

fn kotlin_name(text: &str) -> kotlin::Identifier {
    text.parse().expect("valid test input")
}

fn kotlin_expr(text: &str) -> SyntaxNode {
    kotlin::name_expr(&kotlin_name(text)).syntax().clone()
}

fn kotlin_property(name: &str, value: &str) -> SyntaxNode {
    let value = kotlin::name_expr(&kotlin_name(value));
    let value = vlie_parse_queries::ast::kotlin::KtExpr::cast(value.syntax().clone())
        .expect("valid test input");
    kotlin::property(kotlin::Binding::Val, &kotlin_name(name), None, Some(&value))
        .syntax()
        .clone()
}

const JAVA: &str = "class A {
  int   badly ;

    void run(int x) {
        // about a
        int a = x; // trailing a
        use(a);

        done();
    }
}
";

#[test]
fn java_replace_keeps_every_other_byte() {
    let out = spliced(JAVA, Language::Java, |root| {
        let old = node(root, SyntaxKind::NAME_EXPR, "x");
        let sum = java_node("class N { int n = y+1; }", SyntaxKind::BINARY_EXPR);
        vec![Splice::Replace(old, sum)]
    });
    assert_eq!(out, JAVA.replace("int a = x;", "int a = y + 1;"));
}

#[test]
fn java_statements_are_inserted_and_deleted_formatted() {
    let ret = java::return_statement(None).syntax().clone();
    let before = spliced(JAVA, Language::Java, |root| {
        let at = anchor(root, SyntaxKind::LOCAL_VAR_DECL, "int a = x;");
        vec![Splice::InsertBefore(at, ret.clone())]
    });
    assert_eq!(
        before,
        JAVA.replace("// about a", "return;\n        // about a")
    );

    let after = spliced(JAVA, Language::Java, |root| {
        let at = anchor(root, SyntaxKind::LOCAL_VAR_DECL, "int a = x;");
        vec![Splice::InsertAfter(at, ret.clone())]
    });
    assert_eq!(
        after,
        JAVA.replace("// trailing a", "// trailing a\n        return;")
    );

    let last = spliced(JAVA, Language::Java, |root| {
        let at = anchor(root, SyntaxKind::EXPR_STMT, "done();");
        vec![Splice::InsertAfter(at, ret.clone())]
    });
    assert_eq!(last, JAVA.replace("done();", "done();\n        return;"));

    let deleted = spliced(JAVA, Language::Java, |root| {
        vec![Splice::Delete(node(root, SyntaxKind::EXPR_STMT, "use(a);"))]
    });
    assert_eq!(deleted, JAVA.replace("        use(a);\n\n", "\n"));
}

#[test]
fn java_members_keep_the_file_formatted() {
    let text = "class A {\n    void a() {}\n\n    void b() {}\n}\n";
    let method = java::method(&java::Method {
        modifiers: &[java::Modifier::Private],
        type_parameters: &[],
        result: java::MethodResult::Void,
        name: &java_name("made"),
        parameters: &[],
        throws: &[],
        body: Some(&java::block(&[
            vlie_parse_queries::ast::java::Stmt::ReturnStmt(java::return_statement(None)),
        ])),
    });
    let out = spliced(text, Language::Java, |root| {
        let at = anchor(root, SyntaxKind::METHOD_DECL, "void a() {}");
        vec![Splice::InsertAfter(at, method.syntax().clone())]
    });
    assert_eq!(
        out,
        text.replace(
            "void a() {}",
            "void a() {}\n    private void made() {\n        return;\n    }"
        )
    );
    assert_formatted(&out, Language::Java);

    let out = spliced(text, Language::Java, |root| {
        vec![Splice::Delete(node(
            root,
            SyntaxKind::METHOD_DECL,
            "void b() {}",
        ))]
    });
    assert_eq!(out, "class A {\n    void a() {}\n}\n");
    assert_formatted(&out, Language::Java);
}

#[test]
fn a_member_reused_from_the_file_moves_formatted() {
    let text =
        "class A {\n    void a() {}\n\n    /** B. */\n    void b() {}\n\n    void c() {}\n}\n";
    let out = spliced(text, Language::Java, |root| {
        let moved = node(root, SyntaxKind::METHOD_DECL, "void c() {}");
        let at = anchor(root, SyntaxKind::METHOD_DECL, "void b() {}");
        vec![
            Splice::InsertBefore(at, moved.clone()),
            Splice::Delete(moved),
        ]
    });
    assert_eq!(
        out,
        "class A {\n    void a() {}\n\n    void c() {}\n    /** B. */\n    void b() {}\n}\n"
    );
    assert_formatted(&out, Language::Java);
}

#[test]
fn java_list_splices_carry_their_commas() {
    let text = "class A { void f(int a, int b, int c) { f(a, b, c); } }";
    let param = java::parameter(
        &[],
        &vlie_parse_queries::ast::java::Type::PrimitiveType(java::primitive_type(
            java::Primitive::Int,
        )),
        &java_name("z"),
    );
    let first = |root: &SyntaxNode| node(root, SyntaxKind::PARAM, "int a");
    let out = spliced(text, Language::Java, |root| {
        vec![Splice::InsertBefore(
            first(root).into(),
            param.syntax().clone(),
        )]
    });
    assert_eq!(out, text.replace("int a", "int z, int a"));
    let out = spliced(text, Language::Java, |root| {
        let last = anchor(root, SyntaxKind::PARAM, "int c");
        vec![Splice::InsertAfter(last, param.syntax().clone())]
    });
    assert_eq!(out, text.replace("int c", "int c, int z"));

    for (deleted, expected) in [
        (&["a"][..], "f(b, c)"),
        (&["b"][..], "f(a, c)"),
        (&["c"][..], "f(a, b)"),
        (&["b", "c"][..], "f(a)"),
        (&["a", "b", "c"][..], "f()"),
    ] {
        let out = spliced(text, Language::Java, |root| {
            let call = node(root, SyntaxKind::ARG_LIST, "(a, b, c)");
            deleted
                .iter()
                .map(|name| Splice::Delete(node(&call, SyntaxKind::NAME_EXPR, name)))
                .collect()
        });
        assert_eq!(out, text.replace("f(a, b, c)", expected), "{deleted:?}");
    }
}

const KOTLIN: &str = "class A {
  val   badly=1

    fun run(x: Int) {
        // about a
        val a = x // trailing a
        use(a)
    }
}
";

#[test]
fn kotlin_replace_insert_and_delete_keep_every_other_byte() {
    let out = spliced(KOTLIN, Language::Kotlin, |root| {
        let old = node(root, SyntaxKind::KT_NAME_EXPR, "x");
        vec![Splice::Replace(old, kotlin_expr("other"))]
    });
    assert_eq!(out, KOTLIN.replace("val a = x", "val a = other"));

    let out = spliced(KOTLIN, Language::Kotlin, |root| {
        let at = anchor(root, SyntaxKind::KT_PROPERTY_DECL, "val a = x");
        vec![Splice::InsertBefore(at, kotlin_property("b", "x"))]
    });
    assert_eq!(
        out,
        KOTLIN.replace("// about a", "val b = x\n        // about a")
    );

    let out = spliced(KOTLIN, Language::Kotlin, |root| {
        let at = anchor(root, SyntaxKind::KT_PROPERTY_DECL, "val a = x");
        vec![Splice::InsertAfter(at, kotlin_property("b", "a"))]
    });
    assert_eq!(
        out,
        KOTLIN.replace("// trailing a", "// trailing a\n        val b = a")
    );

    let out = spliced(KOTLIN, Language::Kotlin, |root| {
        vec![Splice::Delete(node(
            root,
            SyntaxKind::KT_PROPERTY_DECL,
            "val a = x",
        ))]
    });
    assert_eq!(
        out,
        KOTLIN.replace("val a = x // trailing a", "// trailing a")
    );
}

#[test]
fn a_kotlin_splice_result_is_already_formatted() {
    let text = "class A {\n    fun run(x: Int) {\n        use(x)\n    }\n}\n";
    assert_formatted(text, Language::Kotlin);
    let out = spliced(text, Language::Kotlin, |root| {
        let at = anchor(root, SyntaxKind::KT_CALL_EXPR, "use(x)");
        vec![Splice::InsertBefore(at, kotlin_property("b", "x"))]
    });
    assert_eq!(out, text.replace("use(x)", "val b = x\n        use(x)"));
    assert_formatted(&out, Language::Kotlin);
}

/// `text` without the arguments `names` of its call.
fn without_arguments(text: &str, language: Language, names: &[&str]) -> String {
    let (list, argument) = if language == Language::Java {
        (SyntaxKind::ARG_LIST, SyntaxKind::NAME_EXPR)
    } else {
        (SyntaxKind::KT_VALUE_ARG_LIST, SyntaxKind::KT_VALUE_ARG)
    };
    spliced(text, language, |root| {
        let list = root
            .descendants()
            .find(|node| node.kind() == list)
            .expect("an argument list");
        names
            .iter()
            .map(|name| Splice::Delete(node(&list, argument, name)))
            .collect()
    })
}

fn call_in(language: Language, arguments: &str) -> String {
    if language == Language::Java {
        format!("class A {{ void g() {{ f({arguments}); }} }}")
    } else {
        format!("fun g() {{ f({arguments}) }}")
    }
}

#[test]
fn kotlin_list_deletions_leave_one_separator_between_elements() {
    for (arguments, deleted, expected) in [
        ("a, b, c", &["a"][..], "b, c"),
        ("a, b, c", &["b"][..], "a, c"),
        ("a, b, c", &["c"][..], "a, b"),
        ("a", &["a"][..], ""),
        ("a, b, c", &["a", "c"][..], "b"),
        ("a, b, c", &["b", "c"][..], "a"),
        ("a, b, c", &["a", "b", "c"][..], ""),
        ("a,", &["a"][..], ""),
        ("a, b,", &["b"][..], "a,"),
        ("a, b, c,", &["b", "c"][..], "a,"),
        ("a, b,", &["a", "b"][..], ""),
    ] {
        let text = call_in(Language::Kotlin, arguments);
        assert_eq!(
            without_arguments(&text, Language::Kotlin, deleted),
            call_in(Language::Kotlin, expected),
            "{arguments}: {deleted:?}"
        );
    }
}

#[test]
fn kotlin_list_insertions_carry_their_commas() {
    for (arguments, anchored, before, expected) in [
        ("a, b", "a", true, "z, a, b"),
        ("a, b", "a", false, "a, z, b"),
        ("a, b", "b", false, "a, b, z"),
        ("a", "a", false, "a, z"),
        ("a,", "a", false, "a, z,"),
    ] {
        let text = call_in(Language::Kotlin, arguments);
        let out = spliced(&text, Language::Kotlin, |root| {
            let at = anchor(root, SyntaxKind::KT_VALUE_ARG, anchored);
            let value = kotlin::name_expr(&kotlin_name("z"));
            let value = vlie_parse_queries::ast::kotlin::KtExpr::cast(value.syntax().clone())
                .expect("an expression");
            let new = kotlin::value_argument(None, &value).syntax().clone();
            vec![if before {
                Splice::InsertBefore(at, new)
            } else {
                Splice::InsertAfter(at, new)
            }]
        });
        assert_eq!(out, call_in(Language::Kotlin, expected), "{arguments}");
    }
}

#[test]
fn deleting_a_list_element_keeps_the_comments_beside_its_comma() {
    for language in [Language::Java, Language::Kotlin] {
        for (arguments, deleted, expected) in [
            ("a /* keep */, b", "a", "/* keep */ b"),
            ("a, /* keep */ b", "b", "a /* keep */"),
            ("a /* keep */, b", "b", "a /* keep */"),
        ] {
            let text = call_in(language, arguments);
            assert_eq!(
                without_arguments(&text, language, &[deleted]),
                call_in(language, expected),
                "{language:?} {arguments}: {deleted}"
            );
        }
    }
}

#[test]
fn a_supertype_keeps_its_delegate() {
    let text = "class C(d: J) : J by d, K\n";
    let supertype = |root: &SyntaxNode| {
        root.descendants()
            .find(|node| node.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
            .expect("a supertype")
    };
    let out = spliced(text, Language::Kotlin, |root| {
        vec![Splice::Delete(supertype(root))]
    });
    assert_eq!(out, "class C(d: J) : K\n");
    let added = kotlin::simple_type(&kotlin_name("I")).syntax().clone();
    let out = spliced(text, Language::Kotlin, |root| {
        vec![Splice::InsertAfter(supertype(root).into(), added.clone())]
    });
    assert_eq!(out, "class C(d: J) : J by d, I, K\n");
}

#[test]
fn splices_follow_the_file_line_endings_and_indentation() {
    let text = "class A {\r\n\tvoid run() {\r\n\t\tdone();\r\n\t}\r\n}\r\n";
    let tabs = FormatOptions::new(IndentStyle::Tabs, 4, 120);
    let statement = java_node(
        "class N { void f() { if (x) {y();} } }",
        SyntaxKind::IF_STMT,
    );
    let out = spliced_with(text, Language::Java, &tabs, |root| {
        let at = anchor(root, SyntaxKind::EXPR_STMT, "done();");
        vec![Splice::InsertBefore(at, statement.clone())]
    });
    assert_eq!(
        out,
        text.replace("done();", "if (x) {\r\n\t\t\ty();\r\n\t\t}\r\n\t\tdone();")
    );
    let again =
        vlie_formatter::format_source(&out, Language::Java, &tabs).expect("valid test input");
    assert_eq!(again.code.replace("\r\n", "\n"), out.replace("\r\n", "\n"));
}

#[test]
fn a_created_file_is_formatted_whole_and_validates() {
    let mut db = TestDb::new();
    db.seal_workspace();
    let options = FormatOptions::default();
    let interface = java::interface(
        &[java::Modifier::Public],
        &java::Identifier::new("Shape", JavaVersion(21), java::NameContext::Type)
            .expect("valid test input"),
        &[],
    )
    .expect("valid test input");
    let property = kotlin_property("a", "b");
    let class = kotlin::class(
        kotlin::ClassKind::Class,
        &kotlin_name("Shape"),
        &[
            vlie_parse_queries::ast::kotlin::KtDeclaration::cast(property)
                .expect("valid test input"),
        ],
    );
    let mut tx = RefactoringTransaction::new("extract");
    assert_eq!(
        tx.create("src/Shape.java", interface.syntax(), &options),
        Layout::Formatted
    );
    assert_eq!(
        tx.create("src/Shape.kt", class.syntax(), &options),
        Layout::Formatted
    );
    let tx = tx.validate(db.db()).expect("valid test input");
    for (path, text) in &tx.creates {
        let language = if path.ends_with(".kt") {
            Language::Kotlin
        } else {
            Language::Java
        };
        assert!(text.ends_with("}\n"), "{text}");
        assert_formatted(text, language);
    }
}

#[test]
fn a_region_the_formatter_cannot_isolate_is_flagged() {
    let text = "class A { void f() { g(a b c); } }";
    let mut db = TestDb::new();
    let (source, id) = db.add_java(text);
    let parse = vlie_parse_queries::queries::full_cst(db.db(), source);
    let root = SyntaxNode::new_root(parse.green().clone());
    let error = root
        .descendants()
        .find(|node| node.kind() == SyntaxKind::ERROR && !node.text().is_empty())
        .unwrap_or_else(|| panic!("{root:#?}"));
    let inside = error
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| !token.kind().is_trivia())
        .expect("valid test input");
    let mut tx = RefactoringTransaction::new("splice");
    let at = SyntaxElement::from(inside);
    let layout = tx
        .splice(
            db.db(),
            id,
            &[Splice::InsertBefore(at, kotlin_expr("z"))],
            &FormatOptions::default(),
        )
        .expect("valid test input");
    assert_eq!(layout, Layout::Unformatted);
    assert!(!tx.is_empty());
}

#[test]
fn overlapping_and_foreign_splices_are_refused() {
    let mut db = TestDb::new();
    let (source, id) = db.add_java(JAVA);
    let parse = vlie_parse_queries::queries::full_cst(db.db(), source);
    let root = SyntaxNode::new_root(parse.green().clone());
    let old = node(&root, SyntaxKind::LOCAL_VAR_DECL, "int a = x;");
    let inner = node(&root, SyntaxKind::NAME_EXPR, "x");
    let mut tx = RefactoringTransaction::new("splice");
    let options = FormatOptions::default();
    let new = kotlin_expr("z");
    assert!(matches!(
        tx.splice(
            db.db(),
            id,
            &[Splice::Delete(old), Splice::Replace(inner, new.clone())],
            &options
        ),
        Err(TransactionError::Overlap { .. })
    ));
    let foreign = java_node("class N { int n = q; }", SyntaxKind::NAME_EXPR);
    assert_eq!(
        tx.splice(db.db(), id, &[Splice::Replace(foreign, new)], &options),
        Err(TransactionError::StaleContent(id))
    );
    assert!(tx.is_empty());
}

#[test]
fn a_deletion_inside_verbatim_output_is_flagged() {
    let text = "fun g() { p(\"${f(a, b)}\") }";
    let mut db = TestDb::new();
    let (source, id) = db.add_kotlin(text);
    let parse = vlie_parse_queries::queries::full_cst(db.db(), source);
    let root = SyntaxNode::new_root(parse.green().clone());
    let inside = node(&root, SyntaxKind::KT_VALUE_ARG, "a");
    let mut tx = RefactoringTransaction::new("splice");
    let layout = tx
        .splice(
            db.db(),
            id,
            &[Splice::Delete(inside)],
            &FormatOptions::default(),
        )
        .expect("a splice");
    assert_eq!(layout, Layout::Unformatted);
    let tx = tx.validate(db.db()).expect("valid Kotlin");
    assert_eq!(
        apply(text, &tx.file_edits[0].edits),
        text.replace("a, b", " b")
    );
}
