// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `.vlie.toml` of each workspace folder, and the extension trust that
//! decides what it may load.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_vfs::Vfs;

use super::ServerState;
use crate::guard::Update;
use crate::window;

/// Canonicalizes a path's deepest existing ancestor directory after lexically
/// normalizing `.` and `..`, keeping any missing trailing directories and the
/// final file name intact so missing or symlinked target files compare and
/// watch consistently.
pub(crate) fn canonical_target_path(path: &Path) -> PathBuf {
    let lexical = vlie_project::normalize_path(path);
    let mut tail = Vec::new();
    let mut current = lexical.as_path();
    while !current.is_dir() {
        let Some(name) = current.file_name() else {
            return lexical;
        };
        tail.push(name.to_os_string());
        let Some(parent) = current.parent() else {
            return lexical;
        };
        current = parent;
    }
    let mut result = Vfs::canonical_path(current);
    for segment in tail.into_iter().rev() {
        result.push(segment);
    }
    result
}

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
    pub(crate) fn is_baseline_path(&self, path: &Path) -> bool {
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
    pub(crate) fn is_baseline_ancestor(&self, path: &Path) -> bool {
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
    pub(crate) fn reload_baselines_under(&mut self, dir: &Path) -> bool {
        let dir = Vfs::canonical_path(dir);
        self.reload_baselines_matching(|target| target.starts_with(&dir))
    }

    /// Reload any workspace folder's baseline whose configured path matches
    /// `changed_path`, updating `DiagnosticsConfig::baseline` in place so
    /// analysis memos remain warm. Returns `true` when any folder's effective
    /// baseline changed.
    pub(crate) fn reload_baselines_for(&mut self, changed_path: &Path) -> bool {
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
        let config_path = vlie_project::find_config_file(&root);
        let config = match &config_path {
            Some(path) => {
                let canonical = Vfs::canonical_path(path);
                let key = format!("config:{}", canonical.display());
                let starlark_key = format!("config-starlark:{}", canonical.display());
                let group_key = format!("config-lint-groups:{}", canonical.display());
                let order = self.format_configs.observation_order();
                match vlie_project::load(path) {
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
                        vlie_project::Config::default()
                    }
                }
            }
            None => vlie_project::Config::default(),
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
        let existing = self
            .workspace
            .db
            .diagnostics_configs()
            .get(index)
            .map(|(_, entry)| *entry);
        let baseline_changed =
            existing.is_none_or(|handle| handle.baseline(&self.workspace.db) != baseline);
        let previous = self
            .workspace
            .project_configs
            .get(index)
            .map(|(_, config)| config);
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
        db_lint_changed || workspace_changed
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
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

    /// REQ-6227: a reload that changes only settings by path keeps the
    /// configuration's handle and re-executes checks only in the files whose
    /// settings changed.
    #[test]
    fn a_path_only_live_reload_reruns_checks_only_where_settings_changed() {
        let root = tempfile::tempdir().unwrap();
        let config_path = root.path().join(".vlie.toml");
        let write = |exclude: &str, level: &str| {
            let text = format!(
                "[lint]\nexclude = [{exclude}]\n[[lint.overrides]]\nfiles = [\"a/**\"]\n\
                 [lint.overrides.rules]\nJ50001 = \"{level}\"\n"
            );
            std::fs::write(&config_path, text).unwrap();
        };
        write("", "off");
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        let mut state = ServerState::for_test();
        state.workspace.db = VlieDatabase::with_logs(Arc::clone(&logs));
        state.roots = vec![root.path().to_path_buf()];
        assert!(state.reload_project_configs(|_| true));
        let sources = ["a/A.java", "b/B.java"].map(|path| {
            let file_id = FileId::new(if path.starts_with('a') { 0 } else { 1 });
            let path = Vfs::canonical_path(&root.path().join(path));
            let source = SourceFile::new(
                &state.workspace.db,
                file_id,
                vlie_salsa::SourceText::from("class A {}"),
                ContentHash::of("class A {}"),
                Language::Java,
                vlie_common::logical_path(&path),
            );
            state.workspace.db.insert_file(file_id, source);
            source
        });
        let handle = state.workspace.db.diagnostics_configs()[0].1;
        let probe = |state: &ServerState| {
            *logs.lock() = Some(Vec::new());
            let on = sources.map(|source| probe_only_check_enabled(&state.workspace.db, source));
            let ran = logs.lock().take().unwrap();
            let count = ran
                .iter()
                .filter(|event| event.contains("probe_only_check_enabled"))
                .count();
            (on, count)
        };
        assert_eq!(probe(&state), ([false, true], 2));
        for (exclude, level, expected) in [
            ("", "hint", ([true, true], 1)),
            ("\"b/**\"", "hint", ([true, false], 1)),
            ("\"b/**\", \"z/**\"", "hint", ([true, false], 0)),
        ] {
            write(exclude, level);
            assert!(state.reload_project_configs(|_| true));
            assert_eq!(probe(&state), expected, "exclude = [{exclude}], {level}");
            assert!(state.workspace.db.diagnostics_configs()[0].1 == handle);
        }
        // An unchanged file changes nothing.
        assert!(!state.reload_project_configs(|_| true));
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
            vlie_salsa::SourceText::from("class A {}"),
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

    #[test]
    fn baseline_live_reload_updates_in_place_without_invalidating_checks() {
        let root = tempfile::tempdir().unwrap();
        let baseline_path = root.path().join("baseline.jsonl");
        std::fs::write(
            &baseline_path,
            "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"old\"}\n",
        )
        .unwrap();
        std::fs::write(
            root.path().join(".vlie.toml"),
            "[lint]\nbaseline = \"baseline.jsonl\"\n",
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
            vlie_salsa::SourceText::from("class A { int x = ; }"),
            ContentHash::of("class A { int x = ; }"),
            Language::Java,
            vlie_common::logical_path(&canonical_file),
        );
        state.workspace.db.insert_file(file_id, source);
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let handle_before = state.workspace.db.diagnostics_configs()[0].1;
        assert!(probe_only_check_enabled(&state.workspace.db, source));
        let initial_diags = vlie_analysis::all_diagnostics(&state.workspace.db, source);
        assert!(!initial_diags.is_empty());
        assert!(
            handle_before
                .baseline(&state.workspace.db)
                .unwrap()
                .as_ref()
                .clone()
                .suppress(Path::new("A.java"), "J08001", "old")
        );

        // Editing the baseline file reloads in place without invalidating
        // check_enabled or all_diagnostics memos.
        std::fs::write(
            &baseline_path,
            "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"updated\"}\n",
        )
        .unwrap();
        assert!(state.is_baseline_path(&baseline_path));
        assert!(state.reload_baselines_for(&baseline_path));
        assert!(
            state.workspace.db.diagnostics_configs()[0].1 == handle_before,
            "baseline reload must update the existing DiagnosticsConfig handle in place"
        );

        *logs.lock() = Some(Vec::new());
        assert!(probe_only_check_enabled(&state.workspace.db, source));
        assert_eq!(
            vlie_analysis::all_diagnostics(&state.workspace.db, source),
            initial_diags
        );
        let ran = logs.lock().take().unwrap();
        assert!(
            !ran.iter().any(|event| {
                event.contains("probe_only_check_enabled") || event.contains("WillExecute")
            }),
            "baseline reload must not re-execute analysis queries: {ran:?}"
        );
        assert!(
            handle_before
                .baseline(&state.workspace.db)
                .unwrap()
                .as_ref()
                .clone()
                .suppress(Path::new("A.java"), "J08001", "updated")
        );

        // Switching [lint].baseline to a different file with equal content must
        // also keep the same DiagnosticsConfig handle and leave analysis warm.
        let alias_path = root.path().join("baseline-copy.jsonl");
        std::fs::write(
            &alias_path,
            "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"updated\"}\n",
        )
        .unwrap();
        std::fs::write(
            root.path().join(".vlie.toml"),
            "[lint]\nbaseline = \"baseline-copy.jsonl\"\n",
        )
        .unwrap();
        assert!(!state.reload_project_configs(|_| true));
        assert!(
            state.workspace.db.diagnostics_configs()[0].1 == handle_before,
            "equal-content baseline path change must keep the existing handle"
        );
        assert!(state.is_baseline_path(&alias_path));

        *logs.lock() = Some(Vec::new());
        assert_eq!(
            vlie_analysis::all_diagnostics(&state.workspace.db, source),
            initial_diags
        );
        let ran = logs.lock().take().unwrap();
        assert!(
            !ran.iter().any(|event| event.contains("WillExecute")),
            "equal-content baseline path switch must not re-execute analysis: {ran:?}"
        );
    }
    #[test]
    fn reloading_directory_baselines_batches_the_database_change() {
        let directory = tempfile::tempdir().unwrap();
        let mut state = ServerState::for_test();
        for name in ["one", "two"] {
            let root = directory.path().join(name);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(
                root.join(".vlie.toml"),
                "[lint]\nbaseline = \"baseline.jsonl\"\n",
            )
            .unwrap();
            std::fs::write(root.join("baseline.jsonl"), "").unwrap();
            state.roots.push(root);
        }
        assert!(state.reload_project_configs(|_| true));
        let before = state.workspace.internal_changes;
        for root in &state.roots {
            std::fs::write(
                root.join("baseline.jsonl"),
                "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"new\"}\n",
            )
            .unwrap();
        }
        assert!(state.reload_baselines_under(directory.path()));
        assert_eq!(state.workspace.internal_changes, before + 1);
        for (_, config) in state.workspace.db.diagnostics_configs() {
            assert!(config.baseline(&state.workspace.db).is_some());
        }
    }
}
