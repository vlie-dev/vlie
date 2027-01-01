// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Requests from an engine worker to the daemon that started it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie::daemon::{Control, ControlReply};
use vlie_ipc::Endpoint;
use vlie_vfs::Vfs;

use crate::relativize;

/// Obtain disk provenance from the daemon that started a worker. Each watch
/// batch asks again so editor opens, edits, saves and closes are reflected.
/// # Errors
/// Returns an error if a worker cannot obtain provenance from its daemon.
pub fn worker_text_sources(
    process: Option<u32>,
    root: &Path,
) -> Result<Vec<(PathBuf, vlie_lsp_protocol::text_source::TextSource)>, String> {
    let Some(process) = process else {
        return Ok(Vec::new());
    };
    let endpoint = vlie::daemon::endpoint().map_err(|error| error.to_string())?;
    buffer_paths(&endpoint, process, root)
}

/// Query the specified daemon for editor-buffer provenance.
pub fn buffer_paths(
    endpoint: &Endpoint,
    process: u32,
    root: &Path,
) -> Result<Vec<(PathBuf, vlie_lsp_protocol::text_source::TextSource)>, String> {
    let root = Vfs::canonical_path(root);
    let request = Control::BufferPaths {
        process,
        root: root.clone().into_os_string(),
    };
    let ControlReply::BufferPaths(paths) = ask_daemon(endpoint, &request)? else {
        return Err("invalid buffer provenance response".to_owned());
    };
    Ok(paths
        .into_iter()
        .map(|path| {
            (
                relativize(Path::new(&path), &root),
                vlie_lsp_protocol::text_source::TextSource::Disk,
            )
        })
        .collect())
}

/// The unsaved editor buffers of the files below `root`, as the daemon that
/// started this worker holds them: none for a process no daemon started.
///
/// # Errors
/// Returns an error if a worker cannot obtain them from its daemon.
pub fn worker_editor_buffers(
    process: Option<u32>,
    root: &Path,
) -> Result<Vec<(PathBuf, Arc<str>)>, String> {
    let Some(process) = process else {
        return Ok(Vec::new());
    };
    let endpoint = vlie::daemon::endpoint().map_err(|error| error.to_string())?;
    editor_buffers(&endpoint, process, root)
}

/// Query the specified daemon for editor text.
pub fn editor_buffers(
    endpoint: &Endpoint,
    process: u32,
    root: &Path,
) -> Result<Vec<(PathBuf, Arc<str>)>, String> {
    let request = Control::EditorBuffers {
        process,
        root: Vfs::canonical_path(root).into_os_string(),
    };
    let ControlReply::EditorBuffers(buffers) = ask_daemon(endpoint, &request)? else {
        return Err("invalid editor buffer response".to_owned());
    };
    Ok(buffers
        .into_iter()
        .map(|(path, text)| (PathBuf::from(path), Arc::from(text)))
        .collect())
}

/// Sends one administration request to the running daemon; a refusal is an
/// error.
fn ask_daemon(endpoint: &Endpoint, request: &Control) -> Result<ControlReply, String> {
    let reply = (|| -> Result<_, Box<dyn std::error::Error>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let mut channel = endpoint.connect().await?;
            channel
                .send(&vlie_ipc::Message::Request {
                    id: vlie::daemon::CALL_ID,
                    method: vlie::daemon::CONTROL_METHOD.to_owned(),
                    payload: vlie::daemon::to_payload(request)?,
                })
                .await?;
            let Some(vlie_ipc::Message::Response {
                id: vlie::daemon::CALL_ID,
                payload,
            }) = channel.receive().await?
            else {
                return Err(std::io::Error::other("the daemon did not answer the request").into());
            };
            Ok(vlie::daemon::from_payload(&payload)?)
        })
    })();
    match reply.map_err(|e| e.to_string())? {
        ControlReply::Error(error) => Err(error),
        reply => Ok(reply),
    }
}
