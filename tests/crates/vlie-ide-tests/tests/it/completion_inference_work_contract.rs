// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_test_mocks::TestDb;

use super::completion_public::end_of;
use vlie_ide_completion::completion::{completion, ranking::LIMIT};

/// The bodies whose type a request infers: none where nothing expects a
/// type, and otherwise no more than the list can hold, whatever the number
/// of members that write no type.
#[test]
fn a_request_infers_only_the_types_of_the_members_it_can_keep() {
    let mut class = "class Item\nclass Box {\n".to_owned();
    for i in 0..3 * LIMIT {
        class.push_str(&format!("    val p{i} = Item()\n"));
    }
    class.push_str("}\n");
    for (statement, inferred) in [
        ("val i: Item = b.", 1..=LIMIT + 1),
        ("val i: Item = b.p299", 1..=1),
        ("b.", 0..=0),
    ] {
        let text = format!("fun f(b: Box) {{\n    {statement}\n}}");
        let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.add_file_at("Box.kt", &class, Language::Kotlin);
        let file = db.add_file_at("A.kt", &text, Language::Kotlin).0;
        db.seal_workspace();
        *logs.lock() = Some(Vec::new());
        let found = completion(db.db(), file, end_of(&text, statement));
        assert!(!found.items.is_empty(), "{statement}");
        let log = logs.lock().take().unwrap();
        let count = log
            .iter()
            .filter(|e| e.contains("implicit_return("))
            .count();
        assert!(inferred.contains(&count), "{statement}: {count}");
    }
}
