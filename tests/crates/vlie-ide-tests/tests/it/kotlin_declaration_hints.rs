// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints on Kotlin declarations that leave their type to inference.

use rowan::{TextRange, TextSize};
use vlie_ide_decorations::inlay_hints::{HintKinds, inlay_hints};
use vlie_salsa::{ClasspathInput, JarEntry, SourceFile};
use vlie_test_mocks::TestDb;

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
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), vec![JarEntry::new(stdlib, [84; 16])].into());
    db.db_mut().set_classpath(classpath);
    let text = "val x = listOf(1)\nclass A {\n    val x = listOf(1)\n    val y: List<Int> = x\n}\nobject O {\n    val z = listOf(1)\n}\n";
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
