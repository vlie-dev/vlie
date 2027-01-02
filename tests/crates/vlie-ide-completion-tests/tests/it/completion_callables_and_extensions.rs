// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `callables.rs`: Kotlin extension functions and properties,
//! member hiding and overload preservation (`add_unhidden`), supertype
//! extension deduplication, extension length ranking, method/callable
//! references in Java and Kotlin, `super::` extension suppression, and
//! unqualified `::` callable references.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_salsa::TestDb;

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
fn kotlin_extensions_offer_functions_and_properties_on_receiver_and_supertypes() {
    let decls = "package p\n\
        interface Named { val name: String }\n\
        open class Base : Named { override val name: String = \"\" }\n\
        class Child : Base()\n\
        fun Named.describe(): String = name\n\
        val Base.summary: String get() = name\n\
        fun Child.childOnly(count: Int): Int = count";
    let user = "package p\n\
        fun use(c: Child) {\n\
            c.|\n\
        }";
    let found = at_cursor(Kotlin, &[(Kotlin, decls)], user);

    let describe = item_named(&found, "describe");
    assert_eq!(describe.kind, CompletionKind::Function);
    assert_eq!(describe.import, None);
    assert_eq!(describe.detail.as_deref(), Some("(): String"));
    assert_eq!(describe.snippet.as_deref(), Some("describe()"));

    let summary = item_named(&found, "summary");
    assert_eq!(summary.kind, CompletionKind::Property);
    assert_eq!(summary.import, None);
    assert_eq!(summary.detail.as_deref(), Some("String"));
    assert_eq!(summary.snippet, None);

    let child_only = item_named(&found, "childOnly");
    assert_eq!(child_only.kind, CompletionKind::Function);
    assert_eq!(
        child_only.snippet.as_deref(),
        Some("childOnly(${1:count})$0")
    );
}

#[test]
fn kotlin_member_hides_extension_with_identical_signature_but_keeps_distinct_overload() {
    let text = "package p\n\
        class Box {\n\
            fun push(x: Int): Int = x\n\
        }\n\
        fun Box.push(x: Int): Int = x\n\
        fun Box.push(x: String): String = x\n\
        fun use(b: Box) { b.pus| }";
    let found = at_cursor(Kotlin, &[], text);
    let pushes: Vec<_> = found.items.iter().filter(|i| i.label == "push").collect();
    assert_eq!(
        pushes.len(),
        2,
        "member hides identical (Int): Int extension while keeping (String): String overload: {pushes:?}"
    );
    assert!(pushes.iter().any(|i| i.kind == CompletionKind::Method));
    assert!(pushes.iter().any(|i| i.kind == CompletionKind::Function));
}

#[test]
fn kotlin_unimported_extension_carries_import_while_imported_or_aliased_does_not() {
    let ext = "package ext\n\
        class Box\n\
        fun Box.remoteExt(): Int = 1\n\
        fun Box.aliasedExt(): Int = 2\n\
        fun Box.importedExt(): Int = 3";
    let user = "package app\n\
        import ext.Box\n\
        import ext.importedExt\n\
        import ext.aliasedExt as renamedExt\n\
        fun use(b: Box) { b.| }";
    let found = at_cursor(Kotlin, &[(Kotlin, ext)], user);

    let remote = item_named(&found, "remoteExt");
    assert_eq!(remote.import.as_deref(), Some("ext.remoteExt"));

    let imported = item_named(&found, "importedExt");
    assert_eq!(imported.import, None);

    let aliased = item_named(&found, "renamedExt");
    assert_eq!(aliased.import, None);
    assert_eq!(aliased.snippet.as_deref(), Some("renamedExt()"));
    assert!(
        !labels(&found).contains(&"aliasedExt"),
        "aliased extension must appear under its alias only"
    );
}

#[test]
fn kotlin_shorter_extension_name_ranks_ahead_of_longer_variant() {
    let text = "package p\n\
        class Box\n\
        fun Box.map(): Int = 1\n\
        fun Box.mapIndexedNotNull(): Int = 2\n\
        fun use(b: Box) { b.map| }";
    let found = at_cursor(Kotlin, &[], text);
    let short = item_named(&found, "map");
    let long = item_named(&found, "mapIndexedNotNull");
    assert!(
        short.score > long.score,
        "shorter extension `map` ({}) must rank above `mapIndexedNotNull` ({})",
        short.score,
        long.score
    );
}

#[test]
fn kotlin_extension_on_nullable_receiver_offered_on_nullable_and_non_null_values() {
    let text = "package p\n\
        class Box\n\
        fun Box?.orDefault(): Int = 0\n\
        fun Box.nonNullOnly(): Int = 1\n\
        fun useNullable(b: Box?) { b.| }";
    let found_null = at_cursor(Kotlin, &[], text);
    let null_names = labels(&found_null);
    assert!(null_names.contains(&"orDefault"), "{null_names:?}");
    assert!(
        !null_names.contains(&"nonNullOnly"),
        "non-null extension must not be offered on nullable receiver with `.`: {null_names:?}"
    );

    let non_null = text.replace("fun useNullable(b: Box?)", "fun useNonNull(b: Box)");
    let found_nn = at_cursor(Kotlin, &[], &non_null);
    let nn_names = labels(&found_nn);
    assert!(nn_names.contains(&"orDefault"), "{nn_names:?}");
    assert!(nn_names.contains(&"nonNullOnly"), "{nn_names:?}");
}

#[test]
fn kotlin_super_dot_and_super_method_ref_do_not_offer_extensions() {
    let text = "package p\n\
        open class Base {\n\
            fun baseMember() {}\n\
        }\n\
        fun Base.baseExt() {}\n\
        class Sub : Base() {\n\
            fun dotUse() { super.| }\n\
        }";
    let found_dot = at_cursor(Kotlin, &[], text);
    let dot_names = labels(&found_dot);
    assert!(dot_names.contains(&"baseMember"), "{dot_names:?}");
    assert!(
        !dot_names.contains(&"baseExt"),
        "super. must not offer extensions: {dot_names:?}"
    );

    let ref_text = text.replace("super.|", "val r = super::|");
    let found_ref = at_cursor(Kotlin, &[], &ref_text);
    let ref_names = labels(&found_ref);
    assert!(ref_names.contains(&"baseMember"), "{ref_names:?}");
    assert!(
        !ref_names.contains(&"baseExt"),
        "super:: must not offer extensions: {ref_names:?}"
    );
}

#[test]
fn java_method_reference_offers_only_methods_without_snippets_or_fields() {
    let text = "class Counter {\n\
        public int value;\n\
        public static int TOTAL = 0;\n\
        public void bump() {}\n\
        public static void reset() {}\n\
    }\n\
    class User {\n\
        void f(Counter c) {\n\
            Object a = c::|;\n\
        }\n\
    }";
    let found_val = at_cursor(Java, &[], text);
    let val_names = labels(&found_val);
    assert!(val_names.contains(&"bump"), "{val_names:?}");
    assert!(val_names.contains(&"reset"), "{val_names:?}");
    assert!(!val_names.contains(&"value"), "Java :: excludes fields");
    assert!(
        !val_names.contains(&"TOTAL"),
        "Java :: excludes static fields"
    );
    for item in &found_val.items {
        assert_eq!(item.kind, CompletionKind::Method);
        assert_eq!(item.snippet, None);
    }

    let type_ref = text.replace("c::|", "Counter::|");
    let found_type = at_cursor(Java, &[], &type_ref);
    let type_names = labels(&found_type);
    assert!(type_names.contains(&"bump"), "{type_names:?}");
    assert!(type_names.contains(&"reset"), "{type_names:?}");
    assert!(!type_names.contains(&"value"));
    assert!(!type_names.contains(&"TOTAL"));
}

#[test]
fn kotlin_method_reference_offers_methods_properties_and_extensions_without_snippets() {
    let text = "package p\n\
        class Box {\n\
            val label: String = \"\"\n\
            fun open() {}\n\
        }\n\
        fun Box.extOp() {}\n\
        fun use(b: Box) {\n\
            val r = b::|\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    let names = labels(&found);
    assert!(names.contains(&"label"), "{names:?}");
    assert!(names.contains(&"open"), "{names:?}");
    assert!(names.contains(&"extOp"), "{names:?}");
    for item in &found.items {
        assert_eq!(
            item.snippet, None,
            "callable reference {} must have no call snippet",
            item.label
        );
    }
}

#[test]
fn kotlin_unqualified_callable_reference_includes_captured_local_fun_and_imported_top_levels() {
    let imported = "package lib\n\
        fun libTop(): Int = 1\n\
        fun libAliased(): Int = 2\n\
        val libProp: Int = 3\n\
        fun Int.libExt(): Int = this";
    let user = "package app\n\
        import lib.libTop\n\
        import lib.libAliased as myLibFn\n\
        import lib.libProp\n\
        fun outer() {\n\
            fun capturedHelper(): Int = 0\n\
            val localVar = 9\n\
            val fn = {\n\
                val r = ::|\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[(Kotlin, imported)], user);
    let names = labels(&found);
    assert!(names.contains(&"capturedHelper"), "{names:?}");
    assert!(names.contains(&"libTop"), "{names:?}");
    assert!(names.contains(&"myLibFn"), "{names:?}");
    assert!(names.contains(&"libProp"), "{names:?}");
    assert!(
        !names.contains(&"localVar"),
        "local variable cannot be referenced by ::: {names:?}"
    );
    assert!(
        !names.contains(&"libExt"),
        "extension function cannot be referenced by unqualified ::: {names:?}"
    );
    assert!(
        !names.contains(&"libAliased"),
        "aliased function must appear under alias myLibFn"
    );
}

#[test]
fn kotlin_deprecated_extension_carries_deprecated_flag_and_penalty() {
    let text = "package p\n\
        class Box\n\
        @Deprecated(\"use fresh\")\n\
        fun Box.legacyOp() {}\n\
        fun Box.freshOp() {}\n\
        fun use(b: Box) { b.| }";
    let found = at_cursor(Kotlin, &[], text);
    let legacy = item_named(&found, "legacyOp");
    let fresh = item_named(&found, "freshOp");
    assert!(legacy.deprecated);
    assert!(!fresh.deprecated);
    assert!(
        fresh.score > legacy.score,
        "non-deprecated extension ({}) must outrank deprecated one ({})",
        fresh.score,
        legacy.score
    );
}

#[test]
fn kotlin_companion_extension_and_object_extension_work_via_type_name() {
    let text = "package p\n\
        object Store {\n\
            fun fetch(): Int = 0\n\
        }\n\
        fun Store.clearAll() {}\n\
        class Config {\n\
            companion object Factory {\n\
                fun load(): Config = Config()\n\
            }\n\
        }\n\
        fun Config.Factory.reload(): Config = Config()\n\
        fun a() { Store.| }";
    let store = at_cursor(Kotlin, &[], text);
    assert!(labels(&store).contains(&"fetch"));
    assert!(labels(&store).contains(&"clearAll"));

    let cfg_text = text.replace("Store.|", "Config.|");
    let cfg = at_cursor(Kotlin, &[], &cfg_text);
    assert!(labels(&cfg).contains(&"load"));
    assert!(labels(&cfg).contains(&"reload"));
}
