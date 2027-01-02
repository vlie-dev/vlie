// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Direct unit tests of `vlie_ide_source_generation::imports::{Changes, organized_edit}`.

use std::num::NonZeroU16;

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::{AliasImports, StaticImports};
use vlie_ide_source_generation::formatting::ImportLayout;
use vlie_ide_source_generation::imports::{Changes, ImportBlock, organized_edit};
use vlie_salsa::{SourceFile, TestDb};

fn nz(n: u16) -> Option<NonZeroU16> {
    NonZeroU16::new(n)
}

fn applied(text: &str, edit: Option<(TextRange, String)>) -> String {
    let Some((range, insert)) = edit else {
        return text.to_owned();
    };
    let mut out = text.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), &insert);
    out
}

fn java_workspace(others: &[&str], main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for text in others {
        db.add_java(text);
    }
    let file = db.add_java(main).0;
    db.seal_workspace();
    (db, file)
}

fn kotlin_workspace(others: &[&str], main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for text in others {
        db.add_kotlin(text);
    }
    let file = db.add_kotlin(main).0;
    db.seal_workspace();
    (db, file)
}

const PKG_LIB: &[&str] = &[
    "package lib; public class Alpha {}",
    "package lib; public class Beta {}",
    "package lib; public class Gamma {}",
    "package lib; public class Utils { public static int one() { return 1; } public static int two() { return 2; } public static int three() { return 3; } }",
];

#[test]
fn organized_edit_applies_remove_and_add_without_thresholds() {
    let main = "package p;\nimport lib.Gamma;\nimport lib.Unused;\nimport lib.Alpha;\nclass C { Alpha a; Beta b; Gamma g; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let add = [SmolStr::new("lib.Beta")];
    let changes = Changes {
        remove: &[1],
        add: &add,
        thresholds: false,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport lib.Alpha;\nimport lib.Beta;\nimport lib.Gamma;\nclass C { Alpha a; Beta b; Gamma g; }\n"
    );
}

#[test]
fn organized_edit_collapses_type_imports_at_exact_threshold() {
    let main = "package p;\nimport lib.Beta;\nimport lib.Alpha;\nclass C { Alpha a; Beta b; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport lib.*;\nclass C { Alpha a; Beta b; }\n"
    );
}

#[test]
fn organized_edit_keeps_single_type_imports_below_threshold() {
    let main = "package p;\nimport lib.Beta;\nimport lib.Alpha;\nclass C { Alpha a; Beta b; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(3), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport lib.Alpha;\nimport lib.Beta;\nclass C { Alpha a; Beta b; }\n"
    );
}

#[test]
fn organized_edit_expands_wildcard_when_fewer_names_than_threshold_are_used() {
    let main = "package p;\nimport lib.*;\nclass C { Alpha a; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport lib.Alpha;\nclass C { Alpha a; }\n"
    );
}

#[test]
fn organized_edit_keeps_wildcard_when_used_names_meet_threshold() {
    let main = "package p;\nimport lib.*;\nclass C { Alpha a; Beta b; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(edit, None);
}

#[test]
fn organized_edit_collapses_and_expands_static_imports_by_static_threshold() {
    let main = "package p;\nimport static lib.Utils.two;\nimport static lib.Utils.one;\nclass C { int x = one() + two(); }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(None, nz(2));
    let collapsed = applied(
        main,
        organized_edit(db.db(), file, &block, &changes, layout),
    );
    assert_eq!(
        collapsed,
        "package p;\nimport static lib.Utils.*;\nclass C { int x = one() + two(); }\n"
    );

    // Expanding static wildcard when only 1 static member is used and threshold is 2.
    let single_use = "package p;\nimport static lib.Utils.*;\nclass C { int x = one(); }\n";
    let (db2, file2) = java_workspace(PKG_LIB, single_use);
    let block2 = ImportBlock::of(db2.db(), file2);
    let expanded = applied(
        single_use,
        organized_edit(db2.db(), file2, &block2, &changes, layout),
    );
    assert_eq!(
        expanded,
        "package p;\nimport static lib.Utils.one;\nclass C { int x = one(); }\n"
    );
}

#[test]
fn organized_edit_skips_thresholds_in_kotlin_even_when_configured() {
    let others = ["package lib\nclass Alpha", "package lib\nclass Beta"];
    let main = "package p\nimport lib.Beta\nimport lib.Alpha\nclass C(val a: Alpha, val b: Beta)\n";
    let (db, file) = kotlin_workspace(&others, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), nz(2));
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p\nimport lib.Alpha\nimport lib.Beta\nclass C(val a: Alpha, val b: Beta)\n"
    );
}

#[test]
fn organized_edit_quotes_kotlin_keyword_packages_when_organizing_and_adding() {
    let main = "package p\nimport z.Z\nimport a.A\nclass K\n";
    let (db, file) = kotlin_workspace(&[], main);
    let block = ImportBlock::of(db.db(), file);
    let add = [
        SmolStr::new("b.in.Box"),
        SmolStr::new("c.is.Flag"),
        SmolStr::new("d.fun.Runner"),
    ];
    let changes = Changes {
        remove: &[],
        add: &add,
        thresholds: false,
    };
    let edit = organized_edit(db.db(), file, &block, &changes, ImportLayout::default());
    assert_eq!(
        applied(main, edit),
        "package p\nimport a.A\nimport b.`in`.Box\nimport c.`is`.Flag\nimport d.`fun`.Runner\nimport z.Z\nclass K\n"
    );
}

#[test]
fn organized_edit_deduplicates_kotlin_optional_and_mandatory_backticks() {
    let main = "package p\nimport a.`Foo`\nimport b.`in`.Box\nimport c.Bar as `Baz`\nimport c.Bar as Baz\nclass K\n";
    let (db, file) = kotlin_workspace(&[], main);
    let block = ImportBlock::of(db.db(), file);
    let add = [SmolStr::new("a.Foo"), SmolStr::new("b.in.Box")];
    let changes = Changes {
        remove: &[],
        add: &add,
        thresholds: false,
    };
    let edit = organized_edit(db.db(), file, &block, &changes, ImportLayout::default());
    let out = applied(main, edit);
    assert_eq!(
        out,
        "package p\nimport a.`Foo`\nimport b.`in`.Box\nimport c.Bar as `Baz`\nclass K\n"
    );
}

#[test]
fn organized_edit_on_interleaved_block_inserts_adds_in_place_without_rewriting() {
    let main = "package p;\nimport lib.Beta;\n// keep order\nimport lib.Alpha;\nclass C { Alpha a; Beta b; Gamma g; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let add = [SmolStr::new("lib.Gamma")];
    let changes = Changes {
        remove: &[],
        add: &add,
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport lib.Beta;\n// keep order\nimport lib.Alpha;\nimport lib.Gamma;\nclass C { Alpha a; Beta b; Gamma g; }\n"
    );

    // Interleaved block with no adds returns None.
    let no_adds = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    assert_eq!(
        organized_edit(db.db(), file, &block, &no_adds, layout),
        None
    );
}

#[test]
fn organized_edit_on_empty_block_adds_requested_types() {
    let main = "package p;\n\nclass C { Alpha a; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let add = [SmolStr::new("lib.Beta"), SmolStr::new("lib.Alpha")];
    let changes = Changes {
        remove: &[],
        add: &add,
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\n\nimport lib.*;\n\nclass C { Alpha a; }\n"
    );
}

#[test]
fn unresolved_single_import_stops_wildcard_collapse() {
    let main = "package p;\nimport lib.Alpha;\nimport lib.Beta;\nimport lib.Missing;\nclass C { Alpha a; Beta b; Missing m; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    // `lib.Missing` is unresolved, so `lib.*` collapse must NOT happen.
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(edit, None);
}

#[test]
fn nonexistent_package_wildcard_is_not_expanded() {
    let main = "package p;\nimport nope.*;\nclass C {}\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    assert_eq!(
        organized_edit(db.db(), file, &block, &changes, layout),
        None
    );
}

#[test]
fn duplicate_imports_are_deduplicated_during_organize_with_thresholds() {
    let main = "package p;\nimport lib.Alpha;\nimport lib.Alpha;\nimport lib.Beta;\nimport lib.Beta;\nclass C { Alpha a; Beta b; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(3), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport lib.Alpha;\nimport lib.Beta;\nclass C { Alpha a; Beta b; }\n"
    );
}

#[test]
fn newly_added_imports_count_toward_collapse_threshold_in_one_pass() {
    let main = "package p;\nimport lib.Alpha;\nclass C { Alpha a; Beta b; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let add = [SmolStr::new("lib.Beta")];
    let changes = Changes {
        remove: &[],
        add: &add,
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport lib.*;\nclass C { Alpha a; Beta b; }\n"
    );
}

#[test]
fn wildcard_collapse_is_refused_when_it_would_cause_ambiguity_with_another_wildcard() {
    let others = [
        "package a; public class Alpha {}",
        "package a; public class Beta {}",
        "package a; public class Clash {}",
        "package b; public class Clash {}",
        "package b; public class Delta {}",
        "package b; public class Epsilon {}",
    ];
    let main = "package p;\nimport a.Alpha;\nimport a.Beta;\nimport b.*;\nclass C { Alpha x; Beta y; Clash c; Delta d; Epsilon e; }\n";
    let (db, file) = java_workspace(&others, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    // Collapsing `a.Alpha` + `a.Beta` into `a.*` would make `Clash` ambiguous
    // with `b.*`, so `same_meaning` blocks the collapse.
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(edit, None);
}

#[test]
fn redundant_singles_alongside_existing_wildcard_collapse_into_existing_wildcard() {
    let main = "package p;\nimport lib.*;\nimport lib.Alpha;\nimport lib.Beta;\nclass C { Alpha a; Beta b; }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let edit = organized_edit(db.db(), file, &block, &changes, layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport lib.*;\nclass C { Alpha a; Beta b; }\n"
    );
}

#[test]
fn organized_edit_respects_static_imports_first_and_alias_imports_last() {
    let main = "package p;\nimport lib.Alpha;\nimport static lib.Utils.one;\nclass C { Alpha a; int x = one(); }\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let layout = ImportLayout::new(StaticImports::First, AliasImports::Sorted);
    let edit = organized_edit(db.db(), file, &block, &Changes::default(), layout);
    assert_eq!(
        applied(main, edit),
        "package p;\nimport static lib.Utils.one;\n\nimport lib.Alpha;\nclass C { Alpha a; int x = one(); }\n"
    );

    let kt_main = "package p\nimport a.A as Alias\nimport b.B\nclass K\n";
    let (db_kt, file_kt) = kotlin_workspace(&[], kt_main);
    let block_kt = ImportBlock::of(db_kt.db(), file_kt);
    let layout_kt = ImportLayout::new(StaticImports::Last, AliasImports::Last);
    let edit_kt = organized_edit(
        db_kt.db(),
        file_kt,
        &block_kt,
        &Changes::default(),
        layout_kt,
    );
    assert_eq!(
        applied(kt_main, edit_kt),
        "package p\nimport b.B\n\nimport a.A as Alias\nclass K\n"
    );
}

#[test]
fn organized_edit_drops_unused_imports_even_when_all_removed() {
    let main = "package p;\nimport lib.Alpha;\nimport lib.Beta;\nclass C {}\n";
    let (db, file) = java_workspace(PKG_LIB, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[0, 1],
        add: &[],
        thresholds: false,
    };
    let edit = organized_edit(db.db(), file, &block, &changes, ImportLayout::default());
    assert_eq!(applied(main, edit), "package p;\nclass C {}\n");
}
