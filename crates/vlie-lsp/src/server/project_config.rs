// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `.vlie.toml` of each workspace folder, and the extension trust that
//! decides what it may load.

use std::path::Path;

use vlie_vfs::Vfs;

use super::ServerState;
use crate::guard::Update;
use crate::window;

impl ServerState {
    /// The first folder's configuration supplies workspace-wide analysis settings.
    pub(crate) fn project_config(&self) -> Option<&vlie_project::Config> {
        self.workspace
            .project_configs
            .first()
            .map(|(_, config)| config)
    }

    /// Install every folder's configuration in workspace order when the
    /// database has none, including when indexing ends without a source scan.
    pub(super) fn initialize_project_configs(&mut self) -> bool {
        if !self.workspace.project_configs.is_empty() {
            return false;
        }
        let mut changed = false;
        for index in 0..self.roots.len() {
            changed |= self.apply_project_config(index);
        }
        changed
    }

    /// Reload the configurations reached by a watched change. Initialize all
    /// folders first if the change arrives before the first scan installs them.
    pub(crate) fn reload_project_configs(&mut self, reaches: impl Fn(&Path) -> bool) -> bool {
        if self.workspace.project_configs.is_empty() {
            return self.roots.iter().any(|root| reaches(root))
                && self.initialize_project_configs();
        }
        let mut changed = false;
        for index in 0..self.roots.len() {
            if reaches(&self.roots[index]) {
                changed |= self.apply_project_config(index);
            }
        }
        changed
    }

    /// Reload the first folder's extensions if its trust decision changed.
    pub(crate) fn refresh_extension_trust(&mut self) -> bool {
        let Some(root) = self.roots.first() else {
            return false;
        };
        if self.shutting_down
            || self.project_config().is_none()
            || self.workspace.watch.extension_trust() == self.is_folder_trusted(root)
        {
            return false;
        }
        let changed = self.apply_project_config(0);
        if changed {
            crate::watch::refresh_config_watch(self);
        }
        changed
    }

    /// Load the `.vlie.toml` for the workspace folder at `index` (REQ-9944,
    /// REQ-9950). The first workspace folder supplies project-wide settings.
    /// A malformed configuration file is shown once and defaults apply.
    fn apply_project_config(&mut self, index: usize) -> bool {
        let root = self.roots[index].clone();
        let canonical_root = Vfs::canonical_path(&root);
        self.format_configs.clear_missing();
        let config = match vlie_project::find_config_file(&root) {
            Some(path) => {
                let canonical = Vfs::canonical_path(&path);
                let key = format!("config:{}", canonical.display());
                let starlark_key = format!("config-starlark:{}", canonical.display());
                match vlie_project::load(&path) {
                    Ok(config) => {
                        window::clear_condition(self, &key);
                        self.format_configs
                            .observe_daemon(&path, config.daemon_ignored);
                        let starlark_warnings = config.starlark.unknown_key_warnings();
                        if starlark_warnings.is_empty() {
                            window::clear_condition(self, &starlark_key);
                        } else {
                            window::show_once(
                                self,
                                &starlark_key,
                                format!("{}: {}", path.display(), starlark_warnings.join("; ")),
                            );
                        }
                        config
                    }
                    Err(e) => {
                        self.format_configs.observe_daemon(&path, false);
                        window::clear_condition(self, &starlark_key);
                        window::show_once(
                            self,
                            &key,
                            format!("Vlie ignores .vlie.toml until it is fixed: {e}"),
                        );
                        vlie_project::Config::default()
                    }
                }
            }
            None => vlie_project::Config::default(),
        };
        let previous = self
            .workspace
            .project_configs
            .get(index)
            .map(|(_, config)| config);
        let lint_changed = previous.is_none_or(|old| old.lint != config.lint);
        let trusted = index == 0 && self.is_folder_trusted(&root);
        let workspace_changed = index == 0
            && (previous.is_none_or(|old| old != &config)
                || self.workspace.watch.extension_trust() != trusted);
        if lint_changed || workspace_changed {
            self.internal_change();
            self.before_db_mutation(Update::Configuration);
        }
        if workspace_changed {
            vlie_workspace::apply_refactor_options(&mut self.workspace.db, &config);
            vlie_workspace::apply_language_versions(&mut self.workspace.db, &config);
            // Apply the shared extension loading rules under the client trust
            // policy, with refusals in the server's log (REQ-1457, REQ-1459).
            let vlie_workspace::ExtensionReport { refused, skipped } =
                vlie_workspace::apply_extensions(
                    &mut self.workspace.db,
                    &config,
                    &root,
                    trusted.into(),
                );
            self.workspace.watch.set_extension_trust(trusted);
            if !skipped.is_empty() {
                let notice = vlie_workspace::skipped_extensions_notice(&skipped, self.client_trust);
                window::show_once(self, &format!("extension-trust:{}", root.display()), notice);
            }
            for refused in refused {
                tracing::warn!("{refused}");
            }
        }
        if lint_changed {
            // An editor shows every level; the client filters.
            let diagnostics = vlie_workspace::diagnostics_config(&self.workspace.db, &config, None);
            let mut configs = self.workspace.db.diagnostics_configs().to_vec();
            if let Some((_, entry)) = configs.get_mut(index) {
                *entry = diagnostics;
            } else {
                configs.push((vlie_common::logical_path(&canonical_root), diagnostics));
            }
            self.workspace.db.set_diagnostics_configs(configs);
        }
        if let Some((_, entry)) = self.workspace.project_configs.get_mut(index) {
            *entry = config;
        } else {
            self.workspace.project_configs.push((root, config));
        }
        if workspace_changed {
            crate::idle::size_memos(self);
        }
        lint_changed || workspace_changed
    }
}
