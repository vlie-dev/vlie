// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_salsa::AvailabilityLevel;
use vlie_test_mocks::TestDb;

use vlie_ide_decorations::{inlay_hints, lenses};
use vlie_ide_navigation_targets::{hierarchy_calls, navigation_ext::type_definition};
use vlie_ide_rename::rename;
use vlie_ide_symbol_queries::{find_references, symbol_at};

/// REQ-1227: below `FullSemantic` an entry point that needs inference,
/// called directly as any front end calls it, answers its empty value
/// and runs no inference, in Java and Kotlin; at `FullSemantic` the
/// same calls answer.
#[test]
fn semantic_entry_points_answer_empty_before_full_semantics() {
    let java =
        "class B {}\nclass A { void f() { var b = new B(); b.hashCode(); g(); } void g() {} }";
    let kotlin = "class B\nclass A { fun f() { val b = B(); b.hashCode(); g() }\n fun g() {} }";
    for (text, kotlin_file) in [(java, false), (kotlin, true)] {
        let logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs_at(logs.clone(), AvailabilityLevel::FullyParsed);
        let (file, _) = if kotlin_file {
            db.add_kotlin(text)
        } else {
            db.add_java(text)
        };
        db.seal_workspace();
        let at = |needle: &str, nth: usize| {
            TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
        };
        let all = TextRange::up_to(TextSize::of(text));
        *logs.lock() = Some(Vec::new());
        let answers = |db: &TestDb| {
            let g = symbol_at(db.db(), file, at("g()", 1)).expect("a declaration resolves");
            let f = symbol_at(db.db(), file, at("f()", 0)).expect("a declaration resolves");
            (
                type_definition(db.db(), file, at("b.", 0)).len(),
                inlay_hints::inlay_hints(db.db(), file, all, Default::default()).len(),
                find_references(db.db(), &g, true).len(),
                lenses::code_lenses(db.db(), file).len(),
                hierarchy_calls::outgoing_calls(db.db(), &f).len(),
                rename(db.db(), file, at("g()", 1), "h").is_ok(),
            )
        };
        assert_eq!(answers(&db), (0, 0, 0, 0, 0, false), "{text}");
        let queries = logs.lock().take().unwrap().join("\n");
        assert!(!queries.contains("inference("), "{text}:\n{queries}");
        db.set_availability(AvailabilityLevel::FullSemantic);
        let (types, _, references, _, calls, renamed) = answers(&db);
        assert!(
            types > 0 && references == 2 && calls > 0 && renamed,
            "{text}"
        );
    }
}
