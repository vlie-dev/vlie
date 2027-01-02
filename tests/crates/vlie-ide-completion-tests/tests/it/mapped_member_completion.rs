// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completion in a subclass of a Java class reads the members of its mapped
//! Kotlin class (REQ-9716), for a Kotlin reader alone.

use rowan::TextSize;
use vlie_core::Language;
use vlie_gold::GoldWriter;
use vlie_ide_completion::{CompletionKind, completion};

/// The completions after the first `typed` in `source`, as labels and kinds.
fn completions(
    source: &str,
    name: &str,
    language: Language,
    typed: &str,
) -> Vec<(String, CompletionKind)> {
    let writer = GoldWriter::try_new(source, name, language).expect("the source builds");
    let text = source.rsplit(" =====\n").next().unwrap_or(source);
    let at = text.find(typed).expect("the text is there") + typed.len();
    let at = TextSize::of(&text[..at]);
    completion(writer.test_db().db(), writer.primary_file(), at)
        .items
        .into_iter()
        .map(|item| (item.label.to_string(), item.kind))
        .collect()
}

fn property(label: &str) -> (String, CompletionKind) {
    (label.to_owned(), CompletionKind::Property)
}

const CLASSES: &str = r#"open class Failure : RuntimeException("x")
class Sub : Failure() {
    fun plain() { mess }
}
class Entry : java.util.AbstractMap.SimpleEntry<String, Int>("a", 1) {
    fun plain() { valu }
}
fun read(e: Sub) { e.mess }
"#;

#[test]
fn a_subclass_completes_the_mapped_properties_it_inherits() {
    for (typed, expected) in [
        ("{ mess", "message"),
        ("e.mess", "message"),
        ("{ valu", "value"),
    ] {
        let found = completions(CLASSES, "failure.kt", Language::Kotlin, typed);
        assert!(found.contains(&property(expected)), "{typed}: {found:?}");
    }
}

#[test]
fn a_java_reader_completes_the_getter_alone() {
    let source = r#"// ===== file: Sub.kt =====
class Sub : RuntimeException("x")
// ===== file: Use.java =====
class Use {
    void read(Sub sub) { sub.getMess }
    void other(Sub sub) { sub.mess }
}
"#;
    let getter = completions(source, "Use.java", Language::Java, "sub.getMess");
    assert!(
        getter.iter().any(|(label, _)| label == "getMessage"),
        "{getter:?}"
    );
    let found = completions(source, "Use.java", Language::Java, "sub.mess");
    assert!(!found.contains(&property("message")), "{found:?}");
}
