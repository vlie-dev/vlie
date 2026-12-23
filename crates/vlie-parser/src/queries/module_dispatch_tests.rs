// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parse queries pick the module entry point by the file's path
//! (REQ-9002, REQ-1682).

use std::sync::Arc;

use salsa::Setter as _;
use vlie_common::{ContentHash, FileId, SyntaxKind};
use vlie_salsa::{AvailabilityLevel, Language, SourceFile, VlieDatabase};

use super::{diet_cst, edit_open_document, full_cst};
use crate::{
    AstNode as _, ParseMode, SyntaxNode, TextEdit, parse_java, parse_java_at, parse_java_module,
};

const MODULE: &str = "@Deprecated open module com.example { requires transitive java.base; \
                      exports a.b to c, d; opens e; uses f.G; provides f.G with h.I, j.K; }";

fn db() -> VlieDatabase {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    db
}

fn add(db: &mut VlieDatabase, id: u32, path: &str, text: &str, language: Language) -> SourceFile {
    let file_id = FileId::new(id);
    let sf = SourceFile::new(
        db,
        file_id,
        Arc::from(text),
        ContentHash::of(text),
        language,
        path.into(),
    );
    db.insert_file(file_id, sf);
    sf
}

fn dump(node: &SyntaxNode) -> String {
    format!("{node:#?}")
}

fn module_decls(node: &SyntaxNode) -> Vec<SyntaxNode> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DECL)
        .collect()
}

/// The module entry point's tree and errors, or the ordinary one's.
fn direct(path: &str, text: &str, mode: ParseMode) -> (String, Vec<String>) {
    let parse = parse_java_at(path, text, mode);
    (
        dump(&parse.tree().syntax().clone()),
        parse.errors().iter().map(|e| e.code().to_owned()).collect(),
    )
}

fn queried(db: &VlieDatabase, sf: SourceFile, mode: ParseMode) -> (String, Vec<String>) {
    let result = match mode {
        ParseMode::Diet => diet_cst(db, sf),
        ParseMode::Full => full_cst(db, sf),
    };
    (
        dump(&result.cst()),
        result.errors.iter().map(|e| e.code().to_owned()).collect(),
    )
}

#[test]
fn a_descriptor_name_is_its_last_segment_exactly() {
    for path in [
        "module-info.java",
        "m/module-info.java",
        "a/b/module-info.java",
    ] {
        assert!(crate::is_java_module_info_path(path), "{path}");
    }
    for path in [
        "",
        "Module-info.java",
        "module-info.jav",
        "module-info.java.bak",
        "xmodule-info.java",
        "module-info.java/A.java",
        "module_info.java",
        "m/package-info.java",
        "m\\module-info.java",
    ] {
        assert!(!crate::is_java_module_info_path(path), "{path}");
    }
}

#[test]
fn both_queries_read_a_descriptor_through_the_module_entry_point() {
    let mut db = db();
    for (id, path) in [(1, "module-info.java"), (2, "m/n/module-info.java")] {
        let sf = add(&mut db, id, path, MODULE, Language::Java);
        let expected = dump(&parse_java_module(MODULE).tree().syntax().clone());
        for mode in [ParseMode::Diet, ParseMode::Full] {
            let (tree, errors) = queried(&db, sf, mode);
            assert_eq!(tree, expected, "{path} {mode:?}");
            assert!(errors.is_empty(), "{path} {mode:?}: {errors:?}");
            assert_eq!(direct(path, MODULE, mode).0, expected, "{path} {mode:?}");
        }
    }
}

#[test]
fn a_descriptor_and_a_misplaced_declaration_have_one_declaration_shape() {
    let module = parse_java_module(MODULE).tree().syntax().clone();
    let ordinary = parse_java(MODULE, ParseMode::Full).tree().syntax().clone();
    assert_eq!(dump(&module), dump(&ordinary));
    let [decl] = &module_decls(&module)[..] else {
        panic!("one module declaration")
    };
    let kinds: Vec<_> = decl.children().map(|c| c.kind()).collect();
    assert_eq!(kinds[0], SyntaxKind::ANNOTATION, "annotations lead it");
    assert_eq!(*kinds.last().unwrap(), SyntaxKind::MODULE_BODY);
    assert!(
        decl.children_with_tokens()
            .filter_map(|e| e.into_token())
            .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "open"),
        "`open` belongs to the declaration"
    );
}

#[test]
fn the_same_text_under_another_name_is_an_ordinary_unit() {
    let text = "class module { }";
    let mut db = db();
    for (id, path) in [
        (1, "Module.java"),
        (2, "module-info.jav"),
        (3, "module-info.java.bak"),
        (4, "src/package-info.java"),
        (5, ""),
    ] {
        let sf = add(&mut db, id, path, text, Language::Java);
        let ordinary = dump(&parse_java(text, ParseMode::Full).tree().syntax().clone());
        assert_eq!(queried(&db, sf, ParseMode::Full).0, ordinary, "{path:?}");
        assert!(ordinary.contains("CLASS_DECL"));
    }
    // The module entry point reads the same text as no class.
    let as_module = dump(&parse_java_module(text).tree().syntax().clone());
    assert!(!as_module.contains("CLASS_DECL"));
}

#[test]
fn a_misplaced_declaration_stays_a_declaration_of_the_ordinary_unit() {
    let text = "module m { }";
    let mut db = db();
    let sf = add(&mut db, 1, "Other.java", text, Language::Java);
    for mode in [ParseMode::Diet, ParseMode::Full] {
        let result = if mode == ParseMode::Diet {
            diet_cst(&db, sf)
        } else {
            full_cst(&db, sf)
        };
        assert_eq!(module_decls(&result.cst()).len(), 1, "{mode:?}");
        assert!(result.errors.is_empty());
    }
}

#[test]
fn a_descriptor_only_in_java_takes_the_module_entry_point() {
    let mut db = db();
    let sf = add(
        &mut db,
        1,
        "module-info.java",
        "fun main() {}",
        Language::Kotlin,
    );
    let kotlin = crate::parse_kotlin("fun main() {}", ParseMode::Full);
    assert_eq!(
        dump(&full_cst(&db, sf).cst()),
        dump(&kotlin.tree().syntax().clone())
    );
}

#[test]
fn a_descriptor_diet_request_reads_the_whole_descriptor() {
    let mut db = db();
    let sf = add(&mut db, 1, "m/module-info.java", MODULE, Language::Java);
    assert_eq!(diet_cst(&db, sf), full_cst(&db, sf));
}

#[test]
fn a_rename_reparses_the_file_under_its_new_entry_point() {
    let text = "module m { requires a; }";
    let mut db = db();
    let sf = add(&mut db, 1, "A.java", text, Language::Java);
    let as_unit = full_cst(&db, sf);
    sf.set_path(&mut db).to("m/module-info.java".into());
    let as_descriptor = full_cst(&db, sf);
    assert_eq!(
        dump(&as_descriptor.cst()),
        dump(&parse_java_module(text).tree().syntax().clone())
    );
    sf.set_path(&mut db).to("A.java".into());
    assert_eq!(full_cst(&db, sf), as_unit);
}

#[test]
fn a_rename_that_keeps_the_entry_point_keeps_the_parse() {
    let mut db = db();
    let sf = add(&mut db, 1, "a/module-info.java", MODULE, Language::Java);
    let before = full_cst(&db, sf);
    sf.set_path(&mut db).to("b/module-info.java".into());
    assert_eq!(full_cst(&db, sf), before);
}

#[test]
fn an_edit_of_a_descriptor_equals_a_fresh_parse() {
    let edits = [
        ("exports a.b", "exports a.bc"),
        ("requires transitive", "requires"),
        ("{ requires", "{ requires static"),
        ("uses f.G;", "uses f.G"),
        ("@Deprecated ", ""),
        ("com.example", "com."),
    ];
    for (from, to) in edits {
        let mut db = db();
        let sf = add(&mut db, 1, "m/module-info.java", MODULE, Language::Java);
        let _ = (diet_cst(&db, sf), full_cst(&db, sf));
        let start = MODULE.find(from).unwrap();
        let range = rowan::TextRange::at(
            u32::try_from(start).unwrap().into(),
            u32::try_from(from.len()).unwrap().into(),
        );
        edit_open_document(&mut db, sf, &TextEdit::new(range, to));
        let edited = sf.content(&db).to_string();
        for mode in [ParseMode::Diet, ParseMode::Full] {
            assert_eq!(
                queried(&db, sf, mode),
                direct("m/module-info.java", &edited, mode),
                "{from:?} -> {to:?} {mode:?}"
            );
        }
    }
}

#[test]
fn a_second_declaration_is_kept_for_the_check_that_reports_it() {
    let text = "module a { } module b { }";
    let tree = parse_java_module(text).tree().syntax().clone();
    assert_eq!(module_decls(&tree).len(), 2);
    assert!(parse_java_module(text).errors().is_empty());
}

#[test]
fn an_empty_descriptor_has_no_declaration_and_no_error() {
    for text in ["", "// nothing\n"] {
        let parse = parse_java_module(text);
        assert!(parse.errors().is_empty(), "{text:?}");
        assert!(module_decls(&parse.tree().syntax().clone()).is_empty());
    }
}

#[test]
fn a_package_before_the_module_is_parsed_as_a_package() {
    let text = "package p; module m { }";
    let tree = parse_java_module(text).tree().syntax().clone();
    assert_eq!(
        tree.children().map(|c| c.kind()).collect::<Vec<_>>(),
        [SyntaxKind::PACKAGE_DECL, SyntaxKind::MODULE_DECL]
    );
}

#[test]
fn only_the_actual_module_word_follows_open() {
    // `open` alone, or before another word, starts no module declaration.
    for text in ["open class A { }", "open foo { }"] {
        let tree = parse_java(text, ParseMode::Full).tree().syntax().clone();
        assert!(module_decls(&tree).is_empty(), "{text}");
    }
    // A name `open` or `transitive` is an identifier elsewhere.
    for text in [
        "module open { requires transitive; }",
        "open module open { requires transitive transitive; }",
    ] {
        let tree = parse_java_module(text).tree().syntax().clone();
        assert_eq!(module_decls(&tree).len(), 1, "{text}");
        assert!(parse_java_module(text).errors().is_empty(), "{text}");
    }
}

#[test]
fn every_contextual_word_is_read_by_its_text_and_static_by_its_kind() {
    let text = "open module m { requires static transitive a; exports b to c; opens d to e; \
                uses f; provides g with h; }";
    let parse = parse_java_module(text);
    assert!(parse.errors().is_empty());
    let tokens: Vec<_> = parse
        .tree()
        .syntax()
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .collect();
    for word in [
        "open",
        "module",
        "requires",
        "transitive",
        "exports",
        "to",
        "opens",
        "uses",
        "provides",
        "with",
    ] {
        assert!(
            tokens
                .iter()
                .any(|t| t.text() == word && t.kind() == SyntaxKind::IDENT),
            "{word} is an IDENT"
        );
    }
    assert!(
        tokens
            .iter()
            .any(|t| t.text() == "static" && t.kind() == SyntaxKind::STATIC_KW)
    );
}

#[test]
fn the_module_entry_point_counts_its_parser_checks_like_the_ordinary_one() {
    let kind = vlie_common::DiagnosticKind::JExpectedModuleDirective;
    let before = vlie_common::counters::check_executions(kind);
    let _ = parse_java_module(MODULE);
    assert!(vlie_common::counters::check_executions(kind) > before);
}
