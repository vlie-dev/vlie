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
                let group_key = format!("config-lint-groups:{}", canonical.display());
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
                        self.format_configs.observe_daemon(&path, false);
                        window::clear_condition(self, &starlark_key);
                        window::clear_condition(self, &group_key);
                        window::show_once(
                            self,
                            &key,
                            format!("Vlie ignores {} until it is fixed: {e}", path.display()),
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
        let only_rule_params_changed = previous.is_some_and(|old| {
            old.lint.same_severity_config(&config.lint)
                && old.lint.rule_params != config.lint.rule_params
        });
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
            // Update rule parameters in place when no severity or enablement
            // field changed so the existing DiagnosticsConfig handle stays
            // identical and check_enabled callers do not re-execute.
            let existing = self
                .workspace
                .db
                .diagnostics_configs()
                .get(index)
                .map(|(_, entry)| *entry);
            if let (true, Some(handle)) = (only_rule_params_changed, existing) {
                use salsa::Setter as _;
                handle
                    .set_rule_params(&mut self.workspace.db)
                    .to(config.lint.rule_params.clone());
            } else {
                // An editor shows every level; the client filters.
                let diagnostics =
                    vlie_workspace::diagnostics_config(&self.workspace.db, &config, None);
                let mut configs = self.workspace.db.diagnostics_configs().to_vec();
                if let Some((_, entry)) = configs.get_mut(index) {
                    *entry = diagnostics;
                } else {
                    configs.push((vlie_common::logical_path(&canonical_root), diagnostics));
                }
                self.workspace.db.set_diagnostics_configs(configs);
            }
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parking_lot::Mutex;
    use smol_str::SmolStr;
    use vlie_common::{ContentHash, DiagnosticKind, FileId, Language};
    use vlie_salsa::{Db, SourceFile, VlieDatabase, check_enabled, rule_params_for_code};
    use vlie_vfs::Vfs;

    use crate::server::ServerState;

    #[salsa::tracked(returns(clone))]
    fn probe_rule_a_with_check_enabled(db: &dyn Db, source: SourceFile) -> Option<SmolStr> {
        let file = source.file_id(db);
        if !check_enabled(db, file, DiagnosticKind::UnusedImport) {
            return None;
        }
        rule_params_for_code(db, file, "ext/rule-a")
            .get_str("pattern")
            .map(SmolStr::from)
    }

    #[salsa::tracked(returns(copy))]
    fn probe_rule_b_with_check_enabled(db: &dyn Db, source: SourceFile) -> Option<i64> {
        let file = source.file_id(db);
        if !check_enabled(db, file, DiagnosticKind::UnusedImport) {
            return None;
        }
        rule_params_for_code(db, file, "ext/rule-b").get_int("max")
    }

    #[salsa::tracked(returns(copy))]
    fn probe_only_check_enabled(db: &dyn Db, source: SourceFile) -> bool {
        check_enabled(db, source.file_id(db), DiagnosticKind::UnusedImport)
    }

    #[test]
    fn compiler_config_reload_observes_changes_and_removals() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(".vlie.toml");
        std::fs::write(&path, "").unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root.path().to_path_buf()];
        assert!(state.reload_project_configs(|_| true));
        std::fs::write(&path, "[compiler.java]\npreview = true\n").unwrap();
        assert!(state.reload_project_configs(|_| true));
        assert_eq!(
            state
                .project_config()
                .unwrap()
                .compiler
                .java
                .effective_args(),
            ["--enable-preview"]
        );
        assert!(!state.reload_project_configs(|_| true));
        std::fs::write(&path, "").unwrap();
        assert!(state.reload_project_configs(|_| true));
        assert!(
            state
                .project_config()
                .unwrap()
                .compiler
                .java
                .effective_args()
                .is_empty()
        );
    }

    #[test]
    fn parameter_only_live_reload_updates_in_place_without_invalidating_unrelated_checks() {
        let root = tempfile::tempdir().unwrap();
        let config_path = root.path().join(".vlie.toml");
        std::fs::write(
            &config_path,
            concat!(
                "[lint.rules.\"ext/rule-a\"]\npattern = \"^A\"\n",
                "[lint.rules.\"ext/rule-b\"]\nmax = 80\n",
            ),
        )
        .unwrap();

        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        let mut state = ServerState::for_test();
        state.workspace.db = VlieDatabase::with_logs(Arc::clone(&logs));
        state.roots = vec![root.path().to_path_buf()];
        assert!(state.reload_project_configs(|_| true));

        let canonical_file = Vfs::canonical_path(&root.path().join("A.java"));
        let file_id = FileId::new(0);
        let source = SourceFile::new(
            &state.workspace.db,
            file_id,
            Arc::from("class A {}"),
            ContentHash::of("class A {}"),
            Language::Java,
            vlie_common::logical_path(&canonical_file),
        );
        state.workspace.db.insert_file(file_id, source);
        let handle_before = state.workspace.db.diagnostics_configs()[0].1;

        assert_eq!(
            probe_rule_a_with_check_enabled(&state.workspace.db, source).as_deref(),
            Some("^A")
        );
        assert_eq!(
            probe_rule_b_with_check_enabled(&state.workspace.db, source),
            Some(80)
        );
        assert!(probe_only_check_enabled(&state.workspace.db, source));

        std::fs::write(
            &config_path,
            concat!(
                "[lint.rules.\"ext/rule-a\"]\npattern = \"^A\"\n",
                "[lint.rules.\"ext/rule-b\"]\nmax = 120\n",
            ),
        )
        .unwrap();
        assert!(state.reload_project_configs(|_| true));
        assert!(
            state.workspace.db.diagnostics_configs()[0].1 == handle_before,
            "parameter-only reload must update the existing DiagnosticsConfig handle in place"
        );

        *logs.lock() = Some(Vec::new());
        assert_eq!(
            probe_rule_a_with_check_enabled(&state.workspace.db, source).as_deref(),
            Some("^A")
        );
        assert!(probe_only_check_enabled(&state.workspace.db, source));
        assert_eq!(
            probe_rule_b_with_check_enabled(&state.workspace.db, source),
            Some(120)
        );
        let ran = logs.lock().take().unwrap();
        assert!(
            !ran.iter()
                .any(|event| event.contains("probe_rule_a_with_check_enabled")
                    || event.contains("probe_only_check_enabled")),
            "parameter-only reload must not re-execute unrelated checks calling check_enabled: {ran:?}"
        );
        assert!(
            ran.iter()
                .any(|event| event.contains("probe_rule_b_with_check_enabled")),
            "parameter-only reload must re-execute the check whose parameter changed: {ran:?}"
        );
    }
}
