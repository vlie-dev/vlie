// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `.vlie/captured.json`: the diagnostics a sync captured, as they are kept
//! beside the project model.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file beside `project.json` that holds the captured diagnostics.
pub const CAPTURED_FILE: &str = "captured.json";

/// The version of [`CapturedModel`]'s format.
pub const CAPTURED_VERSION: u32 = 1;

/// The diagnostics one sync captured, by compilation, as
/// `.vlie/captured.json` holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedModel {
    /// The format of the record, [`CAPTURED_VERSION`].
    pub version: u32,
    /// The sync that captured them, the model's `synced_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<String>,
    /// The compilations that reported or generated anything.
    #[serde(default)]
    pub compilations: Vec<CapturedCompilation>,
    /// Each distinct reason the capture was off for some or all of the
    /// sync's compilations:
    /// the plugin couldn't be built, or it turned itself off on a javac
    /// whose internals it doesn't know. Empty when every compilation was
    /// captured.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    /// Whether the sync was asked to capture nothing, so that no diagnostic
    /// is absent for lack of a capture that failed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub disabled: bool,
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

impl CapturedModel {
    /// A line for the sync's report when the capture was off anywhere, so a
    /// sync that captured nothing says so instead of looking clean.
    pub fn report(&self) -> Option<String> {
        if self.off.is_empty() {
            return None;
        }
        Some(format!(
            "the build's javac diagnostics were not captured: {}",
            self.off.join("; ")
        ))
    }

    /// The record of a sync that was asked to capture nothing: no
    /// diagnostic, and no failure to report. It replaces the record of an
    /// earlier sync, whose diagnostics the code may have outgrown.
    pub fn disabled(synced_at: Option<String>) -> CapturedModel {
        CapturedModel {
            version: CAPTURED_VERSION,
            synced_at,
            compilations: Vec::new(),
            off: Vec::new(),
            disabled: true,
        }
    }

    /// The record of a sync that compiled with no capture, because the
    /// plugin couldn't be built.
    pub fn without_plugin(synced_at: Option<String>, reason: String) -> CapturedModel {
        CapturedModel {
            version: CAPTURED_VERSION,
            synced_at,
            compilations: Vec::new(),
            off: vec![reason],
            disabled: false,
        }
    }
}

/// One compilation the build's javac ran and what it reported.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedCompilation {
    /// The build module whose compilation it was, by its model id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// The class output directory, `-d`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The `-proc:` mode, `none`, `only` or `full`, when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proc: Option<String>,
    /// The processors `-processor` names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub processors: Vec<String>,
    /// What javac reported, in its order.
    #[serde(default)]
    pub diagnostics: Vec<CapturedDiagnostic>,
    /// The class files the compilation's processors generated, which javac
    /// reads as roots of its next round (ADR-0605).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated: Vec<CapturedClass>,
}

/// One class file a processor generated through its `Filer`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedClass {
    /// The class's binary name.
    pub name: String,
    /// The class file, absolute, inside the project.
    pub file: String,
}

/// One diagnostic the build's javac reported.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedDiagnostic {
    /// Kotlin compiler reports have no javac annotation processor.
    #[serde(default)]
    pub kotlinc: bool,
    /// javac's key, as `compiler.err.proc.messager`.
    pub key: String,
    /// `ERROR`, `WARNING`, `MANDATORY_WARNING` or `NOTE`.
    pub kind: String,
    /// The file, absolute, with its one-based line and column; none for a
    /// diagnostic of the compilation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub line: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub column: u32,
    /// javac's position, an index into the file's UTF-16 code units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    /// The hash of the file's text when the sync read it, in hexadecimal
    /// (`vlie_common::ContentHash`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_hash: Option<String>,
    /// The message, bounded and free of control characters.
    pub message: String,
    /// The processor whose call reported it, by binary name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processor: Option<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Writes `model` as the project's `.vlie/captured.json`.
///
/// # Errors
/// What making the directory or writing the file gives.
pub fn write_captured(root: &Path, model: &CapturedModel) -> std::io::Result<()> {
    let path = root.join(".vlie").join(CAPTURED_FILE);
    vlie_common::fs::write_atomic(&path, |file| {
        serde_json::to_writer_pretty(file, model).map_err(std::io::Error::other)
    })
}

/// Removes `.vlie/captured.json` under `root`, if there is one.
///
/// # Errors
///
/// What removing the file gives, other than that there is none.
pub(in crate::sync) fn discard_captured(root: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(root.join(".vlie").join(CAPTURED_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The captured diagnostics of the project at `root`, when its last sync
/// wrote any and the file reads as the current format.
pub fn load_captured(root: &Path) -> Option<CapturedModel> {
    let path = root.join(".vlie").join(CAPTURED_FILE);
    vlie_common::filesystem::check_workspace(&path).ok()?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut model: CapturedModel = serde_json::from_str(&text).ok()?;
    if let Some(session) = crate::path_map::SessionPaths::in_worker().ok()? {
        for compilation in &mut model.compilations {
            for path in compilation
                .output
                .iter_mut()
                .chain(
                    compilation
                        .diagnostics
                        .iter_mut()
                        .filter_map(|diagnostic| diagnostic.file.as_mut()),
                )
                .chain(
                    compilation
                        .generated
                        .iter_mut()
                        .map(|class| &mut class.file),
                )
            {
                let translated = session
                    .model_target(root, Path::new(path))
                    .and_then(|target| {
                        session.check_workspace(&target)?;
                        Ok(target)
                    });
                match translated {
                    Ok(target) => *path = target.to_string_lossy().into_owned(),
                    Err(error) => {
                        tracing::warn!(%error, "captured project data contains an unauthorized path");
                        return None;
                    }
                }
            }
        }
    }
    (model.version == CAPTURED_VERSION).then_some(model)
}
