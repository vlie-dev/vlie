// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

#[test]
fn a_change_is_the_range_or_the_whole_text_by_what_the_server_syncs() {
    use vlie_bench_servers::servers::scenarios::edits::Doc;
    for (full, expected) in [
        (true, json!([{"text": "a\n  x"}])),
        (
            false,
            json!([{"range": {"start": {"line": 1, "character": 2},
            "end": {"line": 1, "character": 3}}, "text": "x"}]),
        ),
    ] {
        let mut doc = Doc::new(
            "file:///A.java".into(),
            "A.java".into(),
            "a\n  b".into(),
            full,
        );
        assert_eq!(doc.edit(4, 5, "x"), expected);
        assert_eq!(doc.text(), "a\n  x");
    }
}

/// Run completion and signature/hover groups through the catalog dispatcher.
#[test]
fn completion_and_hover_groups_judge_scripted_answers() {
    use vlie_bench_harness::outcome::Outcome;
    use vlie_bench_servers::servers::scenarios::run_group;
    use vlie_bench_servers_tests::{Fixture, Outcomes};
    let text = "class A {\n  void f() { a.size(); }\n}\n";
    let column = text.lines().nth(1).unwrap().find("size").unwrap() as u32;
    let select = json!({"k": "select", "file": "A.java", "pos": [1, column],
        "kind": "member", "receiver": "a", "receiver_kind": "local", "name": "size",
        "name_range": [1, column, 1, column + 4], "members": ["size"]});
    let fixture = Fixture::new(&[("A.java", text)], &[select]);
    let capabilities =
        json!({"completionProvider": {}, "hoverProvider": true, "signatureHelpProvider": {}});
    for (answer, expected) in [
        (json!([{"label":"size"}]), Outcome::Passed),
        (json!([]), Outcome::Failed),
    ] {
        let mut session = fixture.session(capabilities.clone(), move |_| Some(Ok(answer.clone())));
        run_group('E', &mut session, &crate::support::plan());
        assert_eq!(session.outcomes("E1"), [expected]);
    }
    let mut dead = fixture.dead_session(capabilities);
    run_group('E', &mut dead, &crate::support::plan());
    assert_eq!(dead.outcomes("E1"), [Outcome::Crashed]);
    let mut unsupported = fixture.session(json!({}), |_| Some(Ok(Value::Null)));
    run_group('E', &mut unsupported, &crate::support::plan());
    run_group('F', &mut unsupported, &crate::support::plan());
    for id in ["E1", "F1", "F3"] {
        assert_eq!(unsupported.outcomes(id), [Outcome::NotOffered], "{id}");
    }

    let fixture = crate::support::fixture();
    for (answer, expected) in [
        (json!({"contents": "grow"}), Outcome::Passed),
        (Value::Null, Outcome::Failed),
    ] {
        let mut session = fixture.session(json!({"hoverProvider": true}), move |_| {
            Some(Ok(answer.clone()))
        });
        run_group('F', &mut session, &crate::support::plan());
        assert_eq!(session.outcomes("F3"), [expected]);
    }
    let mut dead = fixture.dead_session(json!({"hoverProvider": true}));
    run_group('F', &mut dead, &crate::support::plan());
    assert_eq!(dead.outcomes("F3"), [Outcome::Crashed]);
}
