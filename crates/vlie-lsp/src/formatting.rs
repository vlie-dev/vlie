// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP formatting handlers (`SPC-0340`, `SPC-0260`, `REQ-1425`, `REQ-9831`,
//! `REQ-9859`, `REQ-9860`, `REQ-9972`).
//!
//! Full-document formatting, single- and multi-range formatting, on-type
//! indentation, and save-time formatting (`textDocument/willSaveWaitUntil`)
//! all delegate to protocol-agnostic `vlie-service` wrappers backed by
//! `vlie-formatter` and never read or write any CLI format cache (`REQ-1425`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gen_lsp_types::{
    DocumentFormattingRequest, DocumentOnTypeFormattingRequest, DocumentRangeFormattingRequest,
    DocumentRangesFormattingRequest, FormattingOptions, Range, TextEdit, Uri,
    WillSaveTextDocumentWaitUntilRequest,
};
use parking_lot::Mutex;
use rowan::TextRange;
use rustc_hash::FxHashMap;
use vlie_common::{IndentStyle, Language};
use vlie_project::{FormatConfigs, FormatOverrides, FormatSection};
use vlie_service::formatting::{FormatOptions, ImportLayout};

use crate::bridge::Client;
use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;
use crate::structure::Text;

/// Shared per-file formatting settings and daemon-table notices for one LSP
/// session, including workspace-root settings and background edit requests.
#[derive(Clone)]
pub(crate) struct WorkspaceFormats {
    configs: FormatConfigs,
    client: Client,
    warned: Arc<Mutex<FxHashMap<PathBuf, Notice>>>,
}

/// The latest accepted observation of a configuration's daemon table.
#[derive(Clone, Copy)]
struct Notice {
    order: u64,
    ignored: bool,
}

/// Record an observation and report whether it warrants a new warning.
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
    pub(crate) fn new(client: Client) -> Self {
        Self {
            configs: FormatConfigs::default(),
            client,
            warned: Arc::default(),
        }
    }

    /// Forget notices for configuration files that have disappeared.
    pub(crate) fn clear_missing(&self) {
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
    pub(crate) fn observation_order(&self) -> u64 {
        self.configs.observation_order()
    }

    /// Announce a daemon table once per configuration file while it is present.
    pub(crate) fn observe_daemon(&self, path: &Path, ignored: bool, order: u64) {
        self.observe_daemon_ordered(&vlie_vfs::Vfs::canonical_path(path), ignored, order);
    }

    fn observe_daemon_ordered(&self, path: &Path, ignored: bool, order: u64) {
        let announce = record_notice(&mut self.warned.lock(), path, Notice { order, ignored });
        if announce {
            let message = format!(
                "{}: {}",
                path.display(),
                vlie_project::config::WORKSPACE_DAEMON_WARNING
            );
            if self.client.filter().negotiated().show_message {
                crate::window::show_warning(&self.client, message);
            } else {
                crate::window::log_warning(&self.client, message);
            }
        }
    }

    fn section_for(&self, path: &Path) -> Result<Arc<FormatSection>, vlie_project::ConfigError> {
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

/// What a formatting request needs to resolve its document's settings.
/// Building it reads nothing; [`FormatRequest::options`] reads the
/// `.vlie.toml` and `.editorconfig` files and runs on the request's worker,
/// so the main loop keeps taking notifications (`REQ-1305`).
///
/// The nearest `.vlie.toml` and `.editorconfig` of the file decide the
/// layout, whichever workspace folder the file is in and whether indexing
/// has finished, as for `vlie fmt`; `editor` (the request's `tabSize`,
/// `insertSpaces`, and optional whitespace fields) fills what neither sets (`REQ-8872`).
#[derive(Clone)]
pub(crate) struct FormatRequest {
    path: Option<PathBuf>,
    language: Language,
    editor: FormatOverrides,
    configs: WorkspaceFormats,
}

impl FormatRequest {
    pub(crate) fn new(state: &ServerState, uri: &Uri, editor: Option<&FormattingOptions>) -> Self {
        let path = crate::uri::to_path(uri);
        let language = path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .map_or(Language::Unknown, Language::from_extension);
        let editor = editor.map_or_else(FormatOverrides::default, |options| FormatOverrides {
            indent_style: Some(if options.insert_spaces {
                IndentStyle::Spaces
            } else {
                IndentStyle::Tabs
            }),
            indent_width: u8::try_from(options.tab_size.clamp(1, 16)).ok(),
            line_width: None,
            trim_trailing_whitespace: options.trim_trailing_whitespace,
            insert_final_newline: options.insert_final_newline,
            trim_final_newlines: options.trim_final_newlines,
            ..FormatOverrides::default()
        });
        Self {
            path,
            language,
            editor,
            configs: state.format_configs.clone(),
        }
    }

    /// The formatter options. A malformed configuration is logged and its
    /// settings are ignored, so the editor keeps formatting until it is
    /// fixed.
    pub(crate) fn options(&self) -> FormatOptions {
        let Some(path) = &self.path else {
            return FormatOptions::default();
        };
        let path = vlie_project::normalize_path(path);
        let section = self.configs.section_for(&path).unwrap_or_default();
        let settings = section.resolve(self.language, &path, self.editor);
        FormatOptions {
            trim_trailing_whitespace: settings.trim_trailing_whitespace,
            insert_final_newline: settings.insert_final_newline,
            trim_final_newlines: settings.trim_final_newlines,
            ..FormatOptions::new(
                settings.indent_style,
                settings.indent_width,
                settings.line_width,
            )
            .with_imports(
                ImportLayout::new(settings.static_imports, settings.alias_imports).with_thresholds(
                    settings.on_demand_threshold,
                    settings.static_on_demand_threshold,
                ),
            )
        }
    }
}

/// The import layout of the file at `path` written in `language`, from its
/// selected configuration, for an edit that orders the imports of a file no
/// request names (REQ-3313). The import settings come from that file,
/// so no `.editorconfig` is read. A malformed configuration is logged
/// and the file keeps the default layout.
pub(crate) fn import_layout(
    configs: &WorkspaceFormats,
    path: &Path,
    language: Language,
) -> ImportLayout {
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

/// Converts an LSP [`Range`] into a UTF-8 byte [`TextRange`] using the
/// negotiated position encoding.
fn byte_range(text: &Text, range: Range) -> TextRange {
    let start = text.offset(range.start);
    let end = text.offset(range.end).max(start);
    TextRange::new(start, end)
}

/// Register the formatting handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<DocumentFormattingRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let request = FormatRequest::new(state, &uri, Some(&params.options));
        on_document::<DocumentFormattingRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                // Library documents are read-only.
                document.workspace()?;
                let options = request.options();
                let edit = vlie_service::format(db, &document.syntax(), &options);
                Some(
                    edit.map(|edit| TextEdit {
                        range: text.range(edit.range),
                        new_text: edit.new_text,
                    })
                    .into_iter()
                    .collect::<Vec<_>>(),
                )
            },
        )
    });

    router.request::<DocumentRangeFormattingRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let range = params.range;
        let request = FormatRequest::new(state, &uri, Some(&params.options));
        on_document::<DocumentRangeFormattingRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                document.workspace()?;
                let options = request.options();
                let target = byte_range(text, range);
                let edit = vlie_service::format_range(db, &document.syntax(), target, &options);
                Some(
                    edit.map(|edit| TextEdit {
                        range: text.range(edit.range),
                        new_text: edit.new_text,
                    })
                    .into_iter()
                    .collect::<Vec<_>>(),
                )
            },
        )
    });

    router.request::<DocumentRangesFormattingRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let ranges = params.ranges;
        let request = FormatRequest::new(state, &uri, Some(&params.options));
        on_document::<DocumentRangesFormattingRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                document.workspace()?;
                let options = request.options();
                let targets: Vec<_> = ranges
                    .iter()
                    .map(|&range| byte_range(text, range))
                    .collect();
                let edits = vlie_service::formatting::format_ranges(
                    db,
                    &document.syntax(),
                    &targets,
                    &options,
                )
                .into_iter()
                .map(|edit| TextEdit {
                    range: text.range(edit.range),
                    new_text: edit.new_text,
                })
                .collect();
                Some(edits)
            },
        )
    });

    router.request::<DocumentOnTypeFormattingRequest, _>(|state, params| {
        let uri = params.text_document.uri;
        let position = params.position;
        let typed = params.ch;
        let request = FormatRequest::new(state, &uri, Some(&params.options));
        on_document::<DocumentOnTypeFormattingRequest, _, _>(
            state,
            &uri,
            None,
            move |db, document, text| {
                // A library document is read-only, so typing in it edits
                // nothing.
                document.workspace()?;
                let options = request.options();
                let edit = vlie_service::on_type::indent_edit(
                    db,
                    &document.syntax(),
                    text.offset(position),
                    &typed,
                    &options,
                );
                Some(
                    edit.map(|(range, new_text)| TextEdit {
                        range: text.range(range),
                        new_text,
                    })
                    .into_iter()
                    .collect::<Vec<_>>(),
                )
            },
        )
    });

    router.request::<WillSaveTextDocumentWaitUntilRequest, _>(|state, params| {
        let enabled = state.settings.format_on_save;
        let uri = params.text_document.uri;
        let request = FormatRequest::new(state, &uri, None);
        let pending = enabled.then(|| {
            on_document::<WillSaveTextDocumentWaitUntilRequest, _, _>(
                state,
                &uri,
                None,
                move |db, document, text| {
                    document.workspace()?;
                    let options = request.options();
                    let edit = vlie_service::format(db, &document.syntax(), &options)?;
                    Some(vec![TextEdit {
                        range: text.range(edit.range),
                        new_text: edit.new_text,
                    }])
                },
            )
        });
        async move {
            match pending {
                Some(fut) => fut.await,
                None => Ok(None),
            }
        }
    });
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
