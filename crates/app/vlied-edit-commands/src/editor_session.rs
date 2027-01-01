// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unsaved editor buffers across processes (`REQ-0650`): the query a writer
//! on disk puts to the daemon, and the registration through which a language
//! server in a worker answers for its own buffers (`SPC-0755`).

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak, mpsc};
use std::time::Duration;

use rustc_hash::FxHashMap;
use vlie::daemon::{
    CALL_ID, CONTROL_METHOD, Control, ControlReply, OverlayAnswer, OverlayQuery, from_payload,
    to_payload,
};
use vlie_ipc::{Channel, Endpoint, Message};
use vlie_lsp_session::session::WorkspaceActor;
use vlie_vfs::Vfs;
use vlie_workspace_writes::write::UnsavedBuffer;

/// How long a writer waits for the daemon, which gives each of its sessions
/// less than this to answer.
const QUERY_PATIENCE: Duration = Duration::from_secs(30);

/// How long a worker waits for the daemon to take its registration before it
/// serves its editor regardless.
const REGISTRATION_PATIENCE: Duration = Duration::from_secs(10);

#[cfg(feature = "test-utils")]
thread_local! {
    pub static PATH_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The buffers of `held` whose file is one of `paths`, each named as `paths`
/// names it, with its session.
#[must_use]
pub fn among(
    held: impl IntoIterator<Item = UnsavedBuffer>,
    paths: &[OsString],
) -> Vec<(OsString, String)> {
    let mut held = held.into_iter().peekable();
    if held.peek().is_none() {
        return Vec::new();
    }
    let mut asked = FxHashMap::default();
    for path in paths {
        // The first spelling of a physical path is the one the caller sees.
        asked
            .entry(Vfs::canonical_path(path.as_ref()))
            .or_insert(path);
    }
    held.filter_map(|buffer| {
        #[cfg(feature = "test-utils")]
        PATH_LOOKUPS.with(|count| count.set(count.get() + 1));
        let path = asked.get(&buffer.path)?;
        Some(((*path).clone(), buffer.session))
    })
    .collect()
}

/// Which of `paths` an editor session of the daemon at `endpoint` holds with
/// unsaved changes. With no daemon there, no session holds any.
///
/// # Errors
/// Returns an error if a daemon serves the endpoint but doesn't answer, or if
/// one of its sessions can't be asked.
pub fn unsaved_buffers(endpoint: &Endpoint, paths: &[PathBuf]) -> io::Result<Vec<UnsavedBuffer>> {
    let paths = paths
        .iter()
        .map(|path| std::path::absolute(path).map(PathBuf::into_os_string))
        .collect::<io::Result<Vec<_>>>()?;
    ask(endpoint, paths, QUERY_PATIENCE)
}

pub fn ask(
    endpoint: &Endpoint,
    paths: Vec<OsString>,
    patience: Duration,
) -> io::Result<Vec<UnsavedBuffer>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let reply = runtime.block_on(async {
        tokio::time::timeout(patience, query(endpoint, paths))
            .await
            .map_err(|_| io::Error::other("the daemon did not answer in time"))?
    })?;
    match reply {
        None => Ok(Vec::new()),
        Some(ControlReply::UnsavedOverlays(found)) => Ok(found
            .into_iter()
            .map(|(path, session)| UnsavedBuffer {
                path: path.into(),
                session,
            })
            .collect()),
        Some(ControlReply::Error(error)) => Err(io::Error::other(error)),
        Some(_) => Err(io::Error::other("the daemon gave an unexpected answer")),
    }
}

/// The daemon's reply, or `None` when no daemon serves the endpoint.
async fn query(endpoint: &Endpoint, paths: Vec<OsString>) -> io::Result<Option<ControlReply>> {
    let mut channel = match endpoint.connect().await {
        Ok(channel) => channel,
        Err(error) if error.is_unserved() => return Ok(None),
        Err(error) => return Err(io::Error::other(error)),
    };
    request(&mut channel, &Control::UnsavedOverlays { paths }).await?;
    match channel.receive().await.map_err(io::Error::other)? {
        Some(Message::Response { payload, .. }) => {
            from_payload(&payload).map(Some).map_err(io::Error::other)
        }
        _ => Err(io::Error::other("the daemon did not answer the request")),
    }
}

async fn request(channel: &mut Channel, control: &Control) -> io::Result<()> {
    channel
        .send(&Message::Request {
            id: CALL_ID,
            method: CONTROL_METHOD.to_owned(),
            payload: to_payload(control).map_err(io::Error::other)?,
        })
        .await
        .map_err(io::Error::other)
}

/// Serve this worker's editor on stdin and stdout, registered with the daemon
/// `process` so that writers on disk see its unsaved buffers. The daemon takes
/// the registration before the first message is read.
///
/// # Errors
/// Returns an error when the language server's transport fails.
pub fn serve_worker(process: u32) -> Result<i32, vlie_lsp::ServerError> {
    let writer: Arc<OnceLock<Weak<WorkspaceActor>>> = Arc::default();
    if let Err(error) = register(process, Arc::clone(&writer)) {
        tracing::warn!(%error, "writes won't see this editor's unsaved files");
    }
    vlie_lsp::serve_stdio_observed(|actor| {
        // Set once: this process serves one session.
        let _ = writer.set(Arc::downgrade(actor));
    })
}

/// Register with the daemon on a thread of its own, which answers queries for
/// as long as this process lives.
fn register(process: u32, writer: Arc<OnceLock<Weak<WorkspaceActor>>>) -> io::Result<()> {
    let endpoint = vlie::daemon::endpoint()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (registered, registration) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("vlie-overlays".to_owned())
        .spawn(move || {
            runtime.block_on(async {
                match open(&endpoint, process).await {
                    Ok(channel) => {
                        let _ = registered.send(Ok(()));
                        if let Err(error) = answer(channel, &writer).await {
                            tracing::warn!(%error, "the daemon lost this editor's registration");
                        }
                    }
                    Err(error) => drop(registered.send(Err(error))),
                }
            });
        })?;
    registration
        .recv_timeout(REGISTRATION_PATIENCE)
        .map_err(io::Error::other)?
}

async fn open(endpoint: &Endpoint, process: u32) -> io::Result<Channel> {
    let mut channel = endpoint.connect().await.map_err(io::Error::other)?;
    request(&mut channel, &Control::EditorSession { process }).await?;
    match channel.receive().await.map_err(io::Error::other)? {
        Some(Message::Progress { .. }) => Ok(channel),
        _ => Err(io::Error::other("the daemon refused the registration")),
    }
}

async fn answer(mut channel: Channel, writer: &OnceLock<Weak<WorkspaceActor>>) -> io::Result<()> {
    while let Some(message) = channel.receive().await.map_err(io::Error::other)? {
        let Message::Progress { id, payload } = message else {
            break;
        };
        // The daemon looks whether this process is still there.
        if payload.is_empty() {
            continue;
        }
        let held = || {
            writer
                .get()
                .and_then(Weak::upgrade)
                .map_or_else(Vec::new, |writer| writer.unsaved_overlays())
        };
        let answered = from_payload::<OverlayQuery>(&payload).and_then(|query| {
            to_payload(&OverlayAnswer {
                number: query.number,
                held: among(held(), &query.paths),
            })
        });
        // A query this process can't answer must not end the registration,
        // which would pass for an editor that left. An empty answer can't be
        // read, so it refuses the write.
        let sent = match answered {
            Ok(payload) => channel.send(&Message::Progress { id, payload }).await,
            Err(error) => {
                tracing::warn!(%error, "cannot answer for this editor's unsaved files");
                Err(vlie_ipc::Error::Closed)
            }
        };
        if sent.is_err() {
            channel
                .send(&Message::Progress {
                    id,
                    payload: Vec::new(),
                })
                .await
                .map_err(io::Error::other)?;
        }
    }
    Ok(())
}
