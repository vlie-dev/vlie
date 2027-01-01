// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code actions that edit a particular use or declaration.
use super::*;

const OVERRIDE: &str = "Add '@Override'";
const QUALIFY: &str = "Qualify as 'p.Helper'";

async fn change(session: &mut ActionSession, version: u32, text: &str) {
    session
        .client
        .notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": session.uri, "version": version},
                "contentChanges": [{"text": text}]
            }),
        )
        .await;
    session.text = text.to_owned();
}

#[tokio::test]
async fn a_kotlin_alias_conflict_qualifies_the_type_at_its_use() {
    let (listed, resolved) = action_round_trip(
        "kotlin",
        ("p/Helper.kt", "package p\nclass Helper\n"),
        (
            "A.kt",
            "import missing.Type as Helper; class A(val x: Helper)\n",
        ),
        47,
        QUALIFY,
        RESOLVING,
        None,
    )
    .await;
    assert!(listed.get("edit").is_none());
    assert_eq!(first_new_text(&resolved), "p.Helper");
    let edit = &resolved["result"]["edit"]["changes"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()[0];
    assert_eq!(edit["range"]["start"], json!({"line": 0, "character": 46}));
    assert_eq!(edit["range"]["end"], json!({"line": 0, "character": 52}));
}

// The unresolved import reserves the simple name and leaves two unresolved uses.
#[tokio::test]
async fn qualify_actions_follow_their_own_diagnostic_after_an_edit() {
    let helper = ("p/Helper.java", "package p; public class Helper {}");
    let text = "import missing.Helper;\nclass A {\n    Helper a;\n    Helper b;\n}\n";
    let mut session = ActionSession::open(
        "java",
        &[helper],
        ("A.java", text),
        serde_json::from_str(RESOLVING).unwrap(),
    )
    .await;
    let mut actions = Vec::new();
    for (id, site) in [(2, "Helper a"), (3, "Helper b")] {
        let listed = session
            .list(id, position(text, site), Some(&["quickfix"]))
            .await;
        let action = action_titled(&listed, QUALIFY);
        assert_eq!(listed["result"].as_array().unwrap().len(), 1);
        assert_eq!(action["kind"], "quickfix");
        assert!(action.get("edit").is_none());
        assert_eq!(
            session.applied(id + 10, &action).await,
            text.replace(site, &format!("p.{site}"))
        );
        actions.push(action);
    }
    let edited = format!("// moved\n{text}");
    change(&mut session, 2, &edited).await;
    for (i, site) in ["Helper a", "Helper b"].iter().enumerate() {
        assert_eq!(
            session.applied(20 + i as i64, &actions[i]).await,
            edited.replace(site, &format!("p.{site}"))
        );
    }
    change(&mut session, 3, &edited.replace("    Helper b;\n", "")).await;
    let refused = session
        .client
        .request(22, "codeAction/resolve", actions.pop().unwrap())
        .await;
    assert_eq!(refused["error"]["code"], -32801, "{refused}");
}

// The unused import ensures a publication even though overrides have no diagnostic.
const JAVA: &str = "import p.Helper;\ninterface I { void a(); void b(); }\nclass A implements I {\n    public void a() {}\n    public void b() {}\n}\n";
const HELPER: (&str, &str) = ("p/Helper.java", "package p; public class Helper {}");

#[tokio::test]
async fn adding_override_round_trips() {
    let mut session = ActionSession::open(
        "java",
        &[HELPER],
        ("A.java", JAVA),
        serde_json::from_str(RESOLVING).unwrap(),
    )
    .await;
    let mut actions = Vec::new();
    for (id, line) in [(2, 3), (3, 4)] {
        let at = json!({"line": line, "character": 16});
        let listed = session.list(id, at, Some(&["refactor"])).await;
        let action = action_titled(&listed, OVERRIDE);
        assert_eq!(action["kind"], "refactor.rewrite");
        assert!(action.get("edit").is_none() && action.get("diagnostics").is_none());
        actions.push(action);
    }
    assert_eq!(
        session.applied(4, &actions[0]).await,
        JAVA.replace("public void a", "@Override\n    public void a")
    );
    let edited = format!("// moved\n{JAVA}");
    change(&mut session, 2, &edited).await;
    for (i, site) in ["public void a", "public void b"].iter().enumerate() {
        assert_eq!(
            session.applied(5 + i as i64, &actions[i]).await,
            edited.replace(site, &format!("@Override\n    {site}"))
        );
    }
    change(
        &mut session,
        3,
        &edited.replace("    public void b() {}\n", ""),
    )
    .await;
    let refused = session
        .client
        .request(7, "codeAction/resolve", actions.pop().unwrap())
        .await;
    assert_eq!(refused["error"]["code"], -32801, "{refused}");
}

#[tokio::test]
async fn override_command_marks_the_workspace_edit_as_a_refactoring() {
    let capabilities = json!({
        "workspace": {"applyEdit": true, "workspaceEdit": {"metadataSupport": true}},
        "textDocument": {"codeAction": {"codeActionLiteralSupport": {
            "codeActionKind": {"valueSet": ["refactor.rewrite"]}
        }}}
    });
    let mut session =
        ActionSession::open_as("java", &[HELPER], ("A.java", JAVA), capabilities).await;
    let listed = session
        .list(2, position(JAVA, "public void b"), Some(&["refactor"]))
        .await;
    let action = action_titled(&listed, OVERRIDE);
    let command = &action["command"];
    assert_eq!(command["command"], "vlie.applyCodeAction");
    session
        .client
        .answers
        .push(("workspace/applyEdit".to_owned(), json!({"applied": true})));
    let ran = session
        .client
        .request(
            3,
            "workspace/executeCommand",
            json!({
                "command": command["command"], "arguments": command["arguments"]
            }),
        )
        .await;
    assert!(ran.get("error").is_none(), "{ran}");
    let applied = session
        .client
        .skipped
        .iter()
        .find(|m| m["method"] == "workspace/applyEdit")
        .unwrap();
    assert_eq!(applied["params"]["metadata"]["isRefactoring"], true);
    assert_eq!(
        applied["params"]["edit"]["changes"][&session.uri][0]["newText"],
        "@Override\n    "
    );
}

#[tokio::test]
async fn extract_local_is_refused_after_selection_changes() {
    let source = "import p.Helper;\nclass A { int f() { return 12 + 30; } }\n";
    let mut session = ActionSession::open(
        "java",
        &[HELPER],
        ("A.java", source),
        serde_json::from_str(RESOLVING).unwrap(),
    )
    .await;
    let start = position(source, "12 + 30");
    let end = json!({"line": start["line"], "character": start["character"].as_u64().unwrap() + 7});
    let params = json!({
        "textDocument": {"uri": session.uri},
        "range": {"start": start, "end": end},
        "context": {"diagnostics": [], "only": ["refactor.extract"]}
    });
    let listed = session
        .client
        .request(2, "textDocument/codeAction", params)
        .await;
    let action = action_titled(&listed, "Extract to local variable");
    assert_eq!(action["kind"], "refactor.extract");
    assert!(
        session
            .applied(3, &action)
            .await
            .contains("final int value = 12 + 30;")
    );
    change(&mut session, 2, &source.replace("12 + 30", "13 + 30")).await;
    let refused = session
        .client
        .request(4, "codeAction/resolve", action)
        .await;
    assert_eq!(refused["error"]["code"], -32801, "{refused}");
    let shutdown = session.client.request(5, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{shutdown}");
    session.client.notify("exit", Value::Null).await;
    assert_eq!(session._server.await.unwrap(), 0);
}

/// REQ-1440, REQ-1442: the client gets one edit for the declaration and the
/// calls of both languages, and the reason when a use can't be rewritten.
#[tokio::test]
async fn a_changed_signature_edits_every_call_or_says_why_not() {
    const HEADER: &str = "import p.Helper;\nclass A { static void f(int a, int b) {} ";
    let source = format!("{HEADER}void g() {{ f(1, 2); }} }}\n");
    let mut session = ActionSession::open(
        "java",
        &[HELPER],
        ("A.java", &source),
        serde_json::from_str(RESOLVING).unwrap(),
    )
    .await;
    let listed = session
        .list(2, position(&source, "a, "), Some(&["refactor.rewrite"]))
        .await;
    let remove = action_titled(&listed, "Remove unused parameter 'a'");
    let swap = action_titled(&listed, "Move parameter 'a' right");
    assert_eq!(remove["kind"], "refactor.rewrite");
    assert_eq!(
        session.applied(3, &remove).await,
        "import p.Helper;\nclass A { static void f(int b) {} void g() { f(2); } }\n"
    );
    assert_eq!(
        session.applied(4, &swap).await,
        "import p.Helper;\nclass A { static void f(int b, int a) {} void g() { f(2, 1); } }\n"
    );
    // The action stays valid while its parameter does, so an edit elsewhere
    // reaches it with the new call.
    let referenced =
        format!("{HEADER}java.util.function.BiConsumer<Integer, Integer> c = A::f; }}\n");
    change(&mut session, 2, &referenced).await;
    let refused = session
        .client
        .request(5, "codeAction/resolve", swap.clone())
        .await;
    assert_eq!(refused["error"]["code"], -32803, "{refused}");
    assert_eq!(
        refused["error"]["message"],
        "a use of the function isn't a call, such as a method reference",
        "{refused}"
    );
    change(&mut session, 3, &source.replace("int a", "int c")).await;
    let stale = session.client.request(6, "codeAction/resolve", swap).await;
    assert_eq!(stale["error"]["code"], -32801, "{stale}");
    let shutdown = session.client.request(7, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{shutdown}");
    session.client.notify("exit", Value::Null).await;
    assert_eq!(session._server.await.unwrap(), 0);
}

#[tokio::test]
async fn extract_local_command_marks_the_workspace_edit_as_a_refactoring() {
    let source = "import p.Helper;\nclass A { int f() { return 12 + 30; } }\n";
    let capabilities = json!({
        "workspace": {"applyEdit": true, "workspaceEdit": {"metadataSupport": true}},
        "textDocument": {"codeAction": {"codeActionLiteralSupport": {
            "codeActionKind": {"valueSet": ["refactor.extract"]}
        }}}
    });
    let mut session =
        ActionSession::open_as("java", &[HELPER], ("A.java", source), capabilities).await;
    let listed = session
        .list(2, position(source, "12 + 30"), Some(&["refactor.extract"]))
        .await;
    let action = action_titled(&listed, "Extract to local variable");
    let command = &action["command"];
    session
        .client
        .answers
        .push(("workspace/applyEdit".to_owned(), json!({"applied": true})));
    let ran = session
        .client
        .request(
            3,
            "workspace/executeCommand",
            json!({"command": command["command"], "arguments": command["arguments"]}),
        )
        .await;
    assert!(ran.get("error").is_none(), "{ran}");
    let applied = session
        .client
        .skipped
        .iter()
        .find(|m| m["method"] == "workspace/applyEdit")
        .unwrap();
    assert_eq!(applied["params"]["metadata"]["isRefactoring"], true);
    let shutdown = session.client.request(4, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{shutdown}");
    session.client.notify("exit", Value::Null).await;
    assert_eq!(session._server.await.unwrap(), 0);
}
