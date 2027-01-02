// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The judges of group G: definitions outside the project, type definitions,
//! the sites of references and implementations, and the hierarchy chain.

use serde_json::{Value, json};
use vlie_bench_harness::facts::positions::{Expected, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_servers::servers::scenarios::requests::navigation::{
    at_declaration, common_name_sites, first_item, is_call, most_implemented, names_class,
};

use crate::support::{group, location, outcomes, range, site, target};

#[test]
fn a_definition_outside_the_project_names_the_class_used() {
    let uses = Expected::Target(target("Map", Some("java.util.Map"), Vec::new()));
    let answer = |uri: &str| json!([{"uri": uri, "range": range((0, 0), (0, 1))}]);
    for (answer, passes) in [
        (answer("file:///jdk/java/util/Map.java"), true),
        (answer("jdt://contents/rt.jar/java.util/Map.class"), true),
        (answer("file:///jdk/java/util/HashMap.java"), false),
        (answer("file:///jdk/java/lang/Map.java"), false),
        (json!([]), false),
        (Value::Null, false),
    ] {
        assert_eq!(names_class(&answer, &uses), passes, "{answer}");
    }
    let named = answer("file:///jdk/java/util/Map.java");
    let classless = Expected::Target(target("Map", None, Vec::new()));
    assert!(!names_class(&named, &classless));
    assert!(!names_class(&named, &Expected::Empty));
}

#[test]
fn a_definition_figure_names_the_kind_of_uri() {
    for (answer, suffix) in [
        (Some(json!([{"uri": "jdt://x"}])), " (jdt)"),
        (
            Some(json!({"targetUri": "file:///a/B.class"})),
            " (file .class)",
        ),
        (Some(json!([])), ""),
        (Some(Value::Null), ""),
        (None, ""),
    ] {
        let fixture = crate::support::fixture();
        let mut session = fixture.session(json!({"definitionProvider": true}), move |_| {
            Some(
                answer
                    .clone()
                    .ok_or_else(|| json!({"code": -32603, "message": "error"})),
            )
        });
        vlie_bench_servers::servers::scenarios::run_group(
            'G',
            &mut session,
            &crate::support::plan(),
        );
        assert_eq!(
            crate::support::figures(session.results(), "G2"),
            [format!("definition into a library class{suffix}")]
        );
    }
}

#[test]
fn a_type_definition_is_the_declaration_of_the_type() {
    let declared = Expected::Target(target(
        "Shape",
        None,
        vec![location("/p/A.java", (3, 10, 3, 15))],
    ));
    let at = |file: &str, line| json!({"uri": format!("file://{file}"), "range": range((line, 10), (line, 15))});
    for (answer, passes) in [
        (at("/p/A.java", 3), true),
        (at("/p/A.java", 6), false),
        (at("/p/B.java", 3), false),
        (Value::Null, false),
    ] {
        assert_eq!(at_declaration(&answer, &declared), passes, "{answer}");
    }
    let library = Expected::Target(target("Shape", None, Vec::new()));
    assert!(!at_declaration(&at("/p/A.java", 3), &library));
    assert!(!at_declaration(&at("/p/A.java", 3), &Expected::Empty));
}

#[test]
fn a_call_is_a_name_followed_by_a_parenthesis() {
    let text = "a.size (x);\nint size = 0;\nsize$_2();\n";
    for (at, call) in [
        (Pos(0, 2), true),
        (Pos(0, 0), false),
        (Pos(1, 4), false),
        (Pos(2, 0), true),
        (Pos(9, 0), false),
    ] {
        assert_eq!(is_call(text, at), call, "{at:?}");
    }
}

#[test]
fn implementations_are_asked_where_most_classes_implement() {
    let with = |line, count| {
        site(
            "/p/A.java",
            (line, 0),
            Expected::Implementors(vec![location("/p/B.java", (0, 0, 0, 1)); count]),
        )
    };
    let sites = vec![
        with(1, 1),
        with(2, 3),
        site("/p/A.java", (3, 0), Expected::Empty),
        with(4, 2),
    ];
    let lines = |sites: &[Site]| sites.iter().map(|s| s.position.line()).collect::<Vec<_>>();
    assert_eq!(lines(&most_implemented(sites.clone(), 2)), [2, 4]);
    assert_eq!(lines(&most_implemented(sites.clone(), 9)), [2, 4, 1, 3]);
    assert!(most_implemented(sites, 0).is_empty());
}

#[test]
fn the_common_name_is_the_one_most_methods_declare() {
    let method = |name: &str, line: u32, uses: usize| {
        let mut named = target(
            name,
            None,
            (0..uses)
                .map(|i| location("/p/A.java", (100 + i as u32, 0, 100 + i as u32, 1)))
                .collect(),
        );
        named.location = Some(location("/p/A.java", (line, 0, line, 1)));
        site("/p/A.java", (uses as u32, 0), Expected::Target(named))
    };
    let sites = vec![
        method("get", 1, 2),
        method("get", 2, 9),
        method("get", 3, 4),
        method("parse", 4, 50),
        method("parse", 4, 50),
    ];
    let uses: Vec<u32> = common_name_sites(sites, 2)
        .iter()
        .map(|s| s.position.line())
        .collect();
    assert_eq!(uses, [9, 4]);
    // Among names declared equally often the first in order is taken.
    let tied = vec![method("b", 1, 1), method("a", 2, 2)];
    assert_eq!(common_name_sites(tied, 5)[0].position.line(), 2);
    let none = vec![site("/p/A.java", (0, 0), Expected::Empty)];
    assert!(common_name_sites(none, 5).is_empty());
}

#[test]
fn a_hierarchy_follows_the_first_prepared_item() {
    let item = json!({"name": "a"});
    for (prepared, expected) in [
        (Ok(json!([item, {"name": "b"}])), Ok(item.clone())),
        (Ok(json!([])), Err(Outcome::Failed)),
        (Ok(Value::Null), Err(Outcome::Failed)),
        (Ok(item), Err(Outcome::Failed)),
        (Err(json!({"code": -1})), Err(Outcome::Error)),
    ] {
        assert_eq!(first_item(&prepared), expected, "{prepared:?}");
    }
}

#[test]
fn a_group_g_request_the_server_does_not_offer_is_not_offered() {
    let results = group('G', json!({}), |_, _| Value::Null);
    for id in ["G1", "G2", "G3", "G4", "G5", "G6", "G7", "G8", "G9"] {
        assert_eq!(outcomes(&results, id), [Outcome::NotOffered], "{id}");
    }
    assert_eq!(
        crate::support::figures(&results, "G4").len(),
        2,
        "type definition and declaration apart"
    );
}

#[test]
fn navigation_passes_a_right_answer_and_fails_an_empty_one() {
    let capabilities = json!({"definitionProvider": true, "documentHighlightProvider": true,
        "callHierarchyProvider": true});
    for (right, expected) in [(true, Outcome::Passed), (false, Outcome::Failed)] {
        let results = group('G', capabilities.clone(), move |method, params| {
            let uri = params["textDocument"]["uri"].clone();
            match method {
                _ if !right => Value::Null,
                "textDocument/definition" => {
                    json!({"uri": "file:///lib/q/Widget.class", "range": range((0, 0), (0, 1))})
                }
                "textDocument/documentHighlight" => {
                    json!([{"range": range((11, 12), (11, 17))},
                        {"range": range((15, 13), (15, 18))}])
                }
                "textDocument/prepareCallHierarchy" => json!([{"name": "grow"}]),
                "callHierarchy/incomingCalls" => {
                    json!([{"from": {"uri": uri}, "fromRanges": [range((15, 8), (15, 12))]}])
                }
                _ => Value::Null,
            }
        });
        for id in ["G2", "G7"] {
            assert_eq!(outcomes(&results, id), [expected], "{id}, right: {right}");
        }
        // The project has no JDK use, so G3 sends nothing.
        assert!(outcomes(&results, "G3").is_empty());
    }
}

#[test]
fn incoming_calls_are_judged_against_every_call_of_the_prepared_item() {
    for (line, expected) in [(15, Outcome::Passed), (3, Outcome::Failed)] {
        let mut uri = Value::Null;
        let results = group(
            'G',
            json!({"callHierarchyProvider": true}),
            move |method, params| match method {
                "textDocument/prepareCallHierarchy" => {
                    uri = params["textDocument"]["uri"].clone();
                    json!([{"name": "grow"}])
                }
                _ => json!([{"from": {"uri": uri}, "fromRanges": [range((line, 8), (line, 12))]}]),
            },
        );
        assert_eq!(outcomes(&results, "G8"), [expected], "call on line {line}");
    }
}
