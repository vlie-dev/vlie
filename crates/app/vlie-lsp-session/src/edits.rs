// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The one conversion of a `RefactoringTransaction` into LSP edits
//! (SPC-0350, ADR-0454).
//!
//! `to_workspace_edit` sends `documentChanges` with each open document's
//! version to a client that declares them, and `changes` otherwise. A file
//! move goes in as a `RenameFile` after the file's text edits, for a client
//! whose resource operations include renames, and is left out for any other,
//! as SPC-0360 says of a class's file. A create or delete the client can't
//! take refuses the edit, because the text edits alone would leave the
//! workspace inconsistent.

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{
    CreateFile, DeleteFile, DocumentChange, Edit, OptionalVersionedTextDocumentIdentifier,
    RenameFile, SnippetTextEdit, StringValue, TextDocumentEdit, TextDocumentIdentifier, TextEdit,
    Uri, WorkspaceEdit,
};
use rowan::TextRange;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_ide_edit::transaction::{FileEdit, RefactoringTransaction};
use vlie_salsa::VlieDatabase;

use crate::convert::Converter;
use crate::position::Encoding;
use crate::uri;
use vlie_lsp_protocol::uri_mapper::UriMapper;

/// What the client takes in a workspace edit, and how to name its files,
/// carried with a request onto another thread.
#[derive(Clone, Debug, Default)]
pub struct EditContext {
    document_changes: bool,
    negotiated: crate::capabilities::Negotiated,
    /// The options whose values the edit leaves as snippet placeholders.
    placeholders: Vec<SmolStr>,
    versions: FxHashMap<FileId, i32>,
    uris: UriMapper,
    encoding: Encoding,
}

impl EditContext {
    /// Builds an edit context from negotiated capabilities, open document
    /// versions, URI mapper, and negotiated position encoding.
    pub fn new(
        negotiated: crate::capabilities::Negotiated,
        versions: FxHashMap<FileId, i32>,
        uris: UriMapper,
        encoding: Encoding,
    ) -> Self {
        EditContext {
            document_changes: negotiated.document_changes,
            negotiated,
            placeholders: Vec::new(),
            versions,
            uris,
            encoding,
        }
    }

    /// Whether the client accepts `documentChanges` edits.
    pub fn uses_document_changes(&self) -> bool {
        self.document_changes
    }

    /// Leave the values of the options `keys` as snippet placeholders, for
    /// a client that takes snippet edits.
    pub fn with_placeholders(mut self, keys: Vec<SmolStr>) -> Self {
        self.placeholders = keys;
        self
    }

    fn takes(&self, operation: &str) -> bool {
        self.negotiated.takes_resource_operation(operation)
    }
}

fn failed(message: impl std::fmt::Display) -> ResponseError {
    ResponseError::new(ErrorCode::REQUEST_FAILED, message)
}

/// Convert a refused transaction to the request error the client can act on.
pub fn transaction_error(error: vlie_ide_edit::transaction::TransactionError) -> ResponseError {
    let code = match error {
        vlie_ide_edit::transaction::TransactionError::StaleContent(_) => {
            ErrorCode::CONTENT_MODIFIED
        }
        _ => ErrorCode::REQUEST_FAILED,
    };
    ResponseError::new(code, error)
}

/// The text edits of one file, converted through the file's current text
/// (ADR-0462).
pub fn text_edits(
    convert: &mut Converter<'_>,
    file_edit: &FileEdit,
) -> Result<Vec<TextEdit>, ResponseError> {
    let (_, text) = convert.file(file_edit.file)?;
    Ok(file_edit
        .edits
        .iter()
        .map(|edit| TextEdit {
            range: text.range(edit.range),
            new_text: edit.new_text.to_string(),
        })
        .collect())
}

type Marks = Vec<(std::ops::Range<usize>, usize)>;

/// `sent`, the LSP form of `edit`, as a snippet edit when it holds a value
/// the client is to leave selected for the user.
fn client_edit(
    mut marks: Marks,
    edit: &vlie_ide_edit::transaction::TextEdit,
    sent: TextEdit,
) -> Edit {
    if marks.is_empty() {
        return Edit::TextEdit(sent);
    }
    // Validation refused overlapping marks, so in this order each one starts
    // at or after the end of the one before it.
    marks.sort_by_key(|(span, _)| (span.start, span.end));
    let mut snippet = String::new();
    let mut written = 0;
    for (span, stop) in marks {
        let (Some(before), Some(value)) = (
            edit.new_text.get(written..span.start),
            edit.new_text.get(span.clone()),
        ) else {
            continue;
        };
        escape_snippet(&mut snippet, before);
        snippet.push_str("${");
        snippet.push_str(&stop.to_string());
        snippet.push(':');
        escape_snippet(&mut snippet, value);
        snippet.push('}');
        written = span.end;
    }
    escape_snippet(
        &mut snippet,
        edit.new_text.get(written..).unwrap_or_default(),
    );
    Edit::SnippetTextEdit(SnippetTextEdit {
        range: sent.range,
        snippet: StringValue { value: snippet },
        annotation_id: None,
    })
}

/// Append `text` to `snippet` so that it stands for itself.
fn escape_snippet(snippet: &mut String, text: &str) {
    for c in text.chars() {
        if matches!(c, '$' | '}' | '\\') {
            snippet.push('\\');
        }
        snippet.push(c);
    }
}

/// `transaction`, which [`RefactoringTransaction::validate`] accepted, as
/// the `WorkspaceEdit` the client applies.
pub fn to_workspace_edit(
    db: &VlieDatabase,
    transaction: &RefactoringTransaction,
    cx: &EditContext,
) -> Result<WorkspaceEdit, ResponseError> {
    WorkspaceEditConverter::new(db, cx).convert(transaction)
}

/// Converts related transactions using one URI and line index per file.
pub struct WorkspaceEditConverter<'a> {
    convert: Converter<'a>,
    context: &'a EditContext,
}

impl<'a> WorkspaceEditConverter<'a> {
    /// Use the same client capabilities and document snapshot for a batch.
    pub fn new(db: &'a VlieDatabase, context: &'a EditContext) -> Self {
        Self {
            convert: Converter::new(db, &context.uris, context.encoding),
            context,
        }
    }

    /// Convert one validated transaction in the batch.
    pub fn convert(
        &mut self,
        transaction: &RefactoringTransaction,
    ) -> Result<WorkspaceEdit, ResponseError> {
        workspace_edit(&mut self.convert, transaction, self.context)
    }
}

fn workspace_edit(
    convert: &mut Converter<'_>,
    transaction: &RefactoringTransaction,
    cx: &EditContext,
) -> Result<WorkspaceEdit, ResponseError> {
    if !transaction.creates.is_empty() && !cx.takes("create") {
        return Err(failed("the editor can't create the files this edit needs"));
    }
    if !transaction.deletes.is_empty() && !cx.takes("delete") {
        return Err(failed("the editor can't delete the files this edit needs"));
    }
    #[expect(
        clippy::disallowed_types,
        reason = "gen_lsp_types::WorkspaceEdit::changes requires a standard-library HashMap"
    )]
    let mut changes: Option<std::collections::hash_map::HashMap<Uri, Vec<TextEdit>>> =
        (!cx.document_changes).then(std::collections::hash_map::HashMap::new);
    let mut documents: Vec<DocumentChange> = Vec::new();
    let mut marks: FxHashMap<(FileId, TextRange), Marks> = FxHashMap::default();
    if cx.document_changes && cx.negotiated.snippet_edits && !cx.placeholders.is_empty() {
        let mut stops = FxHashMap::default();
        for (index, key) in cx.placeholders.iter().enumerate() {
            stops.entry(key).or_insert(index + 1);
        }
        for mark in &transaction.placeholders {
            if let Some(&stop) = stops.get(&mark.option) {
                marks
                    .entry((mark.file, mark.edit))
                    .or_default()
                    .push((mark.span.into(), stop));
            }
        }
    }
    for (path, text) in &transaction.creates {
        let uri = cx.uris.path_uri(&vlie_core::path_from_logical(path));
        documents.push(DocumentChange::CreateFile(CreateFile {
            uri: uri.clone(),
            options: None,
            annotation_id: None,
        }));
        documents.push(DocumentChange::TextDocumentEdit(TextDocumentEdit {
            text_document: OptionalVersionedTextDocumentIdentifier {
                version: None,
                text_document_identifier: TextDocumentIdentifier { uri },
            },
            edits: vec![Edit::TextEdit(TextEdit {
                range: Default::default(),
                new_text: text.clone(),
            })],
        }));
    }
    for file_edit in &transaction.file_edits {
        if file_edit.edits.is_empty() {
            continue;
        }
        let uri = convert.file(file_edit.file)?.0.clone();
        let edits = text_edits(convert, file_edit)?;
        if let Some(changes) = &mut changes {
            changes.entry(uri).or_default().extend(edits);
        } else {
            documents.push(DocumentChange::TextDocumentEdit(TextDocumentEdit {
                text_document: OptionalVersionedTextDocumentIdentifier {
                    version: cx.versions.get(&file_edit.file).copied(),
                    text_document_identifier: TextDocumentIdentifier { uri },
                },
                edits: file_edit
                    .edits
                    .iter()
                    .zip(edits)
                    .map(|(edit, sent)| {
                        let marks = marks
                            .remove(&(file_edit.file, edit.range))
                            .unwrap_or_default();
                        client_edit(marks, edit, sent)
                    })
                    .collect(),
            }));
        }
    }
    // A file moves after its text changes, so its edits name it by its old
    // URI.
    if cx.takes("rename") {
        for (file, name) in &transaction.moves {
            let old_uri = convert.file(*file)?.0.clone();
            let new_uri = uri::to_path(&old_uri)
                .and_then(|path| path.parent().map(|dir| dir.join(name)))
                .map(|path| uri::from_path(&path))
                .ok_or_else(|| failed("a file the edit moves has no directory"))?;
            documents.push(DocumentChange::RenameFile(RenameFile {
                old_uri,
                new_uri,
                options: None,
                annotation_id: None,
            }));
        }
    }
    for file in &transaction.deletes {
        documents.push(DocumentChange::DeleteFile(DeleteFile {
            uri: convert.file(*file)?.0.clone(),
            options: None,
            annotation_id: None,
        }));
    }
    Ok(WorkspaceEdit {
        changes,
        document_changes: cx.document_changes.then_some(documents),
        change_annotations: None,
    })
}
