// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints on Kotlin declarations that leave their type to inference.

use rowan::{TextRange, TextSize};
use vlie_ide_decorations::inlay_hints::{HintKinds, inlay_hints};
use vlie_salsa::{SourceFile, TestDb};

const TYPES: HintKinds = HintKinds {
    types: true,
    parameter_names: false,
    lambda_receivers: false,
    lambda_returns: false,
};

/// Each hint as the source line up to it, followed by its label.
fn hinted(db: &TestDb, file: SourceFile, range: TextRange, kinds: HintKinds) -> Vec<String> {
    let text = file.content(db.db());
    inlay_hints(db.db(), file, range, kinds)
        .into_iter()
        .map(|hint| {
            let before = &text[..usize::from(hint.offset)];
            let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
            format!("{}{}", line.trim_start(), hint.label())
        })
        .collect()
}

fn all(text: &str) -> TextRange {
    TextRange::up_to(TextSize::of(text))
}

#[test]
fn properties_without_a_written_type_show_it() {
    let mut db = TestDb::new();
    let mut reader = vlie_test_mocks::MemoryBinaryArchiveReader::default();
    let jar = reader.insert_archive(
        "virtual/stdlib-slice.jar".into(),
        include_bytes!("../../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar"),
    );
    let fixture = reader.insert_archive(
        "virtual/owner.jar".into(),
        include_bytes!("../../vlie-test-mocks/fixtures/owner-contracts.jar"),
    );
    reader.install(db.db_mut(), vec![jar, fixture]);
    let text = "import fixture.collections.listOf\nval x = listOf(1)\nclass A {\n    val x = listOf(1)\n    val y: List<Int> = x\n}\nobject O {\n    val z = listOf(1)\n}\n";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();

    assert_eq!(
        hinted(&db, file, all(text), TYPES),
        ["val x: List<Int>", "val x: List<Int>", "val z: List<Int>"]
    );
    let off = HintKinds {
        types: false,
        parameter_names: true,
        lambda_receivers: false,
        lambda_returns: false,
    };
    assert_eq!(
        hinted(&db, file, all(text), off),
        [
            "val x = listOf(element:",
            "val x = listOf(element:",
            "val z = listOf(element:"
        ]
    );
    let in_class = TextSize::of(&text[..text.find("    val x").unwrap() + "    val x".len()]);
    assert_eq!(
        hinted(&db, file, TextRange::empty(in_class), TYPES),
        ["val x: List<Int>"]
    );
}

#[test]
fn expression_bodied_functions_show_their_return_type() {
    let text = r#"fun f() = "a"
fun written(): String = "a"
fun block() { }
fun Int.twice() =
    this
fun <T> same(x: T) where T : Any = x
interface I {
    fun member() = 1
}
class A {
    companion object {
        fun create() = A()
    }
}
fun outer() {
    fun local() = true
    fun typed(): Boolean = true
    val anonymous = fun() = 'c'
    val o = object {
        fun inside() = 2L
    }
    class L {
        fun method() = "b"
    }
}
"#;
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();

    let found = hinted(&db, file, all(text), TYPES);
    let returns: Vec<&str> = found
        .iter()
        .map(String::as_str)
        .filter(|hint| hint.contains("):"))
        .collect();
    assert_eq!(
        returns,
        [
            "fun f(): String",
            "fun Int.twice(): Int",
            "fun <T> same(x: T): T",
            "fun member(): Int",
            "fun create(): A",
            "fun local(): Boolean",
            "val anonymous = fun(): Char",
            "fun inside(): Long",
            "fun method(): String",
        ],
        "{found:?}"
    );

    // A range that reaches the signature alone, not the body on the next line.
    let at = TextSize::of(&text[..text.find("twice()").unwrap() + "twice()".len()]);
    assert_eq!(
        hinted(&db, file, TextRange::empty(at), TYPES),
        ["fun Int.twice(): Int"]
    );

    let off = HintKinds {
        types: false,
        parameter_names: true,
        lambda_receivers: false,
        lambda_returns: false,
    };
    assert!(hinted(&db, file, all(text), off).is_empty());
}

#[test]
fn a_recursive_function_shows_no_type_and_an_edit_updates_the_hint() {
    let mut db = TestDb::new();
    let text = "fun loop() = loop()\nfun value() = 100\nfun read() = value()\n";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_eq!(
        hinted(&db, file, all(text), TYPES),
        ["fun value(): Int", "fun read(): Int"]
    );

    let edited = text.replace("100", "\"a\"");
    db.set_file_text(file, &edited);
    assert_eq!(
        hinted(&db, file, all(&edited), TYPES),
        ["fun value(): String", "fun read(): String"]
    );
}

#[test]
fn kotlin_properties_only_hint_a_type_that_can_be_inferred() {
    let mut db = TestDb::new();
    let text = include_str!(
        "../../../diagnostics/kotlin/10-type-inference/RecursionInImplicitTypes_extension-receiver.kt"
    );
    let file = db.add_kotlin(text).0;
    db.seal_workspace();

    let kinds = HintKinds {
        types: true,
        parameter_names: false,
        ..Default::default()
    };
    let hints = inlay_hints(db.db(), file, TextRange::up_to(TextSize::of(text)), kinds);
    let offset = |name: &str| {
        let at = text.find(name).unwrap() + name.len();
        TextSize::of(&text[..at])
    };
    for property in ["healthy", "concatenated"] {
        assert!(
            hints
                .iter()
                .any(|hint| hint.offset == offset(property) && hint.label() == ": String"),
            "{hints:?}"
        );
    }
    for property in ["recursive", "top"] {
        assert!(
            hints.iter().all(|hint| hint.offset != offset(property)),
            "{hints:?}"
        );
    }
}

#[test]
fn property_hints_follow_initializer_edits() {
    let mut db = TestDb::new();
    let text = "class A { val value = 100 }\nval exposed get() = A().value";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();

    let kinds = HintKinds {
        types: true,
        parameter_names: false,
        ..Default::default()
    };
    let labels = |db: &TestDb, text: &str| {
        inlay_hints(db.db(), file, TextRange::up_to(TextSize::of(text)), kinds)
            .into_iter()
            .map(|hint| hint.label())
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(&db, text), [": Int", ": Int"]);

    // Keep the getter's source range stable to exercise its type dependency.
    let edited = text.replace("100", "\"a\"");
    db.set_file_text(file, &edited);
    assert_eq!(labels(&db, &edited), [": String", ": String"]);
}
