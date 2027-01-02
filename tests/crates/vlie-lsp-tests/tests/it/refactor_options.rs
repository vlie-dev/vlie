// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
use parking_lot::Mutex;
use rowan::TextRange;
use salsa::{Database, Durability};
use serde_json::{Value, json};
use smol_str::SmolStr;
use tokio::sync::oneshot;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use vlie_core::{ContentHash, Language};
use vlie_ide_code_actions::code_actions::CodeActionRegistry;
use vlie_ide_edit::code_action_api::{
    Answers, CodeActionData, CodeActionKind, CodeActionProvider, OptionKind, RefactoringOption,
    check_identifier,
};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};
use vlie_lsp::refactor_options::{
    AnswersReady, InputKind, InputParams, REFACTOR_WITH_OPTIONS, declared, register, run,
};
use vlie_lsp::resolve::{ResolveData, ResolveItem};
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_salsa::{AvailabilityLevel, SourceFile, VlieDatabase};

struct PauseOnce;

static PAUSE_ONCE: &[&dyn CodeActionProvider] = &[&PauseOnce];
static OPTION_RUNS: AtomicUsize = AtomicUsize::new(0);
static COMPUTE_RUNS: AtomicUsize = AtomicUsize::new(0);
static OPTION_ENTERED: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);
static COMPUTE_ENTERED: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);

fn pause_until_cancelled(db: &VlieDatabase, entered: &Mutex<Option<oneshot::Sender<()>>>) {
    if let Some(tx) = entered.lock().take() {
        let _ = tx.send(());
    }
    loop {
        db.unwind_if_revision_cancelled();
        std::thread::sleep(Duration::from_millis(1));
    }
}

impl CodeActionProvider for PauseOnce {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        "pause_once".into()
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
        vec![(
            "Change header".to_owned(),
            CodeActionData::Refactoring {
                action: "pause_once".into(),
                kind: CodeActionKind::Rewrite,
                start: start as u32,
                end: (start + "class Old".len()) as u32,
                options: Answers::new(),
            },
        )]
    }

    fn options(
        &self,
        db: &VlieDatabase,
        _: SourceFile,
        data: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        let CodeActionData::Refactoring { .. } = data else {
            return Vec::new();
        };
        if OPTION_RUNS.fetch_add(1, Ordering::SeqCst) == 0 {
            pause_until_cancelled(db, &OPTION_ENTERED);
        }
        vec![RefactoringOption {
            key: "name".into(),
            label: "New name".to_owned(),
            kind: OptionKind::Text,
            default: Some("Renamed".into()),
        }]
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
        if COMPUTE_RUNS.fetch_add(1, Ordering::SeqCst) == 0 {
            pause_until_cancelled(db, &COMPUTE_ENTERED);
        }
        let name = options.get("name")?;
        let range = TextRange::new((*start).into(), (*end).into());
        let mut transaction = RefactoringTransaction::new("Change header");
        Some(
            transaction
                .edit(db, file.file_id(db), range, format!("class {name}"))
                .and_then(|()| transaction.validate(db)),
        )
    }
}

/// An internal change (such as background usage collection finishing)
/// that cancels the snapshot during option lookup or post-answer edit
/// computation must rerun cleanly instead of failing with
/// `ContentModified` and discarding the user's answers.
#[tokio::test(flavor = "multi_thread")]
async fn internal_change_reruns_option_lookup_and_edit_computation() {
    struct Setup {
        path: PathBuf,
        text: String,
        done: oneshot::Sender<()>,
    }
    struct StartDeclared {
        data: ResolveData,
        answer: oneshot::Sender<Result<Vec<RefactoringOption>, ResponseError>>,
    }
    struct InternalChange;

    OPTION_RUNS.store(0, Ordering::SeqCst);
    COMPUTE_RUNS.store(0, Ordering::SeqCst);
    let (opt_tx, opt_rx) = oneshot::channel();
    let (cmp_tx, cmp_rx) = oneshot::channel();
    *OPTION_ENTERED.lock() = Some(opt_tx);
    *COMPUTE_ENTERED.lock() = Some(cmp_tx);

    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (session, client) = vlie_lsp::transport::Session::new(|client| {
        let filter = client.filter().clone();
        let mut router = Router::new(ServerState::new(client), filter);
        vlie_lsp::executor::register(&mut router);
        register(&mut router);
        router
            .event::<Setup>(|state, Setup { path, text, done }| {
                state.set_code_action_registry(CodeActionRegistry::new(PAUSE_ONCE));
                state
                    .workspace
                    .db
                    .set_availability(AvailabilityLevel::FullSemantic);
                state.did_open(DidOpenTextDocumentParams {
                    text_document: TextDocumentItem {
                        uri: vlie_lsp::uri::from_path(&path),
                        language_id: LanguageKind::Java,
                        version: 1,
                        text,
                    },
                });
                let _ = done.send(());
                ControlFlow::Continue(())
            })
            .event::<StartDeclared>(|state, StartDeclared { data, answer }| {
                let fut = declared(state, data).expect("command available");
                tokio::spawn(async move {
                    let _ = answer.send(fut.await);
                });
                ControlFlow::Continue(())
            })
            .event::<InternalChange>(|state, InternalChange| {
                state.internal_change();
                state.workspace.db.synthetic_write(Durability::LOW);
                ControlFlow::Continue(())
            });
        router
    });
    let loop_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });

    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("A.java");
    let text = "class Old {}\n".to_owned();
    let uri = vlie_lsp::uri::from_path(&path);
    let (setup_tx, setup_rx) = oneshot::channel();
    client
        .emit(Setup {
            path,
            text: text.clone(),
            done: setup_tx,
        })
        .unwrap();
    setup_rx.await.unwrap();

    let data = ResolveData::new(
        &uri,
        &ContentHash::of(&text),
        ResolveItem::Action {
            title: "Change header".to_owned(),
            code_action: CodeActionData::Refactoring {
                action: "pause_once".into(),
                kind: CodeActionKind::Rewrite,
                start: 0,
                end: "class Old".len() as u32,
                options: Answers::new(),
            },
            anchor: None,
        },
    );

    let patience = Duration::from_secs(120);

    // 1. Internal change during option lookup (`declared`) reruns cleanly.
    let (decl_tx, decl_rx) = oneshot::channel();
    client
        .emit(StartDeclared {
            data: data.clone(),
            answer: decl_tx,
        })
        .unwrap();
    tokio::time::timeout(patience, opt_rx)
        .await
        .expect("options lookup entered")
        .unwrap();
    client.emit(InternalChange).unwrap();
    let options = tokio::time::timeout(patience, decl_rx)
        .await
        .expect("options lookup finished")
        .unwrap()
        .expect("options lookup reran after internal change");
    assert_eq!(options.len(), 1);
    assert_eq!(OPTION_RUNS.load(Ordering::SeqCst), 2);

    // 2. Internal change during post-answer edit computation (`AnswersReady`) reruns cleanly.
    let mut answered = data;
    if let ResolveItem::Action { code_action, .. } = &mut answered.item {
        let mut answers = Answers::new();
        answers.insert("name".into(), "Fresh".into());
        code_action.set_answers(answers);
    }
    let (computed_tx, computed_rx) = oneshot::channel();
    client
        .emit(AnswersReady {
            data: answered,
            defaulted: Vec::new(),
            computed: computed_tx,
        })
        .unwrap();
    let computed = tokio::time::timeout(patience, computed_rx)
        .await
        .expect("answers ready handled")
        .unwrap()
        .expect("edit computation started");
    let edit_task = tokio::spawn(computed);
    tokio::time::timeout(patience, cmp_rx)
        .await
        .expect("edit computation entered")
        .unwrap();
    client.emit(InternalChange).unwrap();
    let _edit = tokio::time::timeout(patience, edit_task)
        .await
        .expect("edit computation finished")
        .unwrap()
        .expect("edit computation reran after internal change");
    assert_eq!(COMPUTE_RUNS.load(Ordering::SeqCst), 2);

    drop(client_io);
    drop(client);
    let _ = loop_task.await;
}

struct MultiKind;

static MULTI_KIND: &[&dyn CodeActionProvider] = &[&MultiKind];

impl CodeActionProvider for MultiKind {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        "multi_kind".into()
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        let content = file.content(db);
        let Some(start) = content.find("class Seed") else {
            return Vec::new();
        };
        let end = start + "class Seed".len();
        let start_u32 = u32::try_from(start).unwrap();
        let end_u32 = u32::try_from(end).unwrap();
        let target = TextRange::new(start_u32.into(), end_u32.into());
        if target.intersect(range).is_none() && range != TextRange::empty(target.start()) {
            return Vec::new();
        }
        vec![(
            "Configure class".to_owned(),
            CodeActionData::Refactoring {
                action: "multi_kind".into(),
                kind: CodeActionKind::Rewrite,
                start: start_u32,
                end: end_u32,
                options: Answers::new(),
            },
        )]
    }

    fn options(
        &self,
        _: &VlieDatabase,
        _: SourceFile,
        _: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        let opt = |key: &str, label: &str, kind, default: Option<&str>| RefactoringOption {
            key: key.into(),
            label: label.to_owned(),
            kind,
            default: default.map(Into::into),
        };
        vec![
            opt(
                "vis",
                "Vis",
                OptionKind::Choice(vec!["public".into()]),
                Some("public"),
            ),
            opt("pkg", "Pkg", OptionKind::PackageName, Some("p")),
            opt("ty", "Bound", OptionKind::TypeName, Some("Any")),
            opt("cls", "Class name", OptionKind::ClassName, None),
        ]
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
        let cls = options.get("cls")?;
        let vis = options.get("vis")?;
        Some((|| {
            check_identifier("cls", cls, file.language(db))?;
            let range = TextRange::new((*start).into(), (*end).into());
            let mut tx = RefactoringTransaction::new("Configure class");
            tx.edit(db, file.file_id(db), range, format!("{vis} class {cls}"))?;
            tx.validate(db)
        })())
    }
}

#[tokio::test]
async fn run_and_declared_validate_arguments_availability_capabilities_and_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Guard.java");
    let uri = vlie_lsp::uri::from_path(&path);
    let mut state = vlie_lsp_tests::state::closed_state();
    state.set_code_action_registry(CodeActionRegistry::new(MULTI_KIND));

    // 1. Invalid arguments and non-Action payloads fail with INVALID_PARAMS.
    assert_eq!(
        run(&mut state, &[]).await.unwrap_err().code,
        ErrorCode::INVALID_PARAMS
    );
    let link_payload = ResolveData::new(&uri, &ContentHash::of(""), ResolveItem::DocumentLink)
        .to_value()
        .unwrap();
    assert_eq!(
        run(&mut state, &[link_payload]).await.unwrap_err().code,
        ErrorCode::INVALID_PARAMS
    );

    let action_data = |start: u32, end: u32, text: &str| {
        ResolveData::new(
            &uri,
            &ContentHash::of(text),
            ResolveItem::Action {
                title: "Configure class".to_owned(),
                code_action: CodeActionData::Refactoring {
                    action: "multi_kind".into(),
                    kind: CodeActionKind::Rewrite,
                    start,
                    end,
                    options: Answers::new(),
                },
                anchor: None,
            },
        )
    };

    // 2. Before FullSemantic, `declared` returns None and `run` returns Ok(Null).
    let early = action_data(0, 10, "class Seed {}\n");
    assert!(declared(&mut state, early.clone()).is_none());
    state.client.filter().set_client(json!({
        "workspace": {"applyEdit": true},
        "experimental": {"vlieInputRequest": true},
    }));
    assert_eq!(
        run(&mut state, &[early.to_value().unwrap()]).await.unwrap(),
        Value::Null
    );

    // 3. At FullSemantic, missing document returns INVALID_PARAMS, and unextractable/invalid
    // range where the action is not offered returns CONTENT_MODIFIED.
    state
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    assert_eq!(
        declared(&mut state, early.clone())
            .unwrap()
            .await
            .unwrap_err()
            .code,
        ErrorCode::INVALID_PARAMS
    );

    state.did_open(DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri.clone(),
            language_id: LanguageKind::Java,
            version: 1,
            text: "class Other { int unextractable() { return 1; } }\n".to_owned(),
        },
    });
    let unoffered = action_data(18, 31, "class Seed {}\n");
    assert_eq!(
        declared(&mut state, unoffered)
            .unwrap()
            .await
            .unwrap_err()
            .code,
        ErrorCode::CONTENT_MODIFIED
    );
}

#[tokio::test]
async fn java_change_signature_and_kotlin_options_cover_conflicts_cancels_and_apply() {
    let dir = tempfile::tempdir().unwrap();
    let java_text = "\
package p;
public class Calc {
    public int target(int a, int b) { return a + b; }
    public int clash(int a, int b) { return 0; }
}
";
    let kt_caller = "package p\nfun useCalc(c: Calc): Int = c.target(1, 2)\n";
    let kt_seed = "package p\nclass Seed\n";
    let canonical = vlie_vfs::Vfs::canonical_path(dir.path());
    let java_uri = vlie_lsp::uri::from_path(&canonical.join("Calc.java"));
    let kt_caller_uri = vlie_lsp::uri::from_path(&canonical.join("Caller.kt"));
    let kt_seed_uri = vlie_lsp::uri::from_path(&canonical.join("Seed.kt"));

    // 1. Built-in Java ChangeSignature + Kotlin caller: cancel, conflicting method name,
    // conflicting parameter names, and valid cross-language signature rename.
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (j_uri, kc_uri, root_one) = (java_uri.clone(), kt_caller_uri.clone(), canonical.clone());
    let (session, _client) = vlie_lsp::transport::Session::new(move |client| {
        client.filter().set_client(json!({
            "workspace": {"applyEdit": true},
            "textDocument": {"codeAction": {"codeActionLiteralSupport": {
                "codeActionKind": {"valueSet": ["refactor"]}
            }}},
            "experimental": {"vlieInputRequest": true},
        }));
        let mut router = vlie_lsp::router(client);
        vlie_lsp_tests::state::seed_in_memory_workspace(
            router.state_mut(),
            &root_one,
            &[("Calc.java", java_text), ("Caller.kt", kt_caller)],
            AvailabilityLevel::FullyParsed,
        );
        for (uri, language_id, text) in [
            (j_uri, LanguageKind::Java, java_text),
            (kc_uri, LanguageKind::from("kotlin"), kt_caller),
        ] {
            router.state_mut().did_open(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri,
                    language_id,
                    version: 1,
                    text: text.to_owned(),
                },
            });
        }
        router
            .state_mut()
            .workspace
            .db
            .set_availability(AvailabilityLevel::FullSemantic);
        router
    });
    let server_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    let mut wire = vlie_lsp_tests::wire::Wire::over(client_io);

    wire.send_request(
        1,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": java_uri},
            "range": {"start": {"line": 2, "character": 16}, "end": {"line": 2, "character": 16}},
            "context": {"diagnostics": [], "only": ["refactor"]},
        }),
    )
    .await;
    let actions = wire.response(1).await["result"].as_array().unwrap().clone();
    let change_sig = actions
        .iter()
        .find(|a| a["command"]["command"] == REFACTOR_WITH_OPTIONS)
        .unwrap();
    let sig_args = change_sig["command"]["arguments"].clone();

    // Helper driving one `vlie.refactorWithOptions` execution and answering prompts.
    async fn run_sig(
        wire: &mut vlie_lsp_tests::wire::Wire,
        id: i64,
        args: Value,
        name_answer: Option<&'static str>,
        params_answer: Option<&'static str>,
    ) -> (Value, Vec<Value>) {
        let mut applied_edits = Vec::new();
        wire.send_request(
            id,
            "workspace/executeCommand",
            json!({"command": REFACTOR_WITH_OPTIONS, "arguments": args}),
        )
        .await;
        let response = loop {
            let msg = wire.next().await;
            if msg.get("id") == Some(&json!(id)) && msg.get("method").is_none() {
                break msg;
            }
            match msg["method"].as_str() {
                Some("vlie/inputRequest") => {
                    let params: InputParams =
                        serde_json::from_value(msg["params"].clone()).unwrap();
                    assert_eq!(params.kind, InputKind::Text);
                    let reply = match params.key.as_str() {
                        "name" => match name_answer {
                            Some("__CANCEL__") => Value::Null,
                            Some(custom) => json!(custom),
                            None => json!(params.default),
                        },
                        "parameters" => {
                            params_answer.map_or_else(|| json!(params.default), |p| json!(p))
                        }
                        _ => json!(params.default.unwrap_or_default()),
                    };
                    wire.send(json!({"jsonrpc": "2.0", "id": msg["id"], "result": reply}))
                        .await;
                }
                Some("window/showMessageRequest") => {
                    let first = msg["params"]["actions"][0].clone();
                    wire.send(json!({"jsonrpc": "2.0", "id": msg["id"], "result": first}))
                        .await;
                }
                Some("workspace/applyEdit") => {
                    applied_edits.push(msg["params"]["edit"].clone());
                    wire.send(json!({
                        "jsonrpc": "2.0",
                        "id": msg["id"],
                        "result": {"applied": true}
                    }))
                    .await;
                }
                _ => {}
            }
        };
        (response, applied_edits)
    }

    // User cancels prompt -> null result and no edit applied.
    let (cancelled, edits) =
        run_sig(&mut wire, 2, sig_args.clone(), Some("__CANCEL__"), None).await;
    assert!(cancelled["result"].is_null() && edits.is_empty());

    // Conflicting method name `clash` -> refused with REQUEST_FAILED.
    let (clash_err, edits) = run_sig(&mut wire, 3, sig_args.clone(), Some("clash"), None).await;
    assert_eq!(
        clash_err["error"]["code"],
        json!(ErrorCode::REQUEST_FAILED.0)
    );
    assert!(edits.is_empty());

    // Conflicting duplicate parameter names -> refused with REQUEST_FAILED.
    let (param_err, edits) = run_sig(
        &mut wire,
        4,
        sig_args.clone(),
        None,
        Some("int dup, int dup"),
    )
    .await;
    assert_eq!(
        param_err["error"]["code"],
        json!(ErrorCode::REQUEST_FAILED.0)
    );
    assert!(edits.is_empty());

    // Valid rename `computeSum` updates both Java declaration and Kotlin call site.
    let (ok_resp, edits) = run_sig(&mut wire, 5, sig_args, Some("computeSum"), None).await;
    assert!(ok_resp.get("error").is_none(), "{ok_resp}");
    assert_eq!(edits.len(), 1);
    let changes = edits[0]["changes"].as_object().unwrap();
    assert!(changes.contains_key(&java_uri.0) && changes.contains_key(&kt_caller_uri.0));

    drop(wire);
    let _ = server_task.await;

    // 2. Kotlin option without default on an editor without `vlieInputRequest` reports
    // an error via `window/showMessage` and returns null cleanly.
    let (client_io, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let (seed_open_uri, root_two) = (kt_seed_uri.clone(), canonical);
    let (session, _client) = vlie_lsp::transport::Session::new(move |client| {
        client
            .filter()
            .set_client(json!({"workspace": {"applyEdit": true}}));
        let mut router = vlie_lsp::router(client);
        {
            let state = router.state_mut();
            vlie_lsp_tests::state::seed_in_memory_workspace(
                state,
                &root_two,
                &[("Seed.kt", kt_seed)],
                AvailabilityLevel::FullyParsed,
            );
            state.set_code_action_registry(CodeActionRegistry::new(MULTI_KIND));
        }
        router.state_mut().did_open(DidOpenTextDocumentParams {
            text_document: TextDocumentItem {
                uri: seed_open_uri,
                language_id: LanguageKind::from("kotlin"),
                version: 1,
                text: kt_seed.to_owned(),
            },
        });
        router
            .state_mut()
            .workspace
            .db
            .set_availability(AvailabilityLevel::FullSemantic);
        router
    });
    let server_task = tokio::spawn(async move {
        let _ = session
            .run(
                futures::io::BufReader::new(server_read.compat()),
                server_write.compat_write(),
            )
            .await;
    });
    let mut wire = vlie_lsp_tests::wire::Wire::over(client_io);
    let start = u32::try_from(kt_seed.find("class Seed").unwrap()).unwrap();
    let kt_payload = ResolveData::new(
        &kt_seed_uri,
        &ContentHash::of(kt_seed),
        ResolveItem::Action {
            title: "Configure class".to_owned(),
            code_action: CodeActionData::Refactoring {
                action: "multi_kind".into(),
                kind: CodeActionKind::Rewrite,
                start,
                end: start + 10,
                options: Answers::new(),
            },
            anchor: None,
        },
    )
    .to_value()
    .unwrap();
    wire.send_request(
        10,
        "workspace/executeCommand",
        json!({"command": REFACTOR_WITH_OPTIONS, "arguments": [kt_payload]}),
    )
    .await;
    let unaskable_resp = wire.response(10).await;
    assert!(unaskable_resp["result"].is_null());
    let shown = wire.until(|m| m["method"] == "window/showMessage").await;
    assert_eq!(shown["params"]["type"], 1);
    assert!(
        shown["params"]["message"]
            .as_str()
            .unwrap()
            .contains("Class name")
    );
    drop(wire);
    let _ = server_task.await;
}
