// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_ide_decorations::inline_values::inline_values;
use vlie_salsa::{Language, TestDb};

#[test]
fn debugger_stop_uses_lf_crlf_and_cr_as_line_boundaries() {
    for (language, source) in [
        (
            Language::Java,
            "class A {\nvoid f(int n) {\nint x = n;\nint y = x;\nreturn;\n}\n}",
        ),
        (
            Language::Kotlin,
            "fun f(n: Int) {\nval x = n\nval y = x\nreturn\n}",
        ),
    ] {
        for newline in ["\n", "\r\n", "\r"] {
            let text = source.replace('\n', newline);
            let mut db = TestDb::new();
            let file = db.add_file_lang(&text, language).0;
            db.seal_workspace();
            let size = |offset: usize| TextSize::from(offset as u32);
            let all = TextRange::up_to(size(text.len()));
            let declaration = text.find("y = x").unwrap();
            let next_line =
                declaration + text[declaration..].find(newline).unwrap() + newline.len();
            let from = text.find("x = n").unwrap();
            let expected = ["n", "x", "n", "x"];
            for stop in [
                TextRange::new(size(from), size(next_line)),
                TextRange::empty(size(declaration)),
            ] {
                let found = inline_values(db.db(), file, all, stop);
                assert_eq!(
                    found
                        .iter()
                        .map(|value| &text[value.range])
                        .collect::<Vec<_>>(),
                    expected,
                    "{language:?} {newline:?} {stop:?}"
                );
                assert!(
                    found
                        .iter()
                        .all(|value| value.name.as_str() == &text[value.range])
                );
            }
            if newline == "\r\n" {
                // Both bytes of CRLF belong to the line that just ended.
                let middle = TextRange::empty(size(next_line - 1));
                let found = inline_values(db.db(), file, all, middle);
                assert_eq!(
                    found
                        .iter()
                        .map(|value| &text[value.range])
                        .collect::<Vec<_>>(),
                    expected,
                    "{language:?} {middle:?}",
                );
            }
            // An empty stop on the following line has reached the declaration of y.
            let found = inline_values(db.db(), file, all, TextRange::empty(size(next_line)));
            assert_eq!(
                found
                    .iter()
                    .map(|value| &text[value.range])
                    .collect::<Vec<_>>(),
                ["n", "x", "n", "y", "x"]
            );
            let visible = TextRange::new(size(from), size(next_line));
            let found = inline_values(db.db(), file, visible, TextRange::empty(size(declaration)));
            assert_eq!(
                found
                    .iter()
                    .map(|value| &text[value.range])
                    .collect::<Vec<_>>(),
                ["x", "n", "x"]
            );
        }
    }
}

#[test]
fn debugger_stop_in_inner_block_hides_bindings_after_the_stop_and_in_sibling_blocks() {
    let source = "fun f(parameter: Int) {\nif (parameter > 0) {\nval sibling = parameter\n}\nwhile (parameter > 0) {\nval inner = parameter\nval later = inner\n}\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let stop = TextRange::empty(TextSize::of(&source[..source.find("val later").unwrap()]));
    let found = inline_values(db.db(), file, TextRange::up_to(TextSize::of(source)), stop);
    assert!(
        found
            .iter()
            .all(|value| value.name == "parameter" || value.name == "inner"),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|value| value.name == "inner" && &source[value.range] == "inner")
    );
    assert!(
        found
            .iter()
            .all(|value| value.range.start() < stop.start() || value.name == "inner")
    );
}

#[test]
fn moving_the_debugger_stop_after_an_edit_drops_the_renamed_binding() {
    let mut db = TestDb::new();
    let text = |local: &str| {
        format!(
            "class A {{\nint f(int parameter) {{\nint {local} = parameter;\nreturn {local};\n}}\n}}"
        )
    };
    let before = text("old");
    let file = db.add_java(&before).0;
    db.seal_workspace();
    for local in ["old", "newName"] {
        let source = text(local);
        db.set_file_text(file, &source);
        let all = TextRange::up_to(TextSize::of(source.as_str()));
        let start = TextSize::of(&source[..source.find("return").unwrap()]);
        let found = inline_values(db.db(), file, all, TextRange::empty(start));
        assert_eq!(
            found
                .iter()
                .map(|value| value.name.as_str())
                .collect::<Vec<_>>(),
            ["parameter", local, "parameter", local]
        );
        assert!(
            found
                .iter()
                .all(|value| &source[value.range] == value.name.as_str())
        );
    }
}
