// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-file formatting configuration cache and daemon-table warning tracking
//! (`SPC-0340`, `REQ-3316`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie_core::Language;
use vlie_sync_dispatch::{FormatConfigs, FormatSection};
use vlie_ide_edit::formatting::ImportLayout;

use crate::bridge::Client;

/// Shared per-file formatting settings and daemon-table notices for one LSP
/// session, including workspace-root settings and background edit requests.
#[derive(Clone)]
pub struct WorkspaceFormats {
    configs: FormatConfigs,
    client: Client,
    warned: Arc<Mutex<FxHashMap<PathBuf, Notice>>>,
}

#[derive(Clone, Copy)]
struct Notice {
    order: u64,
    ignored: bool,
}

fn record_notice(warned: &mut FxHashMap<PathBuf, Notice>, path: &Path, notice: Notice) -> bool {
    let previous = warned.get(path);
    if previous.is_some_and(|previous| previous.order > notice.order) {
        return false;
    }
    let announce = notice.ignored && !previous.is_some_and(|previous| previous.ignored);
    warned.insert(path.to_path_buf(), notice);
    announce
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
            .iter()
            .filter(|(_, notice)| notice.ignored)
            .map(|(path, _)| path.clone())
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
        let announce = record_notice(&mut self.warned.lock(), path, Notice { order, ignored });
        if announce {
            let message = format!(
                "{}: {}",
                path.display(),
                vlie_sync_dispatch::config::WORKSPACE_DAEMON_WARNING
            );
            if self.client.filter().negotiated().show_message {
                crate::window_log::show_warning(&self.client, message);
            } else {
                crate::window_log::log_warning(&self.client, message);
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
    ) -> Result<Arc<FormatSection>, vlie_sync_dispatch::ConfigError> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_notice_registry_rejects_late_observations() {
        let mut warned = FxHashMap::default();
        let path = Path::new(".vlie.toml");
        assert!(!record_notice(
            &mut warned,
            path,
            Notice {
                order: 2,
                ignored: false
            }
        ));
        assert!(!record_notice(
            &mut warned,
            path,
            Notice {
                order: 1,
                ignored: true
            }
        ));
        assert!(!warned[path].ignored);
        assert!(record_notice(
            &mut warned,
            path,
            Notice {
                order: 3,
                ignored: true
            }
        ));
        assert!(!record_notice(
            &mut warned,
            path,
            Notice {
                order: 4,
                ignored: true
            }
        ));
        assert!(!record_notice(
            &mut warned,
            path,
            Notice {
                order: 2,
                ignored: false
            }
        ));
        assert!(warned[path].ignored);
    }

    #[test]
    fn a_missing_config_check_preserves_a_replacement_notice() {
        let replaced = PathBuf::from("/w/.vlie.toml");
        let gone = PathBuf::from("/w/sub/.vlie.toml");
        let mut warned = FxHashMap::default();
        assert!(record_notice(
            &mut warned,
            &replaced,
            Notice {
                order: 2,
                ignored: true
            }
        ));
        assert!(record_notice(
            &mut warned,
            &gone,
            Notice {
                order: 3,
                ignored: true
            }
        ));
        assert!(!record_notice(
            &mut warned,
            &replaced,
            Notice {
                order: 1,
                ignored: false
            }
        ));
        assert!(!record_notice(
            &mut warned,
            &gone,
            Notice {
                order: 4,
                ignored: false
            }
        ));
        assert_eq!(warned[&replaced].order, 2);
        assert!(warned[&replaced].ignored);
        assert!(!warned[&gone].ignored);
    }
}
