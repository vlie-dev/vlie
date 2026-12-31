// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin name completion of top-level declarations, implicit lambda
//! receivers and string templates.

use vlie_salsa::TestDb;

use super::tests::{end_of, labels};
use super::*;
use crate::callables::tests::use_fixture_archives;

/// The completions of the last of `files`, compiled with the fixture
/// archives, after `needle`.
fn complete(files: &[&str], needle: &str) -> Completions {
    let mut db = TestDb::new();
    let added: Vec<SourceFile> = files.iter().map(|text| db.add_kotlin(text).0).collect();
    db.seal_workspace();
    use_fixture_archives(&mut db);
    let text = files[files.len() - 1];
    completion(db.db(), added[added.len() - 1], end_of(text, needle))
}

fn item<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|item| item.label == label)
        .unwrap_or_else(|| panic!("no {label} in {:?}", labels(found)))
}

#[test]
fn dataframe_schema_column_completion_and_navigation() {
    use std::{collections::BTreeMap, sync::Arc};

    use vlie_common::Language;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

    let mut db = TestDb::new();
    let fixtures = [
        (
            "Tuples.kt",
            r#"package kotlin
class Pair<A, B>(val first: A, val second: B)
infix fun <A, B> A.to(other: B): Pair<A, B> = Pair(this, other)"#,
        ),
        (
            "Annotations.kt",
            r#"package org.jetbrains.kotlinx.dataframe.annotations
annotation class Refine
annotation class Interpretable(val interpreter: String)"#,
        ),
        (
            "Columns.kt",
            r#"package org.jetbrains.kotlinx.dataframe.columns
interface BaseColumn<out T>"#,
        ),
        (
            "DataFrame.kt",
            r#"package org.jetbrains.kotlinx.dataframe
import org.jetbrains.kotlinx.dataframe.columns.BaseColumn
interface DataColumn<out T> : BaseColumn<T>
interface ColumnsScope<S>
interface DataFrame<S>"#,
        ),
        (
            "Constructors.kt",
            r#"package org.jetbrains.kotlinx.dataframe.api
import org.jetbrains.kotlinx.dataframe.*
import org.jetbrains.kotlinx.dataframe.columns.BaseColumn
@org.jetbrains.kotlinx.dataframe.annotations.Refine
@org.jetbrains.kotlinx.dataframe.annotations.Interpretable(interpreter = "DataFrameOfPairs")
fun dataFrameOf(vararg pairs: Pair<String, BaseColumn<*>>): DataFrame<Any?> = TODO()
fun <T> columnOf(vararg values: T): DataColumn<T> = TODO()
fun <S> DataFrame<S>.view(block: ColumnsScope<S>.() -> Unit) {}
fun <S> DataFrame<S>.nullableView(block: ColumnsScope<S>?.() -> Unit) {}"#,
        ),
    ];
    let mut files: Vec<_> = fixtures
        .iter()
        .map(|(path, text)| db.add_file_at(path, text, Language::Kotlin).1)
        .collect();
    let text = r#"import org.jetbrains.kotlinx.dataframe.api.*
fun sample() {
    val frame = dataFrameOf("xs" to columnOf(1.0), "labels" to columnOf("A"))
    frame.view {
        val bare = xs
        val explicit = this.labels
    }
    frame.nullableView {
        val unsafeBare = labels
        val unsafeExplicit = this.labels
        val safe = this?.labels
    }
}"#;
    let (source, file) = db.add_kotlin(text);
    files.push(file);
    db.seal_workspace();
    use_fixture_archives(&mut db);
    let id = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    for enabled in [true, false] {
        let mut options = KotlincOptions::default();
        if enabled {
            options.activate_plugin("org.jetbrains.kotlin.dataframe");
        }
        let compilation = Compilation {
            kotlinc: Some(Arc::new(options)),
            ..Compilation::default()
        };
        let table = FileCompilations::new(
            db.db(),
            files.iter().map(|file| (*file, id.clone())).collect(),
            BTreeMap::from([(id.clone(), compilation)]),
        );
        db.db_mut().set_file_compilations(table);
        for (prefix, name, key, detail) in [
            ("val bare = x", "xs", "\"xs\"", "DataColumn<Double>"),
            (
                "val explicit = this.la",
                "labels",
                "\"labels\"",
                "DataColumn<String>",
            ),
        ] {
            let offset = end_of(text, prefix);
            let found = completion(db.db(), source, offset);
            if !enabled {
                assert!(!labels(&found).contains(&name));
                assert!(crate::navigation::definition(db.db(), source, offset).is_empty());
                continue;
            }
            let found = item(&found, name);
            assert_eq!(found.kind, CompletionKind::Property);
            assert_eq!(found.detail.as_deref(), Some(detail));
            let target = found.target.as_ref().expect("column source");
            let range = TextRange::new(
                TextSize::from(text.find(key).unwrap() as u32),
                end_of(text, key),
            );
            assert_eq!(target.file, file);
            assert_eq!(target.focus_range, range);
            assert_eq!(
                crate::navigation::definition(db.db(), source, offset),
                vec![crate::navigation::Destination::Workspace(target.clone())]
            );
            assert!(matches!(
                crate::rename::prepare_rename(db.db(), source, offset),
                Err(crate::rename::RenameError::NotRenamable { .. })
            ));
        }
        for prefix in ["val unsafeBare = la", "val unsafeExplicit = this.la"] {
            let found = completion(db.db(), source, end_of(text, prefix));
            assert!(!labels(&found).contains(&"labels"));
        }
        let safe = completion(db.db(), source, end_of(text, "val safe = this?.la"));
        assert_eq!(labels(&safe).contains(&"labels"), enabled);

        if enabled {
            // Editing an earlier declaration moves both the schema-producing
            // expression and its column anchors. The next request must read
            // their current ranges, then follow a change to the schema itself.
            let shifted = text.replace("fun sample()", "fun unrelated() = Unit\nfun sample()");
            db.set_file_text(source, &shifted);
            let target = item(
                &completion(db.db(), source, end_of(&shifted, "val explicit = this.la")),
                "labels",
            )
            .target
            .clone()
            .expect("column in the edited file");
            assert_eq!(
                target.focus_range,
                TextRange::new(
                    TextSize::from(shifted.find("\"labels\"").unwrap() as u32),
                    end_of(&shifted, "\"labels\""),
                )
            );
            let renamed = shifted.replace("labels", "words");
            db.set_file_text(source, &renamed);
            let offset = end_of(&renamed, "val explicit = this.wo");
            let found = completion(db.db(), source, offset);
            let target = item(&found, "words")
                .target
                .clone()
                .expect("renamed column");
            assert!(!labels(&found).contains(&"labels"));
            assert_eq!(
                target.focus_range,
                TextRange::new(
                    TextSize::from(renamed.find("\"words\"").unwrap() as u32),
                    end_of(&renamed, "\"words\""),
                )
            );
            assert_eq!(
                crate::navigation::definition(db.db(), source, offset),
                vec![crate::navigation::Destination::Workspace(target)]
            );
            db.set_file_text(source, text);
        }
    }
}

#[test]
fn a_top_level_function_of_the_package_needs_no_import() {
    let found = complete(
        &[
            "package p\nfun greet(name: String): String = name\nval greeting: String = \"\"",
            "package p\nfun main() {\n    gree\n}",
        ],
        "    gree",
    );
    let greet = item(&found, "greet");
    assert_eq!(greet.kind, CompletionKind::Function);
    assert_eq!(greet.import, None);
    assert_eq!(greet.detail.as_deref(), Some("(name: String): String (p)"));
    assert_eq!(greet.snippet.as_deref(), Some("greet(${1:name})$0"));
    assert!(greet.target.is_some());
    assert_eq!(item(&found, "greeting").kind, CompletionKind::Property);
}

#[test]
fn a_top_level_declaration_of_another_package_is_imported_on_accept() {
    let found = complete(
        &[
            "package q\nfun fetch(a: Int) {}\nfun fetch(a: String) {}\nprivate fun fetchOwn() {}",
            "package p\nfun main() {\n    fetc\n}",
        ],
        "    fetc",
    );
    let fetch = item(&found, "fetch");
    assert_eq!(fetch.import.as_deref(), Some("q.fetch"));
    assert_eq!(fetch.snippet.as_deref(), Some("fetch($0)"));
    assert!(fetch.detail.as_deref().unwrap().contains("(+1 overloads)"));
    assert_eq!(labels(&found).iter().filter(|l| **l == "fetch").count(), 1);
    assert!(!labels(&found).contains(&"fetchOwn"));
}

#[test]
fn a_library_declaration_and_a_clashing_name_are_offered() {
    let found = complete(&["package p\nfun main() {\n    launc\n}"], "    launc");
    let launch = item(&found, "launch");
    assert_eq!(launch.import.as_deref(), Some("lib.calls.launch"));
    assert!(launch.detail.as_deref().unwrap().contains("count: Int"));

    let found = complete(
        &[
            "package q\nfun fetch() {}",
            "package r\nfun fetch() {}",
            "package p\nimport r.fetch\nfun main() {\n    fetc\n}",
        ],
        "    fetc",
    );
    let other = found
        .items
        .iter()
        .find(|i| i.insert.as_deref() == Some("q.fetch"))
        .expect("the other fetch by its qualified name");
    assert_eq!(other.import, None);
}

#[test]
fn an_aliased_import_goes_by_its_alias() {
    let found = complete(
        &[
            "package q\nfun fetch() {}",
            "package p\nimport q.fetch as grab\nfun main() {\n    gra\n}",
        ],
        "    gra",
    );
    assert_eq!(item(&found, "grab").import, None);
}

#[test]
fn typealiases_are_offered_as_names_and_types() {
    let files = [
        "package p\ntypealias Handler = (Int) -> Unit",
        "package p\nfun main() {\n    Hand\n}",
    ];
    let found = complete(&files, "    Hand");
    assert_eq!(item(&found, "Handler").import, None);

    let files = [
        "package q\ntypealias Handler = (Int) -> Unit",
        "package p\nfun f(h: Hand) {}",
    ];
    let found = complete(&files, "h: Hand");
    assert_eq!(item(&found, "Handler").import.as_deref(), Some("q.Handler"));
}

#[test]
fn a_build_string_lambda_offers_string_builder_members() {
    // The fixture slice of the standard library has no `buildString`.
    let builder = "package p\nclass StringBuilder { fun append(s: String) {} }\n\
                   fun buildString(block: StringBuilder.() -> Unit): String = \"\"";
    let found = complete(
        &[
            builder,
            "package p\nfun main() {\n    val s = buildString {\n        appe\n    }\n}",
        ],
        "        appe",
    );
    let append = item(&found, "append");
    assert_eq!(append.kind, CompletionKind::Method, "{append:?}");
}

#[test]
fn a_lambda_receiver_offers_its_members_and_extensions() {
    let prelude = "package p\nclass Dsl { fun entry(v: Int) {}\n val entries = 1 }\n\
                   fun Dsl.entryTwice() {}\nfun Int.entryNever() {}\n\
                   fun dsl(block: Dsl.() -> Unit) {}\n";
    let text = format!("{prelude}fun main() {{\n    dsl {{\n        entr\n    }}\n}}");
    let found = complete(&[&text], "        entr");
    assert_eq!(item(&found, "entry").kind, CompletionKind::Method);
    assert_eq!(item(&found, "entries").kind, CompletionKind::Property);
    assert_eq!(item(&found, "entryTwice").import, None);
    assert!(!labels(&found).contains(&"entryNever"));
    assert!(item(&found, "entry").score > 1_000);
}

#[test]
fn a_dsl_marker_hides_the_outer_lambda_receiver() {
    let prelude = "package p\n@DslMarker annotation class Mark\n\
                   @Mark class Outer { fun outerCall() {} }\n\
                   @Mark class Inner { fun outerInner() {} }\n\
                   fun outer(block: Outer.() -> Unit) {}\n\
                   fun inner(block: Inner.() -> Unit) {}\n";
    let text =
        format!("{prelude}fun main() {{\n    outer {{ inner {{\n        outer\n    }} }}\n}}");
    let found = complete(&[&text], "        outer");
    assert!(labels(&found).contains(&"outerInner"));
    assert!(
        !labels(&found).contains(&"outerCall"),
        "{:?}",
        labels(&found)
    );
}

#[test]
fn names_complete_inside_string_templates() {
    for (body, needle) in [
        ("val s = \"${nam}\"", "${nam"),
        ("val s = \"a ${ nam } b\"", "${ nam"),
        ("val s = \"$nam\"", "$nam"),
        ("val s = \"\"\"x ${nam} y\"\"\"", "${nam"),
        ("println(\"v=${1 + nam}\")", "+ nam"),
    ] {
        let text = format!("package p\nfun main() {{\n    val name = 1\n    {body}\n}}");
        let found = complete(&[&text], needle);
        assert!(
            labels(&found).contains(&"name"),
            "{body}: {:?}",
            labels(&found)
        );
    }
    let text = "package p\nfun main() {\n    val name = 1\n    val s = \"${}\"\n}";
    let found = complete(&[text], "${");
    assert!(labels(&found).contains(&"name"), "{:?}", labels(&found));
}

#[test]
fn scope_functions_and_nested_bodies_keep_their_lambda_receiver() {
    let prelude = "package p\nclass Panel { fun refresh() {} }\n";
    for body in [
        "Panel().apply {\n        refr\n    }",
        "with(Panel()) {\n        refr\n    }",
        "Panel().run {\n        listOf(1).forEach { refr\n        }\n    }",
        "Panel().apply {\n        object { fun g() { refr\n        } }\n    }",
        "Panel().apply {\n        println(\"${refr}\")\n    }",
    ] {
        let text = format!("{prelude}fun main() {{\n    {body}\n}}");
        let found = complete(&[&text], "refr");
        assert!(
            labels(&found).contains(&"refresh"),
            "{body}: {:?}",
            labels(&found)
        );
        assert_eq!(item(&found, "refresh").kind, CompletionKind::Method);
    }
}

#[test]
fn a_nullable_lambda_receiver_offers_no_member() {
    let text = "package p\nclass Panel { fun refresh() {} }\n\
                fun on(block: Panel?.() -> Unit) {}\n\
                fun main() {\n    on {\n        refr\n    }\n}";
    let found = complete(&[text], "        refr");
    assert!(!labels(&found).contains(&"refresh"), "{:?}", labels(&found));
}

#[test]
fn a_lambda_receiver_of_a_type_parameter_offers_its_bounds_members() {
    let text = "interface Named { fun shownName(): String }\n\
                fun <T> on(value: T, block: T.() -> Unit) {}\n\
                fun <T : Named> f(value: T) { on(value) { shown } }";
    let found = complete(&[text], "{ shown");
    assert_eq!(labels(&found), ["shownName"]);
}

#[test]
fn an_unterminated_template_completes_names() {
    for body in ["val s = \"${nam", "val s = \"$nam"] {
        let text = format!("package p\nfun main() {{\n    val name = 1\n    {body}\n}}");
        // The first `nam` of the text is the local's own name.
        let found = complete(&[&text], &body[body.len() - 4..]);
        assert!(
            labels(&found).contains(&"name"),
            "{body}: {:?}",
            labels(&found)
        );
    }
}

#[test]
fn a_clashing_function_inserts_its_qualified_name_as_a_snippet_too() {
    let found = complete(
        &[
            "package q\nfun fetch(id: Int) {}",
            "package q.`in`\nfun fetch() {}",
            "package s\nfun fetch() {}\nfun fetch(a: Int) {}",
            "package r\nfun fetch() {}",
            "package p\nimport r.fetch\nfun main() {\n    fetc\n}",
        ],
        "    fetc",
    );
    let snippet = |insert: &str| {
        found
            .items
            .iter()
            .find(|i| i.insert.as_deref() == Some(insert))
            .unwrap_or_else(|| panic!("no {insert} in {:?}", found.items))
            .snippet
            .clone()
    };
    assert_eq!(snippet("q.fetch").as_deref(), Some("q.fetch(${1:id})$0"));
    assert_eq!(snippet("q.`in`.fetch").as_deref(), Some("q.`in`.fetch()"));
    assert_eq!(snippet("s.fetch").as_deref(), Some("s.fetch($0)"));
}

#[test]
fn an_aliased_extension_needs_a_receiver_that_takes_it() {
    let library = "package q\nclass Panel\nfun Panel.ext() {}\nval Panel.title: Int get() = 1\n";
    let header = "package p\nimport q.Panel\nimport q.ext as grab\nimport q.title as grabbed\n";
    let outside = format!("{header}fun main() {{\n    gra\n}}");
    let found = complete(&[library, &outside], "    gra");
    assert!(!labels(&found).contains(&"grab"), "{:?}", labels(&found));
    assert!(!labels(&found).contains(&"grabbed"), "{:?}", labels(&found));

    let inside = format!("{header}fun main() {{\n    with(Panel()) {{\n        gra\n    }}\n}}");
    let found = complete(&[library, &inside], "        gra");
    for label in ["grab", "grabbed"] {
        let aliased = item(&found, label);
        assert_eq!(aliased.import, None);
        assert!(aliased.score > 2_000, "{aliased:?}");
    }
    assert!(!labels(&found).contains(&"ext"), "{:?}", labels(&found));
    assert_eq!(item(&found, "grab").snippet.as_deref(), Some("grab()"));
}

#[test]
fn an_extension_property_must_take_the_receiver() {
    let prelude = "package p\nclass Panel\nclass Box<T>\n\
                   val Panel.strictTitle: Int get() = 1\n\
                   val Panel?.looseTitle: Int get() = 1\n\
                   val <T : Number> Box<T>.numberTitle: Int get() = 1\n\
                   fun maybe(block: Panel?.() -> Unit) {}\n";
    let complete_in = |receiver: &str| {
        let text = format!("{prelude}fun main() {{\n    {receiver} {{\n        Titl\n    }}\n}}");
        let found = complete(&[&text], "        Titl");
        ["strictTitle", "looseTitle", "numberTitle"]
            .into_iter()
            .filter(|name| labels(&found).contains(name))
            .collect::<Vec<_>>()
    };
    assert_eq!(complete_in("maybe"), ["looseTitle"]);
    assert_eq!(complete_in("with(Panel())"), ["strictTitle", "looseTitle"]);
    assert_eq!(complete_in("with(Box<String>())"), [""; 0]);
    assert_eq!(complete_in("with(Box<Int>())"), ["numberTitle"]);
}

#[test]
fn an_outer_generic_receiver_takes_what_the_inner_one_cannot() {
    let text = "package p\nclass Box<T>\n\
                fun Box<String>.shoutText() {}\n\
                val Box<String>.shoutSize: Int get() = 1\n\
                fun main() {\n    with(Box<String>()) {\n        with(Box<Int>()) {\n            \
                shout\n        }\n    }\n}";
    let found = complete(&[text], "            shout");
    assert!(
        labels(&found).contains(&"shoutText"),
        "{:?}",
        labels(&found)
    );
    assert!(
        labels(&found).contains(&"shoutSize"),
        "{:?}",
        labels(&found)
    );
    assert_eq!(item(&found, "shoutText").detail.as_deref(), Some("() (p)"));
}

#[test]
fn a_typealias_survives_an_inaccessible_dependency_class_of_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let jar = crate::test_jar::package_private_class(dir.path(), "q/HiddenHandler");
    let text = "package p\nfun main() {\n    Hidd\n}";
    let mut db = TestDb::new();
    db.add_kotlin("package q\ntypealias HiddenHandler = Int");
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    crate::callables::tests::use_archives(&mut db, [jar]);
    let found = completion(db.db(), file, end_of(text, "    Hidd"));
    let alias = item(&found, "HiddenHandler");
    assert_eq!(alias.kind, CompletionKind::TypeAlias);
    assert_eq!(alias.import.as_deref(), Some("q.HiddenHandler"));
}
