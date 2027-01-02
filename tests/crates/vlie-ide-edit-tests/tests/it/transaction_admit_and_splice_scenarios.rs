// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional unit tests for `admit`, `Splice` multi-operation edits,
//! and `FileValidator` across Java and Kotlin.

use std::path::Path;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{ContentHash, JavaVersion, Language};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{
    AdmitError, FileValidator, Layout, RefactoringTransaction, RefusedOrigin, Splice, TextEdit,
    TransactionError, admit, admit_with_root, apply, library_origin,
};
use vlie_ide_symbol_queries::archive::LibraryDocument;
use vlie_parse_queries::ast::java::make as java;
use vlie_parse_queries::ast::kotlin::make as kotlin;
use vlie_parse_queries::{AstNode, SyntaxNode};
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

#[test]
fn admit_checks_all_operations_and_stops_at_first_non_written_file() {
    let root = Path::new("/opt/vlie/extracted");
    let mut db = TestDb::new();
    let (_, written_a) = db.add_file_at("/proj/src/A.java", "class A {}\n", Language::Java);
    let (_, written_b) = db.add_file_at("/proj/src/B.kt", "class B\n", Language::Kotlin);
    let (_, generated) = db.add_file_at(
        "/proj/build/generated/G.java",
        "class G {}\n",
        Language::Java,
    );
    let lib_copy = "/opt/vlie/extracted/ab/java/lang/String.java";
    let (_, lib_file) = db.add_file_at(lib_copy, "class String {}\n", Language::Java);
    db.seal_workspace();

    // Mixed written-only transaction (edit + create + move + delete) is admitted.
    let mut ok = RefactoringTransaction::new("mixed-ok");
    ok.insert(db.db(), written_a, TextSize::from(0), " ")
        .unwrap();
    ok.move_file(written_b, "B2.kt");
    ok.creates
        .push(("/proj/src/C.java".to_owned(), "class C {}\n".to_owned()));
    assert_eq!(admit_with_root(db.db(), &ok, root), Ok(()));
    assert_eq!(admit(db.db(), &ok), Ok(()));

    // Adding a generated create fails admission with RefusedOrigin::Generated.
    let mut bad_create = ok.clone();
    bad_create.creates.push((
        "/proj/build/generated/NewGen.java".to_owned(),
        "class NewGen {}\n".to_owned(),
    ));
    assert_eq!(
        admit_with_root(db.db(), &bad_create, root),
        Err(AdmitError::NotWritten {
            path: "/proj/build/generated/NewGen.java".to_owned(),
            origin: RefusedOrigin::Generated,
        })
    );

    // Moving a generated file fails admission.
    let mut bad_move = RefactoringTransaction::new("move-gen");
    bad_move.move_file(generated, "G2.java");
    assert_eq!(
        admit_with_root(db.db(), &bad_move, root),
        Err(AdmitError::NotWritten {
            path: "/proj/build/generated/G.java".to_owned(),
            origin: RefusedOrigin::Generated,
        })
    );

    // Deleting an extracted library file fails admission with RefusedOrigin::Library.
    let mut bad_lib = RefactoringTransaction::new("del-lib");
    bad_lib.deletes.push(lib_file);
    assert_eq!(
        admit_with_root(db.db(), &bad_lib, root),
        Err(AdmitError::NotWritten {
            path: lib_copy.to_owned(),
            origin: RefusedOrigin::Library,
        })
    );

    // Direct library_origin check for Kotlin decompiled stub vs source document.
    let kt_stub = LibraryDocument {
        archive: "ff".into(),
        binary_name: "k/Stub".into(),
        language: Language::Kotlin,
        text: "class Stub".into(),
        from_source: false,
    };
    assert_eq!(library_origin(Some(&kt_stub)), RefusedOrigin::Decompiled);
}

#[test]
fn splice_combines_multiple_non_overlapping_operations_in_java_and_kotlin() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    // Java: simultaneously replace one expression, insert a statement, and delete another.
    let java_src = "\
class Multi {
    void f(int x) {
        int a = x;
        int dead = 0;
        use(a);
    }
}
";
    let (jfile, jid) = db.add_java(java_src);
    let jroot = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), jfile)
            .green()
            .clone(),
    );
    let x_expr = node_matching(&jroot, SyntaxKind::NAME_EXPR, "x");
    let dead_stmt = node_matching(&jroot, SyntaxKind::LOCAL_VAR_DECL, "int dead = 0;");
    let use_stmt = node_matching(&jroot, SyntaxKind::EXPR_STMT, "use(a);");

    let replacement = java::name_expr(&java_ident("y")).syntax().clone();
    let ret = java::return_statement(None).syntax().clone();

    let mut tx_j = RefactoringTransaction::new("multi-java");
    let layout = tx_j
        .splice(
            db.db(),
            jid,
            &[
                Splice::Replace(x_expr, replacement),
                Splice::Delete(dead_stmt),
                Splice::InsertAfter(use_stmt.into(), ret),
            ],
            &opts,
        )
        .expect("multi-op Java splice succeeds");
    assert_eq!(layout, Layout::Formatted);
    let out_j = apply(
        java_src,
        &tx_j.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert!(out_j.contains("int a = y;"), "{out_j}");
    assert!(!out_j.contains("dead"), "{out_j}");
    assert!(out_j.contains("use(a);\n        return;"), "{out_j}");

    // Kotlin: multiple delegates in KT_SUPER_TYPE_LIST — delete first delegate and insert after second.
    let kt_src = "class Impl(a: I, b: J) : I by a, J by b\n";
    let (kfile, kid) = db.add_kotlin(kt_src);
    let kroot = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), kfile)
            .green()
            .clone(),
    );
    let specs: Vec<SyntaxNode> = kroot
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        .collect();
    assert_eq!(specs.len(), 2);
    let extra = kotlin::simple_type(&kotlin_ident("K")).syntax().clone();
    let mut tx_k = RefactoringTransaction::new("multi-delegate");
    let layout_k = tx_k
        .splice(
            db.db(),
            kid,
            &[
                Splice::Delete(specs[0].clone()),
                Splice::InsertAfter(specs[1].clone().into(), extra),
            ],
            &opts,
        )
        .expect("multi-delegate Kotlin splice succeeds");
    assert_eq!(layout_k, Layout::Formatted);
    let out_k = apply(kt_src, &tx_k.validate(db.db()).unwrap().file_edits[0].edits);
    assert_eq!(out_k, "class Impl(a: I, b: J) : J by b, K\n");
}

#[test]
fn file_validator_validates_kotlin_files_and_multi_file_transactions() {
    let mut db = TestDb::new();
    let kt_clean = "class K {\n    val x = 1\n    val y = 2\n}\n";
    let kt_broken = "class Broken {\n    val x = (\n    val y = 2\n}\n";
    let (_, clean_id) = db.add_kotlin(kt_clean);
    let (_, broken_id) = db.add_kotlin(kt_broken);
    db.seal_workspace();

    // Clean Kotlin validator.
    let v = FileValidator::new(db.db(), clean_id).expect("clean Kotlin validator");
    assert_eq!(v.content_hash(), ContentHash::of(kt_clean));
    assert_eq!(v.original_errors(), 0);

    let x_at = kt_clean.find("x = 1").unwrap() as u32;
    let y_at = kt_clean.find("y = 2").unwrap() as u32;
    let mut unsorted = vec![
        TextEdit {
            range: TextRange::new(TextSize::from(y_at), TextSize::from(y_at + 1)),
            new_text: SmolStr::new_static("b"),
        },
        TextEdit {
            range: TextRange::new(TextSize::from(x_at), TextSize::from(x_at + 1)),
            new_text: SmolStr::new_static("a"),
        },
    ];
    assert_eq!(v.validate(&mut unsorted), Ok(()));
    assert_eq!(unsorted[0].new_text, "a");
    assert_eq!(unsorted[1].new_text, "b");
    assert_eq!(
        apply(kt_clean, &unsorted),
        "class K {\n    val a = 1\n    val b = 2\n}\n"
    );

    // Pre-existing Kotlin syntax error allows safe edits elsewhere in the file.
    let bv = FileValidator::new(db.db(), broken_id).expect("broken Kotlin validator");
    assert!(bv.original_errors() > 0);
    let by_at = kt_broken.find("y = 2").unwrap() as u32;
    let mut safe = vec![TextEdit {
        range: TextRange::new(TextSize::from(by_at), TextSize::from(by_at + 1)),
        new_text: SmolStr::new_static("z"),
    }];
    assert_eq!(bv.validate(&mut safe), Ok(()));

    // Multi-file transaction validates both files together and fails atomically if one breaks.
    let mut multi = RefactoringTransaction::new("multi-file");
    multi
        .edit(
            db.db(),
            clean_id,
            TextRange::new(TextSize::from(x_at), TextSize::from(x_at + 1)),
            "a",
        )
        .unwrap();
    multi
        .edit(
            db.db(),
            broken_id,
            TextRange::new(TextSize::from(by_at + 4), TextSize::from(by_at + 5)),
            "\\bad",
        )
        .unwrap();
    assert_eq!(
        multi.validate(db.db()),
        Err(TransactionError::BreaksSyntax(broken_id))
    );
}

#[test]
fn splice_handles_java_type_replacement_and_kotlin_class_param_list_commas() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    // Java: replace CLASS_TYPE with PRIMITIVE_TYPE.
    let java_src = "class Box {\n    Integer count;\n}\n";
    let (jfile, jid) = db.add_java(java_src);
    let jroot = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), jfile)
            .green()
            .clone(),
    );
    let old_type = node_matching(&jroot, SyntaxKind::CLASS_TYPE, "Integer");
    let new_type = java::primitive_type(java::Primitive::Int).syntax().clone();
    let mut tx_j = RefactoringTransaction::new("replace-type");
    let layout = tx_j
        .splice(db.db(), jid, &[Splice::Replace(old_type, new_type)], &opts)
        .expect("type replacement succeeds");
    assert_eq!(layout, Layout::Formatted);
    let out_j = apply(
        java_src,
        &tx_j.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert_eq!(out_j, "class Box {\n    int count;\n}\n");

    // Kotlin: delete first and insert after last in KT_CLASS_PARAM_LIST.
    let kt_src = "class Pair(val a: Int, val b: Int)\n";
    let (kfile, kid) = db.add_kotlin(kt_src);
    let kroot = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), kfile)
            .green()
            .clone(),
    );
    let first_param = node_matching(&kroot, SyntaxKind::KT_CLASS_PARAM, "val a: Int");
    let mut tx_k = RefactoringTransaction::new("del-class-param");
    let layout_k = tx_k
        .splice(db.db(), kid, &[Splice::Delete(first_param)], &opts)
        .expect("class param delete succeeds");
    assert_eq!(layout_k, Layout::Formatted);
    let out_k = apply(kt_src, &tx_k.validate(db.db()).unwrap().file_edits[0].edits);
    assert_eq!(out_k, "class Pair(val b: Int)\n");
}

#[test]
fn combined_transaction_with_edit_create_move_and_delete_validates_atomically() {
    let mut db = TestDb::new();
    let src_edit = "class Keep { int a; }\n";
    let (_, edit_id) = db.add_file_at("src/Keep.java", src_edit, Language::Java);
    let (_, move_id) = db.add_file_at("src/OldName.java", "class OldName {}\n", Language::Java);
    let (_, del_id) = db.add_file_at("src/Obsolete.java", "class Obsolete {}\n", Language::Java);
    db.seal_workspace();

    let mut tx = RefactoringTransaction::new("atomic-refactor");
    let a_pos = src_edit.find("a;").unwrap() as u32;
    tx.edit(
        db.db(),
        edit_id,
        TextRange::new(TextSize::from(a_pos), TextSize::from(a_pos + 1)),
        "renamed",
    )
    .unwrap();
    tx.creates.push((
        "src/Created.java".to_owned(),
        "class Created {}\n".to_owned(),
    ));
    tx.move_file(move_id, "NewName.java");
    tx.deletes.push(del_id);

    let validated = tx
        .validate(db.db())
        .expect("combined transaction validates");
    assert_eq!(validated.file_edits.len(), 1);
    assert_eq!(validated.creates.len(), 1);
    assert_eq!(validated.moves.len(), 1);
    assert_eq!(validated.deletes.len(), 1);
    assert_eq!(
        apply(src_edit, &validated.file_edits[0].edits),
        "class Keep { int renamed; }\n"
    );
}

#[test]
fn splice_handles_java_type_param_list_insertions_and_deletions() {
    let mut db = TestDb::new();
    let opts = FormatOptions::default();

    let source = "class Box<A, B> {}\n";
    let (file, id) = db.add_java(source);
    let root = SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db.db(), file)
            .green()
            .clone(),
    );
    let param_b = node_matching(&root, SyntaxKind::TYPE_PARAM, "B");
    let param_c = vlie_parse_queries::parse_text(
        "C.java",
        "class Tmp<C> {}",
        Language::Java,
        vlie_parse_queries::ParseMode::Full,
    )
    .cst()
    .descendants()
    .find(|n| n.kind() == SyntaxKind::TYPE_PARAM)
    .expect("TYPE_PARAM C");

    // Insert C after B -> `class Box<A, B, C> {}`.
    let mut tx_ins = RefactoringTransaction::new("insert-type-param");
    let layout = tx_ins
        .splice(
            db.db(),
            id,
            &[Splice::InsertAfter(param_b.clone().into(), param_c)],
            &opts,
        )
        .expect("type param insert succeeds");
    assert_eq!(layout, Layout::Formatted);
    let out_ins = apply(
        source,
        &tx_ins.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert_eq!(out_ins, "class Box<A, B, C> {}\n");

    // Delete B -> `class Box<A> {}`.
    let mut tx_del = RefactoringTransaction::new("delete-type-param");
    let layout_del = tx_del
        .splice(db.db(), id, &[Splice::Delete(param_b)], &opts)
        .expect("type param delete succeeds");
    assert_eq!(layout_del, Layout::Formatted);
    let out_del = apply(
        source,
        &tx_del.validate(db.db()).unwrap().file_edits[0].edits,
    );
    assert_eq!(out_del, "class Box<A> {}\n");
}
