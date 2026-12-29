// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_salsa::TestDb;

use super::*;
use crate::navigation::symbol_at;

fn symbol<'db>(db: &'db dyn Db, file: SourceFile, source: &str, name: &str) -> DefKind<'db> {
    let at = TextSize::try_from(source.find(name).unwrap()).unwrap();
    symbol_at(db, file, at).unwrap()
}

#[test]
fn shared_index_records_kotlin_conventions_and_callable_references() {
    let text = "class Value {
    operator fun plus(other: Value): Value = other
    operator fun invoke(): Value = this
    operator fun component1(): Int = 1
    operator fun component2(): Int = 2
    operator fun iterator(): Cursor = Cursor()
    operator fun provideDelegate(receiver: Any?, property: Any): Value = this
    operator fun getValue(receiver: Any?, property: Any): Int = 1
    operator fun setValue(receiver: Any?, property: Any, value: Int) {}
}
class Cursor {
    operator fun hasNext(): Boolean = false
    operator fun next(): Int = 1
}
fun consume(value: Value) {
    value + value
    value()
    val (first, second) = value
    for (element in value) {}
    var delegated: Int by Value()
    delegated = 2
    val callable: (Value) -> Value = value::plus
}";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, file);
    for name in [
        "plus",
        "invoke",
        "component1",
        "component2",
        "iterator",
        "hasNext",
        "next",
        "getValue",
        "setValue",
        "provideDelegate",
    ] {
        let declaration = symbol(db, file, text, name);
        assert!(
            index
                .of(&declaration)
                .iter()
                .any(|(_, kind)| *kind == ReferenceKind::Operator),
            "{name}"
        );
    }
    let plus = symbol(db, file, text, "plus");
    assert!(
        index
            .of(&plus)
            .iter()
            .any(|(range, kind)| { *kind == ReferenceKind::Read && &text[*range] == "plus" })
    );
}

#[test]
fn shared_index_normalizes_java_calls_to_kotlin_declarations() {
    let kotlin = "@file:JvmName(\"Api\")
package p
@JvmName(\"renamed\")
fun original(): Int = 1
var count: Int = 0
@get:JvmName(\"readSize\")
@set:JvmName(\"writeSize\")
var size: Int = 0";
    let java = "package p; class Use { int f() {
        Api.setCount(2); Api.writeSize(3);
        return Api.renamed() + Api.getCount() + Api.readSize();
    } }";
    let mut db = TestDb::new();
    let (kt, _) = db.add_file_at("p/Source.kt", kotlin, vlie_common::Language::Kotlin);
    let (java_file, _) = db.add_file_at("p/Use.java", java, vlie_common::Language::Java);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, java_file);
    let original = symbol(db, kt, kotlin, "original");
    let count = symbol(db, kt, kotlin, "count");
    let size = symbol(db, kt, kotlin, "size: Int");
    let spellings = |symbol| {
        index
            .of(&symbol)
            .iter()
            .map(|(range, _)| &java[*range])
            .collect::<Vec<_>>()
    };
    assert_eq!(spellings(original), ["renamed"]);
    assert_eq!(spellings(count), ["setCount", "getCount"]);
    assert_eq!(spellings(size), ["writeSize", "readSize"]);
}

#[test]
fn shared_index_resolves_kdoc_links_to_declarations() {
    let library = "package q
fun top() {}";
    let text = "package p
class Holder {
    fun member() {}
    /** [q.top] [Holder.member] [parameter] [missing] [label][q.top] [web](https://example.com) */
    fun documented(parameter: Int) {}
}";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("p/Holder.kt", text, vlie_common::Language::Kotlin);
    let (lib, _) = db.add_file_at("q/Library.kt", library, vlie_common::Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, file);
    let top = symbol(db, lib, library, "top");
    let member = symbol(db, file, text, "member");
    let parameter = symbol(db, file, text, "parameter: Int");
    assert!(index.of(&top).is_empty());
    assert!(index.mentions(&top));
    assert!(index.symbols().any(|symbol| *symbol == top));
    assert_eq!(
        index
            .documentation_of(&top)
            .iter()
            .map(|range| &text[*range])
            .collect::<Vec<_>>(),
        ["q.top", "q.top"]
    );
    assert_eq!(
        index
            .documentation_of(&member)
            .iter()
            .map(|range| &text[*range])
            .collect::<Vec<_>>(),
        ["Holder.member"]
    );
    assert_eq!(
        index
            .documentation_of(&parameter)
            .iter()
            .map(|range| &text[*range])
            .collect::<Vec<_>>(),
        ["parameter"]
    );
    assert_eq!(
        index
            .documentation()
            .map(|(_, ranges)| ranges.len())
            .sum::<usize>(),
        4
    );
}

#[test]
fn reference_entries_are_sorted_deterministically_by_range_and_kind() {
    use rowan::{TextRange, TextSize};

    let at = |start, end| TextRange::new(TextSize::from(start), TextSize::from(end));
    let mut forward = vec![
        (at(10, 15), ReferenceKind::Operator),
        (at(10, 12), ReferenceKind::Write),
        (at(10, 12), ReferenceKind::Read),
    ];
    let mut reversed = forward.clone();
    reversed.reverse();
    sort_references(&mut forward);
    sort_references(&mut reversed);
    assert_eq!(forward, reversed);
    assert_eq!(
        forward,
        [
            (at(10, 12), ReferenceKind::Read),
            (at(10, 12), ReferenceKind::Write),
            (at(10, 15), ReferenceKind::Operator),
        ]
    );
}
