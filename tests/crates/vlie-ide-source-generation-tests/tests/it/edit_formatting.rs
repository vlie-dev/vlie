// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of `vlie_ide_source_generation::formatting::normalize_generated_edit`.

use rowan::{TextRange, TextSize};
use vlie_core::{IndentStyle, Language};
use vlie_ide_source_generation::formatting::{FormatOptions, normalize_generated_edit};

#[test]
fn normalizes_generated_code_action_edit_without_touching_neighbors() {
    let source = "package p;\nimport   java.util.List;\nclass A{int x=1;}\n";
    let start = source.find("import").unwrap();
    let end = source.find(";\nclass").unwrap() + 1;
    let (range, text) = normalize_generated_edit(
        source,
        TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32)),
        "import   java.util.Map;\nimport   java.util.List;".to_owned(),
        Language::Java,
        &FormatOptions::default(),
    );
    assert_eq!(
        range,
        TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32))
    );
    assert_eq!(text, "import java.util.Map;\nimport java.util.List;");
}

#[test]
fn normalizes_generated_imports_in_kotlin_scripts() {
    let source = "import java.util.List\n\nprintln(1)\n";
    let range = TextRange::up_to(TextSize::of("import java.util.List"));
    let (edit_range, text) = normalize_generated_edit(
        source,
        range,
        "import   java.util.Map\nimport   java.util.List".to_owned(),
        Language::KotlinScript,
        &FormatOptions::default(),
    );
    assert_eq!(edit_range, range);
    assert_eq!(text, "import java.util.Map\nimport java.util.List");
}

fn indented(width: u8) -> FormatOptions {
    FormatOptions::new(IndentStyle::Spaces, width, 100)
}

/// A generated member takes the indentation of the settings it is
/// given, in Java and Kotlin.
#[test]
fn normalizes_generated_edit_with_the_given_indentation() {
    let java = "class A {\n}\n";
    let kotlin = "class A {\n}\n";
    let cases = [
        (
            java,
            Language::Java,
            "void run() {\nint x = 1;\n}\n",
            [
                (2, "  void run() {\n    int x = 1;\n  }\n"),
                (4, "    void run() {\n        int x = 1;\n    }\n"),
            ],
        ),
        (
            kotlin,
            Language::Kotlin,
            "fun run() {\nval x = 1\n}\n",
            [
                (2, "  fun run() {\n    val x = 1\n  }\n"),
                (4, "    fun run() {\n        val x = 1\n    }\n"),
            ],
        ),
    ];
    for (source, language, generated, expected) in cases {
        let range = TextRange::empty(TextSize::of("class A {\n"));
        for (width, text) in expected {
            let (_, got) = normalize_generated_edit(
                source,
                range,
                generated.to_owned(),
                language,
                &indented(width),
            );
            assert_eq!(got, text, "{language:?} at {width}");
        }
    }
}
