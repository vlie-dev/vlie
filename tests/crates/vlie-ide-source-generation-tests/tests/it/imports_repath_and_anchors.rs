// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of `ImportBlock` anchors (`InPlaceOf`, section anchors), Java
//! `ImportGroup::Module`, and `edit_repathing` edge cases.

use rowan::TextRange;
use vlie_core::{AliasImports, Language, StaticImports};
use vlie_ide_source_generation::formatting::ImportLayout;
use vlie_ide_source_generation::imports::{ImportBlock, ImportGroup};

fn applied(text: &str, edit: Option<(TextRange, String)>) -> String {
    let Some((range, insert)) = edit else {
        return text.to_owned();
    };
    let mut out = text.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), &insert);
    out
}

fn statics_first() -> ImportLayout {
    ImportLayout::new(StaticImports::First, AliasImports::Sorted)
}

fn aliases_last() -> ImportLayout {
    ImportLayout::new(StaticImports::Last, AliasImports::Last)
}

#[test]
fn in_place_of_replaces_all_existing_imports_with_single_or_multiple_adds() {
    let text = "package p;\n\nimport a.A;\nimport b.B;\n\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let edit = block.edit(text, &[0, 1], &["z.Z".into()], ImportLayout::default());
    assert_eq!(
        applied(text, edit),
        "package p;\n\nimport z.Z;\n\nclass X {}\n"
    );

    let edit_many = block.edit(
        text,
        &[0, 1],
        &["y.Y".into(), "c.C".into()],
        ImportLayout::default(),
    );
    assert_eq!(
        applied(text, edit_many),
        "package p;\n\nimport c.C;\nimport y.Y;\n\nclass X {}\n"
    );
}

#[test]
fn in_place_of_preserves_interleaved_comments_and_crlf() {
    let text = "package p;\r\n\r\nimport a.A; // keep\r\n\r\nclass X {}\r\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let edit = block.edit(text, &[0], &["b.B".into()], ImportLayout::default());
    assert_eq!(
        applied(text, edit),
        "package p;\r\n\r\nimport b.B;\r\n // keep\r\n\r\nclass X {}\r\n"
    );

    let indented = "package p;\n\n    import a.A;\n\nclass X {}\n";
    let block_ind = ImportBlock::from_text("X.java", indented, Language::Java);
    let edit_ind = block_ind.edit(
        indented,
        &[0],
        &["c.C".into(), "b.B".into()],
        ImportLayout::default(),
    );
    assert_eq!(
        applied(indented, edit_ind),
        "package p;\n\n    import b.B;\n    import c.C;\n\nclass X {}\n"
    );
}

#[test]
fn in_place_of_works_in_kotlin_when_replacing_entire_block() {
    let text = "package k\n\nimport a.A\nimport b.B\n\nclass K\n";
    let block = ImportBlock::from_text("K.kt", text, Language::Kotlin);
    let edit = block.edit(
        text,
        &[0, 1],
        &["d.D".into(), "c.C".into()],
        ImportLayout::default(),
    );
    assert_eq!(
        applied(text, edit),
        "package k\n\nimport c.C\nimport d.D\n\nclass K\n"
    );
}

#[test]
fn java_module_imports_organize_with_types_and_statics_under_both_layouts() {
    let text = "package p;\n\
                import static z.Z.z;\n\
                import java.util.List;\n\
                import module java.sql;\n\
                import module java.base;\n\
                import module java.base;\n\
                class A {}\n";
    let block = ImportBlock::from_text("A.java", text, Language::Java);
    assert_eq!(block.imports()[2].group, ImportGroup::Module);
    assert_eq!(block.imports()[2].path, "java.sql");

    let default_after = applied(text, block.organize(text, &[], ImportLayout::default()));
    assert_eq!(
        default_after,
        "package p;\n\
         import module java.base;\n\
         import module java.sql;\n\n\
         import java.util.List;\n\n\
         import static z.Z.z;\n\
         class A {}\n"
    );
    let recheck = ImportBlock::from_text("A.java", &default_after, Language::Java);
    assert_eq!(
        recheck.organize(&default_after, &[], ImportLayout::default()),
        None
    );

    let first_after = applied(text, block.organize(text, &[], statics_first()));
    assert_eq!(
        first_after,
        "package p;\n\
         import module java.base;\n\
         import module java.sql;\n\n\
         import static z.Z.z;\n\n\
         import java.util.List;\n\
         class A {}\n"
    );
    let recheck_first = ImportBlock::from_text("A.java", &first_after, Language::Java);
    assert_eq!(
        recheck_first.organize(&first_after, &[], statics_first()),
        None
    );
}

#[test]
fn java_type_import_inserted_after_module_group_starts_new_section() {
    let text = "package p;\n\nimport module java.base;\nclass A {}\n";
    let block = ImportBlock::from_text("A.java", text, Language::Java);
    let after = applied(
        text,
        block.edit(
            text,
            &[],
            &["java.util.List".into()],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        after,
        "package p;\n\nimport module java.base;\n\nimport java.util.List;\nclass A {}\n"
    );

    // Between module and static groups under default layout.
    let both = "package p;\n\nimport module java.base;\n\nimport static z.Z.z;\nclass A {}\n";
    let block_both = ImportBlock::from_text("A.java", both, Language::Java);
    let after_both = applied(
        both,
        block_both.edit(
            both,
            &[],
            &["java.util.List".into()],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        after_both,
        "package p;\n\nimport module java.base;\n\nimport java.util.List;\n\nimport static z.Z.z;\nclass A {}\n"
    );
}

#[test]
fn repathing_java_module_import_keeps_module_keyword_and_sorts_in_module_section() {
    let text = "import module java.sql;\n\nimport java.util.List;\nclass A {}\n";
    let block = ImportBlock::from_text("A.java", text, Language::Java);
    let after = applied(
        text,
        block.edit_repathing(
            text,
            &[],
            &[],
            &[(0, "java.base".into())],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        after,
        "import module java.base;\n\nimport java.util.List;\nclass A {}\n"
    );

    let two_mods = "import module java.base;\nimport module java.xml;\nclass A {}\n";
    let block_two = ImportBlock::from_text("A.java", two_mods, Language::Java);
    let reordered = applied(
        two_mods,
        block_two.edit_repathing(
            two_mods,
            &[],
            &[],
            &[(1, "java.alpha".into())],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        reordered,
        "import module java.alpha;\nimport module java.base;\nclass A {}\n"
    );
}

#[test]
fn edit_repathing_ignores_out_of_bounds_index() {
    let text = "import a.A;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let edit = block.edit_repathing(
        text,
        &[],
        &[],
        &[(5, "b.B".into())],
        ImportLayout::default(),
    );
    assert_eq!(edit, None);

    // Out-of-bounds repath alongside a valid add still applies the add.
    let edit_with_add = block.edit_repathing(
        text,
        &[],
        &["b.B".into()],
        &[(99, "c.C".into())],
        ImportLayout::default(),
    );
    assert_eq!(
        applied(text, edit_with_add),
        "import a.A;\nimport b.B;\nclass X {}\n"
    );
}

#[test]
fn edit_repathing_gives_remove_priority_when_index_is_in_both_remove_and_repath() {
    let text = "import a.A;\nimport b.B;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let edit = block.edit_repathing(
        text,
        &[0],
        &[],
        &[(0, "c.C".into())],
        ImportLayout::default(),
    );
    assert_eq!(applied(text, edit), "import b.B;\nclass X {}\n");
}

#[test]
fn edit_repathing_deduplicates_duplicate_targets_and_overlapping_adds() {
    let text = "import a.A;\nimport b.B;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let edit = block.edit_repathing(
        text,
        &[],
        &["c.C".into()],
        &[(0, "c.C".into()), (1, "c.C".into())],
        ImportLayout::default(),
    );
    assert_eq!(applied(text, edit), "import c.C;\nclass X {}\n");
}

#[test]
fn edit_repathing_into_already_kept_key_drops_source_without_duplicating() {
    let text = "import a.A;\nimport b.B;\nimport c.C;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let edit = block.edit_repathing(
        text,
        &[],
        &[],
        &[(0, "c.C".into())],
        ImportLayout::default(),
    );
    assert_eq!(
        applied(text, edit),
        "import b.B;\nimport c.C;\nclass X {}\n"
    );
}

#[test]
fn edit_repathing_preserves_static_wildcard_and_kotlin_alias() {
    let java_text = "import static a.A.foo;\nimport static b.B.*;\nimport c.C;\nclass X {}\n";
    let java_block = ImportBlock::from_text("X.java", java_text, Language::Java);
    let java_after = applied(
        java_text,
        java_block.edit_repathing(
            java_text,
            &[],
            &[],
            &[(0, "z.Z.foo".into()), (1, "a.A.*".into())],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        java_after,
        "import c.C;\n\nimport static a.A.*;\nimport static z.Z.foo;\nclass X {}\n"
    );

    let kt_text = "import a.A as MyAlias\nimport b.B\nclass K\n";
    let kt_block = ImportBlock::from_text("K.kt", kt_text, Language::Kotlin);
    let kt_after = applied(
        kt_text,
        kt_block.edit_repathing(kt_text, &[], &[], &[(0, "z.Z".into())], aliases_last()),
    );
    assert_eq!(kt_after, "import b.B\n\nimport z.Z as MyAlias\nclass K\n");
}

#[test]
fn edit_repathing_quotes_kotlin_keyword_segments_on_new_path() {
    let text = "import a.A\nimport c.C\nclass K\n";
    let block = ImportBlock::from_text("K.kt", text, Language::Kotlin);
    let after = applied(
        text,
        block.edit_repathing(
            text,
            &[],
            &[],
            &[(0, "b.in.A".into())],
            ImportLayout::default(),
        ),
    );
    assert_eq!(after, "import b.`in`.A\nimport c.C\nclass K\n");
}

#[test]
fn edit_repathing_on_interleaved_block_edits_in_place() {
    let text = "import a.A;\n// note\nimport d.D;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let after = applied(
        text,
        block.edit_repathing(
            text,
            &[],
            &["b.B".into()],
            &[(0, "z.Z".into())],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        after,
        "// note\nimport b.B;\nimport d.D;\nimport z.Z;\nclass X {}\n"
    );
}

#[test]
fn edit_returns_none_when_no_removes_and_all_adds_already_exist() {
    let text = "import a.A;\nimport b.B;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(block.edit(text, &[], &[], ImportLayout::default()), None);
    assert_eq!(
        block.edit(
            text,
            &[],
            &["a.A".into(), "b.B".into()],
            ImportLayout::default()
        ),
        None
    );
}

#[test]
fn anchor_before_and_after_within_section_and_at_file_start() {
    // FileStart with no package and no imports.
    let bare = "class X {}\n";
    let block_bare = ImportBlock::from_text("X.java", bare, Language::Java);
    assert_eq!(
        applied(
            bare,
            block_bare.edit(
                bare,
                &[],
                &["b.B".into(), "a.A".into()],
                ImportLayout::default()
            )
        ),
        "import a.A;\nimport b.B;\n\nclass X {}\n"
    );

    // Before first, between, and after last in same section.
    let text = "import b.B;\nimport d.D;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(
        applied(
            text,
            block.edit(
                text,
                &[],
                &["e.E".into(), "a.A".into(), "c.C".into()],
                ImportLayout::default()
            )
        ),
        "import a.A;\nimport b.B;\nimport c.C;\nimport d.D;\nimport e.E;\nclass X {}\n"
    );
}

#[test]
fn anchor_before_section_and_after_section_for_kotlin_aliases_last() {
    // Only aliased import -> new unaliased goes BeforeSection.
    let only_alias = "import m.M as Alias\nclass K\n";
    let block = ImportBlock::from_text("K.kt", only_alias, Language::Kotlin);
    assert_eq!(
        applied(
            only_alias,
            block.edit(only_alias, &[], &["z.Z".into()], aliases_last())
        ),
        "import z.Z\n\nimport m.M as Alias\nclass K\n"
    );

    // Repath an unaliased import in a block with aliases_last.
    let mixed = "import a.A\n\nimport m.M as Alias\nclass K\n";
    let block_mixed = ImportBlock::from_text("K.kt", mixed, Language::Kotlin);
    assert_eq!(
        applied(
            mixed,
            block_mixed.edit_repathing(
                mixed,
                &[],
                &["b.B".into()],
                &[(1, "z.Z".into())],
                aliases_last()
            )
        ),
        "import a.A\nimport b.B\n\nimport z.Z as Alias\nclass K\n"
    );
}

#[test]
fn multiple_adds_grouping_at_same_anchor_preserve_sorted_order() {
    let text = "import m.M;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let after = applied(
        text,
        block.edit(
            text,
            &[],
            &[
                "c.C".into(),
                "a.A".into(),
                "b.B".into(),
                "z.Z".into(),
                "x.X".into(),
            ],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        after,
        "import a.A;\nimport b.B;\nimport c.C;\nimport m.M;\nimport x.X;\nimport z.Z;\nclass X {}\n"
    );
}

#[test]
fn removing_all_imports_without_adds_deletes_trailing_blank_line() {
    let text = "package p;\n\nimport a.A;\nimport b.B;\n\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let after = applied(
        text,
        block.edit(text, &[0, 1], &[], ImportLayout::default()),
    );
    assert_eq!(after, "package p;\n\nclass X {}\n");
}

#[test]
fn repathing_to_same_path_on_already_sorted_block_is_noop() {
    let text = "import a.A;\nimport b.B;\nclass X {}\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    let edit = block.edit_repathing(
        text,
        &[],
        &[],
        &[(0, "a.A".into())],
        ImportLayout::default(),
    );
    assert_eq!(edit, None);
}
