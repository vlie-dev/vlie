// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_servers::servers::scenarios::stress::{full_sync, offset, position_of};

#[test]
fn an_offset_counts_utf16_columns_and_clamps_to_the_line_and_the_text() {
    let text = "ab\nx\u{1F600}y\r\nz";
    for (at, expected) in [
        (Pos(0, 1), 1),
        (Pos(0, 9), 2),
        (Pos(1, 3), 8),
        // Past a CRLF line, before its carriage return.
        (Pos(1, 9), 9),
        (Pos(2, 1), text.len()),
        (Pos(9, 0), text.len()),
    ] {
        assert_eq!(offset(text, at), expected, "{at:?}");
    }
}

#[test]
fn a_position_is_the_inverse_of_an_offset_at_a_character() {
    let text = "ab\nx\u{1F600}y\nz";
    for (at, position) in [
        (0, Pos(0, 0)),
        (3, Pos(1, 0)),
        (8, Pos(1, 3)),
        (10, Pos(2, 0)),
    ] {
        assert_eq!(position_of(text, at), position, "offset {at}");
        assert_eq!(offset(text, position), at, "{position:?}");
    }
}

#[test]
fn whole_document_sync_is_told_from_either_form() {
    for (sync, full) in [
        (json!(1), true),
        (json!({"change": 1}), true),
        (json!(2), false),
        (json!({"change": 2}), false),
        (json!(0), false),
        (json!({}), false),
    ] {
        let capabilities = json!({"textDocumentSync": sync});
        assert_eq!(full_sync(&capabilities), full, "{capabilities}");
    }
    assert!(!full_sync(&json!({})));
}
