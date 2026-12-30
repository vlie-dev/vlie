// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic output formatters for `vlie check` — text, compact, JSON
//! (NDJSON), SARIF 2.1.0, agent (NDJSON), GitHub Actions, and GitLab Code
//! Quality. Each formatter is a pure `&[FileDiagnostic] -> String` function;
//! [`render`] picks among them by the `--format` flag's [`OutputFormat`].
//!
//! Schemas follow `project/specs/SPC-0760-cli-output-formats.md`.

mod baseline;
mod fix_lines;
mod gitlab;
pub mod limit;
pub mod path_translation;

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie::cli::OutputFormat;
use vlie_common::{DiagnosticTag, Severity};
use vlie_parser::LineIndex;

use crate::{FileDiagnostic, WatchOptions};

pub use self::baseline::suppress_baseline;
pub use self::gitlab::format as format_gitlab;

/// A diagnostic with its file-relative position resolved to 0-indexed line
/// and UTF-16 column offsets, and its severity/code/message pre-extracted —
/// the common shape every formatter in this module renders from.
struct Located<'a> {
    rule: Option<&'static str>,
    fixes: &'a [serde_json::Value],
    path: PathBuf,
    start_line: u32,
    start_col: u32,
    end_line: u32,
    end_col: u32,
    /// The 0-indexed position javac reports the diagnostic at, where it
    /// records one apart from its range's start.
    reported: Option<(u32, u32)>,
    severity: Severity,
    default_severity: Severity,
    code: &'static str,
    name: &'static str,
    message: String,
    tags: &'static [&'static str],
    related: Vec<LocatedRelated>,
    /// The build module of a compilation-level diagnostic, which has no
    /// source line.
    module: Option<String>,
}

/// A related location resolved to 0-indexed line and UTF-16 column positions,
/// matching [`Located`].
struct LocatedRelated {
    path: PathBuf,
    start_line: u32,
    start_col: u32,
    end_line: u32,
    end_col: u32,
    message: String,
}

/// Resolves a UTF-8 byte offset in `source` to a 0-indexed `(line, utf16_col)`
/// position following the LSP convention (`REQ-3213`).
pub(crate) fn line_col_utf16(index: &LineIndex, source: &str, offset: u32) -> (u32, u32) {
    let (line, byte_col) = index.line_col(offset);
    let col = index.to_utf16_col(source, line, byte_col);
    (line, col)
}

fn cached_line_index<'c>(
    cache: &'c mut FxHashMap<(usize, usize), LineIndex>,
    source: &str,
) -> &'c LineIndex {
    let key = (source.as_ptr() as usize, source.len());
    cache.entry(key).or_insert_with(|| LineIndex::new(source))
}

fn locate_related(
    r: &crate::RelatedLocation,
    cache: &mut FxHashMap<(usize, usize), LineIndex>,
) -> LocatedRelated {
    let index = cached_line_index(cache, &r.source);
    let (start_line, start_col) = line_col_utf16(index, &r.source, r.range.start().into());
    let (end_line, end_col) = line_col_utf16(index, &r.source, r.range.end().into());
    LocatedRelated {
        path: r.path.clone(),
        start_line,
        start_col,
        end_line,
        end_col,
        message: r.message.clone(),
    }
}

/// The diagnostic's tags in LSP's spelling, for the JSON and SARIF formats.
fn tag_names(tag: Option<DiagnosticTag>) -> &'static [&'static str] {
    match tag {
        None => &[],
        Some(DiagnosticTag::Unnecessary) => &["unnecessary"],
        Some(DiagnosticTag::Deprecated) => &["deprecated"],
    }
}

/// The diagnostic's message, followed by ` [only in a, b]` when only some
/// compilations of its file report it.
pub(crate) fn labelled_message(d: &FileDiagnostic) -> String {
    vlie_service::diagnostics::labelled_message(&d.diagnostic, &d.compilations, d.partial)
}

/// Resolves every diagnostic's byte range to line/character positions and
/// sorts by `(file, line, col, code)` with ties broken by
/// `(end_line, end_col, message, module)` — the determinism guarantee every
/// formatter relies on (see the Determinism Guarantee in `SPC-0760`'s
/// "Behaviour").
fn locate_all(diagnostics: &[FileDiagnostic]) -> Vec<Located<'_>> {
    let mut line_indices: FxHashMap<(usize, usize), LineIndex> = FxHashMap::default();
    let mut out: Vec<Located<'_>> = diagnostics
        .iter()
        .map(|d| {
            let index = cached_line_index(&mut line_indices, &d.source);
            let range = d.diagnostic.range;
            let (start_line, start_col) = line_col_utf16(index, &d.source, range.start().into());
            let (end_line, end_col) = line_col_utf16(index, &d.source, range.end().into());
            let reported_at = d.diagnostic.reported_at();
            let reported = (reported_at != range.start())
                .then(|| line_col_utf16(index, &d.source, reported_at.into()));
            let related = d
                .related
                .iter()
                .map(|r| locate_related(r, &mut line_indices))
                .collect();
            Located {
                rule: d.diagnostic.kind.javac_lint(),
                fixes: &d.fixes,
                path: d.path.clone(),
                start_line,
                start_col,
                end_line,
                end_col,
                reported,
                severity: d.severity,
                default_severity: d.diagnostic.kind.default_severity(),
                code: d.diagnostic.code(),
                name: d.diagnostic.kind.name(),
                message: labelled_message(d),
                tags: tag_names(d.diagnostic.kind.tag()),
                related,
                module: d.module.clone(),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        (
            &a.path,
            a.start_line,
            a.start_col,
            a.code,
            a.end_line,
            a.end_col,
            &a.message,
            &a.module,
        )
            .cmp(&(
                &b.path,
                b.start_line,
                b.start_col,
                b.code,
                b.end_line,
                b.end_col,
                &b.message,
                &b.module,
            ))
    });
    out
}

/// Renders diagnostics as human-readable text, one line each:
/// `file:line:col: severity[code]: message` (1-indexed line/col), followed by
/// up to three shell-safe `fix:` command lines per diagnostic (`REQ-0733`).
///
/// `color` selects ANSI severity coloring; the caller decides whether stdout
/// is a TTY (not this function's concern — it is a pure formatter).
pub fn format_text(diagnostics: &[FileDiagnostic], color: bool) -> String {
    format_text_in_project(diagnostics, color, None)
}

/// Renders diagnostics in `text` format, including `--project-dir <dir>` in
/// emitted `fix:` commands when `project_dir` is `Some` (a non-default project
/// root passed to `vlie check`).
pub fn format_text_in_project(
    diagnostics: &[FileDiagnostic],
    color: bool,
    project_dir: Option<&Path>,
) -> String {
    let mut out = String::new();
    for d in locate_all(diagnostics) {
        let (label, code_ansi, reset) = if color {
            (severity_ansi_label(d.severity), "\x1b[1m", "\x1b[0m")
        } else {
            (severity_plain_label(d.severity), "", "")
        };
        // A compilation-level diagnostic has no line, so it names its module
        // after the message.
        match &d.module {
            Some(module) => {
                let _ = writeln!(
                    out,
                    "{}: {label}[{code_ansi}{}{reset}]: {} [module {module}]",
                    d.path.display(),
                    d.code,
                    d.message,
                );
            }
            None => {
                let line = d.start_line.saturating_add(1);
                let col = d.start_col.saturating_add(1);
                let _ = writeln!(
                    out,
                    "{}:{line}:{col}: {label}[{code_ansi}{}{reset}]: {}",
                    d.path.display(),
                    d.code,
                    d.message,
                );
                fix_lines::write_text_fix_lines(&mut out, &d.path, line, col, d.fixes, project_dir);
            }
        }
    }
    out
}

/// Replaces `\r\n`, `\r`, and `\n` with a single space so compact output
/// stays strictly one line per diagnostic (`SPC-0760`).
fn sanitize_single_line(message: &str) -> Cow<'_, str> {
    if !message.contains(['\r', '\n']) {
        return Cow::Borrowed(message);
    }
    let mut out = String::with_capacity(message.len());
    let mut chars = message.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                let _ = chars.next_if_eq(&'\n');
                out.push(' ');
            }
            '\n' => out.push(' '),
            _ => out.push(ch),
        }
    }
    Cow::Owned(out)
}

/// Renders diagnostics in the compact single-line machine format (`REQ-3214`):
/// `file:startLine:startCol:endLine:endCol: severity: code: message`
/// (1-indexed positions, `/` path separators, no ANSI sequences).
///
/// Compilation-level diagnostics keep the same 8-field shape (at `1:1:1:1`)
/// with ` [module <name>]` appended to the message.
pub fn format_compact(diagnostics: &[FileDiagnostic]) -> String {
    let mut out = String::new();
    for d in locate_all(diagnostics) {
        let path = path_to_json_string(&d.path);
        let severity = severity_plain_label(d.severity);
        let message = sanitize_single_line(&d.message);
        match &d.module {
            Some(module) => {
                let _ = writeln!(
                    out,
                    "{path}:1:1:1:1: {severity}: {}: {message} [module {module}]",
                    d.code,
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "{path}:{}:{}:{}:{}: {severity}: {}: {message}",
                    d.start_line.saturating_add(1),
                    d.start_col.saturating_add(1),
                    d.end_line.saturating_add(1),
                    d.end_col.saturating_add(1),
                    d.code,
                );
            }
        }
    }
    out
}

/// The word for `severity`: `error`, `warning`, `information` or `hint` — the
/// same vocabulary `.vlie.toml` and `--min-severity` accept, and
/// the one every machine-read format (`json`, `agent`) and the plain-text
/// format use. `pub(crate)` for [`crate::agent`], which has no ANSI variant
/// of its own to need.
pub(crate) fn severity_plain_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "information",
        Severity::Hint => "hint",
    }
}

fn severity_ansi_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "\x1b[1;31merror\x1b[0m",
        Severity::Warning => "\x1b[1;33mwarning\x1b[0m",
        Severity::Information => "\x1b[1;36minformation\x1b[0m",
        Severity::Hint => "\x1b[1;34mhint\x1b[0m",
    }
}

/// Renders `diagnostics` in `format`. `color` is consulted only by
/// [`Text`](OutputFormat::Text) — the caller decides whether stdout is a
/// TTY. `tool_version` is embedded in the SARIF `tool.driver.version`
/// field and ignored by the other formats.
pub fn render(
    format: OutputFormat,
    diagnostics: &[FileDiagnostic],
    color: bool,
    tool_version: &str,
) -> String {
    match format {
        OutputFormat::Text => format_text(diagnostics, color),
        OutputFormat::Compact => format_compact(diagnostics),
        OutputFormat::Json => format_json(diagnostics),
        OutputFormat::Sarif => format_sarif(diagnostics, tool_version),
        OutputFormat::Agent => crate::agent::format_agent(diagnostics),
        OutputFormat::Github => format_github(diagnostics),
        OutputFormat::Gitlab => format_gitlab(diagnostics),
    }
}

/// Render diagnostics and the workspace extension notice in JSON output.
pub fn render_with_skipped_extensions(
    format: OutputFormat,
    diagnostics: &[FileDiagnostic],
    color: bool,
    tool_version: &str,
    skipped: &[PathBuf],
) -> String {
    let mut rendered = render(format, diagnostics, color, tool_version);
    if format == OutputFormat::Json && !skipped.is_empty() {
        let notice = serde_json::json!({
            "skipped_extensions": skipped.iter().map(|path| path_to_json_string(path)).collect::<Vec<_>>(),
            "message": vlie_workspace::skipped_extensions_notice(skipped, vlie_project::TrustPolicy::UserList),
        });
        let _ = writeln!(rendered, "{notice}");
    }
    rendered
}

/// Normalize, sort, and deduplicate text provenance records by `/`-normalized
/// path, keeping the last entry when duplicate paths appear.
pub(crate) fn normalize_text_sources(
    sources: &[(PathBuf, vlie_lsp::session::TextSource)],
) -> Vec<(String, vlie_lsp::session::TextSource)> {
    let mut by_path: FxHashMap<String, vlie_lsp::session::TextSource> = FxHashMap::default();
    for (path, source) in sources {
        by_path.insert(path_to_json_string(path), *source);
    }
    let mut normalized: Vec<(String, vlie_lsp::session::TextSource)> = by_path.into_iter().collect();
    normalized.sort_by(|a, b| a.0.cmp(&b.0));
    normalized
}

fn source_record(path: &str, source: vlie_lsp::session::TextSource) -> serde_json::Value {
    serde_json::json!({
        "file": path,
        "text_source": source.name(),
    })
}

/// Publish a diagnostic report to `--output`, after checking the worker's
/// filesystem scope and translating paths to the client's spelling.
///
/// # Errors
/// Returns an error if path validation, translation, or atomic publication fails.
pub fn write_report(path: &Path, rendered: &str) -> std::io::Result<()> {
    vlie_common::filesystem::check_workspace(path)?;
    // Atomic replacement also writes to the parent directory. Validate it
    // separately, including when the destination is a symbolic link.
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    vlie_common::filesystem::check_workspace(parent)?;
    let rendered = path_translation::in_worker(rendered)?;
    vlie::atomic_output::write(path, rendered.as_bytes())
}

fn check_document(
    format: OutputFormat,
    diagnostics: &[FileDiagnostic],
    tool_version: &str,
    text_sources: &[(PathBuf, vlie_lsp::session::TextSource)],
) -> Option<serde_json::Value> {
    match format {
        OutputFormat::Sarif => Some(sarif_document(diagnostics, tool_version, text_sources)),
        OutputFormat::Gitlab => Some(gitlab::document(diagnostics, text_sources)),
        _ => None,
    }
}

/// Render a watch report, framing a document on stdout as one JSON line.
pub(crate) fn render_watch_check(
    options: &WatchOptions<'_>,
    diagnostics: &[FileDiagnostic],
    skipped: &[PathBuf],
    text_sources: &[(PathBuf, vlie_lsp::session::TextSource)],
) -> String {
    if options.output_path.is_none()
        && let Some(document) =
            check_document(options.format, diagnostics, crate::version(), text_sources)
    {
        return format!("{document}\n");
    }
    render_check(
        options.format,
        diagnostics,
        options.color,
        crate::version(),
        skipped,
        text_sources,
    )
}

/// Render a check with the text provenance of unsaved editor buffers.
pub fn render_check(
    format: OutputFormat,
    diagnostics: &[FileDiagnostic],
    color: bool,
    tool_version: &str,
    skipped: &[PathBuf],
    text_sources: &[(PathBuf, vlie_lsp::session::TextSource)],
) -> String {
    render_check_in_project(
        format,
        diagnostics,
        color,
        tool_version,
        skipped,
        text_sources,
        None,
    )
}

/// Render a check with text provenance and optional non-default `project_dir`
/// for `text` format `fix:` commands (`REQ-0733`).
pub fn render_check_in_project(
    format: OutputFormat,
    diagnostics: &[FileDiagnostic],
    color: bool,
    tool_version: &str,
    skipped: &[PathBuf],
    text_sources: &[(PathBuf, vlie_lsp::session::TextSource)],
    project_dir: Option<&Path>,
) -> String {
    if let Some(document) = check_document(format, diagnostics, tool_version, text_sources) {
        return serde_json::to_string_pretty(&document).unwrap_or_default();
    }
    let render_base = || {
        if format == OutputFormat::Text && project_dir.is_some() {
            format_text_in_project(diagnostics, color, project_dir)
        } else {
            render_with_skipped_extensions(format, diagnostics, color, tool_version, skipped)
        }
    };
    if text_sources.is_empty() {
        return render_base();
    }
    let mut rendered = render_base();
    let sources = normalize_text_sources(text_sources);
    if matches!(format, OutputFormat::Json | OutputFormat::Agent) {
        let by_path: FxHashMap<&str, vlie_lsp::session::TextSource> = sources
            .iter()
            .map(|(path, source)| (path.as_str(), *source))
            .collect();
        let mut output = String::new();
        for line in rendered.lines() {
            if let Ok(mut object) = serde_json::from_str::<serde_json::Value>(line) {
                if let Some(source) = object["file"]
                    .as_str()
                    .and_then(|file| by_path.get(file).copied())
                {
                    object["text_source"] = serde_json::json!(source.name());
                }
                let _ = writeln!(output, "{object}");
            } else {
                let _ = writeln!(output, "{line}");
            }
        }
        for (path, source) in &sources {
            let object = source_record(path, *source);
            let _ = writeln!(output, "{object}");
        }
        return output;
    }
    if format == OutputFormat::Github {
        for (path, source) in &sources {
            let escaped = escape_github_property(path);
            let _ = writeln!(rendered, "{escaped}: text_source={}", source.name());
        }
    } else {
        for (path, source) in &sources {
            let _ = writeln!(rendered, "{path}: text_source={}", source.name());
        }
    }
    rendered
}

/// Resolve the diagnostic actions together before the check releases its database.
pub(crate) fn quick_fixes<'a>(
    db: &vlie_salsa::VlieDatabase,
    file: vlie_salsa::SourceFile,
    diagnostics: impl ExactSizeIterator<Item = &'a vlie_common::Diagnostic>,
    options: &vlie_formatter::FormatOptions,
) -> Vec<Vec<serde_json::Value>> {
    let context = vlie_lsp::edits::EditContext::default();
    let mut converter = vlie_lsp::edits::WorkspaceEditConverter::new(db, &context);
    vlie_service::fixes::resolve_quick_fixes(db, file, diagnostics, options, |tx| {
        serde_json::to_value(converter.convert(tx).ok()?).ok()
    })
    .into_iter()
    .map(|fixes| {
        fixes
            .into_iter()
            .map(|fix| serde_json::json!({"id": fix.id, "title": fix.title, "edit": fix.edit}))
            .collect()
    })
    .collect()
}

/// Render one JSON object per diagnostic, including validated fixes (REQ-9801).
pub fn format_json(diagnostics: &[FileDiagnostic]) -> String {
    let mut out = String::new();
    for object in json_objects(diagnostics) {
        let _ = writeln!(out, "{object}");
    }
    out
}

/// The object [`format_json`] prints for each diagnostic, in its order.
pub(crate) fn json_objects(diagnostics: &[FileDiagnostic]) -> Vec<serde_json::Value> {
    locate_all(diagnostics).iter().map(json_object).collect()
}

/// The line [`format_text`] prints without color for the diagnostic whose
/// [`format_json`] object is `object`.
pub fn text_of_json(object: &serde_json::Value) -> String {
    let text = |field: &str| object[field].as_str().unwrap_or_default();
    let (file, severity, code) = (text("file"), text("severity"), text("code"));
    let message = text("message");
    if let Some(module) = object["module"].as_str() {
        return format!("{file}: {severity}[{code}]: {message} [module {module}]");
    }
    let start = &object["range"]["start"];
    let one_indexed = |part: &str| u128::from(start[part].as_u64().unwrap_or_default()) + 1;
    format!(
        "{file}:{}:{}: {severity}[{code}]: {message}",
        one_indexed("line"),
        one_indexed("character"),
    )
}

fn json_object(d: &Located<'_>) -> serde_json::Value {
    let mut object = serde_json::json!({
        "file": path_to_json_string(&d.path),
        "range": {
            "start": { "line": d.start_line, "character": d.start_col },
            "end": { "line": d.end_line, "character": d.end_col },
        },
        "severity": severity_plain_label(d.severity),
        "code": d.code,
        "message": d.message,
        "tags": d.tags,
        "relatedInformation": d.related.iter().map(|r| serde_json::json!({
            "file": path_to_json_string(&r.path),
            "range": {
                "start": { "line": r.start_line, "character": r.start_col },
                "end": { "line": r.end_line, "character": r.end_col },
            },
            "message": r.message,
        })).collect::<Vec<_>>(),
        "rule": d.rule,
        "fixes": d.fixes,
    });
    if let Some((reported_line, reported_col)) = d.reported {
        object["reportedAt"] =
            serde_json::json!({ "line": reported_line, "character": reported_col });
    }
    if let Some(module) = &d.module {
        object["module"] = serde_json::json!(module);
    }
    object
}

/// SARIF `level`, per `SPC-0760`'s mapping (`error→error`,
/// `warning→warning`, `info→note`). SARIF has no fourth level distinct from `note`, so `Hint`
/// collapses into it too — SARIF consumers (GitHub Code Scanning, etc.) have
/// no lower tier to place it in.
fn severity_sarif_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information | Severity::Hint => "note",
    }
}

/// `path` as the `file` field of a JSON diagnostic writes it.
#[must_use]
pub fn path_to_json_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A version- and OS-stable fingerprint for one diagnostic, shared by SARIF
/// `partialFingerprints["vlie/v1"]` and GitLab Code Quality `fingerprint` so
/// consumers can match a finding across runs and toolchains (`REQ-3216`): the
/// 64-bit xxHash3 digest over length-framed `/` normalized path bytes,
/// little-endian 0-indexed line/UTF-16-column bounds, and length-framed
/// diagnostic code bytes, formatted as 16 lowercase hex digits.
fn diagnostic_fingerprint(d: &Located<'_>) -> String {
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    let path = path_to_json_string(&d.path);
    hasher.update(&(path.len() as u64).to_le_bytes());
    hasher.update(path.as_bytes());
    hasher.update(&d.start_line.to_le_bytes());
    hasher.update(&d.start_col.to_le_bytes());
    hasher.update(&d.end_line.to_le_bytes());
    hasher.update(&d.end_col.to_le_bytes());
    hasher.update(&(d.code.len() as u64).to_le_bytes());
    hasher.update(d.code.as_bytes());
    format!("{:016x}", hasher.digest())
}

fn severity_github_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information | Severity::Hint => "notice",
    }
}

fn escape_github_property(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '\r' => out.push_str("%0D"),
            '\n' => out.push_str("%0A"),
            ':' => out.push_str("%3A"),
            ',' => out.push_str("%2C"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_github_data(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '\r' => out.push_str("%0D"),
            '\n' => out.push_str("%0A"),
            _ => out.push(ch),
        }
    }
    out
}

/// Renders diagnostics as GitHub Actions workflow commands (`REQ-8857`), one
/// line per diagnostic in deterministic order:
/// `::<level> file=<path>,line=<l>,endLine=<l>,col=<c>,endColumn=<c>,title=<code>::<message>`
/// (1-indexed lines and UTF-16 columns, `/` path separators).
///
/// Compilation-level diagnostics (`REQ-9996`) emit `file=` and `title=` only
/// and append ` [module <name>]` to the message.
pub fn format_github(diagnostics: &[FileDiagnostic]) -> String {
    let mut out = String::new();
    for d in locate_all(diagnostics) {
        let level = severity_github_level(d.severity);
        let path = escape_github_property(&path_to_json_string(&d.path));
        let title = escape_github_property(d.code);
        match &d.module {
            Some(module) => {
                let message = escape_github_data(&format!("{} [module {module}]", d.message));
                let _ = writeln!(out, "::{level} file={path},title={title}::{message}");
            }
            None => {
                let message = escape_github_data(&d.message);
                let _ = writeln!(
                    out,
                    "::{level} file={path},line={},endLine={},col={},endColumn={},title={title}::{message}",
                    d.start_line.saturating_add(1),
                    d.end_line.saturating_add(1),
                    d.start_col.saturating_add(1),
                    d.end_col.saturating_add(1),
                );
            }
        }
    }
    out
}

/// Renders diagnostics as a single SARIF 2.1.0 log, deduplicating rules by
/// code into `runs[0].tool.driver.rules` (`REQ-3228`).
pub fn format_sarif(diagnostics: &[FileDiagnostic], tool_version: &str) -> String {
    serde_json::to_string_pretty(&sarif_document(diagnostics, tool_version, &[]))
        .unwrap_or_default()
}

fn sarif_document(
    diagnostics: &[FileDiagnostic],
    tool_version: &str,
    text_sources: &[(PathBuf, vlie_lsp::session::TextSource)],
) -> serde_json::Value {
    let located = locate_all(diagnostics);

    let mut seen_rules: FxHashSet<&'static str> = FxHashSet::default();
    let mut rules: Vec<(&'static str, &'static str, Severity)> = Vec::new();
    for d in &located {
        if seen_rules.insert(d.code) {
            rules.push((d.code, d.name, d.default_severity));
        }
    }
    rules.sort_by_key(|(code, _, _)| *code);

    let rules_json: Vec<serde_json::Value> = rules
        .iter()
        .map(|(code, name, severity)| {
            serde_json::json!({
                "id": code,
                "name": name,
                "shortDescription": { "text": name },
                "defaultConfiguration": { "level": severity_sarif_level(*severity) },
                "helpUri": format!("https://vlie.dev/diagnostics/{code}"),
            })
        })
        .collect();

    let results_json: Vec<serde_json::Value> = located
        .iter()
        .map(|d| {
            let mut properties = serde_json::json!({ "tags": d.tags });
            if let Some(module) = &d.module {
                properties["module"] = serde_json::json!(module);
            }
            serde_json::json!({
                "ruleId": d.code,
                "partialFingerprints": { "vlie/v1": diagnostic_fingerprint(d) },
                "level": severity_sarif_level(d.severity),
                "message": { "text": d.message },
                "properties": properties,
                "relatedLocations": d.related.iter().enumerate().map(|(id, r)| serde_json::json!({
                    "id": id,
                    "message": { "text": r.message },
                    "physicalLocation": {
                        "artifactLocation": { "uri": path_to_json_string(&r.path) },
                        "region": {
                            "startLine": r.start_line.saturating_add(1),
                            "startColumn": r.start_col.saturating_add(1),
                            "endLine": r.end_line.saturating_add(1),
                            "endColumn": r.end_col.saturating_add(1),
                        }
                    }
                })).collect::<Vec<_>>(),
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": path_to_json_string(&d.path) },
                        "region": {
                            "startLine": d.start_line.saturating_add(1),
                            "startColumn": d.start_col.saturating_add(1),
                            "endLine": d.end_line.saturating_add(1),
                            "endColumn": d.end_col.saturating_add(1),
                        }
                    }
                }]
            })
        })
        .collect();

    let mut doc = serde_json::json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "vlie",
                    "version": tool_version,
                    "rules": rules_json,
                }
            },
            "results": results_json,
        }]
    });

    if !text_sources.is_empty() {
        let sources = normalize_text_sources(text_sources);
        let records: Vec<_> = sources
            .iter()
            .map(|(path, source)| source_record(path, *source))
            .collect();
        doc["runs"][0]["properties"]["textSources"] = serde_json::json!(records);
    }
    doc
}

#[cfg(test)]
mod tests;
