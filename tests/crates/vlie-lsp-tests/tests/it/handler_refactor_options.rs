// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
use parking_lot::Mutex;
use rowan::TextRange;
use salsa::{Database, Durability};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use vlie_core::{ContentHash, Language};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};
use vlie_salsa::{AvailabilityLevel, SourceFile, VlieDatabase};
use {
    vlie_ide_edit::code_action_api::{CodeActionKind, CodeActionData, CodeActionProvider},
    vlie_ide_code_actions::code_actions::CodeActionRegistry,
};

use async_lsp::ResponseError;
use smol_str::SmolStr;
use tokio::sync::oneshot;
use vlie_ide_edit::code_action_api::{Answers, OptionKind, RefactoringOption};
use vlie_lsp::refactor_options::{AnswersReady, declared, register};
use vlie_lsp::resolve::{ResolveData, ResolveItem};
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;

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
