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
) -> Result<Vec<(PathBuf, vlie_lsp::session::TextSource)>, String> {
    let Some(process) = process else {
        return Ok(Vec::new());
    };
    let endpoint = vlie::daemon::endpoint().map_err(|error| error.to_string())?;
    buffer_paths(&endpoint, process, root)
}

fn buffer_paths(
    endpoint: &Endpoint,
    process: u32,
    root: &Path,
) -> Result<Vec<(PathBuf, vlie_lsp::session::TextSource)>, String> {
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
                vlie_lsp::session::TextSource::Disk,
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

fn editor_buffers(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_workers_have_no_daemon_buffers() {
        let root = Path::new("missing-workspace");
        assert!(worker_text_sources(None, root).unwrap().is_empty());
        assert!(worker_editor_buffers(None, root).unwrap().is_empty());
    }

    fn with_reply<T>(reply: Option<ControlReply>, call: impl FnOnce(&Endpoint) -> T) -> T {
        #[cfg(unix)]
        let dir = {
            use std::os::unix::fs::PermissionsExt as _;
            tempfile::Builder::new()
                .permissions(std::fs::Permissions::from_mode(0o700))
                .tempdir_in(Path::new("/tmp").canonicalize().unwrap())
                .unwrap()
        };
        #[cfg(not(unix))]
        let dir = tempfile::tempdir().unwrap();
        let endpoint =
            Endpoint::in_directory("worker-client-test", &dir.path().canonicalize().unwrap())
                .unwrap();
        endpoint.create_run_dir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listener = runtime.block_on(async { endpoint.bind().unwrap() });
        std::thread::scope(|scope| {
            let server = scope.spawn(move || {
                runtime.block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(5), async {
                        let mut channel =
                            listener.accept().await.unwrap().handshake().await.unwrap();
                        let Some(vlie_ipc::Message::Request {
                            id,
                            method,
                            payload,
                        }) = channel.receive().await.unwrap()
                        else {
                            panic!("expected a control request");
                        };
                        assert_eq!(id, vlie::daemon::CALL_ID);
                        assert_eq!(method, vlie::daemon::CONTROL_METHOD);
                        assert!(matches!(
                            vlie::daemon::from_payload::<Control>(&payload).unwrap(),
                            Control::BufferPaths { .. } | Control::EditorBuffers { .. }
                        ));
                        if let Some(reply) = reply {
                            channel
                                .send(&vlie_ipc::Message::Response {
                                    id,
                                    payload: vlie::daemon::to_payload(&reply).unwrap(),
                                })
                                .await
                                .unwrap();
                        }
                    })
                    .await
                    .unwrap();
                    listener.close().unwrap();
                });
            });
            let result = call(&endpoint);
            server.join().unwrap();
            result
        })
    }

    #[test]
    fn worker_buffer_requests_distinguish_success_refusal_and_unexpected_replies() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap().join("A.java");
        let sources = with_reply(
            Some(ControlReply::BufferPaths(vec![
                path.clone().into_os_string(),
            ])),
            |endpoint| buffer_paths(endpoint, 1, root.path()),
        )
        .unwrap();
        assert_eq!(
            sources,
            [(PathBuf::from("A.java"), vlie_lsp::session::TextSource::Disk)]
        );
        let buffers = with_reply(
            Some(ControlReply::EditorBuffers(vec![(
                path.clone().into_os_string(),
                "class A {}".into(),
            )])),
            |endpoint| editor_buffers(endpoint, 1, root.path()),
        )
        .unwrap();
        assert_eq!(buffers, [(path, Arc::<str>::from("class A {}"))]);
        let error = with_reply(Some(ControlReply::Done), |endpoint| {
            buffer_paths(endpoint, 1, root.path())
        })
        .unwrap_err();
        assert_eq!(error, "invalid buffer provenance response");
        let error = with_reply(Some(ControlReply::Done), |endpoint| {
            editor_buffers(endpoint, 1, root.path())
        })
        .unwrap_err();
        assert_eq!(error, "invalid editor buffer response");
        let error = with_reply(Some(ControlReply::Error("refused".into())), |endpoint| {
            editor_buffers(endpoint, 1, root.path())
        })
        .unwrap_err();
        assert_eq!(error, "refused");
        let error =
            with_reply(None, |endpoint| buffer_paths(endpoint, 1, root.path())).unwrap_err();
        assert!(error.contains("did not answer"), "{error}");
    }
}
