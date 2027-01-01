// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The notebook synchronization notifications (SPC-0215), accepted and
//! ignored until Kotlin notebooks are analyzed (ADR-0451, #746).
//!
//! The server doesn't advertise `notebookDocumentSync`, so a client keeps a
//! notebook to itself; one that sends these notifications anyway gets no
//! error and no analysis.

use std::ops::ControlFlow;

use gen_lsp_types::{
    DidChangeNotebookDocumentNotification, DidCloseNotebookDocumentNotification,
    DidOpenNotebookDocumentNotification, DidSaveNotebookDocumentNotification,
};

use crate::router::Router;
use crate::server::ServerState;

/// Register the notebook handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.notification::<DidOpenNotebookDocumentNotification>(|_, _| ControlFlow::Continue(()));
    router.notification::<DidChangeNotebookDocumentNotification>(|_, _| ControlFlow::Continue(()));
    router.notification::<DidSaveNotebookDocumentNotification>(|_, _| ControlFlow::Continue(()));
    router.notification::<DidCloseNotebookDocumentNotification>(|_, _| ControlFlow::Continue(()));
}
