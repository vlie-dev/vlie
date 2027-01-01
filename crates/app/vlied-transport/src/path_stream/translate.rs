// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Translate paths at the confined LSP session boundary.

use std::io;
use std::path::Path;

use serde_json::Value;
use vlie_sync_dispatch::path_map::SessionPaths;

use super::{Direction, invalid};

/// Apply the session path map to a complete LSP message.
pub(super) fn translate_message(
    message: &mut Value,
    paths: &SessionPaths,
    direction: Direction,
) -> io::Result<()> {
    let workspace = matches!(direction, Direction::Incoming)
        && matches!(
            message.get("method").and_then(Value::as_str),
            Some("initialize" | "workspace/didChangeWorkspaceFolders")
        );
    if matches!(direction, Direction::Incoming)
        && message.get("method").and_then(Value::as_str) == Some("initialize")
    {
        // A container's process ID belongs to its own process namespace. The daemon monitors
        // the connection and closes the worker when the proxy leaves.
        if let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) {
            params.insert("processId".into(), Value::Null);
        }
    }
    translate_value(message, paths, direction, workspace, None)
}

/// A file URI is meaningful in a known URI field even if malformed. In
/// other values (including custom extensions), an absolute URI-shaped
/// string is a path candidate; ordinary text such as `File: example.java`
/// must not be mistaken for a path.
fn file_reference(text: &str, required_uri: bool) -> bool {
    vlie_lsp_protocol::uri::is_file_uri(text)
        && (required_uri
            || text
                .split_once(':')
                .is_some_and(|(_, rest)| rest.starts_with('/')))
}

fn translate_value(
    value: &mut Value,
    paths: &SessionPaths,
    direction: Direction,
    workspace: bool,
    field: Option<&str>,
) -> io::Result<()> {
    // These fields contain source or prose, including structured markup.
    if matches!(
        field,
        Some("text" | "newText" | "insertText" | "message" | "documentation" | "detail")
    ) {
        return Ok(());
    }
    match value {
        Value::String(text) => {
            // These scalar fields are text or opaque identities, even if a
            // client chose a string that looks like a URI. A structured
            // label or command can still carry a location or arguments.
            if matches!(
                field,
                Some(
                    "title"
                        | "name"
                        | "label"
                        | "description"
                        | "tooltip"
                        | "id"
                        | "token"
                        | "workDoneToken"
                        | "partialResultToken"
                        | "resultId"
                        | "previousResultId"
                        | "annotationId"
                        | "method"
                        | "command"
                        | "source"
                        | "kind"
                        | "code"
                        | "languageId"
                        | "identifier"
                        | "sortText"
                        | "filterText"
                        | "version"
                )
            ) {
                return Ok(());
            }
            let required_uri = matches!(
                field,
                Some(
                    "uri"
                        | "rootUri"
                        | "targetUri"
                        | "scopeUri"
                        | "oldUri"
                        | "newUri"
                        | "document"
                        | "href"
                        | "target"
                        | "baseUri"
                )
            );
            if file_reference(text, required_uri) {
                *text = translate_uri(text, paths, direction, workspace)?;
            }
        }
        Value::Array(values) => {
            for value in values {
                translate_value(value, paths, direction, workspace, field)?;
            }
        }
        Value::Object(object) => {
            let uri_keys = matches!(field, Some("changes" | "relatedDocuments"));
            // The string value of a markup or label part is display text.
            // Other structured fields in a label can name file locations.
            let text_value = field == Some("label")
                || matches!(
                    object.get("kind").and_then(Value::as_str),
                    Some("markdown" | "plaintext")
                );
            let previous = std::mem::take(object);
            for (key, mut value) in previous {
                let key = if field != Some("changeAnnotations") && file_reference(&key, uri_keys) {
                    translate_uri(&key, paths, direction, workspace)?
                } else {
                    key
                };
                if key == "rootPath" && workspace {
                    if let Some(path) = value.as_str() {
                        let path = paths.client_target(Path::new(path))?;
                        paths.check_workspace(&path)?;
                        value = Value::String(path.to_string_lossy().into_owned());
                    }
                } else if !(text_value && key == "value" && value.is_string()) {
                    translate_value(&mut value, paths, direction, workspace, Some(&key))?;
                }
                if object.insert(key, value).is_some() {
                    return Err(invalid("path mapping produced duplicate LSP object keys"));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn translate_uri(
    uri: &str,
    paths: &SessionPaths,
    direction: Direction,
    workspace: bool,
) -> io::Result<String> {
    let uri = uri.into();
    let path = match direction {
        Direction::Incoming => vlie_lsp_protocol::uri::to_client_path(&uri),
        Direction::Outgoing => vlie_lsp_protocol::uri::to_path(&uri),
    }
    .ok_or_else(|| invalid("invalid file URI"))?;
    let translated = match direction {
        Direction::Incoming => {
            let target = paths.client_target(&path)?;
            if workspace {
                paths.check_workspace(&target)?;
            }
            target
        }
        Direction::Outgoing => {
            paths.check_target(&path)?;
            paths.map().to_client(&path)?
        }
    };
    Ok(vlie_lsp_protocol::uri::from_path(&translated).0)
}
