// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_servers::servers::scenarios::stress::files::{
    created, discoverable, edited_files, package_line, run, same_path, unwatched_precondition,
};
use vlie_bench_servers_tests::{Fixture, Outcomes, registration};

use crate::peer::*;

/// REQ-3996: a server that registers a watcher although the client declared
/// no watched-file registration waits for events Q5 withholds, so Q5 records
/// `not offered` rather than a timeout; one that registers none is measured.
#[test]
fn a_watcher_registered_against_the_client_is_not_measured() {
    let watcher = [registration(
        "workspace/didChangeWatchedFiles",
        json!({"watchers": [{"globPattern": "**/*.java"}]}),
    )];
    assert_eq!(unwatched_precondition(&watcher), Some(Outcome::NotOffered));
    let other = [registration("textDocument/completion", json!({}))];
    assert_eq!(unwatched_precondition(&other), None);
    assert_eq!(unwatched_precondition(&[]), None);
}

/// REQ-3945: nothing is sent to a server that doesn't offer the request a
/// figure is read from.
#[test]
fn a_file_change_nobody_can_ask_about_is_not_offered() {
    let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
    let (mut session, seen) = scripted(&fixture, json!({}), |_| Some(Vec::new()));
    run(&mut session);
    for id in ["Q1", "Q2", "Q3", "Q4"] {
        assert_eq!(session.outcomes(id), [Outcome::NotOffered], "{id}");
    }
    assert!(
        seen.of(&mut session, "workspace/didChangeWatchedFiles")
            .is_empty()
    );
}

/// REQ-3944: a server that exits before it registers workspace symbol didn't
/// decline to offer it.
#[test]
fn a_crash_before_a_registration_is_q5_s_outcome() {
    let fixture = Fixture::new(&[], &[]);
    let mut dead = fixture.dead_session(json!({}));
    assert_eq!(discoverable(&mut dead), Err(Outcome::Crashed));
    let mut broken = fixture.broken_session();
    assert_eq!(discoverable(&mut broken), Err(Outcome::Error));
}

/// Q5's clock starts once the server has read the project, which a file
/// that declares its own name shows.
#[test]
fn discovery_waits_for_a_declared_type_only_where_a_file_declares_one() {
    for (name, asked) in [("A", 1), ("Other", 0)] {
        let facts = [decl("A.java", "class", name, "p.A", (0, 6))];
        let fixture = Fixture::new(&[("A.java", "class A {}\n")], &facts);
        let offered = json!({"workspaceSymbolProvider": true});
        let (mut session, seen) = scripted(&fixture, offered, |m| {
            Some(vec![ok(m, json!([{"name": "A"}]))])
        });
        assert_eq!(discoverable(&mut session), Ok(()), "{name}");
        assert_eq!(
            seen.of(&mut session, "workspace/symbol").len(),
            asked,
            "{name}"
        );
    }
}

/// REQ-4012: Q5 runs in a session of its own, where nothing else gives it a
/// row when the project has no file to write beside.
#[test]
fn a_project_without_a_closed_source_gives_q5_no_site() {
    let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
    let (mut session, _) = scripted(&fixture, json!({}), |_| Some(Vec::new()));
    session.open(&path(&fixture, "A.java")).unwrap();
    created(&mut session, "Q5", false);
    assert_eq!(session.outcomes("Q5"), [Outcome::NoSite]);
}

/// Answers a symbol query with the type it names once a file of that name is
/// on disk in `dir`.
fn finding(dir: PathBuf) -> impl FnMut(&Value) -> Option<Vec<Value>> + Send + 'static {
    move |m| {
        Some(match m["method"].as_str() {
            Some("workspace/symbol") => {
                let query = m["params"]["query"].as_str().unwrap();
                let found = dir.join(format!("{query}.java")).exists();
                let names: Vec<Value> = found.then(|| json!({"name": query})).into_iter().collect();
                vec![ok(m, json!(names))]
            }
            _ => Vec::new(),
        })
    }
}

/// REQ-3966: the new class takes its neighbor's package and is removed
/// after, and the server is told both ways only when Q1 notifies.
#[test]
fn a_created_file_is_timed_to_its_symbol_and_removed() {
    for (id, notify, figure, notices) in [
        ("Q1", true, "created file to symbol", 2),
        ("Q5", false, "written file to symbol, no notification", 1),
    ] {
        let fixture = Fixture::new(&[("A.java", "package p;\nclass A {}\n")], &[]);
        let dir = fixture.dir.path().to_path_buf();
        let created_text = std::sync::Arc::new(parking_lot::Mutex::new(String::new()));
        let text = std::sync::Arc::clone(&created_text);
        let file = dir.join(format!("VlieBenchCreated{id}.java"));
        let watched = file.clone();
        let mut answer = finding(dir);
        let (mut session, seen) = scripted(&fixture, json!({}), move |m| {
            if m["method"] == "workspace/symbol" {
                *text.lock() = std::fs::read_to_string(&watched).unwrap();
            }
            answer(m)
        });
        created(&mut session, id, notify);
        assert_eq!(session.results()[0].figure, figure);
        assert_eq!(session.outcomes(id), [Outcome::Passed], "{id}");
        let sent = seen.of(&mut session, "workspace/didChangeWatchedFiles");
        assert_eq!(sent.len(), notices, "{id}");
        assert!(!file.exists(), "{id}");
        assert_eq!(
            *created_text.lock(),
            format!("package p;\npublic class VlieBenchCreated{id} {{\n}}\n")
        );
    }
}

/// A project whose `A.T` is used in `B.java` and `C.java`.
fn referenced() -> Fixture {
    let facts = [
        decl("A.java", "class", "T", "p.T", (0, 6)),
        reference("B.java", (0, 10), "T", "p.T", "A.java"),
        reference("C.java", (0, 10), "T", "p.T", "A.java"),
    ];
    Fixture::new(
        &[
            ("A.java", "class T {}\n"),
            ("B.java", "class B { T b; }\n"),
            ("C.java", "class C { T c; }\n"),
        ],
        &facts,
    )
}

/// REQ-3966: references must drop the deleted file and keep the rest, and
/// the file comes back after.
#[test]
fn a_deleted_file_is_timed_to_references_without_it() {
    let fixture = referenced();
    let location = |name: &str| {
        json!({"uri": uri(&fixture, name), "range": {
            "start": {"line": 0, "character": 10}, "end": {"line": 0, "character": 11}}})
    };
    let (b, c) = (location("B.java"), location("C.java"));
    let doomed = fixture.dir.path().join("B.java");
    let mut asked = 0;
    let offered = json!({"referencesProvider": true});
    let (mut session, seen) = scripted(&fixture, offered, move |m| {
        Some(match m["method"].as_str() {
            Some("textDocument/references") => {
                asked += 1;
                // Still listing the deleted file, then without it.
                let found = if asked == 1 { vec![&b, &c] } else { vec![&c] };
                assert!(!doomed.exists());
                vec![ok(m, json!(found))]
            }
            _ => Vec::new(),
        })
    });
    run(&mut session);
    assert_eq!(session.outcomes("Q2"), [Outcome::Passed]);
    assert_eq!(seen.of(&mut session, "textDocument/references").len(), 2);
    assert_eq!(read(&fixture, "B.java"), "class B { T b; }\n");
    let sent = seen.of(&mut session, "workspace/didChangeWatchedFiles");
    let kinds: Vec<&Value> = sent
        .iter()
        .map(|m| &m["params"]["changes"][0]["type"])
        .collect();
    assert_eq!(kinds, [3, 1]);
}

/// A project where `p/T.java` is imported by `B.java`.
fn imported() -> Fixture {
    let facts = [
        import("B.java", (0, 7), "p.T"),
        reference("B.java", (1, 10), "T", "p.T", "p/T.java"),
        decl("p/T.java", "class", "T", "p.T", (1, 6)),
    ];
    let fixture = Fixture::new(&[("B.java", "import p.T;\nclass B { T t; }\n")], &facts);
    std::fs::create_dir(fixture.dir.path().join("p")).unwrap();
    std::fs::write(
        fixture.dir.path().join("p/T.java"),
        "package p;\nclass T {}\n",
    )
    .unwrap();
    // The facts list files by their own lines, so the type's file is added.
    let summary = json!({"k": "summary", "project": "p", "jdk": "25", "files": 2,
        "compilations": 1, "errors": 0, "unresolved": 0, "max_unresolved": 0});
    let file = |name: &str| {
        json!({"k": "file", "file": name, "module": ":app", "compilation": "main",
            "lines": 2, "chars": 30})
    };
    let mut lines = vec![file("B.java"), file("p/T.java")];
    lines.extend(facts);
    lines.push(summary);
    let text: Vec<String> = lines.iter().map(Value::to_string).collect();
    let mut fixture = fixture;
    fixture.facts =
        vlie_bench_harness::facts::Facts::parse(fixture.dir.path(), &text.join("\n")).unwrap();
    fixture
}

/// REQ-3966: the edit must change every importer; the file is renamed and
/// renamed back with the notifications the server takes.
#[test]
fn a_rename_passes_when_its_edit_changes_every_importer() {
    for (edits_importer, outcome) in [(true, Outcome::Passed), (false, Outcome::Failed)] {
        let fixture = imported();
        let importer = uri(&fixture, if edits_importer { "B.java" } else { "p/T.java" });
        let offered = json!({"workspace": {"fileOperations":
            {"willRename": {}, "didRename": {}}}});
        let (mut session, seen) = scripted(&fixture, offered, move |m| {
            Some(match m["method"].as_str() {
                Some("workspace/willRenameFiles") => {
                    vec![ok(m, json!({"changes": {importer.clone(): []}}))]
                }
                _ => Vec::new(),
            })
        });
        run(&mut session);
        assert_eq!(session.outcomes("Q3"), [outcome], "{edits_importer}");
        let asked = seen.of(&mut session, "workspace/willRenameFiles");
        assert_eq!(
            asked[0]["params"]["files"][0]["newUri"],
            uri(&fixture, "p/TVlieBench.java")
        );
        assert_eq!(seen.of(&mut session, "workspace/didRenameFiles").len(), 2);
        assert_eq!(read(&fixture, "p/T.java"), "package p;\nclass T {}\n");
        assert!(!fixture.dir.path().join("p/TVlieBench.java").exists());
    }
}

/// A registration of `willRename` counts, and `didRenameFiles` goes only to
/// a server that takes it.
#[test]
fn a_registered_rename_without_did_rename_sends_no_notice() {
    let fixture = imported();
    let importer = uri(&fixture, "B.java");
    let (mut session, seen) = scripted(&fixture, json!({}), move |m| {
        Some(match m["method"].as_str() {
            Some("workspace/willRenameFiles") => {
                vec![ok(m, json!({"changes": {importer.clone(): []}}))]
            }
            Some("register") => vec![json!({"jsonrpc": "2.0", "id": 900,
                "method": "client/registerCapability", "params": {"registrations":
                [{"id": "1", "method": "workspace/willRenameFiles"}]}})],
            _ => Vec::new(),
        })
    });
    session.client.notify("register", json!({})).unwrap();
    seen.of(&mut session, "register");
    run(&mut session);
    assert_eq!(session.outcomes("Q3"), [Outcome::Passed]);
    assert!(seen.of(&mut session, "workspace/didRenameFiles").is_empty());
}

/// REQ-3966: 200 files change with one notification, and each is written
/// back; a project with fewer files has no Q4.
#[test]
fn two_hundred_changed_files_are_timed_and_written_back() {
    for (count, outcomes) in [(199, vec![]), (200, vec![Outcome::Passed])] {
        let names: Vec<String> = (0..count).map(|i| format!("F{i:03}.java")).collect();
        let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "class F {}\n")).collect();
        let fixture = Fixture::new(&files, &[]);
        let offered = json!({"workspaceSymbolProvider": true});
        let (mut session, seen) = scripted(&fixture, offered, |m| {
            Some(match m["method"].as_str() {
                Some("workspace/symbol") => {
                    vec![ok(m, json!([{"name": m["params"]["query"]}]))]
                }
                _ => Vec::new(),
            })
        });
        run(&mut session);
        assert_eq!(session.outcomes("Q4"), outcomes, "{count}");
        if count == 200 {
            let sent = seen.of(&mut session, "workspace/didChangeWatchedFiles");
            let mass: Vec<&Value> = sent
                .iter()
                .filter(|m| m["params"]["changes"].as_array().unwrap().len() == 200)
                .collect();
            assert_eq!(mass.len(), 2);
            for name in &names {
                assert_eq!(read(&fixture, name), "class F {}\n", "{name}");
            }
        }
    }
}

#[test]
fn a_package_line_is_taken_from_the_first_package_declaration() {
    for (text, line) in [
        ("// x\npackage a.b ;\nclass A {}", "package a.b;\n"),
        ("  package a;\npackage b;\n", "package a;\n"),
        ("package a; // c\n", "package a;\n"),
        ("package a; class A {}", "package a;\n"),
        ("class A {}", ""),
        ("// package a;\n", ""),
    ] {
        assert_eq!(package_line(text), line, "{text:?}");
    }
}

#[test]
fn a_workspace_edit_names_its_files_in_either_form() {
    let changes = json!({"changes": {"file:///a/B%20c.java": []}});
    assert_eq!(edited_files(&changes), [PathBuf::from("/a/B c.java")]);
    let documents = json!({"documentChanges": [
        {"textDocument": {"uri": "file:///a/C.java", "version": 1}, "edits": []},
        {"kind": "rename", "oldUri": "file:///a/D.java", "newUri": "file:///a/E.java"},
        {"textDocument": {"uri": "untitled:F"}, "edits": []}
    ]});
    assert_eq!(edited_files(&documents), [PathBuf::from("/a/C.java")]);
    assert!(edited_files(&Value::Null).is_empty());
}

/// Parents that don't exist are compared as spelled, so two files of one
/// name in two directories stay two files.
#[test]
fn a_path_compares_by_its_parent_and_name() {
    for (a, b, same) in [
        ("/no-such/a/F.java", "/no-such/a/F.java", true),
        ("/no-such/a/F.java", "/no-such/b/F.java", false),
        ("/no-such/a/F.java", "/no-such/a/G.java", false),
        ("/F.java", "/./F.java", true),
    ] {
        assert_eq!(same_path(Path::new(a), Path::new(b)), same, "{a} {b}");
    }
}
