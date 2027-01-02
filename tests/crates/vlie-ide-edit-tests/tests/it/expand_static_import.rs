// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_ide_edit::imports::expand::ExpandStaticImport`.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_edit::code_action_api::{CodeActionData, CodeActionKind, CodeActionProvider};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::imports::expand::ExpandStaticImport;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_salsa::{SourceFile, TestDb};

fn span_of(source: &str, needle: &str) -> TextRange {
    let start = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in:\n{source}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn rspan_of(source: &str, needle: &str) -> TextRange {
    let start = source
        .rfind(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in:\n{source}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn qualify(db: &TestDb, file: SourceFile, range: TextRange) -> (String, String) {
    let offered = ExpandStaticImport.offer_range(db.db(), file, range);
    assert_eq!(offered.len(), 1, "expected one offer, got {offered:?}");
    let (title, data) = &offered[0];
    let tx = ExpandStaticImport
        .compute(&[], db.db(), file, data, &FormatOptions::default())
        .expect("ExpandStaticImport handles its own data")
        .expect("ExpandStaticImport transaction validates");
    let source = file.content(db.db());
    let updated = tx
        .file_edits
        .first()
        .map_or_else(|| source.to_string(), |fe| apply(source, &fe.edits));
    (title.clone(), updated)
}

#[test]
fn expand_static_import_provider_metadata_is_java_rewrite() {
    let data = CodeActionData::ExpandStaticImport { start: 0, end: 5 };
    assert_eq!(ExpandStaticImport.kind(), CodeActionKind::Rewrite);
    assert_eq!(ExpandStaticImport.languages(), &[Language::Java]);
    assert_eq!(ExpandStaticImport.id(&data), "expand-static-import");
    assert_eq!(ExpandStaticImport.min_level(), None);
    assert_eq!(ExpandStaticImport.max_level(), None);
}

#[test]
fn expand_static_import_from_use_site_and_import_statement_imports_free_owner() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Util.java",
        "\
package lib;
public class Util {
    public static int twice(int x) { return x * 2; }
    public static final int BASE = 10;
}
",
        Language::Java,
    );
    let source = "\
package app;

import static lib.Util.twice;

public class Main {
    int a = twice(1);
    int b = twice(2);
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    // Trigger from use site (Request::Name).
    let (use_title, use_out) = qualify(&db, file, rspan_of(source, "twice"));
    assert_eq!(use_title, "Qualify the uses of 'twice'");
    assert!(use_out.contains("import lib.Util;"), "{use_out}");
    assert!(
        !use_out.contains("import static lib.Util.twice;"),
        "{use_out}"
    );
    assert!(use_out.contains("int a = Util.twice(1);"), "{use_out}");
    assert!(use_out.contains("int b = Util.twice(2);"), "{use_out}");

    // Trigger from import statement (Request::Import).
    let (imp_title, imp_out) = qualify(&db, file, span_of(source, "import static lib.Util.twice;"));
    assert_eq!(imp_title, "Qualify the uses of 'lib.Util.twice'");
    assert_eq!(imp_out, use_out);
}

#[test]
fn expand_static_wildcard_from_name_keeps_wildcard_when_other_members_remain() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/MathOps.java",
        "\
package lib;
public class MathOps {
    public static int add(int a, int b) { return a + b; }
    public static int mul(int a, int b) { return a * b; }
}
",
        Language::Java,
    );
    let source = "\
package app;

import static lib.MathOps.*;

public class Calc {
    int x = add(1, 2);
    int y = mul(3, 4);
}
";
    let (file, _) = db.add_file_at("app/Calc.java", source, Language::Java);
    db.seal_workspace();

    // Qualifying only `add` from its use site keeps `import static lib.MathOps.*;` for `mul`.
    let (name_title, name_out) = qualify(&db, file, rspan_of(source, "add"));
    assert_eq!(name_title, "Qualify the uses of 'add'");
    assert!(name_out.contains("import lib.MathOps;"), "{name_out}");
    assert!(
        name_out.contains("import static lib.MathOps.*;"),
        "{name_out}"
    );
    assert!(name_out.contains("MathOps.add(1, 2)"), "{name_out}");
    assert!(name_out.contains("int y = mul(3, 4);"), "{name_out}");

    // Qualifying from the wildcard import itself qualifies both and removes the wildcard.
    let (imp_title, imp_out) = qualify(&db, file, span_of(source, "import static lib.MathOps.*;"));
    assert_eq!(imp_title, "Qualify the uses of 'lib.MathOps.*'");
    assert!(imp_out.contains("import lib.MathOps;"), "{imp_out}");
    assert!(
        !imp_out.contains("import static lib.MathOps.*;"),
        "{imp_out}"
    );
    assert!(imp_out.contains("MathOps.add(1, 2)"), "{imp_out}");
    assert!(imp_out.contains("MathOps.mul(3, 4)"), "{imp_out}");
}

#[test]
fn expand_static_import_uses_simple_name_when_owner_is_already_in_scope() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Util.java",
        "package lib;\npublic class Util {\n    public static int f() { return 1; }\n}\n",
        Language::Java,
    );
    let source = "\
package app;

import lib.Util;
import static lib.Util.f;

public class Main {
    Util u;
    int x = f();
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    let (_, updated) = qualify(&db, file, span_of(source, "import static lib.Util.f;"));
    assert!(updated.contains("int x = Util.f();"), "{updated}");
    assert!(!updated.contains("import static lib.Util.f;"), "{updated}");
    // Does not duplicate `import lib.Util;`.
    assert_eq!(updated.matches("import lib.Util;").count(), 1, "{updated}");
}

#[test]
fn expand_static_import_uses_fqn_when_owner_simple_name_is_hidden() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Util.java",
        "package lib;\npublic class Util {\n    public static int f() { return 1; }\n}\n",
        Language::Java,
    );
    // Another class named Util in `other` is imported and used, hiding `lib.Util`'s simple name.
    db.add_file_at(
        "other/Util.java",
        "package other;\npublic class Util {}\n",
        Language::Java,
    );
    let source = "\
package app;

import other.Util;
import static lib.Util.f;

public class Main {
    Util otherUtil;
    int x = f();
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    let (_, updated) = qualify(&db, file, span_of(source, "import static lib.Util.f;"));
    assert!(updated.contains("int x = lib.Util.f();"), "{updated}");
    assert!(!updated.contains("import lib.Util;"), "{updated}");
    assert!(!updated.contains("import static lib.Util.f;"), "{updated}");
}

#[test]
fn expand_static_import_refuses_when_both_simple_name_and_package_prefix_are_shadowed() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Util.java",
        "package lib;\npublic class Util {\n    public static int f() { return 1; }\n}\n",
        Language::Java,
    );
    // Local variable `Util` shadows simple name AND local variable `lib` shadows package prefix.
    let source = "\
package app;

import static lib.Util.f;

public class Main {
    void m() {
        int Util = 1;
        int lib = 2;
        int x = f() + Util + lib;
    }
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    assert!(
        ExpandStaticImport
            .offer_range(db.db(), file, span_of(source, "import static lib.Util.f;"))
            .is_empty(),
        "must refuse when neither simple name nor package prefix resolves"
    );
    assert!(
        ExpandStaticImport
            .offer_range(db.db(), file, rspan_of(source, "f"))
            .is_empty()
    );
}

#[test]
fn expand_static_import_leaves_enum_case_labels_unqualified_in_stmt_expr_and_parens() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Color.java",
        "package lib;\npublic enum Color { RED, GREEN }\n",
        Language::Java,
    );
    let source = "\
package app;

import lib.Color;
import static lib.Color.RED;

public class Paint {
    int stmt(Color c) {
        switch (c) {
            case RED: return 1;
            default: return 0;
        }
    }
    int expr(Color c) {
        return switch ((c)) {
            case RED -> 1;
            default -> 0;
        };
    }
    Color value() {
        return RED;
    }
}
";
    let (file, _) = db.add_file_at("app/Paint.java", source, Language::Java);
    db.seal_workspace();

    let (_, updated) = qualify(&db, file, span_of(source, "import static lib.Color.RED;"));
    // Both switch case labels stay unqualified.
    assert!(updated.contains("case RED: return 1;"), "{updated}");
    assert!(updated.contains("case RED -> 1;"), "{updated}");
    // Non-case use IS qualified.
    assert!(updated.contains("return Color.RED;"), "{updated}");
    assert!(
        !updated.contains("import static lib.Color.RED;"),
        "{updated}"
    );

    // When the ONLY use of RED is inside a switch case label, no rewrite is offered.
    let only_case = "\
package app;

import lib.Color;
import static lib.Color.RED;

public class OnlyCase {
    int stmt(Color c) {
        switch ((c)) {
            case RED: return 1;
            default: return 0;
        }
    }
}
";
    let (only_file, _) = db.add_file_at("app/OnlyCase.java", only_case, Language::Java);
    db.seal_workspace();
    assert!(
        ExpandStaticImport
            .offer_range(
                db.db(),
                only_file,
                span_of(only_case, "import static lib.Color.RED;")
            )
            .is_empty()
    );
}

#[test]
fn expand_static_wildcard_keeps_import_when_unresolved_nested_static_type_may_need_it() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Holder.java",
        "\
package lib;
public class Holder {
    public static int ping() { return 1; }
    public static class Nested {}
}
",
        Language::Java,
    );
    // `Nested()` is an unresolved method-like call whose name matches `Holder.Nested`
    // in Namespace::Type, so expanding `import static lib.Holder.*;` must qualify `ping()`
    // while keeping the wildcard import alive!
    let source = "\
package app;

import static lib.Holder.*;

public class Use {
    int a = ping();
    void broken() {
        Nested();
    }
}
";
    let (file, _) = db.add_file_at("app/Use.java", source, Language::Java);
    db.seal_workspace();

    let (_, updated) = qualify(&db, file, span_of(source, "import static lib.Holder.*;"));
    assert!(updated.contains("Holder.ping()"), "{updated}");
    assert!(
        updated.contains("import static lib.Holder.*;"),
        "wildcard must be kept for unresolved Nested candidate: {updated}"
    );
}

#[test]
fn expand_static_import_compute_handles_error_paths_and_unused_imports() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Util.java",
        "package lib;\npublic class Util { public static int f() { return 1; } }\n",
        Language::Java,
    );
    let source = "\
package app;

import static lib.Util.f;

public class Unused {}
";
    let (file, id) = db.add_file_at("app/Unused.java", source, Language::Java);
    db.seal_workspace();

    let opts = FormatOptions::default();

    // Unused static import has no uses to qualify -> offer_range empty.
    assert!(
        ExpandStaticImport
            .offer_range(db.db(), file, span_of(source, "import static lib.Util.f;"))
            .is_empty()
    );

    // Non-ExpandStaticImport data returns None.
    assert!(
        ExpandStaticImport
            .compute(
                &[],
                db.db(),
                file,
                &CodeActionData::RemoveImport { start: 0, end: 5 },
                &opts,
            )
            .is_none()
    );

    // Inverted range start > end returns StaleContent.
    assert_eq!(
        ExpandStaticImport
            .compute(
                &[],
                db.db(),
                file,
                &CodeActionData::ExpandStaticImport { start: 15, end: 5 },
                &opts,
            )
            .expect("handles ExpandStaticImport"),
        Err(TransactionError::StaleContent(id))
    );

    // Valid range with no qualifiable static import returns StaleContent.
    let imp_range = span_of(source, "import static lib.Util.f;");
    assert_eq!(
        ExpandStaticImport
            .compute(
                &[],
                db.db(),
                file,
                &CodeActionData::ExpandStaticImport {
                    start: imp_range.start().into(),
                    end: imp_range.end().into(),
                },
                &opts,
            )
            .expect("handles ExpandStaticImport"),
        Err(TransactionError::StaleContent(id))
    );
}
