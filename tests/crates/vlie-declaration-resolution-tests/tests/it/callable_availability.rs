// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which callables a Kotlin file has at its API version: `@SinceKotlin`,
//! `@WasExperimental`, the hidden level of `@Deprecated` and
//! `@DeprecatedSinceKotlin`, for each kind of declaration and use.

use crate::member_support::{Sources, java, kotlin, library_fixture, own_fixture};
use vlie_declaration_index::KotlinApiUseSite;
use vlie_declaration_resolution::{
    ResolvedName, is_kotlin_callable_available, is_kotlin_callable_available_at,
    is_kotlin_member_available, members_over_type_closure, members_over_type_closure_any,
};
use vlie_salsa::{Language, TypeId};

const USES: [KotlinApiUseSite; 3] = [
    KotlinApiUseSite::Read,
    KotlinApiUseSite::Write,
    KotlinApiUseSite::Reference,
];

/// The index of the member `name` of `owner`.
fn index(sources: &Sources, owner: TypeId<'_>, name: &str) -> u32 {
    vlie_declaration_index::type_decl(sources.db(), owner)
        .members(sources.db())
        .iter()
        .find(|member| member.name.as_str() == name)
        .unwrap_or_else(|| panic!("no member {name}"))
        .member_index
}

#[test]
fn a_member_is_available_from_the_version_it_names() {
    // The annotations of a member, the API version, and whether a read, a
    // write and a reference have it.
    for (annotations, version, expected) in [
        ("", "2.0", [true; 3]),
        ("@SinceKotlin(\"2.1\")", "2.0", [false; 3]),
        ("@SinceKotlin(\"2.1\")", "2.1", [true; 3]),
        ("@SinceKotlin(\"2.1\")", "2.2", [true; 3]),
        ("@SinceKotlin(\"2.0.20\")", "2.0", [false; 3]),
        ("@SinceKotlin(\"2.0.20\")", "2.1", [true; 3]),
        ("@get:SinceKotlin(\"2.1\")", "2.0", [false, true, true]),
        ("@set:SinceKotlin(\"2.1\")", "2.0", [true, false, true]),
        (
            "@Deprecated(\"\", level = DeprecationLevel.HIDDEN)",
            "2.0",
            [false; 3],
        ),
        (
            "@Deprecated(\"\", level = DeprecationLevel.ERROR)",
            "2.0",
            [true; 3],
        ),
        ("@Deprecated(\"\")", "2.0", [true; 3]),
        (
            "@Deprecated(\"\") @DeprecatedSinceKotlin(hiddenSince = \"2.1\")",
            "2.0",
            [true; 3],
        ),
        (
            "@Deprecated(\"\") @DeprecatedSinceKotlin(hiddenSince = \"2.1\")",
            "2.1",
            [false; 3],
        ),
        (
            "@Deprecated(\"\") @DeprecatedSinceKotlin(errorSince = \"2.0\")",
            "2.1",
            [true; 3],
        ),
        // An opt-in reaches a once experimental declaration at any version.
        (
            "@SinceKotlin(\"2.1\") @WasExperimental(A::class)",
            "2.0",
            [true; 3],
        ),
    ] {
        let source = format!("package p\nclass A {{ {annotations} var x: Int = 1 }}");
        let mut sources = Sources::new(&[kotlin(&source)]);
        sources.at_api_version(version);
        let owner = sources.class("p/A");
        let member_index = index(&sources, owner, "x");
        for (use_site, expected) in USES.into_iter().zip(expected) {
            let (db, from) = (sources.db(), sources.file(0));
            assert_eq!(
                is_kotlin_member_available(db, owner, member_index, from, use_site),
                expected,
                "{annotations} at {version}, {use_site:?}"
            );
            for name in [
                ResolvedName::Member {
                    owner,
                    member_index,
                },
                ResolvedName::Extension {
                    receiver: owner,
                    member_index,
                },
            ] {
                assert_eq!(
                    is_kotlin_callable_available_at(db, &name, from, use_site),
                    expected,
                    "{annotations} at {version}, {use_site:?}"
                );
            }
        }
    }
}

#[test]
fn each_kind_of_member_of_a_local_class_is_gated() {
    let gate = "@SinceKotlin(\"2.1\")";
    let source = format!(
        "class H {{ fun m() {{ class L {gate} constructor() {{\n\
         {gate} fun f() {{}}\nfun g() {{}}\n{gate} val p = 1\nval q = 1\n\
         {gate} constructor(a: Int) : this()\n{gate} inner class N }}\n\
         object : Any() {{ {gate} fun f() {{}}; fun g() {{}} }} }} }}"
    );
    for (version, gated) in [("2.0", false), ("2.1", true)] {
        let mut sources = Sources::new(&[kotlin(&source)]);
        sources.at_api_version(version);
        let method = sources.body(0, 0, 0);
        for owner in [sources.local(method, 0), sources.anonymous(method, 0)] {
            let members =
                vlie_hir_queries::local_or_anon_members(sources.db(), owner).expect("members");
            for (member_index, member) in members.iter().enumerate() {
                use vlie_item_tree::MemberItem;
                let expected = match member {
                    MemberItem::Method(method) => gated || method.name.as_str() == "g",
                    MemberItem::Property(property) => gated || property.name.as_str() == "q",
                    MemberItem::Constructor(_) => gated,
                    // A classifier has no gate here.
                    _ => true,
                };
                assert_eq!(
                    is_kotlin_member_available(
                        sources.db(),
                        owner,
                        member_index as u32,
                        sources.file(0),
                        KotlinApiUseSite::Read,
                    ),
                    expected,
                    "{member:?} at {version}"
                );
            }
            assert!(is_kotlin_member_available(
                sources.db(),
                owner,
                999,
                sources.file(0),
                KotlinApiUseSite::Read,
            ));
        }
    }
}

#[test]
fn an_override_the_version_hides_still_hides_the_member_it_overrides() {
    let mut sources = Sources::new(&[
        kotlin(
            "package p\nopen class A { open fun f() {}; fun g() {} }\n\
             class B : A() { @SinceKotlin(\"2.1\") override fun f() {} }",
        ),
        java("package p; class J {}"),
    ]);
    sources.at_api_version("2.0");
    let (db, owner) = (sources.db(), sources.class("p/B"));
    for (name, kotlin, java) in [
        ("f", &[][..], &["p/B.f()"][..]),
        ("g", &["p/A.g()"], &["p/A.g()"]),
    ] {
        for (file, expected) in [(0, kotlin), (1, java)] {
            let from = sources.file(file);
            for found in [
                members_over_type_closure(db, owner, name, from),
                members_over_type_closure_any(db, owner, name, from),
            ] {
                assert_eq!(sources.show(found), expected, "{name} from {file}");
            }
        }
    }
}

#[test]
fn top_level_and_script_declarations_are_gated() {
    let text =
        "@SinceKotlin(\"2.1\") fun f() {}\nfun g() {}\n@SinceKotlin(\"2.1\") val p = 1\nval q = 1";
    for (version, gated) in [("2.0", false), ("2.1", true)] {
        let mut sources = Sources::new(&[
            kotlin(text),
            (Language::KotlinScript, text),
            java("class J {}"),
        ]);
        sources.at_api_version(version);
        let db = sources.db();
        for file in [0, 1] {
            let file = sources.file(file);
            for (item_index, expected) in [(0, gated), (1, true), (9, true)] {
                let name = ResolvedName::TopLevelFn { file, item_index };
                assert_eq!(
                    is_kotlin_callable_available(db, &name, sources.file(0)),
                    expected,
                    "function {item_index} at {version}"
                );
                assert!(
                    is_kotlin_callable_available(db, &name, sources.file(2)),
                    "Java"
                );
            }
        }
        for (item_index, expected) in [(2, gated), (3, true), (9, true)] {
            let name = ResolvedName::ScriptProperty {
                file: sources.file(1),
                item_index,
            };
            assert_eq!(
                is_kotlin_callable_available(db, &name, sources.file(1)),
                expected,
                "script property {item_index} at {version}"
            );
        }
        assert!(is_kotlin_callable_available(
            db,
            &ResolvedName::Error,
            sources.file(0)
        ));
    }
}

#[test]
fn a_hidden_library_member_is_gone_for_both_languages() {
    // kotlinc marks the method of a hidden declaration synthetic, so javac
    // doesn't see it either.
    let sources = Sources::over_archives(
        &[library_fixture("kotlin-java-overloads.jar")],
        &[kotlin("class K"), java("class J {}")],
    );
    let owner = sources.class("lib.overloads/EventSources");
    let found = |file| {
        sources.show_sorted(members_over_type_closure(
            sources.db(),
            owner,
            "createFactory",
            sources.file(file),
        ))
    };
    let visible = "lib.overloads/EventSources.createFactory(Factory)".to_owned();
    assert_eq!(found(0), std::slice::from_ref(&visible), "Kotlin");
    assert_eq!(found(1), [visible], "Java");
}

#[test]
fn a_file_the_database_lacks_restricts_nothing() {
    let sources = Sources::new(&[kotlin(
        "package p\nclass A { @SinceKotlin(\"99.0\") fun f() {} }",
    )]);
    let owner = sources.class("p/A");
    let member_index = index(&sources, owner, "f");
    let name = ResolvedName::Member {
        owner,
        member_index,
    };
    let db = sources.db();
    assert!(!is_kotlin_callable_available(db, &name, sources.file(0)));
    let absent = vlie_core::FileId::new(77);
    assert!(is_kotlin_callable_available(db, &name, absent));
    assert!(is_kotlin_member_available(
        db,
        owner,
        member_index,
        absent,
        KotlinApiUseSite::Read
    ));
}

#[test]
fn a_library_member_is_gated_as_kotlinc_gates_it() {
    // kotlinc 2.4 with `-api-version` 2.2 and 2.3 on kotlin-gates.jar.
    for (name, before, after) in [
        ("always", true, true),
        ("since", false, true),
        ("property", false, true),
        // kotlinc asks for an opt-in there, which another check reports.
        ("experimental", true, true),
        ("hidden", true, false),
        ("refused", true, true),
    ] {
        for (version, expected) in [("2.2", before), ("2.3", after)] {
            let mut sources = Sources::over_archives(
                &[own_fixture("kotlin-gates.jar")],
                &[kotlin("class U"), java("class J {}")],
            );
            sources.at_api_version(version);
            let owner = sources.class("kotlin.gates/Gates");
            let found = |file, name| {
                members_over_type_closure(sources.db(), owner, name, sources.file(file)).len()
            };
            assert_eq!(found(0, name), usize::from(expected), "{name} at {version}");
            // kotlinc marks a member with a hidden level synthetic at any
            // version, so javac finds none. Java calls `getProperty`.
            let to_java = !matches!(name, "property" | "hidden");
            assert_eq!(
                found(1, name),
                usize::from(to_java),
                "{name} at {version} from Java"
            );
            assert_eq!(found(1, "getProperty"), 1, "Java getter at {version}");
        }
    }
}
