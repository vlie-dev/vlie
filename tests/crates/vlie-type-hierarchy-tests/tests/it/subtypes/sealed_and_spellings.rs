// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `kotlin_sealed_subtypes` and `spellings_through_aliases`.

use super::*;

#[test]
fn kotlin_sealed_subtypes_reads_implied_permits_of_java_16_sealed_type() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_file_at(
        "p/Shape.java",
        "package p;\n\
         public sealed interface Shape permits Circle {}\n\
         final class Circle implements Shape {}\n\
         final class Square implements Shape {}\n",
        Language::Java,
    );
    let (_, kotlin_file) = db.add_file_at(
        "p/Use.kt",
        "package p\nfun check(s: Shape) = when (s) { is Circle -> 1; else -> 2 }\n",
        Language::Kotlin,
    );
    db.seal_workspace();

    // Release 16 on JDK 25: implied compilation-unit subtypes `[Circle, Square]`.
    let lv_16_on_25 = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(lv_16_on_25);
    let found = kotlin_sealed_subtypes(db.db(), kotlin_file, source(db.db(), java_file, "Shape"))
        .expect("sealed");
    assert!(found.complete);
    assert!(!found.includes_self);
    assert_eq!(names(db.db(), &found.types), ["Circle", "Square"]);

    // Compiler's own preview release (JDK 16): written `permits Circle` holds.
    let lv_16_on_16 = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V16,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(lv_16_on_16);
    let found = kotlin_sealed_subtypes(db.db(), kotlin_file, source(db.db(), java_file, "Shape"))
        .expect("sealed");
    assert!(found.complete);
    assert!(!found.includes_self);
    assert_eq!(names(db.db(), &found.types), ["Circle"]);
}

/// A Kotlin typealias of a name spells it too.
#[test]
fn a_typealias_spells_its_type() {
    let mut db = TestDb::new();
    db.add_file_at(
        "src/p/Decl.kt",
        "package p\ninterface Callback\ntypealias Handler = Callback\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let spelled = workspace_spelled_subtypes(db.db());
    assert_eq!(
        spellings_through_aliases(&spelled, "Callback".into()),
        ["Callback", "Handler"]
    );
}

#[test]
fn kotlin_sealed_subtypes_covers_source_sealed_class_interface_non_sealed_and_expect() {
    let mut db = TestDb::new();
    let (_, decl_file) = db.add_file_at(
        "p/Hierarchy.kt",
        "package p\n\
         sealed class Expr\nclass Lit : Expr()\nobject Zero : Expr()\n\
         sealed interface Action\nclass Click : Action\n\
         open class NotSealed\nclass FinalClass\n\
         expect sealed class ExpectExpr\nclass ExpectSub : ExpectExpr()\n\
         expect sealed interface ExpectAction\n",
        Language::Kotlin,
    );
    let (_, reader) = db.add_file_at("p/Reader.kt", "package p\nfun f() {}\n", Language::Kotlin);
    db.seal_workspace();
    let db = db.db();

    let expr = kotlin_sealed_subtypes(db, reader, source(db, decl_file, "Expr")).expect("sealed");
    assert_eq!(names(db, &expr.types), ["Lit", "Zero"]);
    assert!(expr.complete && !expr.includes_self);

    let action =
        kotlin_sealed_subtypes(db, reader, source(db, decl_file, "Action")).expect("sealed");
    assert_eq!(names(db, &action.types), ["Click"]);
    assert!(action.complete && !action.includes_self);

    assert!(kotlin_sealed_subtypes(db, reader, source(db, decl_file, "NotSealed")).is_none());
    assert!(kotlin_sealed_subtypes(db, reader, source(db, decl_file, "FinalClass")).is_none());

    let expect_expr =
        kotlin_sealed_subtypes(db, reader, source(db, decl_file, "ExpectExpr")).expect("expect");
    assert_eq!(names(db, &expect_expr.types), ["ExpectSub"]);
    assert!(!expect_expr.complete && !expect_expr.includes_self);

    let expect_action =
        kotlin_sealed_subtypes(db, reader, source(db, decl_file, "ExpectAction")).expect("expect");
    assert!(
        expect_action.types.is_empty() && !expect_action.complete && !expect_action.includes_self
    );
}

#[test]
fn kotlin_sealed_subtypes_filters_cross_compilation_source_subclasses() {
    let mut db = TestDb::new();
    let (_, sealed_file) = db.add_file_at(
        "main/p/Base.kt",
        "package p\nsealed class Base\nclass SameFileSub : Base()\n",
        Language::Kotlin,
    );
    let (_, same_comp_file) = db.add_file_at(
        "main/p/SameComp.kt",
        "package p\nclass SameCompSub : Base()\n",
        Language::Kotlin,
    );
    let (_, test_comp_file) = db.add_file_at(
        "test/p/TestSub.kt",
        "package p\nclass TestSub : Base()\n",
        Language::Kotlin,
    );
    let (_, hidden_file) = db.add_file_at(
        "other/p/HiddenSub.kt",
        "package p\nclass HiddenSub : Base()\n",
        Language::Kotlin,
    );
    db.seal_workspace();

    let id = |name: &str| CompilationId {
        module: SmolStr::new_static("app"),
        name: SmolStr::new(name),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (sealed_file, id("main")),
            (same_comp_file, id("main")),
            (test_comp_file, id("test")),
            (hidden_file, id("other")),
        ]),
        BTreeMap::from([
            (id("main"), Compilation::default()),
            (
                id("test"),
                Compilation {
                    depends_on: vec![id("main")],
                    ..Compilation::default()
                },
            ),
            (id("other"), Compilation::default()),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();

    let base = source(db, sealed_file, "Base");
    let from_main = kotlin_sealed_subtypes(db, same_comp_file, base).expect("sealed in main");
    assert!(from_main.complete && !from_main.includes_self);
    assert_eq!(names(db, &from_main.types), ["SameCompSub", "SameFileSub"]);

    let from_test = kotlin_sealed_subtypes(db, test_comp_file, base).expect("sealed in test");
    assert!(from_test.complete);
    assert_eq!(
        names(db, &from_test.types),
        ["SameCompSub", "SameFileSub", "TestSub"]
    );
}

#[test]
fn kotlin_sealed_subtypes_distinguishes_java_concrete_abstract_interface_and_bytecode() {
    let mut db = with_library(&[
        (
            "lib/BinConcrete",
            class_file(
                "lib/BinConcrete",
                "java/lang/Object",
                PUBLIC,
                &["lib/BinSub"],
            ),
        ),
        (
            "lib/BinAbstract",
            class_file(
                "lib/BinAbstract",
                "java/lang/Object",
                ABSTRACT,
                &["lib/BinSub"],
            ),
        ),
        (
            "lib/BinIface",
            class_file(
                "lib/BinIface",
                "java/lang/Object",
                INTERFACE,
                &["lib/BinSub"],
            ),
        ),
        (
            "lib/BinIncomplete",
            class_file(
                "lib/BinIncomplete",
                "java/lang/Object",
                PUBLIC,
                &["lib/BinSub", "lib/BinMissing"],
            ),
        ),
        (
            "lib/BinSub",
            class_file("lib/BinSub", "lib/BinConcrete", FINAL, &[]),
        ),
    ]);
    let (_, java_file) = db.add_file_at(
        "p/JavaSealed.java",
        "package p;\n\
         public sealed class Concrete permits SubA {}\nfinal class SubA extends Concrete {}\n\
         public abstract sealed class AbstractBase permits SubB {}\nfinal class SubB extends AbstractBase {}\n\
         public sealed interface Iface permits SubC {}\nfinal class SubC implements Iface {}\n\
         public sealed class Incomplete permits SubD, Unresolved {}\nfinal class SubD extends Incomplete {}\n\
         public class Plain {}\n",
        Language::Java,
    );
    let (_, kt_reader) = db.add_file_at("p/Use.kt", "package p\nfun f() {}\n", Language::Kotlin);
    db.seal_workspace();
    let db = db.db();

    for (name, expected_sub, expected_complete, expected_self) in [
        ("Concrete", "SubA", true, true),
        ("AbstractBase", "SubB", true, false),
        ("Iface", "SubC", true, false),
        ("Incomplete", "SubD", false, true),
    ] {
        let found = kotlin_sealed_subtypes(db, kt_reader, source(db, java_file, name)).expect(name);
        assert_eq!(names(db, &found.types), [expected_sub], "{name}");
        assert_eq!(found.complete, expected_complete, "{name} complete");
        assert_eq!(found.includes_self, expected_self, "{name} includes_self");
    }
    assert!(kotlin_sealed_subtypes(db, kt_reader, source(db, java_file, "Plain")).is_none());

    for (name, expected_complete, expected_self) in [
        ("BinConcrete", true, true),
        ("BinAbstract", true, false),
        ("BinIface", true, false),
        ("BinIncomplete", false, true),
    ] {
        let found = kotlin_sealed_subtypes(db, kt_reader, library(db, name)).expect(name);
        assert_eq!(names(db, &found.types), ["BinSub"], "{name}");
        assert_eq!(found.complete, expected_complete, "{name} complete");
        assert_eq!(found.includes_self, expected_self, "{name} includes_self");
    }
}

#[test]
fn kotlin_sealed_subtypes_reads_kotlin_binary_sealed_metadata() {
    let mut db = with_library(&[
        (
            "lib/CompleteSealed",
            kotlin_sealed_class_file("lib/CompleteSealed", &["lib/SubA", "lib/SubB"]),
        ),
        (
            "lib/PartialSealed",
            kotlin_sealed_class_file("lib/PartialSealed", &["lib/SubA", "lib/MissingSub"]),
        ),
        (
            "lib/SubA",
            class_file("lib/SubA", "lib/CompleteSealed", FINAL, &[]),
        ),
        (
            "lib/SubB",
            class_file("lib/SubB", "lib/CompleteSealed", FINAL, &[]),
        ),
    ]);
    let (_, kt_file) = db.add_file_at("p/Use.kt", "package p\nfun f() {}\n", Language::Kotlin);
    db.seal_workspace();
    let db = db.db();

    let complete_tid = library(db, "CompleteSealed");
    let complete_decl = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, complete_tid);
    assert_eq!(
        complete_decl.modifiers(db),
        Modifiers::ABSTRACT | Modifiers::SEALED
    );
    assert!(complete_decl.permitted_subtypes(db).is_none());
    let complete_info = complete_decl
        .kotlin_class_info()
        .expect("Kotlin binary sealed class carries decoded metadata");
    assert!(!complete_info.metadata_undecoded);
    assert_eq!(
        complete_info.sealed_subclasses,
        [
            SmolStr::new_static("lib.SubA"),
            SmolStr::new_static("lib.SubB")
        ]
    );
    let found =
        kotlin_sealed_subtypes(db, kt_file, complete_tid).expect("Kotlin binary sealed class");
    assert!(!found.includes_self);
    assert!(found.complete);
    assert_eq!(names(db, &found.types), ["SubA", "SubB"]);

    let partial_tid = library(db, "PartialSealed");
    let partial_decl = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, partial_tid);
    let partial_info = partial_decl
        .kotlin_class_info()
        .expect("partial Kotlin binary sealed class carries decoded metadata");
    assert_eq!(
        partial_info.sealed_subclasses,
        [
            SmolStr::new_static("lib.SubA"),
            SmolStr::new_static("lib.MissingSub")
        ]
    );
    let partial = kotlin_sealed_subtypes(db, kt_file, partial_tid)
        .expect("partial Kotlin binary sealed class");
    assert!(!partial.includes_self);
    assert!(!partial.complete);
    assert_eq!(names(db, &partial.types), ["SubA"]);
}

#[test]
fn spellings_through_aliases_handles_chains_cycles_nested_aliases_and_dedup() {
    let mut db = TestDb::new();
    db.add_file_at(
        "p/Chains.kt",
        "package p\n\
         interface Root\n\
         typealias Hop1 = Root\ntypealias Hop2 = Hop1\ntypealias Hop3 = Hop2\n\
         typealias DiamondLeft = Root\ntypealias DiamondRight = Root\ntypealias DiamondJoin = DiamondLeft\n\
         typealias CycA = CycB\ntypealias CycB = CycA\ntypealias SelfCyc = SelfCyc\n\
         class Holder { typealias NestedAlias = Hop1 }\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "q/MoreAliases.kt",
        "package q\n\
         typealias Hop1 = Root\ntypealias DiamondJoin = DiamondRight\ntypealias CrossFileAlias = Hop3\n",
        Language::Kotlin,
    );
    db.seal_workspace();

    let spelled = workspace_spelled_subtypes(db.db());
    let mut root_spellings: Vec<String> = spellings_through_aliases(&spelled, "Root".into())
        .into_iter()
        .map(String::from)
        .collect();
    let unique_count = root_spellings.len();
    root_spellings.sort_unstable();
    root_spellings.dedup();
    assert_eq!(
        root_spellings.len(),
        unique_count,
        "spellings must be deduplicated"
    );
    assert_eq!(
        root_spellings,
        [
            "CrossFileAlias",
            "DiamondJoin",
            "DiamondLeft",
            "DiamondRight",
            "Hop1",
            "Hop2",
            "Hop3",
            "NestedAlias",
            "Root",
        ]
    );

    let mut cyc: Vec<String> = spellings_through_aliases(&spelled, "CycA".into())
        .into_iter()
        .map(String::from)
        .collect();
    cyc.sort_unstable();
    assert_eq!(cyc, ["CycA", "CycB"]);
    assert_eq!(
        spellings_through_aliases(&spelled, "SelfCyc".into()),
        ["SelfCyc"]
    );
    assert_eq!(
        spellings_through_aliases(&spelled, "NoSuchType".into()),
        ["NoSuchType"]
    );

    let mut empty = TestDb::new();
    empty.seal_workspace();
    assert_eq!(
        spellings_through_aliases(&workspace_spelled_subtypes(empty.db()), "Solo".into()),
        ["Solo"]
    );
}
