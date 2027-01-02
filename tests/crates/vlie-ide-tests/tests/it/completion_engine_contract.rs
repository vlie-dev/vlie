// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::Db as _;
use vlie_test_mocks::TestDb;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_ide_completion::completion::*;
use vlie_ide_completion::completion::{
    cursor::CursorSyntax,
    cursor_token::typed_prefix,
    expected,
    items::{method_snippet, simple_item},
    ranking::{GATHERED, LIMIT, rank_candidates},
};
use vlie_ide_symbol_queries::{access::Access, implementation::class_of};

#[test]
fn a_panicking_provider_makes_completion_answer_an_empty_list() {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("src/A.java", "class A {}", Language::Java);
    db.seal_workspace();
    let offset = TextSize::from(3);
    PANIC_IN_GATHER.with(|flag| flag.set(true));
    let found = completion(db.db(), file, offset);
    PANIC_IN_GATHER.with(|flag| flag.set(false));
    assert!(found.items.is_empty());
    assert!(found.incomplete);
    assert_eq!(found.replace, TextRange::empty(offset));
}

#[test]
fn a_propagated_panic_without_a_pending_write_answers_an_empty_list() {
    let db = TestDb::new();
    let found = guarded(db.db(), TextSize::from(0), || {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
    });
    assert!(found.items.is_empty());
    assert!(found.incomplete);
}

#[test]
fn a_propagated_panic_during_a_pending_write_unwinds() {
    use salsa::Database;

    let mut db = vlie_salsa::VlieDatabase::new();
    let snapshot = db.clone();
    let writer = std::thread::spawn(move || db.trigger_cancellation());
    // This read-only probe leaves no partial state. Holding the snapshot
    // keeps the write pending until the check finishes.
    while salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        snapshot.unwind_if_revision_cancelled();
    }))
    .is_ok()
    {
        std::thread::yield_now();
    }
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        guarded(&snapshot, TextSize::from(0), || {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
        })
    }));
    drop(snapshot);
    writer.join().unwrap();
    let payload = caught.expect_err("the cancelled revision unwinds");
    assert!(payload.is::<salsa::Cancelled>());
}

#[test]
fn a_propagated_panic_during_a_stale_lazy_load_unwinds() {
    let db = vlie_salsa::VlieDatabase::new();
    db.mark_stale_load();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        guarded(&db, TextSize::from(0), || {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
        })
    }));
    let payload = caught.expect_err("a stale lazy load must unwind as cancellation");
    assert!(payload.is::<salsa::Cancelled>());
}

pub(super) fn end_of(text: &str, needle: &str) -> TextSize {
    TextSize::from((text.find(needle).unwrap() + needle.len()) as u32)
}

pub(super) fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

#[test]
fn a_panic_while_completing_answers_an_empty_list() {
    let db = TestDb::new();
    let offset = TextSize::from(3);
    let found = guarded(db.db(), offset, || panic!("provider broke"));
    assert!(found.items.is_empty());
    assert!(found.incomplete);
    assert_eq!(found.replace, TextRange::empty(offset));
}

#[test]
fn a_cancellation_while_completing_still_unwinds() {
    let db = TestDb::new();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        guarded(db.db(), TextSize::from(0), || {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite))
        })
    }));
    let payload = caught.expect_err("the cancellation unwinds");
    assert!(payload.is::<salsa::Cancelled>());
}

#[test]
fn a_nested_call_ranks_the_second_arguments_expected_type_first() {
    let java = "class Choice {} class Other {}
        class A {
            Choice valueGood;
            Other value;
            int first(int a, int b) { return a; }
            void choose(int first, Choice second) {}
            void run() { choose(first(0, 0), valueGood) }
        }";
    let kotlin = "class Choice
        class Other
        class A {
            val valueGood: Choice = Choice()
            val value: Other = Other()
            fun first(a: Int, b: Int): Int = a
            fun choose(first: Int, second: Choice) {}
            fun run() { choose(first(0, 0), valueGood) }
        }";
    for (language, text) in [(Language::Java, java), (Language::Kotlin, kotlin)] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(text, language);
        db.seal_workspace();
        let offset = end_of(text, "first(0, 0), value");
        let parse = vlie_parse_queries::queries::full_cst(db.db(), file);
        let root = parse.cst();
        let (_, replace) = typed_prefix(&root, offset);
        let tokens = vlie_parse_queries::queries::lexed(db.db(), file);
        let syntax = CursorSyntax::new(&root, &parse, &tokens, replace);
        let access = Access::at(db.db(), file, &root, replace.start());
        let inferred = expected::expected_from_cursor(&access, &syntax, replace.start());
        let expected = inferred
            .and_then(|ty| class_of(db.db(), ty))
            .unwrap_or_else(|| {
                panic!("{language:?}: expected the second parameter's class, got {inferred:?}")
            });
        assert_eq!(
            expected.fqn(db.db()).class_path.last().map(SmolStr::as_str),
            Some("Choice")
        );
        let found = completion(db.db(), file, offset);
        assert_eq!(
            found.replace,
            TextRange::new(offset - TextSize::of("value"), offset)
        );
        let names = labels(&found);
        assert_eq!(names.first(), Some(&"valueGood"), "{language:?}: {names:?}");
        assert!(names.contains(&"value"), "{language:?}: {names:?}");

        let unresolved = text.replace("choose(first(0, 0)", "missing(first(0, 0)");
        db.set_file_text(file, &unresolved);
        let offset = end_of(&unresolved, "first(0, 0), value");
        let found = completion(db.db(), file, offset);
        assert_eq!(labels(&found).first(), Some(&"value"), "{language:?}");
    }
}

#[test]
fn nameless_kotlin_snippet_omits_platform_markers() {
    let ty = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("String"));
    assert_eq!(
        method_snippet("put", &[(None, ty)], true),
        "put(${1:String})$0"
    );
}

use vlie_ide_tests::test_jar::classpath_of;

/// REQ-1347: the 1,000 gathered candidates are the best ranked, not the
/// first enumerated. Items gathered in rising order of score lose their
/// lowest, and the statement keywords the cut would drop stay.
#[test]
fn ranking_keeps_the_best_gathered_candidates_in_any_order() {
    let items = |count: i32| -> Vec<CompletionItem> {
        (0..count)
            .map(|n| CompletionItem {
                score: n,
                ..simple_item(format!("n{n:04}"), CompletionKind::Class)
            })
            .collect()
    };
    let (required, ranked) = rank_candidates(items(1_200), false, false);
    assert!(required.is_empty());
    assert_eq!(ranked.len(), GATHERED);
    assert_eq!(ranked[0].score, 1_199);
    assert_eq!(ranked[GATHERED - 1].score, 200);

    let mut gathered = items(1_200);
    gathered.push(simple_item("return".to_owned(), CompletionKind::Keyword));
    let (required, ranked) = rank_candidates(gathered, true, false);
    assert_eq!(required.len(), 1);
    assert_eq!(ranked.len(), GATHERED - 1);
    assert_eq!(ranked[0].score, 1_199);
}

/// REQ-1347: a keyword, enumerated after more than 1,000 matching
/// classpath types, still leads the list.
#[test]
fn a_keyword_gathered_last_survives_a_flood_of_classpath_types() {
    let text = "package q;\nclass A { int f() { return th } }";
    let names: Vec<String> = (0..1_500).map(|n| format!("z/Th{n:04}")).collect();
    let entries: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    let _jar = classpath_of(&mut db, &entries);
    db.seal_workspace();
    let found = completion(db.db(), file, end_of(text, "return th"));
    assert_eq!(found.items.len(), LIMIT);
    assert!(found.incomplete);
    assert_eq!(found.items[0].label, "this");
}
