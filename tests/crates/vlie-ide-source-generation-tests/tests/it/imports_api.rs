// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct unit tests of `ImportBlock`, `Import`, `declares_top_level`, and
//! `declares_type` in `vlie_ide_source_generation::imports`.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{AliasImports, IndentStyle, Language, StaticImports};
use vlie_ide_source_generation::formatting::{FormatOptions, ImportLayout};
use vlie_ide_source_generation::imports::{
    ImportBlock, ImportGroup, declares_top_level, declares_type,
};
use vlie_salsa::{SourceFile, TestDb};

fn java(text: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    (db, file)
}

fn kotlin(text: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    (db, file)
}

fn applied(text: &str, edit: Option<(TextRange, String)>) -> String {
    let Some((range, insert)) = edit else {
        return text.to_owned();
    };
    let mut out = text.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), &insert);
    out
}

fn delete(text: &str, range: Option<TextRange>) -> String {
    let Some(range) = range else {
        return text.to_owned();
    };
    let mut out = text.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), "");
    out
}

#[test]
fn valid_path_accepts_well_formed_java_type_and_wildcard_paths() {
    for path in [
        "a.B",
        "java.util.List",
        "java.util.*",
        "java.util.Map.Entry",
        "com.example.pkg_1.Outer$Inner",
        "a.b.c.d.E",
    ] {
        assert!(
            ImportBlock::valid_path(path, Language::Java),
            "expected valid Java path: {path}"
        );
    }
}

#[test]
fn valid_path_rejects_malformed_or_non_type_java_paths() {
    for path in [
        "",
        "   ",
        "java.util.List;",
        "static java.lang.Math.max",
        "static java.lang.Math.*",
        "module java.base",
        "java.util.List as L",
        ".java.util.List",
        "java.util.List.",
        "java..util.List",
        "java.class.List",
        "java.int.List",
        "java.return.List",
        "java.util.List; class X {}",
        "java.util.List\nimport a.B",
        "java.util.*.*",
        "java.util.*.Foo",
        "*",
        "123.Foo",
        "java.util.List // comment",
    ] {
        assert!(
            !ImportBlock::valid_path(path, Language::Java),
            "expected invalid Java path: {path}"
        );
    }
}

#[test]
fn valid_path_accepts_well_formed_kotlin_and_script_paths() {
    for language in [Language::Kotlin, Language::KotlinScript] {
        for path in [
            "Foo",
            "a.B",
            "kotlin.collections.List",
            "kotlin.collections.*",
            "a.`in`.B",
            "a.`is`.*",
            "a.`object`.`fun`.C",
            "a.b.Outer.Inner",
        ] {
            assert!(
                ImportBlock::valid_path(path, language),
                "expected valid {language:?} path: {path}"
            );
        }
    }
}

#[test]
fn valid_path_rejects_malformed_or_aliased_kotlin_paths() {
    for language in [Language::Kotlin, Language::KotlinScript] {
        for path in [
            "",
            "   ",
            "a.B as C",
            "a.B; class X",
            "a.B\nimport c.D",
            "a.in.B",
            "a.fun.B",
            "a.object.B",
            "a..B",
            ".a.B",
            "a.B.",
            "*",
            "a.*.*",
            "123.B",
            "a.B // trailing",
        ] {
            assert!(
                !ImportBlock::valid_path(path, language),
                "expected invalid {language:?} path: {path}"
            );
        }
    }
}

#[test]
fn import_block_at_locates_exact_subrange_cursor_and_enclosing_ranges() {
    let text = "package p;\n\nimport a.A;\nimport b.B;\nimport c.C;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(block.imports().len(), 3);

    for (idx, import) in block.imports().iter().enumerate() {
        // Exact statement range.
        assert_eq!(block.at(import.statement), Some(idx));
        // Empty cursor at start, middle, and end.
        assert_eq!(
            block.at(TextRange::empty(import.statement.start())),
            Some(idx)
        );
        let mid = import.statement.start() + TextSize::from(4);
        assert_eq!(block.at(TextRange::empty(mid)), Some(idx));
        assert_eq!(
            block.at(TextRange::empty(import.statement.end())),
            Some(idx)
        );
        // Proper sub-range inside statement.
        let sub = TextRange::at(mid, TextSize::from(3));
        assert_eq!(block.at(sub), Some(idx));
        // Range enclosing the statement (its whole line).
        assert_eq!(block.at(import.line), Some(idx));
    }

    // Before first import (on package line) and after last import (on class).
    let pkg = TextRange::at(TextSize::from(0), TextSize::of("package p;"));
    assert_eq!(block.at(pkg), None);
    let cls_start = TextSize::try_from(text.find("class X").expect("class")).expect("offset");
    assert_eq!(
        block.at(TextRange::at(cls_start, TextSize::of("class"))),
        None
    );
}

#[test]
fn import_block_at_handles_empty_block_and_gaps_between_imports() {
    let empty = ImportBlock::from_text("A.java", "class A {}\n", Language::Java);
    assert_eq!(empty.at(TextRange::empty(TextSize::from(0))), None);
    assert_eq!(
        empty.at(TextRange::at(TextSize::from(0), TextSize::from(5))),
        None
    );

    let spaced = "import a.A;\n\n\nimport b.B;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", spaced, Language::Java);
    let blank_line = TextSize::try_from(spaced.find("\n\n\n").expect("gap") + 1).expect("offset");
    assert_eq!(block.at(TextRange::empty(blank_line)), None);
    assert_eq!(block.at(TextRange::at(blank_line, TextSize::from(1))), None);
}

#[test]
fn remove_one_deletes_single_import_without_touching_neighbors() {
    let text = "package p;\n\nimport a.A;\nimport b.B;\nimport c.C;\n\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let b_range = block.imports()[1].statement;
    assert_eq!(
        delete(text, block.remove_one(text, b_range)),
        "package p;\n\nimport a.A;\nimport c.C;\n\nclass X {}\n"
    );
    // Out-of-range returns None.
    assert_eq!(
        block.remove_one(text, TextRange::empty(TextSize::from(0))),
        None
    );
}

#[test]
fn remove_one_emptying_block_deletes_trailing_blank_line_lf_and_crlf() {
    let lf = "package p;\n\nimport a.A;\n\nclass X {}\n";
    let block_lf = ImportBlock::from_text("X.java", lf, Language::Java);
    assert_eq!(
        delete(lf, block_lf.remove_one(lf, block_lf.imports()[0].statement)),
        "package p;\n\nclass X {}\n"
    );

    let crlf = lf.replace('\n', "\r\n");
    let block_crlf = ImportBlock::from_text("X.java", &crlf, Language::Java);
    assert_eq!(
        delete(
            &crlf,
            block_crlf.remove_one(&crlf, block_crlf.imports()[0].statement)
        ),
        "package p;\r\n\r\nclass X {}\r\n"
    );
}

#[test]
fn remove_one_handles_last_import_without_blank_line_or_at_eof() {
    let no_blank = "package p;\nimport a.A;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", no_blank, Language::Java);
    assert_eq!(
        delete(
            no_blank,
            block.remove_one(no_blank, block.imports()[0].statement)
        ),
        "package p;\nclass X {}\n"
    );

    let at_eof = "import a.A;";
    let block_eof = ImportBlock::from_text("X.java", at_eof, Language::Java);
    assert_eq!(
        delete(
            at_eof,
            block_eof.remove_one(at_eof, block_eof.imports()[0].statement)
        ),
        ""
    );

    let kotlin_eof = "package k\nimport a.A";
    let block_kt = ImportBlock::from_text("X.kt", kotlin_eof, Language::Kotlin);
    assert_eq!(
        delete(
            kotlin_eof,
            block_kt.remove_one(kotlin_eof, block_kt.imports()[0].statement)
        ),
        "package k\n"
    );
}

#[test]
fn add_one_uses_format_options_import_layout() {
    let java_text = "package p;\n\nimport static z.Z.z;\nclass A {}\n";
    let java_block = ImportBlock::from_text("A.java", java_text, Language::Java);
    let mut opts = FormatOptions::new(IndentStyle::Spaces, 4, 100);
    opts.imports = ImportLayout::new(StaticImports::First, AliasImports::Sorted);
    let fqn = SmolStr::new("a.A");
    assert_eq!(
        applied(java_text, java_block.add_one(java_text, &fqn, &opts)),
        "package p;\n\nimport static z.Z.z;\n\nimport a.A;\nclass A {}\n"
    );

    // Already imported returns None.
    let existing = SmolStr::new("a.A");
    let already = "package p;\n\nimport a.A;\nclass A {}\n";
    let already_block = ImportBlock::from_text("A.java", already, Language::Java);
    assert_eq!(already_block.add_one(already, &existing, &opts), None);

    // Kotlin with AliasImports::Last.
    let kt_text = "package k\n\nimport a.A as Alias\nclass K\n";
    let kt_block = ImportBlock::from_text("K.kt", kt_text, Language::Kotlin);
    opts.imports = ImportLayout::new(StaticImports::Last, AliasImports::Last);
    let fqn = SmolStr::new("z.Z");
    assert_eq!(
        applied(kt_text, kt_block.add_one(kt_text, &fqn, &opts)),
        "package k\n\nimport z.Z\n\nimport a.A as Alias\nclass K\n"
    );
}

#[test]
fn declares_top_level_and_declares_type_for_java_declarations() {
    let text = "package p;\n\
                class Top { static class Mid { interface Deep {} } }\n\
                interface TopIface {}\n\
                enum TopEnum { A }\n\
                record TopRec(int x) {}\n";
    let (db, file) = java(text);
    for name in ["Top", "TopIface", "TopEnum", "TopRec"] {
        assert!(declares_top_level(db.db(), file, name), "top-level {name}");
        assert!(declares_type(db.db(), file, name), "type {name}");
    }
    for nested in ["Mid", "Deep"] {
        assert!(
            !declares_top_level(db.db(), file, nested),
            "not top-level {nested}"
        );
        assert!(declares_type(db.db(), file, nested), "nested type {nested}");
    }
    assert!(!declares_top_level(db.db(), file, "Missing"));
    assert!(!declares_type(db.db(), file, "Missing"));
}

#[test]
fn declares_top_level_and_declares_type_for_kotlin_declarations() {
    let text = "package k\n\
                typealias Alias = String\n\
                class Top {\n\
                    class Mid {\n\
                        object Deep\n\
                    }\n\
                }\n\
                object TopObj { class InnerObj }\n\
                fun topFn() {}\n";
    let (db, file) = kotlin(text);
    for name in ["Alias", "Top", "TopObj"] {
        assert!(declares_top_level(db.db(), file, name), "top-level {name}");
        assert!(declares_type(db.db(), file, name), "type {name}");
    }
    for nested in ["Mid", "Deep", "InnerObj"] {
        assert!(
            !declares_top_level(db.db(), file, nested),
            "not top-level {nested}"
        );
        assert!(declares_type(db.db(), file, nested), "nested type {nested}");
    }
    assert!(!declares_top_level(db.db(), file, "topFn"));
    assert!(!declares_type(db.db(), file, "topFn"));
    assert!(!declares_type(db.db(), file, "Missing"));
}

#[test]
fn import_takes_name_binds_type_and_is_on_demand_for_java_groups() {
    let text = "import module java.base;\n\
                import java.util.List;\n\
                import java.util.*;\n\
                import static java.lang.Math.max;\n\
                import static java.lang.Math.*;\n\
                class X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let imports = block.imports();
    assert_eq!(imports.len(), 5);

    // Module import
    assert_eq!(imports[0].group, ImportGroup::Module);
    assert!(!imports[0].is_on_demand());
    assert!(!imports[0].takes_name("base", "other.base"));
    assert!(!imports[0].binds_type("java.base"));

    // Single type import
    assert_eq!(imports[1].group, ImportGroup::Type);
    assert!(!imports[1].is_on_demand());
    assert!(imports[1].takes_name("List", "java.awt.List"));
    assert!(!imports[1].takes_name("List", "java.util.List"));
    assert!(!imports[1].takes_name("Map", "java.util.Map"));
    assert!(imports[1].binds_type("java.util.List"));
    assert!(!imports[1].binds_type("java.awt.List"));
    assert!(!imports[1].binds_type("java.util.Map"));

    // On-demand type import
    assert_eq!(imports[2].group, ImportGroup::Type);
    assert!(imports[2].is_on_demand());
    assert!(!imports[2].takes_name("List", "java.awt.List"));
    assert!(imports[2].binds_type("java.util.List"));
    assert!(imports[2].binds_type("java.util.Map"));
    assert!(!imports[2].binds_type("java.util.Map.Entry"));
    assert!(!imports[2].binds_type("List"));

    // Single static import
    assert_eq!(imports[3].group, ImportGroup::Static);
    assert!(!imports[3].is_on_demand());
    assert!(!imports[3].takes_name("max", "other.Math.max"));
    assert!(!imports[3].binds_type("java.lang.Math.max"));

    // On-demand static import
    assert_eq!(imports[4].group, ImportGroup::Static);
    assert!(imports[4].is_on_demand());
    assert!(!imports[4].takes_name("max", "other.Math.max"));
    assert!(!imports[4].binds_type("java.lang.Math.max"));
}

#[test]
fn import_takes_name_binds_type_and_is_on_demand_for_kotlin_aliases_and_backticks() {
    let text = "import a.Type as Alias\n\
                import b.`in`.Box\n\
                import c.`is`.*\n\
                class K\n";
    let block = ImportBlock::from_text("K.kt", text, Language::Kotlin);
    let imports = block.imports();
    assert_eq!(imports.len(), 3);

    // Aliased import binds the alias name (not the original simple name) and
    // never satisfies `binds_type` under its own name.
    assert!(!imports[0].is_on_demand());
    assert!(imports[0].takes_name("Alias", "other.Alias"));
    assert!(!imports[0].takes_name("Alias", "a.Type"));
    assert!(!imports[0].takes_name("Type", "other.Type"));
    assert!(!imports[0].binds_type("a.Type"));
    assert!(!imports[0].binds_type("a.Alias"));

    // Backticked single type import compares stripped segments.
    assert!(!imports[1].is_on_demand());
    assert!(imports[1].binds_type("b.in.Box"));
    assert!(imports[1].binds_type("b.`in`.Box"));
    assert!(imports[1].takes_name("Box", "other.Box"));
    assert!(!imports[1].takes_name("Box", "b.in.Box"));

    // Backticked on-demand import compares stripped package segments.
    assert!(imports[2].is_on_demand());
    assert!(imports[2].binds_type("c.is.Item"));
    assert!(!imports[2].binds_type("c.other.Item"));
    assert!(!imports[2].takes_name("Item", "other.Item"));
}

#[test]
fn imports_type_and_conflicting_work_across_mixed_block() {
    let text = "import a.First;\n\
                import b.*;\n\
                import static c.C.First;\n\
                import module java.base;\n\
                class X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert!(block.imports_type("a.First"));
    assert!(block.imports_type("b.Second"));
    assert!(!block.imports_type("d.Third"));
    assert!(!block.imports_type("c.C.First"));

    assert_eq!(
        block.conflicting("First", "d.First"),
        Some(&block.imports()[0])
    );
    assert_eq!(block.conflicting("First", "a.First"), None);
    assert_eq!(block.conflicting("Second", "d.Second"), None);
}
