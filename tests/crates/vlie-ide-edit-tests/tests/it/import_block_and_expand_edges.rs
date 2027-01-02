// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional unit tests for `vlie_ide_edit::imports` (`import_transaction`,
//! `ExpandOnDemandImport`, and `ExpandStaticImport` scenarios).

use rowan::{TextRange, TextSize};
use vlie_core::{AliasImports, Language, StaticImports};
use vlie_ide_edit::code_action_api::CodeActionProvider;
use vlie_ide_edit::formatting::{FormatOptions, ImportLayout};
use vlie_ide_edit::imports::expand::{ExpandOnDemandImport, ExpandStaticImport};
use vlie_ide_edit::imports::import_transaction;
use vlie_ide_edit::transaction::apply;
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

fn run_on_demand(db: &TestDb, file: SourceFile, range: TextRange) -> String {
    let offered = ExpandOnDemandImport.offer_range(db.db(), file, range);
    assert_eq!(offered.len(), 1, "expected one offer, got {offered:?}");
    let tx = ExpandOnDemandImport
        .compute(&[], db.db(), file, &offered[0].1, &FormatOptions::default())
        .expect("handles data")
        .expect("valid tx");
    let source = file.content(db.db());
    apply(source, &tx.file_edits[0].edits)
}

fn run_static(db: &TestDb, file: SourceFile, range: TextRange) -> String {
    let offered = ExpandStaticImport.offer_range(db.db(), file, range);
    assert_eq!(offered.len(), 1, "expected one offer, got {offered:?}");
    let tx = ExpandStaticImport
        .compute(&[], db.db(), file, &offered[0].1, &FormatOptions::default())
        .expect("handles data")
        .expect("valid tx");
    let source = file.content(db.db());
    apply(source, &tx.file_edits[0].edits)
}

#[test]
fn import_transaction_inserts_into_default_package_and_preserves_header_comments() {
    let mut db = TestDb::new();
    let default_pkg = "public class Root {}\n";
    let (f1, _) = db.add_file_at("Root.java", default_pkg, Language::Java);

    let with_header = "// License header\npackage app;\n\npublic class App {}\n";
    let (f2, _) = db.add_file_at("app/App.java", with_header, Language::Java);

    let kt_header = "// Header\npackage app\n\nclass App\n";
    let (f3, _) = db.add_file_at("app/App.kt", kt_header, Language::Kotlin);
    db.seal_workspace();

    let opts = FormatOptions::default();

    let tx1 = import_transaction(db.db(), f1, "java.util.List", &opts).unwrap();
    let out1 = apply(default_pkg, &tx1.file_edits[0].edits);
    assert_eq!(out1, "import java.util.List;\n\npublic class Root {}\n");

    let tx2 = import_transaction(db.db(), f2, "java.util.Map", &opts).unwrap();
    let out2 = apply(with_header, &tx2.file_edits[0].edits);
    assert!(
        out2.starts_with("// License header\npackage app;\n"),
        "{out2}"
    );
    assert!(out2.contains("import java.util.Map;\n"), "{out2}");

    let tx3 = import_transaction(db.db(), f3, "kotlin.collections.Map", &opts).unwrap();
    let out3 = apply(kt_header, &tx3.file_edits[0].edits);
    assert!(out3.starts_with("// Header\npackage app\n"), "{out3}");
    assert!(out3.contains("import kotlin.collections.Map\n"), "{out3}");
}

#[test]
fn import_transaction_orders_multiple_additions_with_static_and_alias_layouts() {
    let mut db = TestDb::new();
    let java_src = "package app;\n\nimport static z.Last.x;\n\nimport a.First;\n\nclass A {}\n";
    let (jfile, _) = db.add_file_at("app/A.java", java_src, Language::Java);

    let kt_src = "package app\n\nimport d.Delta\nimport b.Beta as B\n\nclass K\n";
    let (kfile, _) = db.add_file_at("app/K.kt", kt_src, Language::Kotlin);
    db.seal_workspace();

    let statics_first = FormatOptions::default().with_imports(ImportLayout {
        static_imports: StaticImports::First,
        ..ImportLayout::default()
    });
    let tx_j = import_transaction(db.db(), jfile, "m.Middle", &statics_first).unwrap();
    let out_j = apply(java_src, &tx_j.file_edits[0].edits);
    assert!(
        out_j.find("import static z.Last.x;").unwrap() < out_j.find("import a.First;").unwrap(),
        "{out_j}"
    );
    assert!(
        out_j.find("import a.First;").unwrap() < out_j.find("import m.Middle;").unwrap(),
        "{out_j}"
    );

    let aliases_last = FormatOptions::default().with_imports(ImportLayout {
        alias_imports: AliasImports::Last,
        ..ImportLayout::default()
    });
    let tx_k = import_transaction(db.db(), kfile, "a.Alpha", &aliases_last).unwrap();
    let out_k = apply(kt_src, &tx_k.file_edits[0].edits);
    assert!(
        out_k.find("import a.Alpha").unwrap() < out_k.find("import d.Delta").unwrap(),
        "{out_k}"
    );
    assert!(
        out_k.find("import d.Delta").unwrap() < out_k.find("import b.Beta as B").unwrap(),
        "{out_k}"
    );
}

#[test]
fn expand_on_demand_targets_only_selected_wildcard_among_multiple_wildcards() {
    let mut db = TestDb::new();
    db.add_file_at(
        "p1/One.java",
        "package p1;\npublic class One {}\n",
        Language::Java,
    );
    db.add_file_at(
        "p2/Two.java",
        "package p2;\npublic class Two {}\n",
        Language::Java,
    );
    let source = "\
package app;

import p1.*;
import p2.*;

public class Main {
    One a;
    Two b;
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    // Expanding p1.* leaves p2.* untouched.
    let out = run_on_demand(&db, file, span_of(source, "p1.*"));
    assert!(out.contains("import p1.One;"), "{out}");
    assert!(!out.contains("import p1.*;"), "{out}");
    assert!(out.contains("import p2.*;"), "{out}");

    // Cursor at empty offset inside p2.* expands only p2.*.
    let p2_start = span_of(source, "import p2.*;").start();
    let out2 = run_on_demand(&db, file, TextRange::empty(p2_start));
    assert!(out2.contains("import p1.*;"), "{out2}");
    assert!(out2.contains("import p2.Two;"), "{out2}");
    assert!(!out2.contains("import p2.*;"), "{out2}");
}

#[test]
fn expand_static_import_qualifies_static_fields_and_nested_types_independently() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Config.java",
        "\
package lib;
public class Config {
    public static final int PORT = 8080;
    public static class Builder {}
}
",
        Language::Java,
    );
    db.add_file_at(
        "lib/Extra.java",
        "package lib;\npublic class Extra {\n    public static final int LIMIT = 10;\n}\n",
        Language::Java,
    );
    let source = "\
package app;

import static lib.Config.PORT;
import static lib.Config.Builder;
import static lib.Extra.LIMIT;

public class Server {
    int port = PORT;
    Builder b;
    int limit = LIMIT;
}
";
    let (file, _) = db.add_file_at("app/Server.java", source, Language::Java);
    db.seal_workspace();

    // Qualifying PORT leaves Builder and LIMIT static imports intact.
    let out_port = run_static(&db, file, rspan_of(source, "PORT"));
    assert!(out_port.contains("import lib.Config;"), "{out_port}");
    assert!(out_port.contains("int port = Config.PORT;"), "{out_port}");
    assert!(
        !out_port.contains("import static lib.Config.PORT;"),
        "{out_port}"
    );
    assert!(
        out_port.contains("import static lib.Config.Builder;"),
        "{out_port}"
    );
    assert!(
        out_port.contains("import static lib.Extra.LIMIT;"),
        "{out_port}"
    );

    // Qualifying nested static type Builder qualifies type use and imports Config.
    let out_builder = run_static(&db, file, rspan_of(source, "Builder"));
    assert!(out_builder.contains("import lib.Config;"), "{out_builder}");
    assert!(out_builder.contains("Config.Builder b;"), "{out_builder}");
    assert!(
        !out_builder.contains("import static lib.Config.Builder;"),
        "{out_builder}"
    );
}

#[test]
fn expand_static_import_for_same_package_owner_adds_no_redundant_import() {
    let mut db = TestDb::new();
    db.add_file_at(
        "app/Helpers.java",
        "package app;\npublic class Helpers {\n    public static int value() { return 7; }\n}\n",
        Language::Java,
    );
    let source = "\
package app;

import static app.Helpers.value;

public class Consumer {
    int v = value();
}
";
    let (file, _) = db.add_file_at("app/Consumer.java", source, Language::Java);
    db.seal_workspace();

    let out = run_static(
        &db,
        file,
        span_of(source, "import static app.Helpers.value;"),
    );
    assert!(out.contains("int v = Helpers.value();"), "{out}");
    assert!(!out.contains("import static app.Helpers.value;"), "{out}");
    assert!(
        !out.contains("import app.Helpers;"),
        "same-package owner is already in scope: {out}"
    );
}

#[test]
fn expand_on_demand_deduplicates_against_existing_single_import() {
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
    let source = "\
package app;

import lib.Alpha;
import lib.*;

public class Main {
    Alpha a;
    Beta b;
}
";
    let (file, _) = db.add_file_at("app/Main.java", source, Language::Java);
    db.seal_workspace();

    let out = run_on_demand(&db, file, span_of(source, "import lib.*;"));
    assert!(!out.contains("import lib.*;"), "{out}");
    assert!(out.contains("import lib.Alpha;"), "{out}");
    assert!(out.contains("import lib.Beta;"), "{out}");
    assert_eq!(out.matches("import lib.Alpha;").count(), 1, "{out}");
}

#[test]
fn expand_static_import_qualifies_across_multiple_methods_and_ignores_unrelated_names() {
    let mut db = TestDb::new();
    db.add_file_at(
        "lib/Calc.java",
        "package lib;\npublic class Calc {\n    public static int inc(int x) { return x + 1; }\n}\n",
        Language::Java,
    );
    let source = "\
package app;

import static lib.Calc.inc;

public class Multi {
    int localHelper(int x) { return x; }
    int first() { return inc(1); }
    int second() { return localHelper(inc(2)); }
}
";
    let (file, _) = db.add_file_at("app/Multi.java", source, Language::Java);
    db.seal_workspace();

    // Cursor on unrelated identifier `localHelper` offers nothing.
    assert!(
        ExpandStaticImport
            .offer_range(db.db(), file, rspan_of(source, "localHelper"))
            .is_empty()
    );

    // Cursor on `inc` qualifies both call sites across methods.
    let out = run_static(&db, file, rspan_of(source, "inc"));
    assert!(out.contains("import lib.Calc;"), "{out}");
    assert!(out.contains("return Calc.inc(1);"), "{out}");
    assert!(out.contains("return localHelper(Calc.inc(2));"), "{out}");
    assert!(!out.contains("import static lib.Calc.inc;"), "{out}");
}

#[test]
fn import_transaction_handles_default_package_kotlin_and_existing_script_imports() {
    let mut db = TestDb::new();
    let kt_default = "class Standalone\n";
    let (kt_file, _) = db.add_file_at("Standalone.kt", kt_default, Language::Kotlin);

    let kts_src = "import z.Zeta\n\nval v = 1\n";
    let (kts_file, _) = db.add_file_at("run.kts", kts_src, Language::KotlinScript);
    db.seal_workspace();

    let opts = FormatOptions::default();

    let kt_tx = import_transaction(db.db(), kt_file, "a.Alpha", &opts).unwrap();
    let kt_out = apply(kt_default, &kt_tx.file_edits[0].edits);
    assert_eq!(kt_out, "import a.Alpha\n\nclass Standalone\n");

    let kts_tx = import_transaction(db.db(), kts_file, "a.Alpha", &opts).unwrap();
    let kts_out = apply(kts_src, &kts_tx.file_edits[0].edits);
    assert_eq!(kts_out, "import a.Alpha\nimport z.Zeta\n\nval v = 1\n");
}
