// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A refactoring that declares options, from its code action to the edit
//! the server sends, over a test provider (SPC-0370).

use rowan::TextRange;
use serde_json::{Value, json};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};
use vlie_salsa::{SourceFile, VlieDatabase};
use {
    vlie_ide_code_actions::code_actions::CodeActionRegistry,
    vlie_ide_edit::code_action_api::{
        Answers, CodeActionData, CodeActionKind, CodeActionProvider, OptionKind, RefactoringOption,
        check_identifier,
    },
};

use super::{RETRIES, TestClient, deadline, interrupted, start_configured};

/// Rewrites a class header, asking for the name and the visibility. Its
/// second action has no default name, and its third also asks for a note
/// and writes the name twice.
struct Header;

static HEADER: &[&dyn CodeActionProvider] = &[&Header];

const WITH_DEFAULT: &str = "header";
const WITHOUT_DEFAULT: &str = "header:unnamed";
const DOCUMENTED: &str = "header:documented";
/// A note whose every special character a snippet has to escape.
const NOTE: &str = r"$x}\";

impl CodeActionProvider for Header {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin]
    }

    fn id(&self, data: &CodeActionData) -> SmolStr {
        match data {
            CodeActionData::Refactoring { action, .. } => action.clone(),
            _ => WITH_DEFAULT.into(),
        }
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        _: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        let Some(start) = file.content(db).find("class Old") else {
            return Vec::new();
        };
        let data = |action: &str| CodeActionData::Refactoring {
            action: action.into(),
            kind: CodeActionKind::Rewrite,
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

    fn options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        data: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        let CodeActionData::Refactoring { action, .. } = data else {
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
        _: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        _: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let CodeActionData::Refactoring {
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
        state.set_code_action_registry(CodeActionRegistry::new(HEADER));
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

/// The server requests a refactoring command may send before answering.
const INTERACTIVE: &[&str] = &[
    "window/showMessageRequest",
    "vlie/inputRequest",
    "workspace/applyEdit",
];

impl Session {
    fn action(&self, title: &str) -> &Value {
        self.actions
            .iter()
            .find(|action| action["title"] == title)
            .unwrap_or_else(|| panic!("no action {title}: {:?}", self.actions))
    }

    /// Run the command of the action titled `title`, answering each expected
    /// server request in order. Retries when an internal change (such as
    /// background usage collection landing after indexing) interrupts the
    /// command with `ContentModified` or `ServerCancelled` (SPC-0260).
    async fn run(&mut self, title: &str, answers: &[(&str, Value)]) -> (Value, Vec<Value>) {
        let command = self.action(title)["command"].clone();
        assert_eq!(command["command"], "vlie.refactorWithOptions", "{command}");
        for method in INTERACTIVE {
            if !self.client.withheld.iter().any(|m| m == method) {
                self.client.withheld.push((*method).to_owned());
            }
        }
        let deadline = deadline();
        for attempt in 0..RETRIES {
            let id = 3 + attempt as i64;
            self.client.send(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "workspace/executeCommand",
                "params": {"command": command["command"], "arguments": command["arguments"]},
            }));
            let awaited = format!("the response to workspace/executeCommand {id}");
            let mut asked = Vec::new();
            let response = loop {
                let message = self.client.receive_by(deadline, &awaited).await;
                if message.get("id") == Some(&json!(id)) && message.get("method").is_none() {
                    break message;
                }
                let method = message.get("method").and_then(Value::as_str);
                if let Some(method) = method
                    && message.get("id").is_some()
                    && INTERACTIVE.contains(&method)
                {
                    let (expected, reply) = answers.get(asked.len()).unwrap_or_else(|| {
                        panic!(
                            "unexpected server request {method} after {} answer(s): {message}",
                            asked.len()
                        )
                    });
                    assert_eq!(
                        method, *expected,
                        "expected server request {expected}, got {method}: {message}"
                    );
                    self.client.answer(&message, reply);
                    asked.push(message["params"].clone());
                    continue;
                }
                self.client.skipped.push(message);
            };
            if !interrupted(&response) || attempt + 1 == RETRIES {
                assert_eq!(
                    asked.len(),
                    answers.len(),
                    "expected {} server request(s), got {}: {response}",
                    answers.len(),
                    asked.len()
                );
                return (response, asked);
            }
        }
        unreachable!("the attempts end at the last")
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

#[tokio::test]
async fn options_are_asked_for_and_the_edit_is_sent_as_a_refactoring() {
    for (file, language) in [("A.java", "java"), ("A.kt", "kotlin")] {
        let mut session = open(file, language, capabilities(true, true)).await;
        let action = session.action("Change header");
        assert!(action.get("edit").is_none(), "{action}");
        assert!(action.get("data").is_none(), "{action}");

        let (ran, asked) = session
            .run(
                "Change header",
                &[
                    ("window/showMessageRequest", json!({"title": "final"})),
                    ("vlie/inputRequest", json!("Fresh")),
                    ("workspace/applyEdit", json!({"applied": true})),
                ],
            )
            .await;
        assert_eq!(asked[0]["actions"][0]["title"], "public", "{}", asked[0]);
        assert_eq!(asked[0]["actions"][1]["title"], "final", "{}", asked[0]);
        assert_eq!(
            asked[1],
            json!({"title": "Change header", "key": "name", "label": "New name",
                   "kind": "text", "default": "Renamed"}),
        );
        let applied = &asked[2];
        assert_eq!(applied["metadata"]["isRefactoring"], true, "{applied}");
        let document = &applied["edit"]["documentChanges"][0];
        assert_eq!(document["textDocument"]["uri"], session.uri, "{applied}");
        // An answer the user gave is plain text, not a placeholder.
        assert_eq!(
            document["edits"][0]["newText"], "final class Fresh",
            "{applied}"
        );
        assert_eq!(ran["result"], Value::Null, "{ran}");
    }
}

#[tokio::test]
async fn an_unsuitable_answer_fails_the_command_without_an_edit() {
    let mut session = open("A.java", "java", capabilities(true, false)).await;
    let (ran, _) = session
        .run(
            "Change header",
            &[
                ("window/showMessageRequest", json!({"title": "public"})),
                ("vlie/inputRequest", json!("1x")),
            ],
        )
        .await;
    let message = ran["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("'1x' is not a valid identifier"), "{ran}");
}

#[tokio::test]
async fn a_dismissed_question_sends_no_edit() {
    let mut session = open("A.java", "java", capabilities(true, false)).await;
    let (ran, _) = session
        .run(
            "Change header",
            &[("window/showMessageRequest", Value::Null)],
        )
        .await;
    assert_eq!(ran["result"], Value::Null, "{ran}");
}

#[tokio::test]
async fn without_the_input_request_a_default_is_a_placeholder() {
    for snippets in [true, false] {
        let mut session = open("A.java", "java", capabilities(false, snippets)).await;
        let (ran, asked) = session
            .run(
                "Change header",
                &[
                    ("window/showMessageRequest", json!({"title": "public"})),
                    ("workspace/applyEdit", json!({"applied": true})),
                ],
            )
            .await;
        assert_eq!(ran["result"], Value::Null, "{ran}");
        let applied = &asked[1];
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
    let (ran, _) = session.run("Name header", &[]).await;
    assert_eq!(ran["result"], Value::Null, "{ran}");
    // The server shows other notices too, such as of an unsynced build.
    loop {
        let told = session.client.notification("window/showMessage").await;
        let message = told["params"]["message"].as_str().unwrap_or_default();
        if message.starts_with("Name header needs a value for 'New name'") {
            break;
        }
    }
}

#[tokio::test]
async fn linked_and_repeated_placeholders_are_numbered_and_escaped() {
    let mut session = open("A.java", "java", capabilities(false, true)).await;
    let (ran, asked) = session
        .run(
            "Document header",
            &[
                ("window/showMessageRequest", json!({"title": "public"})),
                ("workspace/applyEdit", json!({"applied": true})),
            ],
        )
        .await;
    assert_eq!(ran["result"], Value::Null, "{ran}");
    let applied = &asked[1];
    let edit = &applied["edit"]["documentChanges"][0]["edits"][0];
    assert_eq!(
        edit["snippet"]["value"], r"public class ${1:Renamed} /* ${2:\$x\}\\} ${1:Renamed} \$ */",
        "{applied}"
    );
}

/// A provider of a kind the default registry has none of.
struct Mover;

impl CodeActionProvider for Mover {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Move
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        "mover".into()
    }
}

/// The advertised kinds, their documentation and the command that explains
/// one come from the registry the session serves.
#[tokio::test]
async fn the_advertised_kinds_are_the_session_registrys() {
    static MOVER: &[&dyn CodeActionProvider] = &[&Mover];
    let (mut client, _server) = start_configured(None, |state| {
        state.set_code_action_registry(CodeActionRegistry::new(MOVER));
    });
    let mut declared = capabilities(true, true);
    declared["textDocument"]["codeAction"]["documentationSupport"] = json!(true);
    let initialized = client
        .request(
            1,
            "initialize",
            json!({"processId": null, "capabilities": declared}),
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

async fn open_default(text: &str, line: u32, character: u32, capabilities: Value) -> Session {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("Calc.java");
    std::fs::write(&path, text).unwrap();
    let uri = vlie_lsp::uri::from_path(&path).0;
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start_configured(None, |_| {});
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
            json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": text}}),
        )
        .await;
    let start = json!({"line": line, "character": character});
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

#[tokio::test]
async fn change_signature_asks_declared_options_and_sends_workspace_edit() {
    let text = "class Calc {\n    int add(int a, int b) { return a + b; }\n    int use() { return add(1, 2); }\n}\n";
    let mut session = open_default(text, 1, 8, capabilities(true, false)).await;
    let action = session.action("Change signature of 'add'");
    assert!(action.get("edit").is_none(), "{action}");
    assert!(action.get("data").is_none(), "{action}");

    let (ran, asked) = session
        .run(
            "Change signature of 'add'",
            &[
                ("vlie/inputRequest", json!("sum")),
                ("vlie/inputRequest", json!("int")),
                ("window/showMessageRequest", json!({"title": "public"})),
                (
                    "vlie/inputRequest",
                    json!("#1 int b, #0 int a, int bonus = 10"),
                ),
                ("vlie/inputRequest", json!("")),
                ("window/showMessageRequest", json!({"title": "false"})),
                ("window/showMessageRequest", json!({"title": "true"})),
                ("workspace/applyEdit", json!({"applied": true})),
            ],
        )
        .await;

    assert_eq!(asked[0]["key"], "name");
    assert_eq!(asked[0]["default"], "add");
    assert_eq!(asked[1]["key"], "return_type");
    assert_eq!(asked[1]["default"], "int");
    assert_eq!(asked[2]["actions"][0]["title"], "package");
    assert_eq!(asked[3]["key"], "parameters");
    assert_eq!(asked[3]["default"], "#0 int a, #1 int b");
    assert_eq!(asked[4]["key"], "throws");
    assert_eq!(asked[4]["default"], "");
    assert_eq!(asked[5]["actions"][0]["title"], "false");
    assert_eq!(asked[6]["actions"][0]["title"], "true");

    let applied = &asked[7];
    assert_eq!(applied["metadata"]["isRefactoring"], true, "{applied}");
    let changes = applied["edit"]["documentChanges"]
        .as_array()
        .expect("documentChanges");
    assert_eq!(changes.len(), 1, "{applied}");
    assert_eq!(changes[0]["textDocument"]["uri"], session.uri, "{applied}");
    let edits_json = changes[0]["edits"].to_string();
    assert!(edits_json.contains("sum"), "{edits_json}");
    assert!(edits_json.contains("public"), "{edits_json}");
    assert!(
        edits_json.contains("int b, int a, int bonus"),
        "{edits_json}"
    );
    assert!(edits_json.contains("2, 1, 10"), "{edits_json}");
    assert_eq!(ran["result"], Value::Null, "{ran}");
}

#[tokio::test]
async fn change_signature_is_not_offered_without_the_input_request_capability() {
    let text = "class Calc {\n    int add(int a, int b) { return a + b; }\n    int use() { return add(1, 2); }\n}\n";
    let session = open_default(text, 1, 8, capabilities(false, true)).await;
    assert!(
        !session
            .actions
            .iter()
            .any(|a| a["title"] == "Change signature of 'add'"),
        "change-signature must not be offered without vlieInputRequest: {:?}",
        session.actions
    );
}

#[tokio::test]
async fn change_signature_is_not_offered_on_java_call_to_kotlin_function() {
    let kt_text = "open class K {\n    fun foo(a: Int): Int = a\n}\n";
    let java_text = "class A {\n    int run(K k) { return k.foo(1); }\n}\n";
    for takes_input in [true, false] {
        let workspace = tempfile::tempdir().unwrap();
        let kt_path = workspace.path().join("K.kt");
        let java_path = workspace.path().join("A.java");
        std::fs::write(&kt_path, kt_text).unwrap();
        std::fs::write(&java_path, java_text).unwrap();
        let kt_uri = vlie_lsp::uri::from_path(&kt_path).0;
        let java_uri = vlie_lsp::uri::from_path(&java_path).0;
        let root = vlie_lsp::uri::from_path(workspace.path());
        let (mut client, _server) = start_configured(None, |_| {});
        client
            .request(
                1,
                "initialize",
                json!({"processId": null, "rootUri": root.0, "capabilities": capabilities(takes_input, false)}),
            )
            .await;
        client.notify("initialized", json!({})).await;
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": kt_uri, "languageId": "kotlin", "version": 1, "text": kt_text}}),
            )
            .await;
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": java_uri, "languageId": "java", "version": 1, "text": java_text}}),
            )
            .await;
        let start = json!({"line": 1, "character": 28});
        let listed = client
            .request(
                2,
                "textDocument/codeAction",
                json!({
                    "textDocument": {"uri": java_uri},
                    "range": {"start": start, "end": start},
                    "context": {"diagnostics": [], "only": ["refactor"]},
                }),
            )
            .await;
        let actions = listed["result"].as_array().cloned().unwrap_or_default();
        assert!(
            !actions
                .iter()
                .any(|a| a["title"] == "Change signature of 'foo'"),
            "change-signature must not be offered for Kotlin function called from Java (takes_input={takes_input}): {actions:?}"
        );
    }
}
