// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_ide_tests::test_fixtures::use_fixture_archives;
use vlie_test_mocks::TestDb;

fn end_of(text: &str, needle: &str) -> TextSize {
    TextSize::from((text.find(needle).unwrap() + needle.len()) as u32)
}

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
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

    use vlie_core::Language;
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
                assert!(
                    vlie_ide_navigation_targets::navigation_ext::definition(
                        db.db(),
                        source,
                        offset
                    )
                    .is_empty()
                );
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
                vlie_ide_navigation_targets::navigation_ext::definition(db.db(), source, offset),
                vec![vlie_ide_symbol_queries::Destination::Workspace(
                    target.clone()
                )]
            );
            assert!(matches!(
                vlie_ide_rename::prepare_rename(db.db(), source, offset),
                Err(vlie_ide_rename::RenameError::NotRenamable { .. })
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
                vlie_ide_navigation_targets::navigation_ext::definition(db.db(), source, offset),
                vec![vlie_ide_symbol_queries::Destination::Workspace(target)]
            );
            db.set_file_text(source, text);
        }
    }
}
