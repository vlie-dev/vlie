// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::spelling` alias helpers:
//! `aliased_uses`, `typealias_names`, and `typealiased_uses`.

use std::collections::BTreeSet;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_analysis_symbols::navigation::declared_here;
use vlie_analysis_symbols::spelling::{aliased_uses, typealias_names, typealiased_uses};
use vlie_declaration_index::{resolve_type_id, type_decl};
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_salsa::{SourceFile, TestDb};

use crate::support::{full_root, offset_of, token_at_needle, token_at_offset};

fn declared_at_needle<'db>(
    db: &'db TestDb,
    file: SourceFile,
    source: &str,
    needle: &str,
) -> DefKind<'db> {
    let tok = token_at_needle(db.db(), file, source, needle);
    declared_here(db.db(), file, &tok)
        .unwrap_or_else(|| panic!("no declaration at {needle:?} in:\n{source}"))
}

fn constructor_of<'db>(db: &'db TestDb, package: &str, class: &str) -> DefKind<'db> {
    let tid = resolve_type_id(db.db(), package, class)
        .unwrap_or_else(|| panic!("type {package}.{class} not found"));
    let members = type_decl(db.db(), tid).members(db.db());
    if let Some(member) = members
        .iter()
        .find(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
    {
        DefKind::Constructor(MemberId::new(tid, member.member_index))
    } else {
        DefKind::Type(tid)
    }
}

fn slices<'a>(source: &'a str, ranges: &[TextRange]) -> Vec<&'a str> {
    ranges
        .iter()
        .map(|r| &source[usize::from(r.start())..usize::from(r.end())])
        .collect()
}

fn name_set(names: &[SmolStr]) -> BTreeSet<&str> {
    names.iter().map(SmolStr::as_str).collect()
}

// ── aliased_uses: migrated test (preserved verbatim in name & behavior) ──────

#[test]
fn aliased_uses_finds_short_string_template_reference() {
    let lib_src = "package p\nval pad = \"x\"\n";
    let use_src = "package q\nimport p.pad as fill\nfun render(): String = \"$fill\"\n";

    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (use_file, _) = db.add_kotlin(use_src);
    db.seal_workspace();

    let pad = declared_at_needle(&db, lib_file, lib_src, "pad");
    let uses = aliased_uses(db.db(), use_file, &pad);

    let expected_start = offset_of(use_src, "$fill") + TextSize::from(1);
    let expected = TextRange::at(expected_start, TextSize::from(4));
    assert_eq!(uses, vec![expected]);
    assert_eq!(slices(use_src, &uses), vec!["fill"]);
}

// ── aliased_uses: functions, properties, extensions, classes, annotations ────

#[test]
fn aliased_uses_finds_top_level_function_calls_and_callable_references() {
    let lib_src = r#"
package p
fun pad(s: String): String = s
"#;
    let use_src = r#"
package q
import p.pad as fill
fun demo(): String {
    val direct = fill("a")
    val fnRef = ::fill
    val qualified = p.pad("b")
    return direct
}
"#;
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (use_file, _) = db.add_kotlin(use_src);
    db.seal_workspace();

    let pad = declared_at_needle(&db, lib_file, lib_src, "pad");
    let uses = aliased_uses(db.db(), use_file, &pad);

    assert_eq!(slices(use_src, &uses), vec!["fill", "fill"]);
    assert_eq!(uses[0].start(), offset_of(use_src, "fill(\"a\")"));
    assert_eq!(
        uses[1].start(),
        offset_of(use_src, "::fill") + TextSize::from(2)
    );
}

#[test]
fn aliased_uses_finds_top_level_property_reads_writes_and_templates() {
    let lib_src = r#"
package p
var count: Int = 0
"#;
    let use_src = r#"
package q
import p.count as total
fun demo(): String {
    val read = total
    total = 3
    total += 2
    val s1 = "$total"
    val s2 = "${total}"
    val nonAliased = p.count
    return s1 + s2
}
"#;
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (use_file, _) = db.add_kotlin(use_src);
    db.seal_workspace();

    let count = declared_at_needle(&db, lib_file, lib_src, "count");
    let uses = aliased_uses(db.db(), use_file, &count);

    assert_eq!(
        slices(use_src, &uses),
        vec!["total", "total", "total", "total", "total"]
    );
    assert_eq!(
        uses[0].start(),
        offset_of(use_src, "= total") + TextSize::from(2)
    );
    assert_eq!(uses[1].start(), offset_of(use_src, "total = 3"));
    assert_eq!(uses[2].start(), offset_of(use_src, "total += 2"));
    assert_eq!(
        uses[3].start(),
        offset_of(use_src, "$total") + TextSize::from(1)
    );
    assert_eq!(
        uses[4].start(),
        offset_of(use_src, "${total}") + TextSize::from(2)
    );
}

#[test]
fn aliased_uses_finds_class_constructors_companions_class_literals_and_annotation_args() {
    let lib_src = r#"
package p
annotation class Tag(val kind: Any)
class Foo constructor() {
    companion object {
        fun make(): Foo = Foo()
        val CODE: Int = 7
    }
}
"#;
    let use_src = r#"
package q
import p.Foo as Bar
import p.Tag as MyTag
@MyTag(Bar::class)
class Holder {
    fun demo(any: Any): Boolean {
        val created = Bar()
        val made = Bar.make()
        val code = Bar.CODE
        val kcls = Bar::class
        val typed: Bar = created
        val check = any is Bar
        val cast = any as Bar
        return check
    }
}
"#;
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (use_file, _) = db.add_kotlin(use_src);
    db.seal_workspace();

    let foo_ctor = constructor_of(&db, "p", "Foo");
    let ctor_uses = aliased_uses(db.db(), use_file, &foo_ctor);
    assert_eq!(slices(use_src, &ctor_uses), vec!["Bar"]);
    assert_eq!(ctor_uses[0].start(), offset_of(use_src, "Bar()"));

    let foo_type = declared_at_needle(&db, lib_file, lib_src, "Foo constructor()");
    let type_uses = aliased_uses(db.db(), use_file, &foo_type);
    // Finds `Bar` in `@MyTag(Bar::class)` (annotation body), `Bar.make()`, `Bar.CODE`, and `Bar::class`.
    let starts: Vec<TextSize> = type_uses.iter().map(|r| r.start()).collect();
    assert_eq!(
        slices(use_src, &type_uses),
        vec!["Bar", "Bar", "Bar", "Bar"]
    );
    assert_eq!(
        starts,
        vec![
            offset_of(use_src, "Bar::class)"),
            offset_of(use_src, "Bar.make()"),
            offset_of(use_src, "Bar.CODE"),
            offset_of(use_src, "kcls = Bar::class") + TextSize::from(7),
        ]
    );

    // Annotation class imported as `@MyTag` is referenced in header position, not body expressions.
    let tag_type = declared_at_needle(&db, lib_file, lib_src, "Tag(");
    assert!(aliased_uses(db.db(), use_file, &tag_type).is_empty());
}

#[test]
fn aliased_uses_finds_extension_functions_and_extension_properties() {
    let lib_src = r#"
package p
class Item
fun Item.shout(): Int = 1
val Item.tag: Int get() = 2
"#;
    let use_src = r#"
package q
import p.Item
import p.shout as yell
import p.tag as label
fun demo(item: Item): Int {
    val a = item.yell()
    val b = item.label
    return a + b
}
"#;
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (use_file, _) = db.add_kotlin(use_src);
    db.seal_workspace();

    let shout_tok = token_at_offset(&full_root(db.db(), lib_file), offset_of(lib_src, "shout"));
    let shout = declared_here(db.db(), lib_file, &shout_tok).expect("extension fun shout");
    let shout_uses = aliased_uses(db.db(), use_file, &shout);
    assert_eq!(slices(use_src, &shout_uses), vec!["yell"]);
    assert_eq!(shout_uses[0].start(), offset_of(use_src, "yell()"));

    let tag_tok = token_at_offset(&full_root(db.db(), lib_file), offset_of(lib_src, "tag"));
    let tag = declared_here(db.db(), lib_file, &tag_tok).expect("extension prop tag");
    let tag_uses = aliased_uses(db.db(), use_file, &tag);
    assert_eq!(slices(use_src, &tag_uses), vec!["label"]);
    assert_eq!(
        tag_uses[0].start(),
        offset_of(use_src, "item.label") + TextSize::from(5)
    );
}

#[test]
fn aliased_uses_supports_multiple_aliases_excludes_shadowed_locals_and_skips_java() {
    let lib_src = r#"
package p
fun helper(): Int = 1
"#;
    let use_src = r#"
package q
import p.helper as firstAlias
import p.helper as secondAlias
import p.helper
fun demo(): Int {
    val a = firstAlias()
    val b = secondAlias()
    val c = helper()
    return a + b + c
}
fun shadowed(firstAlias: Int): Int {
    val v = firstAlias
    val s = "$firstAlias"
    return v
}
"#;
    let java_src = r#"
package q;
class JavaUser {
    void f() {}
}
"#;
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (use_file, _) = db.add_kotlin(use_src);
    let (java_file, _) = db.add_java(java_src);
    db.seal_workspace();

    let helper = declared_at_needle(&db, lib_file, lib_src, "helper");
    let uses = aliased_uses(db.db(), use_file, &helper);

    // Non-aliased `helper()` and shadowed parameter `firstAlias` (including `"$firstAlias"`) are excluded.
    assert_eq!(slices(use_src, &uses), vec!["firstAlias", "secondAlias"]);
    assert_eq!(uses[0].start(), offset_of(use_src, "firstAlias()"));
    assert_eq!(uses[1].start(), offset_of(use_src, "secondAlias()"));

    // Java files and files without alias imports return empty.
    assert!(aliased_uses(db.db(), java_file, &helper).is_empty());
    assert!(aliased_uses(db.db(), lib_file, &helper).is_empty());
}

#[test]
fn aliased_uses_handles_backticked_alias_names_and_templates() {
    let lib_src = "package p\nval pad = \"x\"\n";
    let use_src = r#"
package q
import p.pad as `when`
fun render(): String = "${`when`}" + `when`
"#;
    let mut db = TestDb::new();
    let (lib_file, _) = db.add_kotlin(lib_src);
    let (use_file, _) = db.add_kotlin(use_src);
    db.seal_workspace();

    let pad = declared_at_needle(&db, lib_file, lib_src, "pad");
    let uses = aliased_uses(db.db(), use_file, &pad);
    assert_eq!(slices(use_src, &uses), vec!["`when`", "`when`"]);
}

// ── typealias_names & typealiased_uses ───────────────────────────────────────

#[test]
fn typealias_names_collects_direct_generic_nested_chained_and_import_aliased_names() {
    let a_src = r#"
package p
class Box<T>(val value: T)
class Other
typealias DirectBox<T> = Box<T>
typealias ChainedA<T> = DirectBox<T>
typealias NullableBox<T> = Box<T>?
typealias FnAlias = () -> Unit
class Outer {
    typealias NestedBox<T> = Box<T>
}
"#;
    let b_src = r#"
package q
import p.Box as ImportedBox
import p.ChainedA as AliasedChain
typealias ThroughImport<T> = ImportedBox<T>
typealias ChainedB<T> = AliasedChain<T>
typealias Unrelated = p.Other
"#;
    let c_src = r#"
package otherpkg
class Box
typealias SameSimpleNameAlias = Box
"#;
    let java_src = "package j; class Ignored {}\n";

    let mut db = TestDb::new();
    let (_, _) = db.add_kotlin(a_src);
    let (_, _) = db.add_kotlin(b_src);
    let (_, _) = db.add_kotlin(c_src);
    let (_, _) = db.add_java(java_src);
    db.seal_workspace();

    let box_tid = resolve_type_id(db.db(), "p", "Box").expect("p.Box");
    let names = typealias_names(db.db(), box_tid);
    let set = name_set(&names);

    for expected in [
        "DirectBox",
        "ChainedA",
        "NullableBox",
        "NestedBox",
        "ImportedBox",
        "AliasedChain",
        "ThroughImport",
        "ChainedB",
        // `typealias_names` matches by simple name across the workspace.
        "SameSimpleNameAlias",
    ] {
        assert!(
            set.contains(expected),
            "expected {expected:?} in typealias_names, got {names:?}"
        );
    }
    assert!(!set.contains("Box"), "own name should not be included");
    assert!(!set.contains("Unrelated"));
    assert!(!set.contains("FnAlias"));
    assert!(!set.contains("Other"));
}

#[test]
fn typealias_names_handles_cyclic_typealiases_safely() {
    let source = r#"
package cyc
class Box
typealias SelfAlias = SelfAlias
typealias CycleA = CycleB
typealias CycleB = CycleA
typealias ToBox = Box
typealias Loop1 = Loop2
typealias Loop2 = ToBox
typealias BackToLoop = Loop1
"#;
    let mut db = TestDb::new();
    let (_, _) = db.add_kotlin(source);
    db.seal_workspace();

    let box_tid = resolve_type_id(db.db(), "cyc", "Box").expect("cyc.Box");
    let names = typealias_names(db.db(), box_tid);
    let set = name_set(&names);

    assert!(set.contains("ToBox"));
    assert!(set.contains("Loop2"));
    assert!(set.contains("Loop1"));
    assert!(set.contains("BackToLoop"));
    assert!(!set.contains("SelfAlias"));
    assert!(!set.contains("CycleA"));
    assert!(!set.contains("CycleB"));
}

#[test]
fn typealiased_uses_finds_direct_generic_chained_and_callable_ref_constructor_uses() {
    let source = r#"
package demo
class Box<T>(val v: T) {
    companion object {
        fun make(): Box<Int> = Box(0)
    }
}
typealias MyList<T> = Box<T>
typealias IntBox = Box<Int>
typealias AliasA<T> = Box<T>
typealias AliasB<T> = AliasA<T>
typealias UnusedAlias<T> = Box<T>

fun demo() {
    val a = MyList(1)
    val b = MyList<Int>(2)
    val c = AliasB(3)
    val d = Box(4)
    val typed: MyList<Int> = a
    val comp = MyList.make()
    val ref: (Int) -> Box<Int> = ::IntBox
}
"#;
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(source);
    db.seal_workspace();

    let box_tid = resolve_type_id(db.db(), "demo", "Box").expect("demo.Box");
    let box_ctor = constructor_of(&db, "demo", "Box");
    let names = typealias_names(db.db(), box_tid);
    assert!(name_set(&names).contains("UnusedAlias"));

    let uses = typealiased_uses(db.db(), file, &box_ctor, &names);

    // Finds constructor calls `MyList(1)`, `MyList<Int>(2)`, `AliasB(3)` and `::IntBox`;
    // excludes own-name `Box(4)`, type position `val typed: MyList<Int>`, and `MyList.make()`.
    assert_eq!(
        slices(source, &uses),
        vec!["MyList", "MyList", "AliasB", "IntBox"]
    );
    assert_eq!(uses[0].start(), offset_of(source, "MyList(1)"));
    assert_eq!(uses[1].start(), offset_of(source, "MyList<Int>(2)"));
    assert_eq!(uses[2].start(), offset_of(source, "AliasB(3)"));
    assert_eq!(
        uses[3].start(),
        offset_of(source, "::IntBox") + TextSize::from(2)
    );

    assert!(typealiased_uses(db.db(), file, &box_ctor, &[]).is_empty());
}

#[test]
fn typealiased_uses_works_across_three_files_and_skips_java() {
    let a_src = "package a\nclass Box(val n: Int)\n";
    let b_src = "package b\nimport a.Box\ntypealias RemoteBox = Box\n";
    let c_src = "package c\nimport b.RemoteBox\nfun make(): RemoteBox = RemoteBox(9)\n";
    let java_src = "package c;\nimport a.Box;\nclass J { Box make() { return new Box(1); } }\n";

    let mut db = TestDb::new();
    let (file_a, _) = db.add_kotlin(a_src);
    let (file_b, _) = db.add_kotlin(b_src);
    let (file_c, _) = db.add_kotlin(c_src);
    let (java_file, _) = db.add_java(java_src);
    db.seal_workspace();

    let box_tid = resolve_type_id(db.db(), "a", "Box").expect("a.Box");
    let box_ctor = constructor_of(&db, "a", "Box");
    let names = typealias_names(db.db(), box_tid);
    assert_eq!(name_set(&names), BTreeSet::from(["RemoteBox"]));

    let uses_c = typealiased_uses(db.db(), file_c, &box_ctor, &names);
    assert_eq!(slices(c_src, &uses_c), vec!["RemoteBox"]);
    assert_eq!(uses_c[0].start(), offset_of(c_src, "RemoteBox(9)"));

    assert!(typealiased_uses(db.db(), file_a, &box_ctor, &names).is_empty());
    assert!(typealiased_uses(db.db(), file_b, &box_ctor, &names).is_empty());
    assert!(typealiased_uses(db.db(), java_file, &box_ctor, &names).is_empty());
}

#[test]
fn typealias_names_and_uses_update_after_incremental_edit_changing_target() {
    let decl_src = "package inc\nclass Alpha\nclass Beta\n";
    let alias_src_v1 = "package inc\ntypealias Target = Alpha\n";
    let alias_src_v2 = "package inc\ntypealias Target = Beta\n";
    let use_src = "package inc\nfun build() { val x = Target() }\n";

    let mut db = TestDb::new();
    let (_, _) = db.add_kotlin(decl_src);
    let (alias_file, _) = db.add_kotlin(alias_src_v1);
    let (use_file, _) = db.add_kotlin(use_src);
    db.seal_workspace();

    {
        let alpha_tid = resolve_type_id(db.db(), "inc", "Alpha").expect("inc.Alpha");
        let beta_tid = resolve_type_id(db.db(), "inc", "Beta").expect("inc.Beta");
        let alpha_ctor = constructor_of(&db, "inc", "Alpha");
        let beta_ctor = constructor_of(&db, "inc", "Beta");

        let alpha_names = typealias_names(db.db(), alpha_tid);
        let beta_names = typealias_names(db.db(), beta_tid);
        assert_eq!(name_set(&alpha_names), BTreeSet::from(["Target"]));
        assert!(beta_names.is_empty());

        let alpha_uses = typealiased_uses(db.db(), use_file, &alpha_ctor, &alpha_names);
        assert_eq!(slices(use_src, &alpha_uses), vec!["Target"]);
        assert!(typealiased_uses(db.db(), use_file, &beta_ctor, &beta_names).is_empty());
    }

    // Incremental edit: retarget `Target` from `Alpha` to `Beta`.
    db.set_file_text(alias_file, alias_src_v2);

    {
        let alpha_tid = resolve_type_id(db.db(), "inc", "Alpha").expect("inc.Alpha");
        let beta_tid = resolve_type_id(db.db(), "inc", "Beta").expect("inc.Beta");
        let alpha_ctor = constructor_of(&db, "inc", "Alpha");
        let beta_ctor = constructor_of(&db, "inc", "Beta");

        let alpha_names = typealias_names(db.db(), alpha_tid);
        let beta_names = typealias_names(db.db(), beta_tid);
        assert!(alpha_names.is_empty());
        assert_eq!(name_set(&beta_names), BTreeSet::from(["Target"]));

        assert!(typealiased_uses(db.db(), use_file, &alpha_ctor, &alpha_names).is_empty());
        let beta_uses = typealiased_uses(db.db(), use_file, &beta_ctor, &beta_names);
        assert_eq!(slices(use_src, &beta_uses), vec!["Target"]);
        assert_eq!(beta_uses[0].start(), offset_of(use_src, "Target()"));
    }
}
