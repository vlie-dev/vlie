// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::{Language, MemoBudget};
use vlie_ide_decorations::{colors, inlay_hints, inline_values, lenses, set_memo_capacity};
use vlie_salsa::{AvailabilityLevel, TestDb};

fn all(text: &str) -> TextRange {
    TextRange::up_to(TextSize::of(text))
}

#[test]
fn decorations_respect_availability_for_both_languages() {
    for (language, text) in [
        (Language::Java, "class A { void f() { var n = 1; } }"),
        (Language::Kotlin, "fun f() { val n = 1 }"),
    ] {
        let mut db = TestDb::at_availability(AvailabilityLevel::OpenFilesParsed);
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        assert!(colors::document_colors(db.db(), file).is_empty());
        assert!(
            inlay_hints::inlay_hints(db.db(), file, all(text), inlay_hints::HintKinds::default())
                .is_empty()
        );
        assert!(inline_values::inline_values(db.db(), file, all(text), all(text)).is_empty());
        assert!(lenses::code_lenses(db.db(), file).is_empty());
        assert!(colors::color_presentation(db.db(), file, all(text), [0.0; 4]).is_none());
        db.set_availability(AvailabilityLevel::FullSemantic);
        assert!(
            !inlay_hints::inlay_hints(db.db(), file, all(text), inlay_hints::HintKinds::default())
                .is_empty()
        );
        assert!(!lenses::code_lenses(db.db(), file).is_empty());
    }
}

#[test]
fn unnamed_hint_parts_keep_their_slots_without_resolving_any_symbol() {
    let db = TestDb::new();
    for language in [Language::Java, Language::Kotlin] {
        let empty = inlay_hints::resolve_hint(db.db(), &[], language);
        assert!(empty.destinations.is_empty());
        assert!(empty.tooltip.is_none());
        let resolved = inlay_hints::resolve_hint(db.db(), &[None, None, None], language);
        assert_eq!(resolved.destinations, [None, None, None]);
        assert!(resolved.tooltip.is_none());
    }
}

#[test]
fn executable_body_selection_omits_unrelated_methods() {
    for (language, text) in [
        (
            Language::Java,
            "class A { void first() { int one = 1; }\n void second() {\n int two = 2;\n two++;\n } }",
        ),
        (
            Language::Kotlin,
            "fun first() { val one = 1 }\nfun second() {\n var two = 2\n two++\n}",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let start = TextSize::of(&text[..text.find("two++").unwrap()]);
        let found = inline_values::inline_values(
            db.db(),
            file,
            all(text),
            TextRange::at(start, TextSize::of("two++")),
        );
        assert_eq!(found.len(), 2);
        assert!(
            found
                .iter()
                .all(|lookup| lookup.name == "two" && &text[lookup.range] == "two")
        );
        assert!(found[0].range.start() < found[1].range.start());
    }
}

#[test]
fn capacity_changes_preserve_hints_and_lenses() {
    let text = "fun f() { val n = 1 }";
    let (mut db, file) = TestDb::single_kotlin(text);
    db.seal_workspace();
    let hints = |db: &TestDb| {
        inlay_hints::inlay_hints(db.db(), file, all(text), inlay_hints::HintKinds::default())
    };
    let expected_hints = hints(&db);
    let expected_lenses = lenses::code_lenses(db.db(), file);
    assert!(!expected_hints.is_empty());
    assert!(!expected_lenses.is_empty());
    for budget in [
        MemoBudget::Flush,
        MemoBudget::Restore {
            threads: 2,
            scale: 1,
        },
    ] {
        set_memo_capacity(db.db_mut(), budget);
        assert_eq!(hints(&db), expected_hints);
        assert_eq!(lenses::code_lenses(db.db(), file), expected_lenses);
    }
}

#[test]
fn cancelled_decoration_reads_propagate_instead_of_returning_partial_results() {
    use std::panic::AssertUnwindSafe;
    use vlie_salsa::{CallCancellation, Cancelled};
    let text = "class A { void target(int count) {} void f() { var x = 1; target(2); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let all = TextRange::up_to(TextSize::of(text));
    let cancellation = CallCancellation::default();
    cancellation.attach(db.db());
    cancellation.cancel();
    assert!(
        Cancelled::catch(AssertUnwindSafe(|| {
            inlay_hints::inlay_hints(db.db(), file, all, inlay_hints::HintKinds::default())
        }))
        .is_err()
    );
    cancellation.finish();
}
