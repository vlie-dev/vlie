// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rename, adapted from `vlie-ide-rename` (SPC-0360).

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{
    PrepareRenamePlaceholder, PrepareRenameRequest, PrepareRenameResult, RenameRequest,
};

use vlie_lsp_editor_state::document::Document;
use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;

fn refused(error: &vlie_ide_rename::RenameError) -> ResponseError {
    ResponseError::new(ErrorCode::REQUEST_FAILED, error.to_string())
}

/// The file a rename edits, or the refusal for a library document, whose
/// declarations a rename can't change.
fn renamed_file(document: &Document) -> Result<vlie_salsa::SourceFile, ResponseError> {
    document.workspace().ok_or_else(|| {
        refused(&vlie_ide_rename::RenameError::NotRenamable {
            reason: "a library declaration",
        })
    })
}

/// Register the rename handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<PrepareRenameRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let answer = on_document::<PrepareRenameRequest, _, _>(
            state,
            &at.text_document.uri,
            Ok(None),
            move |db, document, text| match vlie_ide_rename::prepare_rename(
                db,
                renamed_file(document)?,
                text.offset(at.position),
            ) {
                Ok((range, name)) => Ok(Some(PrepareRenameResult::PrepareRenamePlaceholder(
                    PrepareRenamePlaceholder {
                        range: text.range(range),
                        placeholder: name.to_string(),
                    },
                ))),
                // Nothing at the cursor is no rename, not a failure.
                Err(vlie_ide_rename::RenameError::NoSymbol) => Ok(None),
                Err(error) => Err(refused(&error)),
            },
        );
        async move { answer.await? }
    });

    router.request::<RenameRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let new_name = params.new_name;
        let cx = crate::server::edit_context(state);
        let answer = on_document::<RenameRequest, _, _>(
            state,
            &at.text_document.uri,
            Ok(None),
            move |db, document, text| {
                if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
                    return Ok(None);
                }
                let file = renamed_file(document)?;
                let transaction =
                    vlie_ide_rename::rename(db, file, text.offset(at.position), &new_name)
                        .map_err(|e| refused(&e))?;
                vlie_lsp_session::edits::to_workspace_edit(db, &transaction, &cx).map(Some)
            },
        );
        async move { answer.await? }
    });
}
