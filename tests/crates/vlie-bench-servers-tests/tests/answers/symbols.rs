// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The judges of group H: document and workspace symbols, the queries made of
//! type names, and each scenario against a right and a wrong server.

use serde_json::{Value, json};
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_servers::servers::Plan;
use vlie_bench_servers::servers::scenarios::requests::symbols::{
    broad_queries, holds_a_symbol, most_common_initial, prefix_query,
};
use vlie_bench_servers_tests::{Fixture, Outcomes};

use crate::support::{figures, group, outcomes, site, target};

#[test]
fn a_workspace_symbol_answer_passes_only_with_the_type() {
    for (answer, passes) in [
        (json!([{"name": "ShapeBox", "kind": 5}]), true),
        (json!([{"name": "Other"}, {"name": "ShapeBox"}]), true),
        (
            json!([{"name": "p", "children": [{"name": "ShapeBox"}]}]),
            true,
        ),
        (json!([{"name": "ShapeBoxes"}]), false),
        (json!([{"name": "shapebox"}]), false),
        (
            json!([{"containerName": "ShapeBox", "name": "grow"}]),
            false,
        ),
        (json!([]), false),
        (Value::Null, false),
    ] {
        assert_eq!(
            vlie_bench_harness::facts::check::symbols_contain(&answer, &["ShapeBox".into()]).passed,
            passes,
            "{answer}"
        );
    }
}

#[test]
fn a_broad_query_passes_with_any_symbol() {
    for (answer, passes) in [
        (json!([{"name": "A"}]), true),
        (json!([]), false),
        (Value::Null, false),
        (json!({"name": "A"}), false),
    ] {
        assert_eq!(holds_a_symbol(&answer), passes, "{answer}");
    }
}

/// REQ-4012: a name no longer than the prefix is its own prefix.
#[test]
fn a_prefix_query_is_the_first_three_letters_of_a_longer_name() {
    for (name, query) in [
        ("Shape", Some("Sha")),
        ("Shap", Some("Sha")),
        ("App", None),
        ("A", None),
        ("", None),
        ("Éclair", Some("Écl")),
    ] {
        assert_eq!(prefix_query(name).as_deref(), query, "{name}");
    }
}

#[test]
fn the_broad_letter_starts_the_most_type_names() {
    let types = |names: &[&str]| -> Vec<Site> {
        names
            .iter()
            .map(|n| {
                site(
                    "/p/A.java",
                    (0, 0),
                    Expected::Target(target(n, None, Vec::new())),
                )
            })
            .collect()
    };
    for (names, letter) in [
        (&["Alpha", "Beta", "Bravo"][..], "b"),
        // Case folds, and the first letter in order wins a tie.
        (&["Delta", "delta", "Alpha", "Apex"], "a"),
        (&["Zed", "Yak"], "y"),
        (&[], "a"),
        (&[""], "a"),
    ] {
        assert_eq!(most_common_initial(&types(names)), letter, "{names:?}");
    }
    let unnamed = [site("/p/A.java", (0, 0), Expected::Empty)];
    assert_eq!(most_common_initial(&unnamed), "a");
}

fn capabilities() -> Value {
    json!({"documentSymbolProvider": true, "workspaceSymbolProvider": true})
}

#[test]
fn every_group_h_scenario_passes_a_right_server_and_fails_a_wrong_one() {
    let all = json!([{"name": "Shape"}, {"name": "ShapeBox"}, {"name": "widget"},
        {"name": "grow"}]);
    let missing = json!([{"name": "Shape"}]);
    for (answer, expected) in [
        (all, Outcome::Passed),
        // It holds a symbol, and not the file's names or the queried type:
        // `Shape` is the first type by position, so H3 to H7 ask for it.
        (missing, Outcome::Passed),
        (json!([]), Outcome::Failed),
    ] {
        let reply = answer.clone();
        let results = group('H', capabilities(), move |_, _| reply.clone());
        let listing = answer.as_array().map_or(0, Vec::len);
        let documents = if listing == 4 {
            Outcome::Passed
        } else {
            Outcome::Failed
        };
        for id in ["H1", "H2"] {
            assert_eq!(outcomes(&results, id), [documents], "{id}: {answer}");
        }
        for id in ["H3", "H4", "H7"] {
            assert_eq!(outcomes(&results, id), [expected], "{id}: {answer}");
        }
        // One type has two capitals, `ShapeBox`, which only a full list holds.
        assert_eq!(outcomes(&results, "H5"), [documents], "H5: {answer}");
        assert!(outcomes(&results, "H6").contains(&expected), "H6: {answer}");
        assert_eq!(
            figures(&results, "H6").len(),
            4,
            "a count beside each query"
        );
    }
}

#[test]
fn a_group_h_request_the_server_does_not_offer_is_not_offered() {
    let results = group('H', json!({}), |_, _| Value::Null);
    for id in ["H1", "H2", "H3", "H4", "H5", "H6", "H7"] {
        assert_eq!(outcomes(&results, id), [Outcome::NotOffered], "{id}");
    }
}

/// REQ-3943: the empty query asks for every symbol and the letter for those
/// most types start with, so no symbol answers neither.
#[test]
fn a_broad_query_records_the_count_of_a_failed_answer_too() {
    let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "A",
        "owner": "p", "sym": "p.A", "name_range": [0, 6, 0, 7], "range": [0, 0, 0, 10],
        "access": "public", "static": false, "top": true});
    let fixture = Fixture::new(&[("A.java", "class A {}")], &[decl]);
    let types = fixture.facts.positions(Category::TopLevelType, usize::MAX);
    let plan = Plan {
        rounds: 1,
        ..Plan::default()
    };
    let offered = json!({"workspaceSymbolProvider": true});
    for answer in [json!([]), Value::Null] {
        let mut session = fixture.session(offered.clone(), move |_| Some(Ok(answer.clone())));
        broad_queries(&mut session, &plan, &types);
        assert_eq!(
            session.outcomes("H6"),
            [Outcome::Passed, Outcome::Failed],
            "the count rows pass and the queries fail"
        );
    }
}

/// REQ-3938: the first request round warms the server and is kept out of
/// subsequent rounds' samples.
#[test]
fn the_first_round_is_excluded_from_warm_samples() {
    let plan = Plan {
        rounds: 3,
        ..crate::support::plan()
    };
    let results = crate::support::group_with(
        'H',
        json!({"workspaceSymbolProvider": true}),
        &plan,
        |_, _| json!([{"name": "Shape"}, {"name": "ShapeBox"}]),
    );
    let figure = results.iter().find(|r| r.id == "H3").unwrap();
    assert_eq!(figure.first_round.len(), 1);
    assert_eq!(figure.runs.iter().map(Vec::len).sum::<usize>(), 2);
}

#[test]
fn a_name_too_short_for_a_prefix_has_no_site() {
    let decl = json!({"k": "decl", "file": "App.java", "kind": "class", "name": "App", "owner": "p",
        "sym": "p.App", "name_range": [0, 6, 0, 9], "range": [0, 0, 0, 12],
        "access": "public", "static": false, "top": true});
    let fixture = Fixture::new(&[("App.java", "class App {}")], &[decl]);
    let mut session = fixture.session(json!({"workspaceSymbolProvider": true}), |_| {
        Some(Ok(json!([{"name": "App"}])))
    });
    vlie_bench_servers::servers::scenarios::run_group('H', &mut session, &crate::support::plan());
    assert_eq!(session.outcomes("H3"), [Outcome::Passed]);
    assert_eq!(session.outcomes("H4"), [Outcome::NoSite]);
}
