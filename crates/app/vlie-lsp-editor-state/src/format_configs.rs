// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-file formatting configuration cache and daemon-table warning tracking
//! (`SPC-0340`, `REQ-3316`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie_core::Language;
use vlie_ide_source_generation::formatting::ImportLayout;
use vlie_project_model::{FormatConfigs, FormatSection};

use vlie_lsp_protocol::bridge::Client;

/// Shared per-file formatting settings and daemon-table notices for one LSP
/// session, including workspace-root settings and background edit requests.
#[derive(Clone)]
pub struct WorkspaceFormats {
    configs: FormatConfigs,
    client: Client,
    warned: Arc<Mutex<NoticeRegistry>>,
}

/// One observed daemon table notice and its captured read order.
#[derive(Clone, Copy)]
pub struct Notice {
    /// Observation serial, allocated before reading the configuration.
    pub order: u64,
    /// Whether a workspace daemon table was ignored.
    pub ignored: bool,
}

/// The latest daemon-table observations, ordered against delayed reads.
#[derive(Default)]
pub struct NoticeRegistry(FxHashMap<PathBuf, Notice>);

impl NoticeRegistry {
    /// Record the observation and return whether a warning is due.
    pub fn observe(&mut self, path: &Path, notice: Notice) -> bool {
        let previous = self.0.get(path);
        if previous.is_some_and(|previous| previous.order > notice.order) {
            return false;
        }
        let announce = notice.ignored && !previous.is_some_and(|previous| previous.ignored);
        self.0.insert(path.to_path_buf(), notice);
        announce
    }

    /// Most recent accepted notice for the configuration path.
    pub fn latest(&self, path: &Path) -> Option<Notice> {
        self.0.get(path).copied()
    }

    /// Paths of the configurations whose daemon tables were ignored.
    pub fn ignored_paths(&self) -> impl Iterator<Item = &PathBuf> + '_ {
        self.0.iter().filter_map(|(path, notice)| notice.ignored.then_some(path))
    }
}

impl WorkspaceFormats {
    /// Create an empty formatting cache and notice set for this client.
    pub fn new(client: Client) -> Self {
        Self {
            configs: FormatConfigs::default(),
            client,
            warned: Arc::default(),
        }
    }

    /// Forget notices for configuration files that have disappeared.
    pub fn clear_missing(&self) {
        let paths: Vec<_> = self
            .warned
            .lock()
            .ignored_paths()
            .cloned()
            .collect();
        for path in paths {
            let order = self.configs.observation_order();
            if !path.is_file() {
                self.observe_daemon_ordered(&path, false, order);
            }
        }
    }

    /// Reserve an observation order before reading a workspace configuration.
    pub fn observation_order(&self) -> u64 {
        self.configs.observation_order()
    }

    /// Announce a daemon table once per configuration file while it is present.
    pub fn observe_daemon(&self, path: &Path, ignored: bool, order: u64) {
        self.observe_daemon_ordered(&vlie_vfs::Vfs::canonical_path(path), ignored, order);
    }

    fn observe_daemon_ordered(&self, path: &Path, ignored: bool, order: u64) {
        let announce = self.warned.lock().observe(path, Notice { order, ignored });
        if announce {
            let message = format!(
                "{}: {}",
                path.display(),
                vlie_project_model::config::WORKSPACE_DAEMON_WARNING
            );
            if self.client.filter().negotiated().show_message {
                vlie_lsp_protocol::window_log::show_warning(&self.client, message);
            } else {
                vlie_lsp_protocol::window_log::log_warning(&self.client, message);
            }
        }
    }

    /// Resolves the `[format]` section for `path`.
    ///
    /// # Errors
    ///
    /// Returns a configuration error when the selected configuration file is
    /// malformed.
    pub fn section_for(
        &self,
        path: &Path,
    ) -> Result<Arc<FormatSection>, vlie_project_model::ConfigError> {
        self.clear_missing();
        self.configs
            .section_for_observing(path, |config, ignored, order| {
                self.observe_daemon_ordered(&vlie_vfs::Vfs::canonical_path(config), ignored, order);
            })
            .inspect_err(|error| {
                let config = self.configs.config_path_for(path);
                tracing::warn!(%error, config = %config.as_deref().unwrap_or(path).display(),
                "using default format settings for malformed configuration");
            })
    }
}

/// The import layout of the file at `path` written in `language`, from its
/// selected configuration, for an edit that orders the imports of a file no
/// request names (REQ-3313).
pub fn import_layout(configs: &WorkspaceFormats, path: &Path, language: Language) -> ImportLayout {
    let section = configs.section_for(path).unwrap_or_default();
    let overrides = section.overrides_for(language);
    ImportLayout::new(
        overrides.static_imports.unwrap_or_default(),
        overrides.alias_imports.unwrap_or_default(),
    )
    .with_thresholds(
        overrides.on_demand_threshold,
        overrides.static_on_demand_threshold,
    )
}
