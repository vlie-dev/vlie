// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `rename/edits.rs` (`name_slot`, `alias_uses`, `kept_import`)
//! and `rename/occurrences.rs` (raw strings, text blocks, Unicode escapes,
//! local scope filtering, and constructor parameter documentation).

use rowan::TextSize;
use vlie_core::{Language, config_defaults::RenameOptions};
use vlie_ide_edit::transaction::{RefactoringTransaction, apply};
use vlie_ide_rename::rename::{RenameError, rename};
use vlie_salsa::{SourceFile, TestDb};

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn applied(db: &TestDb, file: SourceFile, tx: &RefactoringTransaction) -> String {
    let id = file.file_id(db.db());
    let text = file.content(db.db());
    match tx.file_edits.iter().find(|e| e.file == id) {
        Some(edit) => apply(text, &edit.edits),
        None => text.to_string(),
    }
}

fn enable_text_occurrences(db: &mut TestDb) {
    db.db_mut().set_rename_options(RenameOptions {
        rename_accessors: false,
        rename_in_strings_and_comments: true,
    });
}

#[test]
fn name_slot_allows_yield_for_qualified_generic_call_and_refuses_unqualified_call() {
    let qualified = "package p;\nclass Box {\n    <T> T run(T x) { return x; }\n    String use(Box a) { return a.<String>run(\"ok\"); }\n}\n";
    let unqualified = "package p;\nclass Box {\n    int run() { return 1; }\n    int use() { return run(); }\n}\n";
    let mut db = TestDb::new();
    let (q_file, _) = db.add_file_at("src/p/Box.java", qualified, Language::Java);
    let (u_file, _) = db.add_file_at("src/q/Box.java", unqualified, Language::Java);
    db.seal_workspace();

    // `a.<String>run("ok")` is qualified, so `name_slot` classifies it as Ordinary and allows `yield`.
    let tx = rename(db.db(), q_file, at(qualified, "run", 0), "yield").unwrap();
    let out = applied(&db, q_file, &tx);
    assert!(out.contains("<T> T yield(T x)"));
    assert!(out.contains("a.<String>yield(\"ok\")"));

    // Unqualified `run()` cannot be spelled `yield()` in Java.
    assert_eq!(
        rename(db.db(), u_file, at(unqualified, "run", 0), "yield"),
        Err(RenameError::NotRenamable {
            reason: "to `yield`, which no unqualified Java call can name",
        })
    );
}

#[test]
fn name_slot_rejects_restricted_type_names_for_java_classes() {
    let java = "package p;\nclass Alpha {\n    Alpha self() { return this; }\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Alpha.java", java, Language::Java);
    db.seal_workspace();

    for restricted in ["record", "var", "yield", "sealed", "permits"] {
        assert!(
            matches!(
                rename(db.db(), file, at(java, "Alpha", 0), restricted),
                Err(RenameError::InvalidName(_))
            ),
            "restricted type name `{restricted}` must be rejected"
        );
    }
}

#[test]
fn alias_uses_preserve_extension_function_and_extension_property_aliases_on_receivers() {
    let decl = "package p\nfun String.tag(): Int = length\nval String.badge: Int get() = length\n";
    let user = "package q\nimport p.tag as mark\nimport p.badge as label\nfun f(s: String): Int = s.mark() + s.label\n";
    let mut db = TestDb::new();
    let (decl_file, _) = db.add_file_at("src/p/Ext.kt", decl, Language::Kotlin);
    let (user_file, _) = db.add_file_at("src/q/User.kt", user, Language::Kotlin);
    db.seal_workspace();

    let tx_fun = rename(db.db(), decl_file, at(decl, "tag", 0), "stamp").unwrap();
    assert!(applied(&db, decl_file, &tx_fun).contains("fun String.stamp(): Int"));
    assert_eq!(
        applied(&db, user_file, &tx_fun),
        "package q\nimport p.stamp as mark\nimport p.badge as label\nfun f(s: String): Int = s.mark() + s.label\n"
    );

    let tx_prop = rename(db.db(), decl_file, at(decl, "badge", 0), "emblem").unwrap();
    assert!(applied(&db, decl_file, &tx_prop).contains("val String.emblem: Int"));
    assert_eq!(
        applied(&db, user_file, &tx_prop),
        "package q\nimport p.tag as mark\nimport p.emblem as label\nfun f(s: String): Int = s.mark() + s.label\n"
    );
}

#[test]
fn alias_uses_preserve_short_string_template_alias_reference() {
    let decl = "package p\nval greeting: String = \"hi\"\n";
    let user = "package q\nimport p.greeting as hello\nfun render(): String = \"say $hello and ${hello}\"\n";
    let mut db = TestDb::new();
    let (decl_file, _) = db.add_file_at("src/p/Decl.kt", decl, Language::Kotlin);
    let (user_file, _) = db.add_file_at("src/q/User.kt", user, Language::Kotlin);
    db.seal_workspace();

    let tx = rename(db.db(), decl_file, at(decl, "greeting", 0), "salutation").unwrap();
    assert!(applied(&db, decl_file, &tx).contains("val salutation: String"));
    assert_eq!(
        applied(&db, user_file, &tx),
        "package q\nimport p.salutation as hello\nfun render(): String = \"say $hello and ${hello}\"\n"
    );
}

#[test]
fn alias_uses_still_renames_qualified_non_extension_reference() {
    let decl = "package p\nclass Box\n";
    let user = "package q\nimport p.Box as Box\nfun f(a: Box, b: p.Box): Box = b\n";
    let mut db = TestDb::new();
    let (decl_file, _) = db.add_file_at("src/p/Box.kt", decl, Language::Kotlin);
    let (user_file, _) = db.add_file_at("src/q/User.kt", user, Language::Kotlin);
    db.seal_workspace();

    let tx = rename(db.db(), decl_file, at(decl, "Box", 0), "Crate").unwrap();
    let out = applied(&db, user_file, &tx);
    // The import path and the qualified `p.Box` rename, while unqualified `Box` alias uses stay.
    assert!(out.contains("import p.Crate as Box"));
    assert!(out.contains("b: p.Crate"));
    assert!(out.contains("a: Box"));
}

#[test]
fn kept_import_duplicates_shared_java_static_import_for_overloaded_methods() {
    let util = "package p;\npublic class Util {\n    public static int calc() { return 1; }\n    public static int calc(int x) { return x; }\n}\n";
    let user = "package q;\nimport static p.Util.calc;\nclass User {\n    int f() { return calc() + calc(2); }\n}\n";
    let mut db = TestDb::new();
    let (util_file, _) = db.add_file_at("src/p/Util.java", util, Language::Java);
    let (user_file, _) = db.add_file_at("src/q/User.java", user, Language::Java);
    db.seal_workspace();

    let tx = rename(db.db(), util_file, at(util, "calc", 0), "compute").unwrap();
    let out_user = applied(&db, user_file, &tx);
    assert!(out_user.contains("import static p.Util.calc;"));
    assert!(out_user.contains("import static p.Util.compute;"));
    assert!(out_user.contains("return compute() + calc(2);"));
}

#[test]
fn kept_import_handles_kotlin_import_with_trailing_comment_and_shared_overload() {
    let decl = "package p\nfun work(): Int = 1\nfun work(n: Int): Int = n\n";
    let user = "package q\nimport p.work // shared\nfun f(): Int = work() + work(2)\n";
    let mut db = TestDb::new();
    let (decl_file, _) = db.add_file_at("src/p/Work.kt", decl, Language::Kotlin);
    let (user_file, _) = db.add_file_at("src/q/User.kt", user, Language::Kotlin);
    db.seal_workspace();

    let tx = rename(db.db(), decl_file, at(decl, "work", 0), "task").unwrap();
    let out_user = applied(&db, user_file, &tx);
    assert!(out_user.contains("import p.work"));
    assert!(out_user.contains("import p.task"));
    assert!(out_user.contains("task() + work(2)"));
}

#[test]
fn kotlin_raw_triple_quoted_strings_do_not_treat_backslashes_as_escapes() {
    let kt = "package p\nclass Box {\n    val item: Int = 1\n    val raw: String = \"\"\"\\item and item\"\"\"\n    val templ: String = \"\"\"\\item $item \\item\"\"\"\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.kt", kt, Language::Kotlin);
    db.seal_workspace();
    enable_text_occurrences(&mut db);

    let tx = rename(db.db(), file, at(kt, "item", 0), "entry").unwrap();
    let out = applied(&db, file, &tx);
    assert!(out.contains("\"\"\"\\entry and entry\"\"\""));
    assert!(out.contains("\"\"\"\\entry $entry \\entry\"\"\""));
}

#[test]
fn java_text_blocks_treat_backslashes_as_escapes_and_pair_escaped_backslashes() {
    let java = "package p;\nclass Box {\n    int note = 1;\n    String blk = \"\"\"\n        \\note\n        \\\\note\n        plain note\n        \"\"\";\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", java, Language::Java);
    db.seal_workspace();
    enable_text_occurrences(&mut db);

    let tx = rename(db.db(), file, at(java, "note", 0), "memo").unwrap();
    let out = applied(&db, file, &tx);
    // `\note` starts with `\n` escape (consumes `n`), so it is skipped.
    assert!(out.contains("\\note"));
    // `\\note` has paired backslashes, so `note` is ordinary text and is renamed.
    assert!(out.contains("\\\\memo"));
    assert!(out.contains("plain memo"));
}

#[test]
fn java_unicode_escapes_including_multiple_u_prefixes_are_not_renamed_as_words() {
    let java = "package p;\nclass Esc {\n    int u0061 = 1;\n    int uuuu0061 = 2;\n    String s1 = \"\\u0061 and u0061\";\n    String s2 = \"\\uuuu0061 and uuuu0061\";\n}\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Esc.java", java, Language::Java);
    db.seal_workspace();
    enable_text_occurrences(&mut db);

    let tx1 = rename(db.db(), file, at(java, "u0061", 0), "alpha").unwrap();
    let out1 = applied(&db, file, &tx1);
    assert!(out1.contains("String s1 = \"\\u0061 and alpha\";"));

    let tx2 = rename(db.db(), file, at(java, "uuuu0061", 0), "beta").unwrap();
    let out2 = applied(&db, file, &tx2);
    assert!(out2.contains("String s2 = \"\\uuuu0061 and beta\";"));
}

#[test]
fn local_variable_textual_occurrences_respect_declaration_order_and_block_scope() {
    let java = r#"package p;
class ScopedText {
    void f(boolean flag) {
        String before = "token";
        // token before
        if (flag) {
            int token = 1;
            String inside = "token";
            int x = /* token inside */ token;
        }
        String after = "token";
        // token after
    }
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/ScopedText.java", java, Language::Java);
    db.seal_workspace();
    enable_text_occurrences(&mut db);

    let tx = rename(
        db.db(),
        file,
        at(java, "int token =", 0) + TextSize::from(4),
        "marker",
    )
    .unwrap();
    let out = applied(&db, file, &tx);
    // Before declaration and outside block remain unchanged.
    assert!(out.contains("String before = \"token\";"));
    assert!(out.contains("// token before"));
    assert!(out.contains("String after = \"token\";"));
    assert!(out.contains("// token after"));
    // Inside the block after declaration, both string and comment are renamed.
    assert!(out.contains("int marker = 1;"));
    assert!(out.contains("String inside = \"marker\";"));
    assert!(out.contains("int x = /* marker inside */ marker;"));
}

#[test]
fn local_parameter_textual_occurrences_do_not_edit_other_files() {
    let decl = "package p\nfun greet(label: String): String {\n    // label in body\n    return label\n}\n";
    let caller = "package q\nimport p.greet\nfun use(): String {\n    // label in caller\n    val s = \"label\"\n    return greet(label = s)\n}\n";
    let mut db = TestDb::new();
    let (decl_file, _) = db.add_file_at("src/p/Greet.kt", decl, Language::Kotlin);
    let (caller_file, _) = db.add_file_at("src/q/Use.kt", caller, Language::Kotlin);
    db.seal_workspace();
    enable_text_occurrences(&mut db);

    let tx = rename(db.db(), decl_file, at(decl, "label", 0), "title").unwrap();
    let out_decl = applied(&db, decl_file, &tx);
    assert!(out_decl.contains("// title in body"));
    assert!(out_decl.contains("fun greet(title: String)"));

    let out_caller = applied(&db, caller_file, &tx);
    // Named argument label updates, but comments/strings in the caller file stay untouched.
    assert!(out_caller.contains("greet(title = s)"));
    assert!(out_caller.contains("// label in caller"));
    assert!(out_caller.contains("val s = \"label\""));
}

#[test]
fn parameter_doc_updates_javadoc_on_java_constructors() {
    let java = r#"package p;
/** Doc mentioning count outside constructor. */
class Box {
    /**
     * Builds a box with count items.
     * @param count the initial count
     */
    Box(int count) {
        int x = count;
    }
    /** Another doc mentioning count. */
    void other() {}
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Box.java", java, Language::Java);
    db.seal_workspace();
    enable_text_occurrences(&mut db);

    let tx = rename(
        db.db(),
        file,
        at(java, "int count", 0) + TextSize::from(4),
        "size",
    )
    .unwrap();
    let out = applied(&db, file, &tx);
    assert!(out.contains("Doc mentioning count outside constructor."));
    assert!(out.contains("Builds a box with size items."));
    assert!(out.contains("@param size the initial size"));
    assert!(out.contains("Another doc mentioning count."));
}

#[test]
fn parameter_doc_updates_kdoc_on_kotlin_primary_and_secondary_constructors() {
    let kt = r#"package p
class Primary /** @param width the width */ constructor(width: Int) {
    val w = width
    /**
     * Secondary with depth.
     * @param depth the depth
     */
    constructor(depth: Int, extra: Int) : this(depth + extra)
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/Primary.kt", kt, Language::Kotlin);
    db.seal_workspace();
    enable_text_occurrences(&mut db);

    let tx_primary = rename(db.db(), file, at(kt, "width: Int", 0), "span").unwrap();
    let out_primary = applied(&db, file, &tx_primary);
    assert!(out_primary.contains("@param span the span"));
    assert!(out_primary.contains("constructor(span: Int)"));

    let tx_secondary = rename(db.db(), file, at(kt, "depth: Int", 0), "extent").unwrap();
    let out_secondary = applied(&db, file, &tx_secondary);
    assert!(out_secondary.contains("Secondary with extent."));
    assert!(out_secondary.contains("@param extent the extent"));
    assert!(out_secondary.contains("constructor(extent: Int, extra: Int)"));
}

#[test]
fn doc_comment_tags_with_at_prefix_are_skipped_by_textual_occurrences() {
    let java = r#"package p;
class DocTag {
    /**
     * @param param explains param
     */
    void run(int param) {}
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/p/DocTag.java", java, Language::Java);
    db.seal_workspace();
    enable_text_occurrences(&mut db);

    let tx = rename(
        db.db(),
        file,
        at(java, "int param", 0) + TextSize::from(4),
        "arg",
    )
    .unwrap();
    let out = applied(&db, file, &tx);
    // `@param` tag itself stays `@param`, while the parameter name and description update.
    assert!(out.contains("@param arg explains arg"));
}
