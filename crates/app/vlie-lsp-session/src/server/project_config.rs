// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `.vlie.toml` of each workspace folder, and the extension trust that
//! decides what it may load.

use std::path::Path;
use std::sync::Arc;

use vlie_lsp_watch::canonical_target_path;
use vlie_vfs::Vfs;

use super::ServerState;
use crate::guard::Update;
use crate::window;

fn format_error_chain(error: &dyn std::error::Error) -> String {
    use std::fmt::Write as _;
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let _ = write!(message, ": {cause}");
        source = cause.source();
    }
    message
}

impl ServerState {
    /// The first folder's configuration supplies workspace-wide analysis settings.
    pub fn project_config(&self) -> Option<&vlie_sync_dispatch::Config> {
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
        self.workspace.baseline_paths.clear();
        let mut changed = false;
        for index in 0..self.roots.len() {
            changed |= self.apply_project_config(index);
        }
        changed
    }

    /// Configured `[lint].baseline` paths across all workspace folders.
    pub(crate) fn configured_baseline_paths(&self) -> impl Iterator<Item = &Path> {
        self.workspace
            .baseline_paths
            .iter()
            .filter_map(|path| path.as_deref())
    }

    /// Whether `path` matches any workspace folder's configured baseline file.
    pub fn is_baseline_path(&self, path: &Path) -> bool {
        if !self.workspace.baseline_paths.iter().any(Option::is_some) {
            return false;
        }
        let target = canonical_target_path(path);
        self.workspace
            .baseline_paths
            .iter()
            .flatten()
            .any(|configured| canonical_target_path(configured) == target)
    }

    /// Whether `path` is a strict ancestor directory of any workspace folder's
    /// configured baseline file (used to upgrade native watches when a missing
    /// parent directory is created).
    pub fn is_baseline_ancestor(&self, path: &Path) -> bool {
        if !self.workspace.baseline_paths.iter().any(Option::is_some) {
            return false;
        }
        let dir = Vfs::canonical_path(path);
        self.workspace
            .baseline_paths
            .iter()
            .flatten()
            .any(|configured| {
                let target = canonical_target_path(configured);
                target != dir && target.starts_with(&dir)
            })
    }

    /// Reload any workspace folder's baseline whose configured path lies under
    /// `dir`, updating `DiagnosticsConfig::baseline` in place.
    pub fn reload_baselines_under(&mut self, dir: &Path) -> bool {
        let dir = Vfs::canonical_path(dir);
        self.reload_baselines_matching(|target| target.starts_with(&dir))
    }

    /// Reload any workspace folder's baseline whose configured path matches
    /// `changed_path`, updating `DiagnosticsConfig::baseline` in place so
    /// analysis memos remain warm. Returns `true` when any folder's effective
    /// baseline changed.
    pub fn reload_baselines_for(&mut self, changed_path: &Path) -> bool {
        let target = canonical_target_path(changed_path);
        self.reload_baselines_matching(|configured| configured == target)
    }

    fn reload_baselines_matching(&mut self, matches: impl Fn(&Path) -> bool) -> bool {
        use salsa::Setter as _;
        let paths = self.workspace.baseline_paths.clone();
        let mut changed = false;
        for (index, slot) in paths.into_iter().enumerate() {
            let Some(configured) = slot else {
                continue;
            };
            if !matches(&canonical_target_path(&configured)) {
                continue;
            }
            let Some(root) = self.roots.get(index).cloned() else {
                continue;
            };
            let new_baseline = self.load_folder_baseline(&root, Some(&configured));
            let Some(&(_, handle)) = self.workspace.db.diagnostics_configs().get(index) else {
                continue;
            };
            if handle.baseline(&self.workspace.db) != new_baseline {
                if !changed {
                    self.internal_change();
                    self.before_db_mutation(Update::Configuration);
                }
                handle.set_baseline(&mut self.workspace.db).to(new_baseline);
                changed = true;
            }
        }
        changed
    }

    fn load_folder_baseline(
        &mut self,
        root: &Path,
        baseline_path: Option<&Path>,
    ) -> Option<Arc<vlie_workspace::Baseline>> {
        let key = format!("config-baseline:{}", Vfs::canonical_path(root).display());
        let Some(path) = baseline_path else {
            window::clear_condition(self, &key);
            return None;
        };
        match vlie_workspace::read_baseline(path, root) {
            Ok(baseline) => {
                window::clear_condition(self, &key);
                Some(Arc::new(baseline))
            }
            Err(error) => {
                window::show_once(
                    self,
                    &key,
                    format!(
                        "Vlie ignores [lint].baseline until it is fixed: {}",
                        format_error_chain(&error)
                    ),
                );
                None
            }
        }
    }

    /// Reload the configurations reached by a watched change. Initialize all
    /// folders first if the change arrives before the first scan installs them.
    pub fn reload_project_configs(&mut self, reaches: impl Fn(&Path) -> bool) -> bool {
        if self.workspace.project_configs.is_empty() {
            return self.roots.iter().any(|root| reaches(root))
                && self.initialize_project_configs();
        }
        let mut changed = false;
        if self.workspace.project_configs.len() > self.roots.len() {
            self.internal_change();
            self.before_db_mutation(Update::Configuration);
            self.workspace.project_configs.truncate(self.roots.len());
            self.workspace.baseline_paths.truncate(self.roots.len());
            let mut configs = self.workspace.db.diagnostics_configs().to_vec();
            configs.truncate(self.roots.len());
            self.workspace.db.set_diagnostics_configs(configs);
            changed = true;
        }
        for index in 0..self.roots.len() {
            let root_mismatch =
                self.workspace
                    .project_configs
                    .get(index)
                    .is_none_or(|(old_root, _)| {
                        Vfs::canonical_path(old_root) != Vfs::canonical_path(&self.roots[index])
                    });
            if root_mismatch || reaches(&self.roots[index]) {
                changed |= self.apply_project_config(index);
            }
        }
        changed
    }

    /// Reload the first folder's extensions if its trust decision changed.
    pub fn refresh_extension_trust(&mut self) -> bool {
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
        let config_path = vlie_sync_dispatch::find_config_file(&root);
        let config = match &config_path {
            Some(path) => {
                let canonical = Vfs::canonical_path(path);
                let key = format!("config:{}", canonical.display());
                let starlark_key = format!("config-starlark:{}", canonical.display());
                let group_key = format!("config-lint-groups:{}", canonical.display());
                let order = self.format_configs.observation_order();
                match vlie_sync_dispatch::load(path) {
                    Ok(config) => {
                        window::clear_condition(self, &key);
                        self.format_configs
                            .observe_daemon(path, config.daemon_ignored, order);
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
                        let group_warnings = config.lint.unknown_group_warnings();
                        if group_warnings.is_empty() {
                            window::clear_condition(self, &group_key);
                        } else {
                            window::show_once(
                                self,
                                &group_key,
                                format!("{}: {}", path.display(), group_warnings.join("; ")),
                            );
                        }
                        config
                    }
                    Err(e) => {
                        self.format_configs.observe_daemon(path, false, order);
                        window::clear_condition(self, &starlark_key);
                        window::clear_condition(self, &group_key);
                        window::show_once(
                            self,
                            &key,
                            format!("Vlie ignores {} until it is fixed: {e}", path.display()),
                        );
                        vlie_sync_dispatch::Config::default()
                    }
                }
            }
            None => vlie_sync_dispatch::Config::default(),
        };
        let baseline_path = config_path
            .as_deref()
            .and_then(|path| config.lint.baseline_path(path));
        let baseline = self.load_folder_baseline(&root, baseline_path.as_deref());
        if let Some(slot) = self.workspace.baseline_paths.get_mut(index) {
            *slot = baseline_path;
        } else {
            self.workspace.baseline_paths.push(baseline_path);
        }
        let previous = self
            .workspace
            .project_configs
            .get(index)
            .filter(|(old_root, _)| Vfs::canonical_path(old_root) == canonical_root)
            .map(|(_, config)| config);
        let existing = self
            .workspace
            .db
            .diagnostics_configs()
            .get(index)
            .filter(|_| previous.is_some())
            .map(|(_, entry)| *entry);
        let baseline_changed =
            existing.is_none_or(|handle| handle.baseline(&self.workspace.db) != baseline);
        let path_lints = vlie_workspace::path_lints(&config, &root);
        let path_lints_changed =
            existing.is_some_and(|handle| handle.path_lints(&self.workspace.db) != &path_lints);
        let rule_params_changed =
            previous.is_some_and(|old| old.lint.rule_params != config.lint.rule_params);
        // The project-wide levels stay, so the installed configuration takes
        // what else changed.
        let in_place = existing
            .filter(|_| previous.is_some_and(|old| old.lint.same_severity_config(&config.lint)));
        let db_lint_changed =
            in_place.is_none() || path_lints_changed || rule_params_changed || baseline_changed;
        let trusted = index == 0 && self.is_folder_trusted(&root);
        let workspace_changed = index == 0
            && (previous.is_none_or(|old| {
                old.project != config.project
                    || old.compiler != config.compiler
                    || old.analysis != config.analysis
                    || old.extensions != config.extensions
                    || old.starlark != config.starlark
                    || old.format != config.format
                    || old.refactor != config.refactor
            }) || self.workspace.watch.extension_trust() != trusted);
        if db_lint_changed || workspace_changed {
            self.internal_change();
            self.before_db_mutation(Update::Configuration);
        }
        if workspace_changed {
            vlie_workspace::apply_refactor_options(&mut self.workspace.db, &config);
            vlie_workspace::apply_language_versions(&mut self.workspace.db, &config);
            // Apply the shared extension loading rules under the client trust
            // policy, with refusals in the server's log (REQ-1457, REQ-1459).
            self.workspace.watch.bump_extension_revision();
            let vlie_workspace_extensions::ExtensionReport { refused, skipped } =
                vlie_workspace_extensions::apply_extensions(
                    &mut self.workspace.db,
                    &config,
                    &root,
                    trusted.into(),
                );
            self.workspace.watch.set_extension_trust(trusted);
            let trust_key = format!("extension-trust:{}", canonical_root.display());
            if !skipped.is_empty() {
                let notice = vlie_workspace_extensions::skipped_extensions_notice(
                    &skipped,
                    self.client_trust,
                );
                window::show_once(self, &trust_key, notice);
            } else {
                window::clear_condition(self, &trust_key);
            }
            for refused in refused {
                tracing::warn!("{refused}");
            }
        }
        if db_lint_changed {
            // Update rule parameters, path settings and baseline in place when
            // no project-wide severity or enablement field changed, so the
            // DiagnosticsConfig handle stays identical and check_enabled /
            // all_diagnostics callers re-execute only in files whose settings
            // changed.
            if let Some(handle) = in_place {
                use salsa::Setter as _;
                if rule_params_changed {
                    handle
                        .set_rule_params(&mut self.workspace.db)
                        .to(config.lint.rule_params.clone());
                }
                if path_lints_changed {
                    handle.set_path_lints(&mut self.workspace.db).to(path_lints);
                }
                if baseline_changed {
                    handle.set_baseline(&mut self.workspace.db).to(baseline);
                }
            } else {
                // An editor shows every level; the client filters.
                let diagnostics = vlie_workspace::diagnostics_config(
                    &self.workspace.db,
                    &config,
                    &root,
                    None,
                    baseline,
                );
                let mut configs = self.workspace.db.diagnostics_configs().to_vec();
                let next_entry = (vlie_core::logical_path(&canonical_root), diagnostics);
                if let Some(slot) = configs.get_mut(index) {
                    *slot = next_entry;
                } else {
                    configs.push(next_entry);
                }
                self.workspace.db.set_diagnostics_configs(configs);
            }
        }
        if let Some(slot) = self.workspace.project_configs.get_mut(index) {
            *slot = (root, config);
        } else {
            self.workspace.project_configs.push((root, config));
        }
        if workspace_changed {
            crate::idle::size_memos(self);
        }
        db_lint_changed || workspace_changed
    }
}
