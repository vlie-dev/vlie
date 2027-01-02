// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_test_mocks::TestDb;

use super::completion_public::{end_of, labels};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};

/// The completions after `site` in the last of `files`, with the
/// standard library's slice on the classpath.
fn complete(files: &[&str], site: &str) -> Completions {
    let mut db = TestDb::new();
    let added: Vec<_> = files
        .iter()
        .map(|text| db.add_file_lang(text, Language::Kotlin).0)
        .collect();
    db.seal_workspace();
    vlie_ide_tests::test_fixtures::use_fixture_archives(&mut db);
    let (Some(&file), Some(text)) = (added.last(), files.last()) else {
        panic!("a file to complete in");
    };
    completion(db.db(), file, end_of(text, site))
}

fn item<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|item| item.label == label)
        .unwrap_or_else(|| panic!("{label} is missing from {:?}", labels(found)))
}

const EXTENSIONS: &str = "\
package ext

fun <T> List<T>.second(): T = this[1]
val List<*>.half: Int get() = size / 2
fun String.shout(): String = this
fun String?.orBlank(): String = this ?: \"\"
fun <T : Number> T.twice(): T = this
private fun String.hidden() {}
";

/// REQ-1352: `list.` offers the standard library's extensions and those
/// the workspace declares elsewhere, with their imports.
#[test]
fn a_member_access_offers_extensions_with_their_imports() {
    let user = "package app\nfun f(list: List<Int>) {\n    list.\n}\n";
    let found = complete(&[EXTENSIONS, user], "list.");
    assert_eq!(item(&found, "map").import, None);
    let second = item(&found, "second");
    assert_eq!(second.import.as_deref(), Some("ext.second"));
    assert_eq!(second.kind, CompletionKind::Function);
    assert_eq!(second.detail.as_deref(), Some("(): T"));
    assert_eq!(second.snippet.as_deref(), Some("second()"));
    let half = item(&found, "half");
    assert_eq!(half.import.as_deref(), Some("ext.half"));
    assert_eq!(half.kind, CompletionKind::Property);
    assert_eq!(half.detail.as_deref(), Some("Int"));
    assert!(!labels(&found).contains(&"shout"), "{:?}", labels(&found));
    assert!(!labels(&found).contains(&"twice"), "{:?}", labels(&found));
}

#[test]
fn an_imported_extension_needs_no_further_import() {
    let user = "package app\nimport ext.second\nimport ext.half as middle\n\
                    fun f(list: List<Int>) {\n    list.\n}\n";
    let found = complete(&[EXTENSIONS, user], "list.");
    assert_eq!(item(&found, "second").import, None);
    assert_eq!(item(&found, "middle").import, None);
    assert!(!labels(&found).contains(&"half"), "{:?}", labels(&found));
}

/// REQ-1352: the selector of a safe call sees the non-null receiver.
/// An ordinary dot on the same nullable value only takes extensions
/// that accept null.
#[test]
fn a_safe_call_offers_extensions_on_a_non_null_receiver() {
    let user = "package app\nfun f(text: String?) {\n    text?.\n}\n";
    let found = complete(&[EXTENSIONS, user], "text?.");
    assert!(
        found
            .items
            .iter()
            .any(|item| { item.label == "shout" && item.import.as_deref() == Some("ext.shout") }),
        "{:?}",
        labels(&found)
    );
    item(&found, "orBlank");
    item(&found, "length");
    assert!(!labels(&found).contains(&"hidden"));

    let ordinary = "package app\nfun f(text: String?) {\n    text.\n}\n";
    let found = complete(&[EXTENSIONS, ordinary], "text.");
    item(&found, "orBlank");
    let names = labels(&found);
    assert!(!names.contains(&"shout"), "{names:?}");
    assert!(!names.contains(&"hidden"), "{names:?}");
}

#[test]
fn a_smart_cast_receiver_offers_the_narrowed_type() {
    let user = "package app\nfun f(x: Any) {\n    if (x is String) {\n        x.\n    }\n}\n";
    let found = complete(&[EXTENSIONS, user], "        x.");
    item(&found, "length");
    item(&found, "shout");
    item(&found, "orBlank");
}

#[test]
fn a_smart_cast_to_an_intersection_offers_every_part() {
    let user = "\
open class A { fun first() {} }
interface B { fun second() }
fun f(x: A) {
    if (x is B) {
        x.
    }
}
";
    let found = complete(&[user], "        x.");
    item(&found, "first");
    item(&found, "second");
}

#[test]
fn a_callable_reference_offers_properties_and_extensions() {
    let user = "package app\nclass Foo(val prop: Int) { fun run() {} }\n\
                    fun Foo.extra() {}\nfun f() {\n    Foo::\n}\n";
    let found = complete(&[user], "Foo::\n".trim_end());
    assert_eq!(item(&found, "prop").kind, CompletionKind::Property);
    item(&found, "run");
    assert_eq!(item(&found, "extra").snippet, None);
}

#[test]
fn a_reference_with_no_qualifier_offers_functions_and_properties_in_scope() {
    let other = "package app\nfun neighbor(n: Int) {}\nval shared = 1\n";
    let unimported = "package far\nfun distant() {}\n";
    let user = "package app\nclass C {\n    fun own() {}\n    fun f() {\n        \
                    val count = 1\n        fun inner() {}\n        ::\n    }\n}\n";
    let found = complete(&[other, unimported, user], "::");
    for name in ["neighbor", "shared", "own", "inner"] {
        item(&found, name);
    }
    assert_eq!(item(&found, "neighbor").snippet, None);
    let names = labels(&found);
    assert!(!names.contains(&"distant"), "{names:?}");
    assert!(!names.contains(&"count"), "{names:?}");
}

#[test]
fn a_companion_and_an_object_offer_their_extensions() {
    let declared = "package app\nclass C { companion object }\nobject O\n\
                        fun C.Companion.make() {}\nfun O.go() {}\n";
    let companion = "package app\nfun f() {\n    C.\n}\n";
    item(&complete(&[declared, companion], "    C."), "make");
    let object = "package app\nfun f() {\n    O.\n}\n";
    item(&complete(&[declared, object], "    O."), "go");
}

#[test]
fn a_member_hides_the_extension_of_its_signature() {
    let user = "class C { fun go() {} }\nfun C.go() {}\nfun C.go(n: Int) {}\n\
                    fun f(c: C) {\n    c.\n}\n";
    let found = complete(&[user], "    c.");
    let details: Vec<_> = found
        .items
        .iter()
        .filter(|item| item.label == "go")
        .map(|item| item.detail.as_deref())
        .collect();
    assert_eq!(details.len(), 2, "{details:?}");
}

#[test]
fn a_receiver_with_no_class_of_its_own_offers_its_extensions() {
    let declared = "package ext\nfun Any?.tag() {}\nfun Int.doubled(): Int = this * 2\n\
                        fun (() -> Unit).twice() {}\nfun <T : CharSequence> T.self(): T = this\n";
    for (user, expected) in [
        ("fun <T> f(x: T) {\n    x.\n}\n", "tag"),
        ("fun <T : Any> f(x: T) {\n    x.\n}\n", "tag"),
        ("fun <T : CharSequence> f(x: T) {\n    x.\n}\n", "self"),
        ("fun f(x: Int) {\n    x.\n}\n", "doubled"),
        ("fun f() {\n    1.\n}\n", "doubled"),
        ("fun f(x: () -> Unit) {\n    x.\n}\n", "twice"),
        ("fun <T> f(x: T) {\n    x::\n}\n", "tag"),
    ] {
        let site = if user.contains("x::") {
            "x::"
        } else if user.contains("1.") {
            "    1."
        } else {
            "    x."
        };
        let found = complete(&[declared, user], site);
        assert!(
            found.items.iter().any(|item| item.label == expected),
            "{user}: {:?}",
            labels(&found)
        );
    }
}

#[test]
fn a_reference_on_an_intersection_offers_every_part() {
    let user = "\
open class A { fun first() {} }
interface B { val second: Int; fun third() }
fun f(x: A) {
    if (x is B) {
        x::
    }
}
";
    let found = complete(&[user], "x::");
    for name in ["first", "second", "third"] {
        item(&found, name);
    }
}

#[test]
fn an_escaped_name_is_inserted_in_backticks() {
    let declared = "package ext\nfun String.`when`(n: Int) {}\nfun `object`() {}\n";
    let user = "package app\nfun f(s: String) {\n    s.\n}\n";
    let found = complete(&[declared, user], "    s.");
    let when = item(&found, "when");
    assert_eq!(when.insert.as_deref(), Some("`when`"));
    assert_eq!(when.snippet.as_deref(), Some("`when`(${1:n})$0"));
    assert_eq!(when.import.as_deref(), Some("ext.`when`"));

    let imported = "package app\nimport ext.`when`\nfun f(s: String) {\n    s.\n}\n";
    let found = complete(&[declared, imported], "    s.");
    assert_eq!(item(&found, "when").import, None);

    let reference = "package app\nfun f() {\n    String::\n}\n";
    let found = complete(&[declared, reference], "String::");
    assert_eq!(item(&found, "when").insert.as_deref(), Some("`when`"));
    assert_eq!(item(&found, "when").snippet, None);

    let bare = "package ext\nfun g() {\n    ::\n}\n";
    let found = complete(&[declared, bare], "    ::");
    assert_eq!(item(&found, "object").insert.as_deref(), Some("`object`"));
}

#[test]
fn overloads_of_an_extension_stay_apart() {
    let user = "class C\nfun C.go(a: Int) {}\nfun C.go(a: Int, b: Int) {}\n\
                    fun Any.go(x: Int) {}\nfun f(c: C) {\n    c.\n}\n";
    let found = complete(&[user], "    c.");
    let snippets: Vec<_> = found
        .items
        .iter()
        .filter(|item| item.label == "go")
        .map(|item| item.snippet.as_deref())
        .collect();
    assert_eq!(
        snippets,
        [Some("go(${1:a})$0"), Some("go(${1:a}, ${2:b})$0")]
    );
}

#[test]
fn a_java_intersection_cast_offers_every_part() {
    let text = "\
class A {
    interface B { void second(); }
    interface C { void third(); }
    void f(Object o) {
        var both = (B & C) o;
        both.
    }
}
";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(text, "both."));
    item(&found, "second");
    item(&found, "third");
}
