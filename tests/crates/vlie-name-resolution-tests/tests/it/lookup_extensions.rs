// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lookups that take the caller's filter: calls, extension functions and
//! extension properties, and what the Kotlin API version hides from them.

use rowan::TextSize;
use vlie_declaration_index::KotlinApiUseSite;
use vlie_name_resolution::{
    Namespace, ResolvedName, WrittenFacts, extension_properties_of_dispatch_for_use,
    has_api_hidden_unqualified_reference, resolve_extension_in_body, resolve_extension_in_body_any,
    resolve_extension_in_written_scopes, resolve_extension_property_in_body_for_use,
    resolve_extension_property_in_written_scopes, resolve_kotlin_call_in_body,
    resolve_matching_kotlin_variable_in_body,
};
use vlie_salsa::Language::{self, Java, Kotlin};

use crate::lookup_common::{Ask, Place, files, set_kotlin_api, single};

/// Every declaration a call of `name` at `here()` asks, in the order it asks
/// them, one level in brackets.
fn levels(texts: &[(Language, &str)], name: &str, ns: Namespace) -> Vec<String> {
    let (db, sf) = files(texts);
    let place = Place::here(&db, sf);
    let text = texts.last().expect("a text").1;
    let at = text.find("here()").and_then(|at| u32::try_from(at).ok());
    let body = vlie_hir_queries::body_base_offset(db.db(), place.func);
    let at = TextSize::new(at.expect("the marker")) - body;
    let mut passed: Vec<ResolvedName<'_>> = Vec::new();
    let mut levels = Vec::new();
    loop {
        let found = resolve_kotlin_call_in_body(
            db.db(),
            &place.site(),
            name,
            Some(at),
            ns,
            &WrittenFacts,
            &|candidate| !passed.contains(candidate),
        );
        if found.is_empty() {
            return levels;
        }
        levels.push(place.spelled(&found).join(" "));
        passed.extend(found);
    }
}

/// kotlinc asks one scope after the other until a candidate applies: the
/// blocks with what each declares, then the classes, then the file.
#[test]
fn a_call_asks_each_scope_in_turn() {
    for (case, source, expected) in [
        (
            "blocks",
            "fun c(x: Int) { fun c() {}; run0(); { class c; val c = 1; here() } }",
            &["local c#1 type c", "local c#0", "fun c@File0.kt:0"][..],
        ),
        (
            "a class in a body before its place",
            "fun c() { here(); class c }",
            &["fun c@File0.kt:0"],
        ),
        (
            "the instance, the class and its companion",
            "fun c() {}\nclass A { fun c() {}; fun f() { here() }\n\
             class c; companion object { fun c() {} } }",
            &["A.c()", "type A.c", "A.Companion.c()", "fun c@File0.kt:0"],
        ),
        (
            "an extension receiver first",
            "class R { fun c() {} }\nclass A { fun c() {}; fun R.f() { here() } }",
            &["ext R.c()", "A.c()"],
        ),
        (
            "the locals around an object before its members",
            "fun f(c: Int) = object { fun c() {}; fun g() { here() } }",
            &["captured(f) c#0", "<anonymous>.c()"],
        ),
        (
            "a member out of reach after the file's",
            "fun c() {}\nclass O { fun c() {}; class N { fun f() { here() } } }",
            &["fun c@File0.kt:0", "O.c()"],
        ),
        (
            "a class and a function of the file together",
            "class c(x: Int)\nfun c() {}\nfun f() { here() }",
            &["fun c@File0.kt:1 type c"],
        ),
    ] {
        let found = levels(&[(Kotlin, source)], "c", Namespace::Both);
        assert_eq!(found, expected, "{case}");
    }
}

/// A call that takes functions only names no class.
#[test]
fn a_call_in_the_value_namespace_passes_over_classes() {
    let source = "fun c() {}\nclass A { class c; fun f() { class c; here() } }";
    assert_eq!(
        levels(&[(Kotlin, source)], "c", Namespace::Value),
        ["fun c@File0.kt:0"]
    );
    assert_eq!(
        levels(&[(Kotlin, source)], "c", Namespace::Both),
        ["type c", "type A.c", "fun c@File0.kt:0"]
    );
}

/// Without the place of a call, every class the blocks around it declare is a
/// candidate.
#[test]
fn a_call_with_no_place_sees_the_later_classes_of_its_block() {
    let (db, sf) = single(Kotlin, "fun f() { here(); class c }");
    let place = Place::here(&db, sf);
    let found = resolve_kotlin_call_in_body(
        db.db(),
        &place.site(),
        "c",
        None,
        Namespace::Both,
        &WrittenFacts,
        &|_| true,
    );
    assert_eq!(place.spelled(&found), ["type c"]);
}

const LIBRARY: &str = "package kotlin\nclass T\nfun T.ext() {}\nval T.prop: T get() = this";
const PACKAGE: &str = "package lib\nimport kotlin.T\nfun T.ext() {}\nval T.prop: T get() = this\n\
     private fun T.hidden() {}";

/// An extension is looked up in the scopes of the file, and past one whose
/// receiver doesn't fit. What no import of the file brings in is a scope of
/// its own, which a lookup in the written scopes leaves out.
#[test]
fn an_extension_lookup_reads_written_scopes_then_default_imports() {
    for (case, source, everywhere, written) in [
        (
            "an import",
            "package app\nimport lib.ext\nfun f() { here() }",
            "fun ext@File1.kt:0",
            "fun ext@File1.kt:0",
        ),
        (
            "a star import",
            "package app\nimport lib.*\nfun f() { here() }",
            "fun ext@File1.kt:0",
            "fun ext@File1.kt:0",
        ),
        (
            "a default import",
            "package app\nfun f() { here() }",
            "fun ext@File0.kt:1",
            "",
        ),
        (
            "a member of the class",
            "package app\nclass A { fun T.ext() {}; fun f() { here() } }",
            "A.ext()",
            "A.ext()",
        ),
    ] {
        let (db, sf) = files(&[(Kotlin, LIBRARY), (Kotlin, PACKAGE), (Kotlin, source)]);
        let place = Place::here(&db, sf);
        let site = place.site();
        let all = resolve_extension_in_body(db.db(), &site, "ext", &WrittenFacts, &|_| true);
        let own =
            resolve_extension_in_written_scopes(db.db(), &site, "ext", &WrittenFacts, &|_| true);
        assert_eq!(place.spelled(&all).concat(), everywhere, "{case}");
        assert_eq!(place.spelled(&own).concat(), written, "{case}, written");
        let none = resolve_extension_in_body(db.db(), &site, "ext", &WrittenFacts, &|_| false);
        assert!(none.is_empty(), "{case}: nothing fits");
    }
}

#[test]
fn an_extension_lookup_for_a_report_finds_what_is_private() {
    let source = "package app\nimport lib.*\nfun f() { here() }";
    let (db, sf) = files(&[(Kotlin, LIBRARY), (Kotlin, PACKAGE), (Kotlin, source)]);
    let place = Place::here(&db, sf);
    let site = place.site();
    let visible = resolve_extension_in_body(db.db(), &site, "hidden", &WrittenFacts, &|_| true);
    assert!(visible.is_empty());
    let any = resolve_extension_in_body_any(db.db(), &site, "hidden", &WrittenFacts, &|_| true);
    assert_eq!(place.spelled(&any), ["fun hidden@File1.kt:2"]);
}

/// An extension property is found by the lookups that ask for one and by no
/// other, since no simple name reads it.
#[test]
fn an_extension_property_is_found_only_when_asked_for() {
    for (case, source, everywhere, written) in [
        (
            "an import",
            "package app\nimport lib.prop\nfun f() { here() }",
            "File1Kt.prop",
            "File1Kt.prop",
        ),
        (
            "a default import",
            "package app\nfun f() { here() }",
            "File0Kt.prop",
            "",
        ),
        (
            "a member of the class",
            "package app\nclass A { val T.prop: Int get() = 1; fun f() { here() } }",
            "A.prop",
            "A.prop",
        ),
        (
            "a local of the name is no extension",
            "package app\nimport lib.prop\nfun f(prop: Int) { here() }",
            "File1Kt.prop",
            "File1Kt.prop",
        ),
    ] {
        let (db, sf) = files(&[(Kotlin, LIBRARY), (Kotlin, PACKAGE), (Kotlin, source)]);
        let place = Place::here(&db, sf);
        let site = place.site();
        let read = KotlinApiUseSite::Read;
        let all = resolve_extension_property_in_body_for_use(
            db.db(),
            &site,
            "prop",
            read,
            &WrittenFacts,
            &|_| true,
        );
        let own = resolve_extension_property_in_written_scopes(
            db.db(),
            &site,
            "prop",
            read,
            &WrittenFacts,
            &|_| true,
        );
        assert_eq!(place.spelled(&all).concat(), everywhere, "{case}");
        assert_eq!(place.spelled(&own).concat(), written, "{case}, written");
        let plain = place.names("prop", Ask::Read);
        let expected: &[&str] = if source.contains("prop: Int)") {
            &["local prop#0"]
        } else {
            &[]
        };
        assert_eq!(plain, expected, "{case}, read by its name");
    }
}

/// The caller's filter decides what a read takes, a Java method that stands
/// for a property among it, and a local function is never a variable.
#[test]
fn a_matching_read_takes_what_its_caller_takes() {
    let java = (
        Java,
        "package j; public class B { public int getX() { return 1; } }",
    );
    let source = "class A : j.B() { fun f() { fun getX() {}; here() } }";
    let (db, sf) = files(&[java, (Kotlin, source)]);
    let place = Place::here(&db, sf);
    let take = |accepts: &dyn Fn(&ResolvedName<'_>) -> bool| {
        place.spelled(&resolve_matching_kotlin_variable_in_body(
            db.db(),
            &place.site(),
            "getX",
            &WrittenFacts,
            accepts,
        ))
    };
    assert_eq!(take(&|_| true), ["B.getX()"]);
    assert!(take(&|_| false).is_empty());
    assert!(
        place.names("getX", Ask::Read).is_empty(),
        "no property itself"
    );
}

/// A dispatch receiver has the extension properties its class declares and
/// inherits, those of the file's Kotlin API version.
#[test]
fn a_dispatch_receiver_has_its_extension_properties() {
    let source = "class R\n\
         open class B { val R.base: Int get() = 1; private val R.mine: Int get() = 1 }\n\
         class A : B() { val R.own: Int get() = 1; val plain = 1\n\
         @SinceKotlin(\"2.1\") val R.late: Int get() = 1; fun f() { here() } }";
    let (mut db, sf) = single(Kotlin, source);
    for (api, late) in [("2.0", &[][..]), ("2.1", &["A.late"][..])] {
        set_kotlin_api(&mut db, &[sf], api);
        let place = Place::here(&db, sf);
        let class = vlie_name_resolution::enclosing_type_ids(db.db(), place.func)[0];
        for (name, expected) in [
            ("own", &["A.own"][..]),
            ("base", &["B.base"]),
            ("mine", &[]),
            ("plain", &[]),
            ("late", late),
        ] {
            let found = extension_properties_of_dispatch_for_use(
                db.db(),
                sf.file_id(db.db()),
                class,
                name,
                KotlinApiUseSite::Read,
            );
            assert_eq!(place.spelled(&found), expected, "{name} at {api}");
        }
    }
}

/// A class in a body keeps its members with the body, and inference supplies
/// what it inherits.
#[test]
fn a_dispatch_receiver_in_a_body_has_the_properties_it_declares() {
    let source = "class R\nopen class B { val R.base: Int get() = 1 }\n\
         fun m() = object : B() { val R.own: Int get() = 1; val plain = 1\n\
         @SinceKotlin(\"2.1\") val R.late: Int get() = 1; fun f() { here() } }";
    let (mut db, sf) = single(Kotlin, source);
    for (api, late) in [("2.0", 0), ("2.1", 1)] {
        set_kotlin_api(&mut db, &[sf], api);
        let place = Place::here(&db, sf);
        let site = vlie_name_resolution::capture_site(db.db(), place.func).expect("an object");
        let class = vlie_hir_queries::anonymous_class_type_id(db.db(), site.owner, 0);
        for (name, expected) in [("own", 1), ("plain", 0), ("base", 0), ("late", late)] {
            let found = extension_properties_of_dispatch_for_use(
                db.db(),
                sf.file_id(db.db()),
                class,
                name,
                KotlinApiUseSite::Read,
            );
            assert_eq!(found.len(), expected, "{name} at {api}");
        }
    }
}

/// A reference that finds nothing is hidden by the API version when any scope
/// of the file has the name in a later one.
#[test]
fn an_unresolved_reference_tells_what_the_api_version_hides() {
    let since = "@SinceKotlin(\"2.1\")";
    let lib = format!(
        "package lib\n{since} fun late() {{}}\nfun early() {{}}\nclass U\n\
         {since} typealias Late = U\ntypealias Early = U\n\
         object O {{ {since} fun inner() {{}} }}"
    );
    for (case, source, name, hidden) in [
        (
            "an import",
            "package app\nimport lib.late\nfun f() { here() }",
            "late",
            true,
        ),
        (
            "an import of an alias",
            "package app\nimport lib.Late\nfun f() { here() }",
            "Late",
            true,
        ),
        (
            "an import under another name",
            "package app\nimport lib.late as l\nfun f() { here() }",
            "l",
            true,
        ),
        (
            "a star import",
            "package app\nimport lib.*\nfun f() { here() }",
            "late",
            true,
        ),
        (
            "an alias of a star import",
            "package app\nimport lib.*\nfun f() { here() }",
            "Late",
            true,
        ),
        (
            "a member of an object",
            "package app\nimport lib.O.inner\nfun f() { here() }",
            "inner",
            true,
        ),
        (
            "its package",
            "package lib\nfun f() { here() }",
            "late",
            true,
        ),
        (
            "no import",
            "package app\nfun f() { here() }",
            "late",
            false,
        ),
        (
            "what every version has",
            "package app\nimport lib.*\nfun f() { here() }",
            "early",
            false,
        ),
        (
            "an alias every version has",
            "package app\nimport lib.*\nfun f() { here() }",
            "Early",
            false,
        ),
        (
            "nothing",
            "package app\nimport lib.*\nfun f() { here() }",
            "none",
            false,
        ),
    ] {
        let (mut db, sf) = files(&[(Kotlin, &lib), (Kotlin, source)]);
        set_kotlin_api(&mut db, &[sf], "2.0");
        let ask = |db: &vlie_salsa::TestDb| {
            let place = Place::here(db, sf);
            has_api_hidden_unqualified_reference(db.db(), &place.imports, place.func, name)
        };
        assert_eq!(ask(&db), hidden, "{case} at 2.0");
        set_kotlin_api(&mut db, &[sf], "2.1");
        assert!(!ask(&db), "{case} at 2.1");
    }
    for (case, source, hidden) in [
        (
            "its file",
            format!("{since} fun late() {{}}\nfun f() {{ here() }}"),
            true,
        ),
        (
            "its class",
            format!("class A {{ {since} fun late() {{}}; fun f() {{ here() }} }}"),
            true,
        ),
        (
            "a superclass",
            format!(
                "open class B {{ {since} fun late() {{}} }}\nclass A : B() {{ fun f() {{ here() }} }}"
            ),
            true,
        ),
    ] {
        let (mut db, sf) = single(Kotlin, &source);
        set_kotlin_api(&mut db, &[sf], "2.0");
        let place = Place::here(&db, sf);
        let found =
            has_api_hidden_unqualified_reference(db.db(), &place.imports, place.func, "late");
        assert_eq!(found, hidden, "{case}");
    }
    let (db, sf) = single(Java, "class A { void f() { here(); } }");
    let place = Place::here(&db, sf);
    assert!(
        !has_api_hidden_unqualified_reference(db.db(), &place.imports, place.func, "f"),
        "Java reads no Kotlin API version"
    );
}

/// A reference uses a property's own bound alone, a read and a write that of
/// its accessor too.
#[test]
fn a_property_accessor_bound_hides_its_use_alone() {
    let source = "class A { var x: Int = 1\n@SinceKotlin(\"2.1\") set\n\
         fun f() { here() } }";
    let (mut db, sf) = single(Kotlin, source);
    for (api, write) in [("2.0", &[][..]), ("2.1", &["A.x"][..])] {
        set_kotlin_api(&mut db, &[sf], api);
        let place = Place::here(&db, sf);
        assert_eq!(place.names("x", Ask::Read), ["A.x"], "read at {api}");
        assert_eq!(place.names("x", Ask::ReadAny), ["A.x"], "read at {api}");
        assert_eq!(place.names("x", Ask::Write), write, "written at {api}");
        assert_eq!(place.names("x", Ask::WriteAny), write, "written at {api}");
        assert_eq!(
            place.names("x", Ask::Reference(Namespace::Value)),
            ["A.x"],
            "referred to at {api}"
        );
    }
}

/// The superclass arguments of an object see the classes the object inherits
/// (kotlinc resolves them in the object's static scope), and no more than
/// those.
#[test]
fn superclass_arguments_see_the_inherited_classes() {
    let source = "open class B(x: Any) { class T; fun m() {} }\n\
         class T\nfun f() { object : B(here()) {}; after() }";
    let (db, sf) = single(Kotlin, source);
    for (marker, name, expected) in [
        ("here", "T", &["type B.T"][..]),
        ("here", "m", &[]),
        ("after", "T", &["type T"]),
    ] {
        let place = Place::of_call(&db, sf, marker);
        let base = vlie_hir_queries::body_base_offset(db.db(), place.func);
        let at = u32::try_from(source.find(&format!("{marker}()")).expect("the marker"))
            .expect("a small text");
        let found = resolve_kotlin_call_in_body(
            db.db(),
            &place.site(),
            name,
            Some(TextSize::new(at) - base),
            Namespace::Both,
            &WrittenFacts,
            &|_| true,
        );
        assert_eq!(place.spelled(&found), expected, "{name} at {marker}");
    }
}
