// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Multi-interaction tests across `imports.rs`, `imports/organize.rs`,
//! `imports/resolution.rs`, `imports/header.rs`, and `imports/lines.rs`.

use std::num::NonZeroU16;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{AliasImports, Language, StaticImports};
use vlie_ide_source_generation::formatting::ImportLayout;
use vlie_ide_source_generation::imports::{
    Changes, ImportBlock, ImportGroup, header_end, organized_edit,
};
use vlie_parse_queries::{ParseMode, SyntaxNode};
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

fn parse_root(text: &str, language: Language) -> SyntaxNode {
    let parse = vlie_parse_queries::parse_text("", text, language, ParseMode::Full);
    SyntaxNode::new_root(parse.green().clone())
}

#[test]
fn expanding_one_wildcard_unlocks_collapsing_another_package_in_the_same_pass() {
    // Package `a` has Alpha, Beta, Clash; package `b` has Clash, Delta.
    // File imports `a.Alpha`, `a.Beta`, `b.*`, and uses `Alpha`, `Beta`, `Delta` (NOT `Clash`).
    // Initially `b.*` is expanded to `b.Delta` (only 1 used < threshold 2).
    // Once `b.*` is gone, collapsing `a.Alpha` + `a.Beta` -> `a.*` no longer
    // conflicts on `Clash`, so BOTH happen in one `organized_edit` call!
    let others = [
        "package a; public class Alpha {}",
        "package a; public class Beta {}",
        "package a; public class Clash {}",
        "package b; public class Clash {}",
        "package b; public class Delta {}",
    ];
    let main = "package p;\n\
                import a.Alpha;\n\
                import a.Beta;\n\
                import b.*;\n\
                class C { Alpha x; Beta y; Delta z; }\n";
    let (db, file) = java_workspace(&others, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let after = applied(
        main,
        organized_edit(db.db(), file, &block, &changes, layout),
    );
    assert_eq!(
        after,
        "package p;\n\
         import a.*;\n\
         import b.Delta;\n\
         class C { Alpha x; Beta y; Delta z; }\n"
    );
}

#[test]
fn doc_comment_references_count_as_used_for_wildcard_expansion_and_collapse() {
    let others = [
        "package lib; public class Alpha {}",
        "package lib; public class Beta {}",
    ];
    // `Beta` is only referenced in a Javadoc `{@link Beta}` tag.
    // With threshold 2, `lib.*` supplies both `Alpha` (code) and `Beta` (doc),
    // so `lib.*` stays unexpanded.
    let main = "package p;\n\
                import lib.*;\n\
                /** See {@link Beta}. */\n\
                class C { Alpha a; }\n";
    let (db, file) = java_workspace(&others, main);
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

    // With threshold 3, `lib.*` expands to both `Alpha` and `Beta`.
    let layout3 = ImportLayout::default().with_thresholds(nz(3), None);
    let after = applied(
        main,
        organized_edit(db.db(), file, &block, &changes, layout3),
    );
    assert_eq!(
        after,
        "package p;\n\
         import lib.Alpha;\n\
         import lib.Beta;\n\
         /** See {@link Beta}. */\n\
         class C { Alpha a; }\n"
    );
}

#[test]
fn markdown_doc_references_count_as_used_for_collapse() {
    let others = [
        "package lib; public class Alpha {}",
        "package lib; public class Beta {}",
    ];
    let main = "package p;\n\
                import lib.Alpha;\n\
                import lib.Beta;\n\
                /// Uses [Alpha] and [Beta].\n\
                class C {}\n";
    let (db, file) = java_workspace(&others, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), None);
    let after = applied(
        main,
        organized_edit(db.db(), file, &block, &changes, layout),
    );
    assert_eq!(
        after,
        "package p;\n\
         import lib.*;\n\
         /// Uses [Alpha] and [Beta].\n\
         class C {}\n"
    );
}

#[test]
fn all_four_import_layout_combinations_organize_idempotently() {
    let java_text = "package p;\n\
                     import static z.Z.z;\n\
                     import b.B;\n\
                     import module java.sql;\n\
                     import static a.A.a;\n\
                     import a.A;\n\
                     import module java.base;\n\
                     class X {}\n";
    let kt_text = "package k\n\
                   import z.Z as ZAlias\n\
                   import c.C\n\
                   import a.A as AAlias\n\
                   import b.B\n\
                   class K\n";

    for statics in [StaticImports::Last, StaticImports::First] {
        for aliases in [AliasImports::Sorted, AliasImports::Last] {
            let layout = ImportLayout::new(statics, aliases);

            let j_block = ImportBlock::from_text("X.java", java_text, Language::Java);
            let j_after = applied(java_text, j_block.organize(java_text, &[], layout));
            let j_again = ImportBlock::from_text("X.java", &j_after, Language::Java);
            assert_eq!(
                j_again.organize(&j_after, &[], layout),
                None,
                "Java not idempotent for {layout:?}:\n{j_after}"
            );

            let k_block = ImportBlock::from_text("K.kt", kt_text, Language::Kotlin);
            let k_after = applied(kt_text, k_block.organize(kt_text, &[], layout));
            let k_again = ImportBlock::from_text("K.kt", &k_after, Language::Kotlin);
            assert_eq!(
                k_again.organize(&k_after, &[], layout),
                None,
                "Kotlin not idempotent for {layout:?}:\n{k_after}"
            );
        }
    }
}

#[test]
fn simultaneous_remove_add_and_repath_across_all_three_java_groups() {
    let text = "package p;\n\n\
                import module java.xml;\n\
                import a.RemoveMe;\n\
                import b.MoveMe;\n\
                import static s.Old.val;\n\n\
                class X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(block.imports().len(), 4);
    assert_eq!(block.imports()[0].group, ImportGroup::Module);
    assert_eq!(block.imports()[1].group, ImportGroup::Type);
    assert_eq!(block.imports()[2].group, ImportGroup::Type);
    assert_eq!(block.imports()[3].group, ImportGroup::Static);

    let after = applied(
        text,
        block.edit_repathing(
            text,
            &[1],
            &["c.Added".into(), "a.First".into()],
            &[
                (0, "java.base".into()),
                (2, "z.Moved".into()),
                (3, "a.New.val".into()),
            ],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        after,
        "package p;\n\n\
         import module java.base;\n\n\
         import a.First;\n\
         import c.Added;\n\
         import z.Moved;\n\n\
         import static a.New.val;\n\n\
         class X {}\n"
    );
}

#[test]
fn import_block_at_distinguishes_adjacent_imports_on_one_line() {
    let text = "import a.A; import b.B; import c.C;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(block.imports().len(), 3);

    for (idx, imp) in block.imports().iter().enumerate() {
        assert_eq!(block.at(imp.statement), Some(idx));
        let mid = imp.statement.start() + TextSize::from(2);
        assert_eq!(block.at(TextRange::empty(mid)), Some(idx));
    }

    // The space between `import a.A;` and `import b.B;` is not inside either
    // statement, though cursors at exact boundaries match their statement.
    let after_a = block.imports()[0].statement.end();
    assert_eq!(block.at(TextRange::empty(after_a)), Some(0));
    let start_b = block.imports()[1].statement.start();
    assert_eq!(block.at(TextRange::empty(start_b)), Some(1));
}

#[test]
fn kotlin_script_header_shebang_spdx_and_file_annotations_interact_cleanly() {
    let script = "#!/usr/bin/env kotlin\n\
                  // SPDX-FileCopyrightText: 2027 Vlie Development Team\n\
                  // SPDX-License-Identifier: Apache-2.0\n\n\
                  @file:JvmName(\"Tool\")\n\n\
                  val x = 1\n";
    let root = parse_root(script, Language::KotlinScript);
    let expected_end = TextSize::of(
        "#!/usr/bin/env kotlin\n\
         // SPDX-FileCopyrightText: 2027 Vlie Development Team\n\
         // SPDX-License-Identifier: Apache-2.0\n\n\
         @file:JvmName(\"Tool\")",
    );
    assert_eq!(header_end(&root, script), Some(expected_end));

    let block = ImportBlock::from_text("tool.kts", script, Language::KotlinScript);
    let after = applied(
        script,
        block.edit(
            script,
            &[],
            &["a.in.Box".into(), "java.util.List".into()],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        after,
        "#!/usr/bin/env kotlin\n\
         // SPDX-FileCopyrightText: 2027 Vlie Development Team\n\
         // SPDX-License-Identifier: Apache-2.0\n\n\
         @file:JvmName(\"Tool\")\n\n\
         import a.`in`.Box\n\
         import java.util.List\n\n\
         val x = 1\n"
    );
}

#[test]
fn java_organized_edit_does_not_expand_wildcard_when_type_and_static_thresholds_are_separate() {
    let others = [
        "package lib; public class Alpha {}",
        "package lib; public class Beta {}",
        "package lib; public class Utils { public static int one() { return 1; } public static int two() { return 2; } }",
    ];
    let main = "package p;\n\
                import lib.*;\n\
                import static lib.Utils.one;\n\
                import static lib.Utils.two;\n\
                class C { Alpha a; int x = one() + two(); }\n";
    let (db, file) = java_workspace(&others, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: true,
    };
    // Only static threshold configured: type wildcard `lib.*` is untouched,
    // while static singles collapse to `lib.Utils.*`.
    let layout = ImportLayout::default().with_thresholds(None, nz(2));
    let after = applied(
        main,
        organized_edit(db.db(), file, &block, &changes, layout),
    );
    assert_eq!(
        after,
        "package p;\n\
         import lib.*;\n\n\
         import static lib.Utils.*;\n\
         class C { Alpha a; int x = one() + two(); }\n"
    );
}

#[test]
fn kotlin_repathing_with_duplicate_aliases_and_backticks() {
    let text = "import a.`in`.First as AliasA\n\
                import b.Second\n\
                import c.Third as AliasC\n\
                class K\n";
    let block = ImportBlock::from_text("K.kt", text, Language::Kotlin);
    let layout = ImportLayout::new(StaticImports::Last, AliasImports::Last);
    let after = applied(
        text,
        block.edit_repathing(
            text,
            &[],
            &["a.is.Added".into()],
            &[(0, "z.fun.Moved".into()), (1, "a.First".into())],
            layout,
        ),
    );
    assert_eq!(
        after,
        "import a.First\n\
         import a.`is`.Added\n\n\
         import c.Third as AliasC\n\
         import z.`fun`.Moved as AliasA\n\
         class K\n"
    );
}

#[test]
fn organized_edit_with_thresholds_false_never_collapses_or_expands() {
    let others = [
        "package lib; public class Alpha {}",
        "package lib; public class Beta {}",
    ];
    let main = "package p;\nimport lib.Beta;\nimport lib.Alpha;\nclass C { Alpha a; Beta b; }\n";
    let (db, file) = java_workspace(&others, main);
    let block = ImportBlock::of(db.db(), file);
    let changes = Changes {
        remove: &[],
        add: &[],
        thresholds: false,
    };
    let layout = ImportLayout::default().with_thresholds(nz(2), nz(2));
    let after = applied(
        main,
        organized_edit(db.db(), file, &block, &changes, layout),
    );
    assert_eq!(
        after,
        "package p;\nimport lib.Alpha;\nimport lib.Beta;\nclass C { Alpha a; Beta b; }\n"
    );
}

#[test]
fn organized_edit_on_empty_kotlin_file_with_keyword_add() {
    let main = "package p\n\nclass K\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(main).0;
    db.seal_workspace();
    let block = ImportBlock::of(db.db(), file);
    let add = [SmolStr::new("a.in.Foo")];
    let changes = Changes {
        remove: &[],
        add: &add,
        thresholds: true,
    };
    let after = applied(
        main,
        organized_edit(db.db(), file, &block, &changes, ImportLayout::default()),
    );
    assert_eq!(after, "package p\n\nimport a.`in`.Foo\n\nclass K\n");
}
