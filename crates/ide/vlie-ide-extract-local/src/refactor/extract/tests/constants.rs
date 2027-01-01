// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant expressions of JLS 15.29 that code depends on, which stay
//! constant only when the extracted variable is `final`.

use super::movement::extracted;
use super::*;

/// What a method needs is found once, however many of its expressions are
/// compared with the extracted one.
#[test]
fn many_occurrences_share_one_search_for_constants() {
    let work = |count: usize| {
        let uses = "b = 12 + 30;\n".repeat(count);
        let source = format!("class A {{ void f(byte b) {{\n{uses}}} }}");
        crate::refactor::extract::java::SEARCHES.set(0);
        let options = [("replace_all_occurrences".to_owned(), "true".to_owned())];
        let edited = extracted(Language::Java, &source, "12 + 30", &options);
        let edited = edited.unwrap().unwrap();
        assert_eq!(edited.matches("= value;").count(), count, "{edited}");
        crate::refactor::extract::java::SEARCHES.get()
    };
    assert_eq!(work(4), work(40));
}
