// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::path::Path;
use vlie_bench_harness::facts::documents::VarHint;
use vlie_bench_servers::servers::record::ScenarioResult;
use vlie_bench_servers_tests::{Fixture, Outcomes};

use crate::support::{group, outcomes, range};
use vlie_bench_harness::lsp_client::answers::lsp_range;
use vlie_bench_harness::{facts::schema::Pos, outcome::Outcome};
use vlie_bench_servers::servers::Plan;
use vlie_bench_servers::servers::scenarios::requests::hints::{
    hint_list, hint_resolved, inline_value_lines, inline_value_params, lens_list, lens_resolved,
    line_length, run, under_test_directory, unresolved_lens,
};

/// REQ-3944: a server that crashed gave no item to resolve because it
/// crashed, not because it offers none.
#[test]
fn a_dead_server_s_resolves_are_crashes() {
    let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
    let resolves = json!({"resolveProvider": true});
    let mut session =
        fixture.dead_session(json!({"inlayHintProvider": resolves, "codeLensProvider": resolves}));
    let plan = Plan {
        rounds: 1,
        positions: 1,
        ..Plan::default()
    };
    run(&mut session, &plan);
    for id in ["L1", "L2", "L3", "L4"] {
        assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
    }
}

/// REQ-4006: the request asks about five lines on each side, stopped on
/// the site's line alone, as a debugger stopped there sends it.
#[test]
fn inline_values_ask_about_five_lines_on_each_side_stopped_on_one() {
    assert_eq!(inline_value_lines(Pos(12, 4)), (7, 17));
    assert_eq!(inline_value_lines(Pos(2, 0)), (0, 7));
    let params = inline_value_params("file:///a", Pos(12, 4), 30);
    assert_eq!(params["range"]["start"]["line"], 7);
    assert_eq!(params["range"]["end"]["line"], 17);
    assert_eq!(
        params["context"]["stoppedLocation"],
        lsp_range(Pos(12, 0), Pos(12, 30))
    );
}

#[test]
fn hints_pass_only_with_the_type_of_each_var_on_its_line() {
    let expected = [VarHint {
        line: 3,
        type_name: "Shape".to_string(),
    }];
    let hint =
        |line, label: &str| json!({"position": {"line": line, "character": 0}, "label": label});
    for (answer, passes, count) in [
        (json!([hint(3, ": Shape")]), true, 1.0),
        (json!([hint(1, "x"), hint(3, "Shape")]), true, 2.0),
        (json!([hint(2, ": Shape")]), false, 1.0),
        (json!([hint(3, ": ShapeBox")]), false, 1.0),
        (json!([]), false, 0.0),
        (Value::Null, false, 0.0),
    ] {
        assert_eq!(hint_list(&answer, &expected), (passes, count), "{answer}");
    }
}

#[test]
fn lenses_pass_with_one_per_test_method_and_are_counted_beyond_them() {
    let lenses = json!([{}, {}, {}]);
    for (answer, methods, expected) in [
        (lenses.clone(), 2, (true, 1.0)),
        (lenses.clone(), 3, (true, 0.0)),
        (lenses, 4, (false, -1.0)),
        (Value::Null, 1, (false, -1.0)),
        (Value::Null, 0, (true, 0.0)),
    ] {
        assert_eq!(
            lens_list(&answer, methods),
            expected,
            "{answer} for {methods}"
        );
    }
}

#[test]
fn a_list_with_nothing_to_judge_passes_as_a_list_or_null() {
    for (answer, expected) in [
        (json!([1, 2]), (true, 2.0)),
        (Value::Null, (true, 0.0)),
        (json!({}), (false, 0.0)),
        (json!("x"), (false, 0.0)),
    ] {
        assert_eq!(
            vlie_bench_harness::facts::check::list_answer(&answer),
            expected,
            "{answer}"
        );
    }
}

#[test]
fn a_resolve_passes_only_with_what_it_fills_in() {
    assert!(hint_resolved(&json!({"label": "x"})));
    assert!(!hint_resolved(&json!({"tooltip": "x"})));
    let command = json!({"command": {"title": "run"}});
    assert!(lens_resolved(&command));
    assert!(!lens_resolved(&json!({"command": null})));
    assert!(!lens_resolved(&json!({"range": {}})));
    let bare = json!({"range": {}});
    assert_eq!(unresolved_lens(&bare), Some(bare.clone()));
    assert_eq!(unresolved_lens(&command), None);
}

#[test]
fn a_test_directory_is_one_below_the_project_named_test() {
    let root = Path::new("/test/p");
    for (file, under) in [
        ("/test/p/src/test/java/A.java", true),
        ("/test/p/test/A.java", true),
        ("/test/p/src/main/A.java", false),
        ("/test/p/src/tests/A.java", false),
        ("/test/p/test", false),
    ] {
        assert_eq!(under_test_directory(root, Path::new(file)), under, "{file}");
    }
}

#[test]
fn a_line_length_counts_utf16_units_without_the_line_break() {
    let text = "ab\r\n𝒳\n";
    assert_eq!(line_length(text, 0), 2);
    assert_eq!(line_length(text, 1), 2);
    assert_eq!(line_length(text, 2), 0);
    assert_eq!(line_length(text, 9), 0);
}

/// Group L on the project, whose `total` is its one `var` and whose `grow`
/// its one test method.
fn group_l(right: bool) -> Vec<ScenarioResult> {
    let resolve = json!({"resolveProvider": true});
    let capabilities = json!({"inlayHintProvider": resolve, "codeLensProvider": resolve,
        "inlineValueProvider": true});
    group('L', capabilities, move |method, params| match method {
        "textDocument/inlayHint" if right => {
            json!([{"position": {"line": 11, "character": 17}, "label": ": Shape"}])
        }
        "textDocument/codeLens" if right => json!([{"range": range((9, 9), (9, 13))}]),
        "inlayHint/resolve" if right => params.clone(),
        "codeLens/resolve" if right => {
            let mut lens = params.clone();
            lens["command"] = json!({"title": "run"});
            lens
        }
        "textDocument/inlineValue" if right => {
            json!([{"range": range((11, 20), (11, 25))},
                {"range": range((15, 13), (15, 18))}])
        }
        // A hint with no label and a lens with no command.
        "textDocument/inlayHint" => json!([{"position": {"line": 0, "character": 0}}]),
        "textDocument/codeLens" => json!([]),
        _ => json!({}),
    })
}

#[test]
fn every_group_l_scenario_passes_a_right_server_and_fails_a_wrong_one() {
    let results = group_l(true);
    for id in ["L1", "L2", "L3", "L4", "L5"] {
        assert_eq!(outcomes(&results, id), [Outcome::Passed], "{id}");
    }
    let results = group_l(false);
    for id in ["L1", "L2", "L3", "L5"] {
        assert_eq!(outcomes(&results, id), [Outcome::Failed], "{id}");
    }
    // The empty lens list held nothing to resolve (REQ-4012).
    assert_eq!(outcomes(&results, "L4"), [Outcome::NotOffered]);
}

#[test]
fn a_group_l_request_the_server_does_not_offer_is_not_offered() {
    let results = group('L', json!({}), |_, _| Value::Null);
    for id in ["L1", "L2", "L3", "L4", "L5"] {
        assert_eq!(outcomes(&results, id), [Outcome::NotOffered], "{id}");
    }
    let listing = json!({"inlayHintProvider": true, "codeLensProvider": {}});
    let results = group('L', listing, |_, _| json!([]));
    for id in ["L2", "L4"] {
        assert_eq!(outcomes(&results, id), [Outcome::NotOffered], "{id}");
    }
}
