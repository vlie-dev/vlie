// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The judges of group K: selection and linked editing ranges and semantic
//! tokens as pure functions, then each K scenario against a right and a wrong
//! server.

use serde_json::{Value, json};
use vlie_bench_harness::facts::positions::Expected;
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_servers::servers::scenarios::requests::syntax::{
    are_tokens, delta_matches, linked_ranges_cover, range_starts, selection_holds,
    window_is_complete,
};

use crate::support::{group, location, outcomes, range, site, target};

#[test]
fn a_selection_passes_only_around_the_position_with_a_parent() {
    let at = Pos(2, 5);
    let parent = json!({"range": range((0, 0), (9, 0))});
    let selection = |from, to| json!([{"range": range(from, to), "parent": parent}]);
    for (answer, passes) in [
        (selection((2, 4), (2, 8)), true),
        (selection((2, 5), (2, 5)), true),
        (selection((1, 0), (2, 5)), true),
        (selection((2, 6), (2, 8)), false),
        (selection((2, 0), (2, 4)), false),
        (json!([{"range": range((2, 4), (2, 8))}]), false),
        (
            json!([{"range": range((2, 4), (2, 8)), "parent": null}]),
            false,
        ),
        (json!([{"parent": parent}]), false),
        (json!([]), false),
        (Value::Null, false),
    ] {
        assert_eq!(selection_holds(&answer, at), passes, "{answer}");
    }
}

#[test]
fn linked_ranges_cover_every_occurrence_of_the_label_in_the_file() {
    let uses = vec![
        location("/p/A.java", (1, 2, 1, 7)),
        location("/p/A.java", (3, 8, 3, 13)),
        location("/p/B.java", (9, 0, 9, 5)),
    ];
    let label = site(
        "/p/A.java",
        (1, 2),
        Expected::Target(target("outer", None, uses)),
    );
    let ranges = |r: Vec<Value>| json!({"ranges": r});
    let first = range((1, 2), (1, 7));
    let second = range((3, 8), (3, 13));
    for (answer, passes) in [
        (ranges(vec![first.clone(), second.clone()]), true),
        // The other file's use needs no range, and a missing one fails.
        (ranges(vec![first.clone()]), false),
        (ranges(vec![second]), false),
        // A range ends where the use would start, so it doesn't cover it.
        (ranges(vec![first.clone(), range((3, 0), (3, 8))]), false),
        (ranges(vec![]), false),
        (json!({}), false),
        (Value::Null, false),
    ] {
        assert_eq!(linked_ranges_cover(&answer, &label), passes, "{answer}");
    }
    let keyword = site("/p/A.java", (1, 2), Expected::Empty);
    assert!(!linked_ranges_cover(&ranges(vec![first]), &keyword));
}

#[test]
fn tokens_are_a_non_empty_list_of_whole_five_integer_tokens() {
    for (answer, passes) in [
        (json!({"data": [0, 0, 3, 1, 0]}), true),
        (json!({"data": [0, 0, 3, 1, 0, 1, 0, 2, 0, 0]}), true),
        (json!({"data": []}), false),
        (json!({"data": [0, 0, 3, 1]}), false),
        (json!({"data": [0, 0, -3, 1, 0]}), false),
        (json!({"data": "0"}), false),
        (json!({}), false),
        (Value::Null, false),
    ] {
        assert_eq!(are_tokens(&answer), passes, "{answer}");
    }
}

#[test]
fn a_delta_passes_when_it_gives_the_fresh_data() {
    let previous = [0, 0, 3, 1, 0];
    let fresh: &[u64] = &[0, 0, 4, 1, 0];
    let edits = |data: Value| json!({"edits": [{"start": 2, "deleteCount": 1, "data": data}]});
    for (answer, fresh, passes) in [
        (edits(json!([4])), Some(fresh), true),
        // Data in place of edits is a full answer.
        (json!({"data": [0, 0, 4, 1, 0]}), Some(fresh), true),
        (edits(json!([5])), Some(fresh), false),
        (json!({"edits": []}), Some(fresh), false),
        (json!({"data": [0, 0, 3, 1, 0]}), Some(fresh), false),
        (edits(json!([4])), None, false),
        (Value::Null, Some(fresh), false),
    ] {
        assert_eq!(delta_matches(&answer, &previous, fresh), passes, "{answer}");
    }
    assert!(delta_matches(
        &json!({"edits": []}),
        &previous,
        Some(&previous)
    ));
}

#[test]
fn a_range_answer_holds_every_token_of_its_window() {
    // Tokens on lines 0, 10, 109 and 110.
    let full = [
        (0, 0, 1, 0, 0),
        (10, 0, 1, 0, 0),
        (109, 0, 1, 0, 0),
        (110, 0, 1, 0, 0),
    ];
    let data = |lines: &[u64]| {
        let mut last = 0;
        let mut data = Vec::new();
        for line in lines {
            data.extend([line - last, 0, 1, 0, 0]);
            last = *line;
        }
        json!({"data": data})
    };
    for (start, lines, passes) in [
        (10, &[10, 109][..], true),
        // A server may answer more than the window.
        (10, &[0, 10, 109, 110], true),
        (10, &[10], false),
        (10, &[109], false),
        (11, &[109, 110], true),
        (0, &[0, 10], true),
        (0, &[0], false),
    ] {
        assert_eq!(
            window_is_complete(&data(lines), Some(&full), start),
            passes,
            "window {start}, answer {lines:?}"
        );
    }
    assert!(!window_is_complete(&data(&[10]), None, 10));
    assert!(!window_is_complete(&Value::Null, Some(&full), 10));
    assert!(!window_is_complete(&json!({"data": [1]}), Some(&full), 10));
}

#[test]
fn windows_start_from_the_first_line_to_the_last_whole_window() {
    for (lines, count, starts) in [
        (0, 3, vec![0]),
        (100, 3, vec![0]),
        (101, 3, vec![0]),
        (103, 3, vec![0, 1, 2]),
        (301, 3, vec![0, 100, 200]),
        (301, 0, vec![]),
    ] {
        assert_eq!(range_starts(lines, count), starts, "{lines} lines, {count}");
    }
}

fn capabilities() -> Value {
    json!({"foldingRangeProvider": true, "selectionRangeProvider": true,
        "linkedEditingRangeProvider": true, "documentLinkProvider": {},
        "semanticTokensProvider": {"full": {"delta": true}, "range": true}})
}

/// A server's answer to each group K request, right when `right`.
fn answer(method: &str, params: &Value, right: bool) -> Value {
    match method {
        "textDocument/foldingRange" if right => json!([{"startLine": 6}, {"startLine": 9}]),
        "textDocument/foldingRange" => json!([{"startLine": 6}]),
        "textDocument/selectionRange" => {
            let at = params["positions"][0].clone();
            let mut selection = json!([{"range": {"start": at, "end": at}}]);
            if right {
                selection[0]["parent"] = json!({});
            }
            selection
        }
        "textDocument/linkedEditingRange" if right => {
            json!({"ranges": [range((12, 8), (12, 13)), range((13, 18), (13, 23))]})
        }
        "textDocument/linkedEditingRange" => json!({"ranges": [range((12, 8), (12, 13))]}),
        "textDocument/documentLink" if right => {
            json!([{"range": range((8, 11), (8, 34)), "target": "https://example.org/doc"}])
        }
        "textDocument/documentLink" => {
            json!([{"range": range((8, 11), (8, 34)), "target": "https://example.org/other"}])
        }
        "textDocument/semanticTokens/full" => {
            json!({"resultId": "1", "data": [1, 0, 6, 0, 0]})
        }
        "textDocument/semanticTokens/full/delta" if right => json!({"edits": []}),
        "textDocument/semanticTokens/full/delta" => {
            json!({"edits": [{"start": 2, "deleteCount": 1, "data": [9]}]})
        }
        "textDocument/semanticTokens/range" if right => json!({"data": [1, 0, 6, 0, 0]}),
        "textDocument/semanticTokens/range" => json!({"data": []}),
        _ => Value::Null,
    }
}

#[test]
fn every_group_k_scenario_passes_a_right_server_and_fails_a_wrong_one() {
    for (right, expected) in [(true, Outcome::Passed), (false, Outcome::Failed)] {
        let results = group('K', capabilities(), move |method, params| {
            answer(method, params, right)
        });
        for id in ["K1", "K2", "K3", "K4", "K6", "K7"] {
            assert_eq!(outcomes(&results, id), [expected], "{id}, right: {right}");
        }
        // The full answer is the same whole tokens either way.
        assert_eq!(outcomes(&results, "K5"), [Outcome::Passed], "{right}");
    }
    let results = group('K', capabilities(), |method, params| match method {
        "textDocument/semanticTokens/full" => json!({"data": []}),
        _ => answer(method, params, true),
    });
    assert_eq!(outcomes(&results, "K5"), [Outcome::Failed]);
    // With no result id to start from there is no delta to ask.
    assert_eq!(outcomes(&results, "K6"), [Outcome::Failed]);
}

#[test]
fn a_group_k_request_the_server_does_not_offer_is_not_offered() {
    for (capabilities, ids) in [
        (json!({}), &["K1", "K2", "K3", "K4", "K5", "K6", "K7"][..]),
        (
            json!({"semanticTokensProvider": {"range": false}}),
            &["K5", "K6", "K7"],
        ),
    ] {
        let results = group('K', capabilities.clone(), |_, _| Value::Null);
        for id in ids {
            assert_eq!(
                outcomes(&results, id),
                [Outcome::NotOffered],
                "{id} under {capabilities}"
            );
        }
    }
    // Full tokens without deltas offers K5 and not K6.
    let full = json!({"semanticTokensProvider": {"full": true}});
    let results = group('K', full, |method, params| answer(method, params, true));
    assert_eq!(outcomes(&results, "K5"), [Outcome::Passed]);
    assert_eq!(outcomes(&results, "K6"), [Outcome::NotOffered]);
}
