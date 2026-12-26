// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A refactoring that declares options, from its code action to the edit
//! the server sends, over a test provider (SPC-0370).

use rowan::TextRange;
use serde_json::{Value, json};
use smol_str::SmolStr;
use vlie_common::Language;
use vlie_salsa::{Db, SourceFile};
use vlie_service::fixes::{
    ActionKind, Answers, FixData, FixProvider, FixRegistry, OptionKind, RefactoringOption,
    check_identifier,
};
use vlie_service::formatting::FormatOptions;
use vlie_service::transaction::{RefactoringTransaction, TransactionError};

use super::{TestClient, start_configured};

/// Rewrites a class header, asking for the name and the visibility. Its
/// second action has no default name, and its third also asks for a note
/// and writes the name twice.
struct Header;

static HEADER: &[&dyn FixProvider] = &[&Header];

const WITH_DEFAULT: &str = "header";
const WITHOUT_DEFAULT: &str = "header:unnamed";
const DOCUMENTED: &str = "header:documented";
/// A note whose every special character a snippet has to escape.
const NOTE: &str = r"$x}\";

impl FixProvider for Header {
    fn kind(&self) -> ActionKind {
        ActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin]
    }

    fn id(&self, data: &FixData) -> SmolStr {
        match data {
            FixData::Refactoring { action, .. } => action.clone(),
            _ => WITH_DEFAULT.into(),
        }
    }

    fn offer_range(&self, db: &dyn Db, file: SourceFile, _: TextRange) -> Vec<(String, FixData)> {
        let Some(start) = file.content(db).find("class Old") else {
            return Vec::new();
        };
        let data = |action: &str| FixData::Refactoring {
            action: action.into(),
            kind: ActionKind::Rewrite,
            start: start as u32,
            end: (start + "class Old".len()) as u32,
            options: Answers::new(),
        };
        vec![
            ("Change header".to_owned(), data(WITH_DEFAULT)),
            ("Name header".to_owned(), data(WITHOUT_DEFAULT)),
            ("Document header".to_owned(), data(DOCUMENTED)),
        ]
    }

    fn options(&self, _: &dyn Db, _: SourceFile, data: &FixData) -> Vec<RefactoringOption> {
        let FixData::Refactoring { action, .. } = data else {
            return Vec::new();
        };
        let mut options = vec![
            RefactoringOption {
                key: "visibility".into(),
                label: "Visibility".to_owned(),
                kind: OptionKind::Choice(vec!["public".into(), "final".into()]),
                default: Some("public".into()),
            },
            RefactoringOption {
                key: "name".into(),
                label: "New name".to_owned(),
                kind: OptionKind::Text,
                default: (action != WITHOUT_DEFAULT).then(|| "Renamed".into()),
            },
        ];
        if action == DOCUMENTED {
            options.push(RefactoringOption {
                key: "note".into(),
                label: "Note".to_owned(),
                kind: OptionKind::Text,
                default: Some(NOTE.into()),
            });
        }
        options
    }

    fn compute(
        &self,
        _: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::Refactoring {
            start,
            end,
            options,
            ..
        } = data
        else {
            return None;
        };
        let name = options.get("name")?;
        let visibility = options.get("visibility")?;
        Some((|| {
            check_identifier("name", name, file.language(db))?;
            let range = TextRange::new((*start).into(), (*end).into());
            let mut header = format!("{visibility} class ");
            let mut marks = vec![("name", header.len(), name.len())];
            header.push_str(name);
            if let Some(note) = options.get("note") {
                header.push_str(" /* ");
                marks.push(("note", header.len(), note.len()));
                header.push_str(note);
                header.push(' ');
                marks.push(("name", header.len(), name.len()));
                header.push_str(name);
                header.push_str(" $ */");
            }
            let id = file.file_id(db);
            let mut transaction = RefactoringTransaction::new("Change header");
            transaction.edit(db, id, range, header)?;
            for (key, at, length) in marks {
                let span = TextRange::at((at as u32).into(), (length as u32).into());
                transaction.placeholder(key, id, range, span);
            }
            transaction.validate(db)
        })())
    }
}

/// A session over one open file that holds `class Old`, with the test
/// provider, and the actions it lists.
struct Session {
    client: TestClient,
    uri: String,
    actions: Vec<Value>,
    _workspace: tempfile::TempDir,
}

async fn open(file: &str, language: &str, capabilities: Value) -> Session {
    let workspace = tempfile::tempdir().unwrap();
    let text = "class Old {}\n";
    let path = workspace.path().join(file);
    std::fs::write(&path, text).unwrap();
    let uri = vlie_lsp::uri::from_path(&path).0;
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start_configured(None, |state| {
        state.set_fix_registry(FixRegistry::new(HEADER));
    });
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": capabilities}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
        )
        .await;
    let start = json!({"line": 0, "character": 6});
    let listed = client
        .request(
            2,
            "textDocument/codeAction",
            json!({
                "textDocument": {"uri": uri},
                "range": {"start": start, "end": start},
                "context": {"diagnostics": [], "only": ["refactor"]},
            }),
        )
        .await;
    let actions = listed["result"].as_array().cloned().unwrap_or_default();
    Session {
        client,
        uri,
        actions,
        _workspace: workspace,
    }
}

impl Session {
    fn action(&self, title: &str) -> &Value {
        self.actions
            .iter()
            .find(|action| action["title"] == title)
            .unwrap_or_else(|| panic!("no action {title}: {:?}", self.actions))
    }

    /// Send the command of the action titled `title`, as request 3.
    fn run(&self, title: &str) {
        let command = &self.action(title)["command"];
        assert_eq!(command["command"], "vlie.refactorWithOptions", "{command}");
        self.client.send(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "workspace/executeCommand",
            "params": {"command": command["command"], "arguments": command["arguments"]},
        }));
    }
}

fn capabilities(input: bool, snippets: bool) -> Value {
    json!({
        "experimental": {"vlieInputRequest": input},
        "workspace": {
            "applyEdit": true,
            "workspaceEdit": {
                "documentChanges": true,
                "metadataSupport": true,
                "snippetEditSupport": snippets,
            },
        },
        "textDocument": {"codeAction": {
            "dataSupport": true,
            "resolveSupport": {"properties": ["edit"]},
            "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["refactor"]}},
        }},
    })
}

/// The next message of `method` the server sends, answered with `result`.
async fn answer(session: &mut Session, method: &str, result: Value) -> Value {
    let request = session.client.server_request(method).await;
    session.client.answer(&request, &result);
    request["params"].clone()
}

fn withheld(session: &mut Session) {
    for method in [
        "window/showMessageRequest",
        "vlie/inputRequest",
        "workspace/applyEdit",
    ] {
        session.client.withheld.push(method.to_owned());
    }
}

#[tokio::test]
async fn options_are_asked_for_and_the_edit_is_sent_as_a_refactoring() {
    for (file, language) in [("A.java", "java"), ("A.kt", "kotlin")] {
        let mut session = open(file, language, capabilities(true, true)).await;
        let action = session.action("Change header");
        assert!(action.get("edit").is_none(), "{action}");
        assert!(action.get("data").is_none(), "{action}");
        withheld(&mut session);
        session.run("Change header");

        let asked = answer(
            &mut session,
            "window/showMessageRequest",
            json!({"title": "final"}),
        )
        .await;
        assert_eq!(asked["actions"][0]["title"], "public", "{asked}");
        assert_eq!(asked["actions"][1]["title"], "final", "{asked}");
        let asked = answer(&mut session, "vlie/inputRequest", json!("Fresh")).await;
        assert_eq!(
            asked,
            json!({"title": "Change header", "key": "name", "label": "New name",
                   "kind": "text", "default": "Renamed"}),
        );
        let applied = answer(
            &mut session,
            "workspace/applyEdit",
            json!({"applied": true}),
        )
        .await;
        assert_eq!(applied["metadata"]["isRefactoring"], true, "{applied}");
        let document = &applied["edit"]["documentChanges"][0];
        assert_eq!(document["textDocument"]["uri"], session.uri, "{applied}");
        // An answer the user gave is plain text, not a placeholder.
        assert_eq!(
            document["edits"][0]["newText"], "final class Fresh",
            "{applied}"
        );
        let ran = session.client.response(3).await;
        assert_eq!(ran["result"], Value::Null, "{ran}");
    }
}

#[tokio::test]
async fn an_unsuitable_answer_fails_the_command_without_an_edit() {
    let mut session = open("A.java", "java", capabilities(true, false)).await;
    withheld(&mut session);
    session.run("Change header");
    answer(
        &mut session,
        "window/showMessageRequest",
        json!({"title": "public"}),
    )
    .await;
    answer(&mut session, "vlie/inputRequest", json!("1x")).await;
    let ran = session.client.response(3).await;
    let message = ran["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("'1x' is not a valid identifier"), "{ran}");
    assert!(
        session
            .client
            .skipped
            .iter()
            .all(|m| m["method"] != "workspace/applyEdit")
    );
}

#[tokio::test]
async fn a_dismissed_question_sends_no_edit() {
    let mut session = open("A.java", "java", capabilities(true, false)).await;
    withheld(&mut session);
    session.run("Change header");
    answer(&mut session, "window/showMessageRequest", Value::Null).await;
    let ran = session.client.response(3).await;
    assert_eq!(ran["result"], Value::Null, "{ran}");
}

#[tokio::test]
async fn without_the_input_request_a_default_is_a_placeholder() {
    for snippets in [true, false] {
        let mut session = open("A.java", "java", capabilities(false, snippets)).await;
        withheld(&mut session);
        session.run("Change header");
        answer(
            &mut session,
            "window/showMessageRequest",
            json!({"title": "public"}),
        )
        .await;
        let applied = answer(
            &mut session,
            "workspace/applyEdit",
            json!({"applied": true}),
        )
        .await;
        let edit = &applied["edit"]["documentChanges"][0]["edits"][0];
        if snippets {
            assert_eq!(
                edit["snippet"],
                json!({"kind": "snippet", "value": "public class ${1:Renamed}"}),
                "{applied}"
            );
        } else {
            assert_eq!(edit["newText"], "public class Renamed", "{applied}");
        }
    }
}

#[tokio::test]
async fn without_the_input_request_a_missing_default_refuses_with_a_message() {
    let mut session = open("A.java", "java", capabilities(false, true)).await;
    withheld(&mut session);
    session.run("Name header");
    let ran = session.client.response(3).await;
    assert_eq!(ran["result"], Value::Null, "{ran}");
    // The server shows other notices too, such as of an unsynced build.
    loop {
        let told = session.client.notification("window/showMessage").await;
        let message = told["params"]["message"].as_str().unwrap_or_default();
        if message.starts_with("Name header needs a value for 'New name'") {
            break;
        }
    }
    assert!(session.client.skipped.iter().all(|m| {
        m["method"] != "workspace/applyEdit" && m["method"] != "window/showMessageRequest"
    }));
}

#[tokio::test]
async fn linked_and_repeated_placeholders_are_numbered_and_escaped() {
    let mut session = open("A.java", "java", capabilities(false, true)).await;
    withheld(&mut session);
    session.run("Document header");
    answer(
        &mut session,
        "window/showMessageRequest",
        json!({"title": "public"}),
    )
    .await;
    let applied = answer(
        &mut session,
        "workspace/applyEdit",
        json!({"applied": true}),
    )
    .await;
    let edit = &applied["edit"]["documentChanges"][0]["edits"][0];
    assert_eq!(
        edit["snippet"]["value"], r"public class ${1:Renamed} /* ${2:\$x\}\\} ${1:Renamed} \$ */",
        "{applied}"
    );
}

/// A provider of a kind the default registry has none of.
struct Mover;

impl FixProvider for Mover {
    fn kind(&self) -> ActionKind {
        ActionKind::Move
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        "mover".into()
    }
}

/// The advertised kinds, their documentation and the command that explains
/// one come from the registry the session serves.
#[tokio::test]
async fn the_advertised_kinds_are_the_session_registrys() {
    static MOVER: &[&dyn FixProvider] = &[&Mover];
    let (mut client, _server) = start_configured(None, |state| {
        state.set_fix_registry(FixRegistry::new(MOVER));
    });
    let initialized = client
        .request(
            1,
            "initialize",
            json!({"processId": null, "capabilities": capabilities(true, true)}),
        )
        .await;
    let provider = &initialized["result"]["capabilities"]["codeActionProvider"];
    assert_eq!(provider["codeActionKinds"], json!(["refactor.move"]));
    assert_eq!(
        provider["documentation"][0]["kind"], "refactor.move",
        "{provider}"
    );
    client.notify("initialized", json!({})).await;
    let explain = |id, kind: &str| {
        json!({"jsonrpc": "2.0", "id": id, "method": "workspace/executeCommand",
               "params": {"command": "vlie.explainActionKind", "arguments": [kind]}})
    };
    client.send(&explain(2, "refactor.move"));
    let explained = client.response(2).await;
    assert_eq!(explained["result"], Value::Null, "{explained}");
    assert!(explained.get("error").is_none(), "{explained}");
    client.send(&explain(3, "refactor.rewrite"));
    let refused = client.response(3).await;
    assert!(refused.get("error").is_some(), "{refused}");
}
