// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retained-session admission of navigation requests.

use std::path::Path;
use vlied_navigation::navigation::{Answer, Request, answer};

impl crate::WorkspaceSession {
    /// Answer a query on the current saved workspace.
    ///
    /// # Errors
    /// Returns configuration or editor snapshot errors.
    pub fn inspect(
        &mut self,
        root: &Path,
        config: Option<&Path>,
        request: &Request,
        warning: &mut dyn FnMut(&str),
    ) -> Result<Answer, crate::QueryError> {
        use crate::QueryError;
        use crate::workspace_session::editor::snapshot_result;
        if let Some(editor) = &self.editor {
            // The search for a configuration goes upward from the path the
            // caller names the root by.
            let config_dir = root;
            let root = vlie_vfs::Vfs::canonical_path(root);
            let stop = self.cancellation.clone().unwrap_or_default();
            let settings = match config {
                Some(path) => vlie_sync_dispatch::load(path)?,
                None => vlie_sync_dispatch::load_from(config_dir)?,
            };
            let result = loop {
                let result = snapshot_result(Some(&stop), || {
                    use vlie_lsp_protocol::text_source::TextSource;
                    use vlie_lsp_session::session::Isolation;
                    let refresh = editor
                        .call(root.clone(), &stop, |state| state.prepare_command_refresh())?
                        .read();
                    let request_root = config_dir.to_path_buf();
                    let config = settings.clone();
                    let mut snapshot = editor.call(root.clone(), &stop, move |state| {
                        state.apply_command_refresh(refresh)?;
                        let report = state.validate_command_config(&request_root, &config)?;
                        let snapshot =
                            state.command_snapshot(TextSource::Disk, None, Isolation::Shared)?;
                        if !snapshot.single_root {
                            return Err(
                                vlie_lsp_scheduling::session_error::SessionError::OtherFolders
                                    .into(),
                            );
                        }
                        Ok::<_, QueryError>((snapshot, report))
                    })??;
                    crate::record_extension_report(snapshot.1, &mut Vec::new(), warning);
                    for message in &snapshot.0.warnings {
                        warning(message);
                    }
                    snapshot.0.db.set_call(Some(stop.clone()));
                    let mut answer = stop.scoped(|| answer(&snapshot.0.db, &root, request));
                    answer.disk_sources = snapshot
                        .0
                        .unsaved
                        .iter()
                        .filter(|path| path.starts_with(&root))
                        .map(|path| crate::relativize(path, &root))
                        .collect();
                    Ok::<_, QueryError>(answer)
                });
                match result {
                    Err(QueryError::Editor(error)) if error.can_retry() => {}
                    result => break result,
                }
            };
            match result {
                Err(QueryError::Editor(error)) if error.can_fallback() => {
                    let disk_sources = editor
                        .unsaved_paths()
                        .into_iter()
                        .filter(|path| path.starts_with(&root))
                        .map(|path| crate::relativize(&path, &root))
                        .collect();
                    // A fallback for an attached root is temporary; the
                    // editor continues to own the retained workspace.
                    let mut temporary = crate::WorkspaceSession::default();
                    temporary.set_cancellation(Some(stop));
                    let mut answer =
                        temporary.inspect_disk(config_dir, config, request, warning)?;
                    answer.disk_sources = disk_sources;
                    return Ok(answer);
                }
                result => return result,
            }
        }
        Ok(self.inspect_disk(root, config, request, warning)?)
    }

    fn inspect_disk(
        &mut self,
        root: &Path,
        config: Option<&Path>,
        request: &Request,
        warning: &mut dyn FnMut(&str),
    ) -> Result<Answer, vlie_sync_dispatch::ConfigError> {
        let prepared = self.prepare(root, config, None, None, crate::Sources::Project, warning)?;
        Ok(answer(
            &prepared.loaded.db,
            &prepared.loaded.project_root,
            request,
        ))
    }
}
