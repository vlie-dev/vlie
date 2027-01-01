// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retained-session entry points for independent proposed-text checks.

use crate::WorkspaceSession;
use std::path::PathBuf;
use std::sync::Arc;
use vlied_check::{CheckError, CheckOutcome, CheckRequest};
use vlied_script_commands::overlay::{OverlayContext, check_overlays_with_filter};

impl WorkspaceSession {
    /// Check proposed source buffers in a private, disk-based workspace. The
    /// working-set scope selects changed files and their dependents.
    ///
    /// # Errors
    /// Returns validation, configuration or analysis errors.
    pub fn check_overlays(
        &self,
        request: CheckRequest<'_>,
        buffers: &[(PathBuf, Arc<str>)],
        on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        self.check_overlays_with_filter(request, buffers, None, on_warning)
    }

    /// Check proposed source buffers with an optional workspace-relative path filter.
    pub fn check_overlays_with_filter(
        &self,
        request: CheckRequest<'_>,
        buffers: &[(PathBuf, Arc<str>)],
        paths_filter: Option<&dyn Fn(&str) -> bool>,
        on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        check_overlays_with_filter(
            OverlayContext {
                cancellation: self.cancellation.as_ref(),
                editor: self.editor.as_ref(),
                baseline_load: self.baseline_load(),
            },
            request,
            buffers,
            paths_filter,
            on_warning,
        )
    }
}
