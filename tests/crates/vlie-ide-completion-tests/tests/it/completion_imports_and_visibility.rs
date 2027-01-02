// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for multi-level package imports, classpath package and nested
//! type imports, workspace and classpath visibility filtering, Kotlin star
//! imports, Kotlin `typealias` completion across positions, and cross-language
//! Java/Kotlin visibility.

use std::sync::atomic::{AtomicU64, Ordering};

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_ide_tests::test_fixtures::use_archives;
use vlie_ide_tests::test_jar::{classpath_of, package_private_class};
use vlie_salsa::TestDb;

static DIR_SEQ: AtomicU64 = AtomicU64::new(0);

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(language: Language, others: &[(Language, &str)], text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    for &(lang, src) in others {
        db.add_file_lang(src, lang);
    }
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

fn item_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| panic!("expected {label:?} in {:?}", labels(found)))
}

#[test]
fn multi_level_package_import_walks_each_segment_in_java_and_kotlin() {
    let deep = "package alpha.beta.gamma;\npublic class DeepWidget {}";
    for language in [Java, Kotlin] {
        let root = at_cursor(language, &[(Java, deep)], "import |");
        assert_eq!(item_named(&root, "alpha").kind, CompletionKind::Module);

        let seg1 = at_cursor(language, &[(Java, deep)], "import alpha.|");
        assert_eq!(item_named(&seg1, "beta").kind, CompletionKind::Module);

        let seg2 = at_cursor(language, &[(Java, deep)], "import alpha.beta.|");
        assert_eq!(item_named(&seg2, "gamma").kind, CompletionKind::Module);

        let seg3 = at_cursor(language, &[(Java, deep)], "import alpha.beta.gamma.|");
        let widget = item_named(&seg3, "DeepWidget");
        assert_eq!(widget.kind, CompletionKind::Class);
        assert_eq!(
            widget.detail.as_deref(),
            Some("alpha.beta.gamma.DeepWidget")
        );
    }
}

#[test]
fn classpath_import_offers_packages_top_level_and_nested_classes() {
    let entries = ["lib/pkg/Alpha", "lib/pkg/Alpha$Nested", "lib/pkg/sub/Beta"];
    for (text, expected_label, expected_kind) in [
        ("import lib.|", "pkg", CompletionKind::Module),
        ("import lib.pkg.|", "sub", CompletionKind::Module),
        ("import lib.pkg.|", "Alpha", CompletionKind::Class),
        ("import lib.pkg.Alpha.|", "Nested", CompletionKind::Class),
        ("import lib.pkg.sub.|", "Beta", CompletionKind::Class),
    ] {
        let offset = TextSize::of(&text[..text.find('|').unwrap()]);
        let cleaned = text.replacen('|', "", 1);
        let mut db = TestDb::new();
        let file = db.add_java(&cleaned).0;
        let _jar = classpath_of(&mut db, &entries);
        db.seal_workspace();
        let found = completion(db.db(), file, offset);
        let item = item_named(&found, expected_label);
        assert_eq!(item.kind, expected_kind, "{text}: {item:?}");
    }
}

#[test]
fn inaccessible_workspace_types_are_hidden_across_packages_but_visible_in_same_package() {
    let decl = "package p;\n\
        public class PublicOne {}\n\
        class PackagePrivateOne {}";

    // Another package cannot import or complete PackagePrivateOne.
    let foreign_type = at_cursor(Java, &[(Java, decl)], "package q;\nclass User { One| x; }");
    let foreign_names = labels(&foreign_type);
    assert!(foreign_names.contains(&"PublicOne"), "{foreign_names:?}");
    assert!(
        !foreign_names.contains(&"PackagePrivateOne"),
        "package-private class must not be offered in another package: {foreign_names:?}"
    );

    // Same package sees both without import.
    let same_type = at_cursor(Java, &[(Java, decl)], "package p;\nclass Peer { One| x; }");
    let same_names = labels(&same_type);
    assert!(same_names.contains(&"PublicOne"), "{same_names:?}");
    assert!(same_names.contains(&"PackagePrivateOne"), "{same_names:?}");
    assert_eq!(item_named(&same_type, "PackagePrivateOne").import, None);
}

#[test]
fn kotlin_private_top_level_class_is_hidden_from_other_files_in_same_package() {
    let decl = "package p\n\
        class OpenType\n\
        private class SecretType";
    let peer = at_cursor(Kotlin, &[(Kotlin, decl)], "package p\nfun f(x: |) {}");
    let names = labels(&peer);
    assert!(names.contains(&"OpenType"), "{names:?}");
    assert!(
        !names.contains(&"SecretType"),
        "private top-level Kotlin class must not be visible in another file: {names:?}"
    );
}

#[test]
fn inaccessible_classpath_package_private_class_is_dropped_from_foreign_package() {
    let seq = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "vlie-completion-hidden-{}-{seq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let jar = package_private_class(&dir, "p/HiddenLib");

    // Foreign package `q` cannot name `p.HiddenLib`.
    let text_q = "package q;\nclass User { HiddenL| x; }";
    let offset_q = TextSize::of(&text_q[..text_q.find('|').unwrap()]);
    let cleaned_q = text_q.replacen('|', "", 1);
    let mut db_q = TestDb::new();
    let file_q = db_q.add_java(&cleaned_q).0;
    use_archives(&mut db_q, [jar.clone()]);
    db_q.seal_workspace();
    let found_q = completion(db_q.db(), file_q, offset_q);
    assert!(
        !labels(&found_q).contains(&"HiddenLib"),
        "package-private classpath class must be dropped in foreign package: {:?}",
        labels(&found_q)
    );
    drop(db_q);

    // Same package `p` CAN name `p.HiddenLib`.
    let text_p = "package p;\nclass Peer { HiddenL| x; }";
    let offset_p = TextSize::of(&text_p[..text_p.find('|').unwrap()]);
    let cleaned_p = text_p.replacen('|', "", 1);
    let mut db_p = TestDb::new();
    let file_p = db_p.add_java(&cleaned_p).0;
    use_archives(&mut db_p, [jar]);
    db_p.seal_workspace();
    let found_p = completion(db_p.db(), file_p, offset_p);
    assert!(
        labels(&found_p).contains(&"HiddenLib"),
        "package-private classpath class must be visible in same package: {:?}",
        labels(&found_p)
    );
    drop(db_p);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn kotlin_star_import_brings_top_level_functions_properties_and_typealiases_in_scope() {
    let lib = "package tools\n\
        class Hammer\n\
        typealias Mallet = Hammer\n\
        fun strike(): Int = 1\n\
        val weight: Int = 5";
    let user = "package app\n\
        import tools.*\n\
        fun work() {\n\
            |\n\
        }";
    let found = at_cursor(Kotlin, &[(Kotlin, lib)], user);

    for (name, kind) in [
        ("Hammer", CompletionKind::Class),
        ("Mallet", CompletionKind::TypeAlias),
        ("strike", CompletionKind::Function),
        ("weight", CompletionKind::Property),
    ] {
        let item = item_named(&found, name);
        assert_eq!(item.kind, kind, "{name}");
        assert_eq!(
            item.import, None,
            "star-imported {name} must need no import"
        );
    }
}

#[test]
fn kotlin_typealias_completes_in_type_position_with_import_alias_and_clash_handling() {
    let a = "package a\nclass RawA\ntypealias SharedAlias = RawA";
    let b = "package b\nclass RawB\ntypealias SharedAlias = RawB\ntypealias UniqueAlias = RawB";

    // Unimported typealias carries import.
    let unimported = at_cursor(Kotlin, &[(Kotlin, b)], "package app\nfun f(x: UniqueA|) {}");
    let unique = item_named(&unimported, "UniqueAlias");
    assert_eq!(unique.kind, CompletionKind::TypeAlias);
    assert_eq!(unique.import.as_deref(), Some("b.UniqueAlias"));

    // Aliased typealias appears under its alias with no import.
    let aliased = at_cursor(
        Kotlin,
        &[(Kotlin, b)],
        "package app\nimport b.UniqueAlias as LocalName\nfun f(x: LocalN|) {}",
    );
    let local_name = item_named(&aliased, "LocalName");
    assert_eq!(local_name.kind, CompletionKind::TypeAlias);
    assert_eq!(local_name.import, None);

    // Clashing typealias inserts its qualified name without an import edit.
    let clashing = at_cursor(
        Kotlin,
        &[(Kotlin, a), (Kotlin, b)],
        "package app\nimport a.SharedAlias\nfun f(x: SharedA|) {}",
    );
    let qualified = clashing
        .items
        .iter()
        .find(|i| i.insert.as_deref() == Some("b.SharedAlias"))
        .expect("clashing b.SharedAlias should insert qualified name");
    assert_eq!(qualified.kind, CompletionKind::TypeAlias);
    assert_eq!(qualified.import, None);
}

#[test]
fn cross_language_java_and_kotlin_types_and_members_complete_cleanly() {
    let java_decl = "package shared;\n\
        public class JavaModel {\n\
            public static class Entry {}\n\
            public String title() { return \"\"; }\n\
        }";
    let kt_user = "package app\n\
        fun f(m: JavaM|) {}";
    let found_kt = at_cursor(Kotlin, &[(Java, java_decl)], kt_user);
    let jm = item_named(&found_kt, "JavaModel");
    assert_eq!(jm.import.as_deref(), Some("shared.JavaModel"));

    let kt_decl = "package shared\n\
        class KotlinModel {\n\
            fun describe(): String = \"\"\n\
        }";
    let java_user = "package app;\n\
        class User { KotlinM| m; }";
    let found_java = at_cursor(Java, &[(Kotlin, kt_decl)], java_user);
    let km = item_named(&found_java, "KotlinModel");
    assert_eq!(km.import.as_deref(), Some("shared.KotlinModel"));
}
