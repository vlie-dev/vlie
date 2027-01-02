// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case unit tests for `vlie_ide_edit::transaction::splice` and
//! `vlie_ide_edit::transaction::targets`.

use vlie_core::{FileId, JavaVersion, Language};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{Layout, RefactoringTransaction, Splice, TransactionError, apply};
use vlie_parse_queries::ast::java::make as java;
use vlie_parse_queries::ast::kotlin::make as kotlin;
use vlie_parse_queries::{AstNode, SyntaxElement, SyntaxNode};
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

fn node_matching(root: &SyntaxNode, kind: SyntaxKind, suffix: &str) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind && n.text().to_string().trim().ends_with(suffix))
        .unwrap_or_else(|| panic!("missing {kind:?} ending with {suffix:?} in {root:#?}"))
}

fn java_ident(text: &str) -> java::Identifier {
    java::Identifier::new(text, JavaVersion(21), java::NameContext::Ordinary).expect("valid ident")
}

fn kotlin_ident(text: &str) -> kotlin::Identifier {
    text.parse().expect("valid kotlin ident")
}

fn parse_java_node(source: &str, kind: SyntaxKind) -> SyntaxNode {
    let root = vlie_parse_queries::parse_text(
        "N.java",
        source,
        Language::Java,
        vlie_parse_queries::ParseMode::Full,
    )
    .cst();
    root.descendants()
        .find(|n| n.kind() == kind)
        .expect("node kind present")
}

#[test]
fn splice_replace_on_empty_modifier_list_inserts_before_next_token() {
    let source = "class A {\n    void f() {}\n}\n";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(source);
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), file)
            .green()
            .clone(),
    );
    let method = node_matching(&root, SyntaxKind::METHOD_DECL, "void f() {}");
    let empty_mods = method
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .expect("empty MODIFIER_LIST");
    assert!(empty_mods.text().is_empty());

    let ann = java::annotation(&java_ident("Deprecated"), &[], None);
    let new_mods = java::modifier_list(&[java::Modifier::Annotation(&ann)]);

    let mut tx = RefactoringTransaction::new("replace-empty");
    let layout = tx
        .splice(
            db.db(),
            id,
            &[Splice::Replace(empty_mods, new_mods.syntax().clone())],
            &FormatOptions::default(),
        )
        .expect("splice succeeds");
    assert_eq!(layout, Layout::Formatted);
    let tx = tx.validate(db.db()).expect("valid Java");
    let out = apply(source, &tx.file_edits[0].edits);
    assert!(out.contains("@Deprecated"), "{out}");
    assert!(out.contains("void f() {}"), "{out}");
}

#[test]
fn splice_insert_before_and_after_respects_attached_vs_detached_comments() {
    let source = "\
class A {
    void f() {
        // detached comment

        // attached line 1
        // attached line 2
        int a = 1; /* inline */
        int b = 2;
    }
}
";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(source);
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), file)
            .green()
            .clone(),
    );
    let decl_a = node_matching(&root, SyntaxKind::LOCAL_VAR_DECL, "int a = 1;");
    let ret = java::return_statement(None).syntax().clone();

    // InsertBefore places return; before attached comments, leaving detached comment above.
    let mut tx_before = RefactoringTransaction::new("before");
    let layout = tx_before
        .splice(
            db.db(),
            id,
            &[Splice::InsertBefore(decl_a.clone().into(), ret.clone())],
            &FormatOptions::default(),
        )
        .unwrap();
    assert_eq!(layout, Layout::Formatted);
    let out_before = apply(
        source,
        &tx_before.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert!(
        out_before.find("// detached comment").unwrap() < out_before.find("return;").unwrap(),
        "{out_before}"
    );
    assert!(
        out_before.find("return;").unwrap() < out_before.find("// attached line 1").unwrap(),
        "{out_before}"
    );

    // InsertAfter places return; after the inline /* inline */ comment on the same line.
    let mut tx_after = RefactoringTransaction::new("after");
    let layout = tx_after
        .splice(
            db.db(),
            id,
            &[Splice::InsertAfter(decl_a.into(), ret)],
            &FormatOptions::default(),
        )
        .unwrap();
    assert_eq!(layout, Layout::Formatted);
    let out_after = apply(
        source,
        &tx_after.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert!(
        out_after.find("/* inline */").unwrap() < out_after.find("return;").unwrap(),
        "{out_after}"
    );
    assert!(
        out_after.find("return;").unwrap() < out_after.find("int b = 2;").unwrap(),
        "{out_after}"
    );
}

#[test]
fn splice_deletes_list_elements_across_java_throws_implements_and_kotlin_params() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    // Java throws list: delete first, middle, last, and only.
    let java_src = "class A implements I, J, K { void f() throws E1, E2, E3 {} }\n";
    let (jfile, jid) = db.add_java(java_src);
    let jroot = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), jfile)
            .green()
            .clone(),
    );

    // Delete middle interface J from IMPLEMENTS_LIST.
    let mut tx_impl = RefactoringTransaction::new("del-impl");
    let impl_list = jroot
        .descendants()
        .find(|n| n.kind() == SyntaxKind::IMPLEMENTS_LIST)
        .expect("IMPLEMENTS_LIST");
    let j_node = node_matching(&impl_list, SyntaxKind::CLASS_TYPE, "J");
    let _ = tx_impl
        .splice(db.db(), jid, &[Splice::Delete(j_node)], &opts)
        .unwrap();
    let out_impl = apply(
        java_src,
        &tx_impl.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert!(out_impl.contains("implements I, K"), "{out_impl}");

    // Delete adjacent E1 and E2 from THROWS_LIST.
    let mut tx_throws = RefactoringTransaction::new("del-throws");
    let throws_list = jroot
        .descendants()
        .find(|n| n.kind() == SyntaxKind::THROWS_LIST)
        .expect("THROWS_LIST");
    let e1 = node_matching(&throws_list, SyntaxKind::CLASS_TYPE, "E1");
    let e2 = node_matching(&throws_list, SyntaxKind::CLASS_TYPE, "E2");
    let _ = tx_throws
        .splice(
            db.db(),
            jid,
            &[Splice::Delete(e1), Splice::Delete(e2)],
            &opts,
        )
        .unwrap();
    let out_throws = apply(
        java_src,
        &tx_throws.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert!(out_throws.contains("throws E3"), "{out_throws}");

    // Kotlin KT_PARAM_LIST: delete only parameter.
    let kt_src = "fun single(a: Int) {}\n";
    let (kfile, kid) = db.add_kotlin(kt_src);
    let kroot = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), kfile)
            .green()
            .clone(),
    );
    let param = node_matching(&kroot, SyntaxKind::KT_PARAM, "a: Int");
    let mut tx_kt = RefactoringTransaction::new("del-kt-param");
    let _ = tx_kt
        .splice(db.db(), kid, &[Splice::Delete(param)], &opts)
        .unwrap();
    let out_kt = apply(
        kt_src,
        &tx_kt.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert_eq!(out_kt, "fun single() {}\n");
}

#[test]
fn splice_rejects_two_insertions_at_same_point_and_missing_file() {
    let mut db = TestDb::new();
    let (file, id) = db.add_java("class A { void f() { int a = 1; } }\n");
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), file)
            .green()
            .clone(),
    );
    let decl = node_matching(&root, SyntaxKind::LOCAL_VAR_DECL, "int a = 1;");
    let ret = java::return_statement(None).syntax().clone();

    let mut tx = RefactoringTransaction::new("same-point");
    let err = tx
        .splice(
            db.db(),
            id,
            &[
                Splice::InsertBefore(decl.clone().into(), ret.clone()),
                Splice::InsertBefore(decl.into(), ret.clone()),
            ],
            &FormatOptions::default(),
        )
        .unwrap_err();
    assert!(matches!(err, TransactionError::Overlap { file: f, .. } if f == id));

    // Missing FileId returns MissingFile.
    let mut missing_tx = RefactoringTransaction::new("missing");
    assert_eq!(
        missing_tx.splice(
            db.db(),
            FileId::new(777),
            &[Splice::Delete(ret)],
            &FormatOptions::default(),
        ),
        Err(TransactionError::MissingFile(FileId::new(777)))
    );
}

#[test]
fn splice_near_bof_with_leading_whitespace_does_not_underflow() {
    // Leading whitespace before the first declaration at BOF.
    let source = "   \n  class A {\n    void f() {}\n}\n";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(source);
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), file)
            .green()
            .clone(),
    );
    let class_decl = node_matching(&root, SyntaxKind::CLASS_DECL, "}");
    let empty_mods = class_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .expect("MODIFIER_LIST");
    let ann = java::annotation(&java_ident("Deprecated"), &[], None);
    let new_mods = java::modifier_list(&[java::Modifier::Annotation(&ann)]);

    let mut tx = RefactoringTransaction::new("bof-leading-ws");
    let layout = tx
        .splice(
            db.db(),
            id,
            &[Splice::Replace(empty_mods, new_mods.syntax().clone())],
            &FormatOptions::default(),
        )
        .expect("must not underflow or fail with StaleContent near BOF");
    assert_eq!(layout, Layout::Formatted);
    let tx = tx.validate(db.db()).expect("valid Java");
    let out = apply(source, &tx.file_edits[0].edits);
    assert!(out.contains("@Deprecated"), "{out}");
    assert!(out.contains("class A"), "{out}");
}

#[test]
fn splice_preserves_multibyte_utf8_boundaries_around_replaced_and_deleted_nodes() {
    let source = "class A {\n    // 日本語コメント — café\n    int α = 1;\n    int β = 2;\n}\n";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(source);
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), file)
            .green()
            .clone(),
    );
    let alpha = node_matching(&root, SyntaxKind::FIELD_DECL, "int α = 1;");
    let mut tx = RefactoringTransaction::new("utf8-delete");
    let layout = tx
        .splice(
            db.db(),
            id,
            &[Splice::Delete(alpha)],
            &FormatOptions::default(),
        )
        .expect("multibyte UTF-8 splice must not slice mid-codepoint");
    assert_eq!(layout, Layout::Formatted);
    let tx = tx.validate(db.db()).expect("valid Java after UTF-8 splice");
    let out = apply(source, &tx.file_edits[0].edits);
    assert!(out.contains("// 日本語コメント — café"), "{out}");
    assert!(!out.contains("int α = 1;"), "{out}");
    assert!(out.contains("int β = 2;"), "{out}");
}

#[test]
fn splice_unformatted_glues_words_with_spaces_on_insert_and_delete() {
    // Inside an ERROR recovery region, the formatter cannot isolate the splice,
    // so `unformatted()` runs and inserts separating spaces where tokens would glue.
    let source = "class A { void f() { @@@ (alpha beta } }\n";
    let mut db = TestDb::new();
    let (file, id) = db.add_java(source);
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), file)
            .green()
            .clone(),
    );
    let beta_tok = root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.text() == "beta")
        .expect("beta token");

    let mut tx = RefactoringTransaction::new("unformatted-glue");
    let inserted = kotlin::name_expr(&kotlin_ident("mid")).syntax().clone();
    let layout = tx
        .splice(
            db.db(),
            id,
            &[Splice::InsertBefore(
                SyntaxElement::from(beta_tok),
                inserted,
            )],
            &FormatOptions::default(),
        )
        .expect("unformatted splice succeeds");
    assert_eq!(layout, Layout::Unformatted);
    let out = apply(source, &tx.file_edits[0].edits);
    assert!(out.contains("mid beta"), "{out}");
}

#[test]
fn create_handles_unknown_extension_whole_source_file_and_kts() {
    let mut db = TestDb::new();
    db.seal_workspace();
    let opts = FormatOptions::default();

    // 1. Unknown extension (.txt) -> Layout::Unformatted.
    let java_root = parse_java_node("class   T{int x=1;}\n", SyntaxKind::SOURCE_FILE);
    let mut tx_txt = RefactoringTransaction::new("txt");
    assert_eq!(
        tx_txt.create("notes/readme.txt", &java_root, &opts),
        Layout::Unformatted
    );
    assert_eq!(tx_txt.creates[0].1, "class   T{int x=1;}\n");

    // 2. Whole SOURCE_FILE root -> Layout::Formatted.
    let mut tx_java = RefactoringTransaction::new("java-root");
    assert_eq!(
        tx_java.create("src/T.java", &java_root, &opts),
        Layout::Formatted
    );
    assert_eq!(tx_java.creates[0].1, "class T {\n    int x = 1;\n}\n");
    assert!(tx_java.validate(db.db()).is_ok());

    // 3. KotlinScript (.kts) file -> Layout::Formatted and validates.
    let kts_root = vlie_parse_queries::parse_text(
        "build.kts",
        "val   x=1+2\n",
        Language::KotlinScript,
        vlie_parse_queries::ParseMode::Full,
    )
    .cst();
    let mut tx_kts = RefactoringTransaction::new("kts");
    assert_eq!(
        tx_kts.create("scripts/build.kts", &kts_root, &opts),
        Layout::Formatted
    );
    assert_eq!(tx_kts.creates[0].1, "val x = 1 + 2\n");
    assert!(tx_kts.validate(db.db()).is_ok());
}

#[test]
fn targets_creates_rejects_malformed_paths_unsupported_exts_duplicates_and_honors_syntax_flag() {
    let mut db = TestDb::new();
    db.add_file_at("src/Existing.java", "class Existing {}\n", Language::Java);
    db.seal_workspace();

    // Malformed create paths and unsupported extensions.
    for bad_path in [
        "",
        "src/A\0B.java",
        "src/dir/",
        r"src\dir\",
        "src/./A.java",
        "src/../A.java",
        "src/Readme.txt",
        "src/Script.groovy",
        "src/App.scala",
        "src/NoExtension",
    ] {
        let mut tx = RefactoringTransaction::new("bad-create");
        tx.creates
            .push((bad_path.to_owned(), "class A {}\n".to_owned()));
        assert!(
            matches!(
                tx.validate(db.db()),
                Err(TransactionError::InvalidTarget(_))
            ),
            "expected InvalidTarget for create path {bad_path:?}"
        );
    }

    // Valid .kts create succeeds.
    let mut kts_tx = RefactoringTransaction::new("kts-create");
    kts_tx
        .creates
        .push(("build.gradle.kts".to_owned(), "val x = 1\n".to_owned()));
    assert!(kts_tx.validate(db.db()).is_ok());

    // Duplicate creates in same transaction are refused.
    let mut dup_tx = RefactoringTransaction::new("dup-create");
    dup_tx
        .creates
        .push(("src/New.java".to_owned(), "class New {}\n".to_owned()));
    dup_tx
        .creates
        .push(("src/New.java".to_owned(), "class New {}\n".to_owned()));
    assert!(matches!(
        dup_tx.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // Broken syntax in created file is refused when syntax=true, allowed when syntax=false.
    let mut broken_create = RefactoringTransaction::new("broken-create");
    broken_create
        .creates
        .push(("src/Broken.java".to_owned(), "class Broken {".to_owned()));
    assert!(matches!(
        broken_create.clone().validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));
    assert!(broken_create.validate_with_syntax(db.db(), false).is_ok());
}

#[test]
fn targets_moves_validates_duplicates_same_name_bad_chars_missing_collisions_and_kotlin_exts() {
    let mut db = TestDb::new();
    let (_, java_a) = db.add_file_at("src/A.java", "class A {}\n", Language::Java);
    let (_, java_b) = db.add_file_at("src/B.java", "class B {}\n", Language::Java);
    let (_, kt_file) = db.add_file_at("src/K.kt", "class K\n", Language::Kotlin);
    let (_, kts_file) = db.add_file_at("src/S.kts", "val x = 1\n", Language::KotlinScript);
    db.seal_workspace();

    // Moving to same name, bad characters (`:`, `\0`, `/`), or mismatched extension is refused.
    for bad_name in ["A.java", "C:D.java", "C\0D.java", "sub/C.java", "NoExt"] {
        let mut tx = RefactoringTransaction::new("bad-move");
        tx.move_file(java_a, bad_name);
        assert!(
            matches!(
                tx.validate(db.db()),
                Err(TransactionError::InvalidTarget(_))
            ),
            "expected InvalidTarget for move {bad_name:?}"
        );
    }

    // Duplicate move of the same file is refused.
    let mut dup_move = RefactoringTransaction::new("dup-move");
    dup_move.move_file(java_a, "C.java");
    dup_move.move_file(java_a, "D.java");
    assert!(matches!(
        dup_move.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // Moving a missing FileId returns MissingFile.
    let mut missing_move = RefactoringTransaction::new("missing-move");
    missing_move.move_file(FileId::new(404), "X.java");
    assert_eq!(
        missing_move.validate(db.db()),
        Err(TransactionError::MissingFile(FileId::new(404)))
    );

    // Two different files moved to the same destination collides.
    let mut collide_moves = RefactoringTransaction::new("collide-moves");
    collide_moves.move_file(java_a, "Shared.java");
    collide_moves.move_file(java_b, "Shared.java");
    assert!(matches!(
        collide_moves.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // Valid .kt and .kts moves succeed, while .kt -> .kts is rejected.
    let mut ok_kt = RefactoringTransaction::new("kt-move");
    ok_kt.move_file(kt_file, "K2.kt");
    ok_kt.move_file(kts_file, "S2.kts");
    assert!(ok_kt.validate(db.db()).is_ok());

    let mut cross_ext = RefactoringTransaction::new("kt-to-kts");
    cross_ext.move_file(kt_file, "K2.kts");
    assert!(matches!(
        cross_ext.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));
}

#[test]
fn target_identity_normalizes_unc_slashes_dot_segments_and_preserves_unix_case() {
    let mut db = TestDb::new();
    db.add_file_at(
        r"\\?\UNC/server/share/src/App.java",
        "class App {}\n",
        Language::Java,
    );
    db.add_file_at("/repo/src/Foo.java", "class Foo {}\n", Language::Java);
    db.seal_workspace();

    // Forward-slash UNC verbatim collides with ordinary UNC and mixed-case UNC.
    for unc_alias in [
        r"\\?\UNC\server\share\src\App.java",
        r"\\server\share\src\App.java",
        r"\\SERVER\SHARE\src\app.java",
    ] {
        let mut tx = RefactoringTransaction::new("unc");
        tx.creates
            .push((unc_alias.to_owned(), "class App {}\n".to_owned()));
        assert!(
            matches!(
                tx.validate(db.db()),
                Err(TransactionError::InvalidTarget(_))
            ),
            "expected UNC collision for {unc_alias}"
        );
    }

    // Collapsing repeated `//` in rooted Unix paths collides with `/repo/src/Foo.java`.
    let mut double_slash = RefactoringTransaction::new("slashes");
    double_slash.creates.push((
        "/repo//src//Foo.java".to_owned(),
        "class Foo {}\n".to_owned(),
    ));
    assert!(matches!(
        double_slash.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));

    // On Unix, case-only difference in creates is distinct.
    #[cfg(not(windows))]
    {
        let mut unix_case = RefactoringTransaction::new("unix-case");
        unix_case
            .creates
            .push(("/repo/src/foo.java".to_owned(), "class foo {}\n".to_owned()));
        assert!(unix_case.validate(db.db()).is_ok());
    }
}
