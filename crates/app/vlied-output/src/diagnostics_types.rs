// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic reporting types, path relativization, and stale-model notice
//! shared across `vlied-output`, `vlied-engine`, and `vlied`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};

/// Synthetic file path used when checking source text piped on standard input.
pub const STDIN_NAME: &str = "<stdin>";

/// A diagnostic located in a specific file, for CLI reporting.
#[derive(Clone)]
pub struct FileDiagnostic {
    /// Path to the source file, relative to the project root (or `<stdin>`).
    pub path: PathBuf,
    /// The file's full source text, for resolving the diagnostic's byte range
    /// to a line/character position (see [`crate::output`]) and, for
    /// [`crate::agent`], for re-parsing to a CST.
    pub source: Arc<str>,
    /// The file's language, for [`crate::agent`] to pick the right re-parse
    /// entry point.
    pub language: Language,
    /// The diagnostic produced by the analysis pass.
    pub diagnostic: Diagnostic,
    /// A panic interrupted analysis of at least one view of this file.
    pub partial: bool,
    /// `quickfix` code actions resolved against the same snapshot as this diagnostic.
    pub fixes: Vec<serde_json::Value>,
    /// The diagnostic's effective severity, resolved against configuration.
    pub severity: Severity,
    /// The javac lint category that switches the diagnostic in the javac of
    /// its compilation, or `None` where no category does.
    pub lint: Option<&'static str>,
    /// The diagnostic's related locations, each resolved to its file's path
    /// and text (REQ-3420). Empty for most diagnostics.
    pub related: Vec<RelatedLocation>,
    /// The compilations that report the diagnostic, for a file several
    /// compilations compile when only some of them report it (SPC-0240).
    pub compilations: Vec<String>,
    /// The build module of a diagnostic of a compilation as a whole, which
    /// has no position: `path` is then the module's build descriptor, and
    /// the formatters print no line. `None` for a diagnostic in a source file.
    pub module: Option<String>,
}

/// A related location of a [`FileDiagnostic`], resolved for reporting.
#[derive(Clone)]
pub struct RelatedLocation {
    /// The location's file, relative to the project root like
    /// [`FileDiagnostic::path`].
    pub path: PathBuf,
    /// That file's full source text, for resolving `range` to a position.
    pub source: Arc<str>,
    /// The location's byte range in that file.
    pub range: rowan::TextRange,
    /// What the location is, such as "first declared here".
    pub message: String,
}

/// `path` as a report names it: relative to `project_root` where it lies
/// below it.
#[must_use]
pub fn relativize(path: &Path, project_root: &Path) -> PathBuf {
    // Text read from stdin is named alone, whatever directory it is checked in.
    if path.file_name().is_some_and(|name| name == STDIN_NAME) {
        return PathBuf::from(STDIN_NAME);
    }
    path.strip_prefix(project_root)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Constructs a stale-project-model diagnostic when build inputs changed
/// since the last sync and `min_severity` permits it.
#[must_use]
pub fn stale_model_diagnostic(
    project_root: &Path,
    changed: &[vlie_sync_dispatch::StaleInput],
    min_severity: Option<Severity>,
) -> Option<FileDiagnostic> {
    let kind = DiagnosticKind::ProjectModelStale;
    let severity = kind.default_severity();
    if min_severity.is_some_and(|least| severity > least) {
        return None;
    }
    let anchor = vlie_sync_dispatch::stale_anchors(project_root, changed)
        .into_iter()
        .next()?;
    Some(FileDiagnostic {
        path: relativize(&anchor, project_root),
        source: Arc::from(""),
        language: Language::Java,
        diagnostic: Diagnostic::of_compilation(kind, []),
        severity,
        lint: kind.javac_lint(),
        related: Vec::new(),
        fixes: Vec::new(),
        compilations: Vec::new(),
        partial: false,
        module: None,
    })
}
