// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_ide_edit::imports::import_transaction` and
//! `vlie_ide_edit::imports::expand::ExpandOnDemandImport`.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{Language, StaticImports};
use vlie_ide_edit::code_action_api::{CodeActionData, CodeActionKind, CodeActionProvider};
use vlie_ide_edit::formatting::{FormatOptions, ImportLayout, IndentStyle};
use vlie_ide_edit::imports::expand::ExpandOnDemandImport;
use vlie_ide_edit::imports::import_transaction;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_salsa::{SourceFile, TestDb};

fn span_of(source: &str, needle: &str) -> TextRange {
    let start = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in:\n{source}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn expand_on_demand_with(
    db: &TestDb,
    file: SourceFile,
    range: TextRange,
    options: &FormatOptions,
) -> (String, String) {
    let offered = ExpandOnDemandImport.offer_range(db.db(), file, range);
    assert_eq!(offered.len(), 1, "expected one offer, got {offered:?}");
    let (title, data) = &offered[0];
    let tx = ExpandOnDemandImport
        .compute(&[], db.db(), file, data, options)
        .expect("ExpandOnDemandImport handles its own data")
        .expect("ExpandOnDemandImport transaction validates");
    let source = file.content(db.db());
    let updated = tx
        .file_edits
        .first()
        .map_or_else(|| source.to_string(), |fe| apply(source, &fe.edits));
    (title.clone(), updated)
}

#[test]
fn import_transaction_is_empty_when_fqn_is_already_imported() {
    let mut db = TestDb::new();
    let java_src = "package p;\n\nimport a.Alpha;\n\nclass Host { Alpha a; }\n";
    let (java_file, _) = db.add_file_at("p/Host.java", java_src, Language::Java);
    let kt_src = "package p\n\nimport a.Alpha\n\nclass Host(val a: Alpha)\n";
    let (kt_file, _) = db.add_file_at("p/Host.kt", kt_src, Language::Kotlin);
    db.seal_workspace();

    let opts = FormatOptions::default();
    let java_tx = import_transaction(db.db(), java_file, "a.Alpha", &opts).unwrap();
    assert!(java_tx.is_empty());
    assert_eq!(java_tx.label, "Import 'a.Alpha'");

    let kt_tx = import_transaction(db.db(), kt_file, "a.Alpha", &opts).unwrap();
    assert!(kt_tx.is_empty());
}

#[test]
fn import_transaction_supports_kotlin_script_crlf_and_tab_options() {
    let mut db = TestDb::new();

    // KotlinScript (.kts) file.
    let kts_src = "import a.Alpha\n\nval x = 1\n";
    let (kts_file, _) = db.add_file_at("build.gradle.kts", kts_src, Language::KotlinScript);

    // CRLF Java file.
    let crlf_src = "package p;\r\n\r\nimport a.Alpha;\r\n\r\nclass C {}\r\n";
    let (crlf_file, _) = db.add_file_at("p/C.java", crlf_src, Language::Java);

    // Tabbed Java file with IndentStyle::Tabs.
    let tab_src = "package p;\n\nclass T {\n\tint x;\n}\n";
    let (tab_file, _) = db.add_file_at("p/T.java", tab_src, Language::Java);
    db.seal_workspace();

    let opts = FormatOptions::default();
    let kts_tx = import_transaction(db.db(), kts_file, "b.Beta", &opts).unwrap();
    let kts_out = apply(kts_src, &kts_tx.file_edits[0].edits);
    assert_eq!(kts_out, "import a.Alpha\nimport b.Beta\n\nval x = 1\n");

    let crlf_tx = import_transaction(db.db(), crlf_file, "b.Beta", &opts).unwrap();
    let crlf_out = apply(crlf_src, &crlf_tx.file_edits[0].edits);
    assert_eq!(
        crlf_out,
        "package p;\r\n\r\nimport a.Alpha;\r\nimport b.Beta;\r\n\r\nclass C {}\r\n"
    );

    let tab_opts = FormatOptions::new(IndentStyle::Tabs, 4, 120);
    let tab_tx = import_transaction(db.db(), tab_file, "a.Alpha", &tab_opts).unwrap();
    let tab_out = apply(tab_src, &tab_tx.file_edits[0].edits);
    assert!(tab_out.contains("import a.Alpha;\n"), "{tab_out}");
    assert!(tab_out.contains("\tint x;\n"), "{tab_out}");
}

#[test]
fn expand_on_demand_provider_metadata_is_java_rewrite() {
    let data = CodeActionData::ExpandOnDemandImport { start: 0, end: 10 };
    assert_eq!(ExpandOnDemandImport.kind(), CodeActionKind::Rewrite);
    assert_eq!(ExpandOnDemandImport.languages(), &[Language::Java]);
    assert_eq!(ExpandOnDemandImport.id(&data), "expand-on-demand-import");
    assert_eq!(ExpandOnDemandImport.min_level(), None);
    assert_eq!(ExpandOnDemandImport.max_level(), None);
}

#[test]
fn expand_on_demand_replaces_regular_wildcard_with_used_single_imports() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Alpha.java",
        "package lib;\npublic class Alpha {}\n",
        Language::Java,
    );
    db.add_file_at(
        "lib/Beta.java",
        "package lib;\npublic class Beta {}\n",
        Language::Java,
    );
    db.add_file_at(
        "lib/Unused.java",
        "package lib;\npublic class Unused {}\n",
        Language::Java,
    );
    let source = "\
package app;

import lib.*;

public class Main {
    Beta b;
    Alpha a;
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    let (title, updated) = expand_on_demand_with(
        &db,
        file,
        span_of(source, "import lib.*;"),
        &FormatOptions::default(),
    );
    assert_eq!(title, "Replace 'lib.*' with single imports");
    assert!(updated.contains("import lib.Alpha;"), "{updated}");
    assert!(updated.contains("import lib.Beta;"), "{updated}");
    assert!(!updated.contains("import lib.*;"), "{updated}");
    assert!(!updated.contains("Unused"), "{updated}");
    assert!(
        updated.find("import lib.Alpha;").unwrap() < updated.find("import lib.Beta;").unwrap(),
        "{updated}"
    );
}

#[test]
fn expand_on_demand_replaces_static_wildcard_with_used_static_imports() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Ops.java",
        "\
package lib;
public class Ops {
    public static int add(int a, int b) { return a + b; }
    public static int sub(int a, int b) { return a - b; }
    public static final int UNUSED = 0;
}
",
        Language::Java,
    );
    let source = "\
package app;

import static lib.Ops.*;

public class Calc {
    int r = sub(add(1, 2), 3);
}
";
    let (file, _) = db.add_file_at("app/Calc.java", source, Language::Java);
    db.seal_workspace();

    let (title, updated) = expand_on_demand_with(
        &db,
        file,
        span_of(source, "import static lib.Ops.*;"),
        &FormatOptions::default(),
    );
    assert_eq!(title, "Replace 'lib.Ops.*' with single imports");
    assert!(updated.contains("import static lib.Ops.add;"), "{updated}");
    assert!(updated.contains("import static lib.Ops.sub;"), "{updated}");
    assert!(!updated.contains("import static lib.Ops.*;"), "{updated}");
    assert!(!updated.contains("UNUSED"), "{updated}");
}

#[test]
fn expand_on_demand_removes_unused_wildcard_with_remove_title() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Alpha.java",
        "package lib;\npublic class Alpha {}\n",
        Language::Java,
    );
    let source = "\
package app;

import lib.*;

public class Empty {}
";
    let (file, _) = db.add_file_at("app/Empty.java", source, Language::Java);
    db.seal_workspace();

    let (title, updated) = expand_on_demand_with(
        &db,
        file,
        span_of(source, "import lib.*;"),
        &FormatOptions::default(),
    );
    assert_eq!(title, "Remove unused import 'lib.*'");
    assert!(!updated.contains("import lib.*;"), "{updated}");
    assert!(updated.contains("public class Empty {}"), "{updated}");
}

#[test]
fn expand_on_demand_skips_module_imports_single_imports_and_non_import_ranges() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Alpha.java",
        "package lib;\npublic class Alpha {}\n",
        Language::Java,
    );
    let source = "\
package app;

import module java.base;
import lib.Alpha;

public class Main {
    Alpha a;
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    // Module import is skipped.
    assert!(
        ExpandOnDemandImport
            .offer_range(db.db(), file, span_of(source, "import module java.base;"))
            .is_empty()
    );
    // Single import is skipped.
    assert!(
        ExpandOnDemandImport
            .offer_range(db.db(), file, span_of(source, "import lib.Alpha;"))
            .is_empty()
    );
    // Cursor outside import block is skipped.
    assert!(
        ExpandOnDemandImport
            .offer_range(db.db(), file, span_of(source, "Alpha a;"))
            .is_empty()
    );
}

#[test]
fn expand_on_demand_refuses_unknown_package_and_ambiguous_same_meaning_change() {
    let mut db = TestDb::new();
    db.add_file_at(
        "p1/Clash.java",
        "package p1;\npublic class Clash {}\n",
        Language::Java,
    );
    db.add_file_at(
        "p2/Clash.java",
        "package p2;\npublic class Clash {}\n",
        Language::Java,
    );

    // Unknown package wildcard has no supplier -> refused.
    let unknown_src = "package app;\nimport nonexistent.*;\nclass A {}\n";
    let (unknown_file, _) = db.add_file_at("app/A.java", unknown_src, Language::Java);

    // Two conflicting wildcards supplying Clash: before expansion Clash is ambiguous,
    // after expanding p1.* to single `import p1.Clash;` Clash would become unambiguous,
    // so `same_meaning` returns false and expansion is refused!
    let clash_src = "\
package app;

import p1.*;
import p2.*;

class UseClash {
    Clash c;
}
";
    let (clash_file, _) = db.add_file_at("app/UseClash.java", clash_src, Language::Java);
    db.seal_workspace();

    assert!(
        ExpandOnDemandImport
            .offer_range(
                db.db(),
                unknown_file,
                span_of(unknown_src, "import nonexistent.*;")
            )
            .is_empty()
    );
    assert!(
        ExpandOnDemandImport
            .offer_range(db.db(), clash_file, span_of(clash_src, "import p1.*;"))
            .is_empty()
    );
}

#[test]
fn expand_on_demand_respects_static_import_layout_option() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/A.java",
        "package lib;\npublic class A {}\n",
        Language::Java,
    );
    db.add_file_at(
        "lib/Ops.java",
        "package lib;\npublic class Ops { public static int f() { return 1; } }\n",
        Language::Java,
    );
    let source = "\
package app;

import lib.A;
import static lib.Ops.*;

class Main {
    A a;
    int x = f();
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    let statics_first = FormatOptions::default().with_imports(ImportLayout {
        static_imports: StaticImports::First,
        ..ImportLayout::default()
    });
    let (_, updated) = expand_on_demand_with(
        &db,
        file,
        span_of(source, "import static lib.Ops.*;"),
        &statics_first,
    );
    assert!(
        updated.find("import static lib.Ops.f;").unwrap() < updated.find("import lib.A;").unwrap(),
        "{updated}"
    );
}

#[test]
fn expand_on_demand_compute_handles_non_matching_data_invalid_bounds_and_stale_ranges() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Alpha.java",
        "package lib;\npublic class Alpha {}\n",
        Language::Java,
    );
    let source = "package app;\nimport lib.Alpha;\nclass Main { Alpha a; }\n";
    let (file, id) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    let opts = FormatOptions::default();

    // Non-ExpandOnDemandImport data returns None.
    assert!(
        ExpandOnDemandImport
            .compute(
                &[],
                db.db(),
                file,
                &CodeActionData::AddImport {
                    fqn: SmolStr::new_static("lib.Alpha"),
                },
                &opts,
            )
            .is_none()
    );

    // start > end returns StaleContent.
    let inverted = CodeActionData::ExpandOnDemandImport { start: 20, end: 10 };
    assert_eq!(
        ExpandOnDemandImport
            .compute(&[], db.db(), file, &inverted, &opts)
            .expect("handles ExpandOnDemandImport"),
        Err(TransactionError::StaleContent(id))
    );

    // Range pointing to a non-wildcard import returns StaleContent.
    let single_range = span_of(source, "import lib.Alpha;");
    let stale = CodeActionData::ExpandOnDemandImport {
        start: single_range.start().into(),
        end: single_range.end().into(),
    };
    assert_eq!(
        ExpandOnDemandImport
            .compute(&[], db.db(), file, &stale, &opts)
            .expect("handles ExpandOnDemandImport"),
        Err(TransactionError::StaleContent(id))
    );
}
