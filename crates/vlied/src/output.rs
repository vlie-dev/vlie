// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic output formatters for `vlie check` — text, compact, JSON
//! (NDJSON), SARIF 2.1.0, GitHub Actions, and GitLab Code Quality. Each
//! formatter is a pure `&[FileDiagnostic] -> String` function; [`render`] picks
//! among them by the `--format` flag's [`OutputFormat`].
//!
//! Schemas follow `project/specs/SPC-0760-cli-output-formats.md`.

pub mod limit;
pub mod path_translation;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use vlie::cli::OutputFormat;
use vlie_common::{DiagnosticTag, Severity};
use vlie_parser::LineIndex;

use crate::FileDiagnostic;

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

fn locate_related(r: &crate::RelatedLocation) -> LocatedRelated {
    let index = LineIndex::new(&r.source);
    let (start_line, start_col) = line_col_utf16(&index, &r.source, r.range.start().into());
    let (end_line, end_col) = line_col_utf16(&index, &r.source, r.range.end().into());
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
    let mut message = d.diagnostic.message().into_owned();
    if !d.compilations.is_empty() {
        let _ = write!(message, " [only in {}]", d.compilations.join(", "));
    }
    if d.partial {
        message.push_str(" [partial analysis]");
    }
    message
}

/// Resolves every diagnostic's byte range to line/character positions and
/// sorts by `(file, line, col, code)` with ties broken by
/// `(end_line, end_col, message, module)` — the determinism guarantee every
/// formatter relies on (see the Determinism Guarantee in `SPC-0760`'s
/// "Behaviour").
fn locate_all(diagnostics: &[FileDiagnostic]) -> Vec<Located<'_>> {
    let mut out: Vec<Located<'_>> = diagnostics
        .iter()
        .map(|d| {
            let index = LineIndex::new(&d.source);
            let range = d.diagnostic.range;
            let (start_line, start_col) = line_col_utf16(&index, &d.source, range.start().into());
            let (end_line, end_col) = line_col_utf16(&index, &d.source, range.end().into());
            let reported_at = d.diagnostic.reported_at();
            let reported = (reported_at != range.start())
                .then(|| line_col_utf16(&index, &d.source, reported_at.into()));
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
                code: d.diagnostic.code(),
                name: d.diagnostic.kind.name(),
                message: labelled_message(d),
                tags: tag_names(d.diagnostic.kind.tag()),
                related: d.related.iter().map(locate_related).collect(),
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
/// `file:line:col: severity[code]: message` (1-indexed line/col).
///
/// `color` selects ANSI severity coloring; the caller decides whether stdout
/// is a TTY (not this function's concern — it is a pure formatter).
pub fn format_text(diagnostics: &[FileDiagnostic], color: bool) -> String {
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
                let _ = writeln!(
                    out,
                    "{}:{}:{}: {label}[{code_ansi}{}{reset}]: {}",
                    d.path.display(),
                    d.start_line + 1,
                    d.start_col + 1,
                    d.code,
                    d.message,
                );
            }
        }
    }
    out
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
        match &d.module {
            Some(module) => {
                let _ = writeln!(
                    out,
                    "{path}:{}:{}:{}:{}: {severity}: {}: {} [module {module}]",
                    d.start_line + 1,
                    d.start_col + 1,
                    d.end_line + 1,
                    d.end_col + 1,
                    d.code,
                    d.message,
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "{path}:{}:{}:{}:{}: {severity}: {}: {}",
                    d.start_line + 1,
                    d.start_col + 1,
                    d.end_line + 1,
                    d.end_col + 1,
                    d.code,
                    d.message,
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
        rendered.push_str(
            &serde_json::json!({
                "skipped_extensions": skipped.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
                "message": vlie_workspace::skipped_extensions_notice(skipped, vlie_project::TrustPolicy::UserList),
            })
            .to_string(),
        );
        rendered.push('\n');
    }
    rendered
}

fn source_record(path: &Path, source: vlie_lsp::session::TextSource) -> serde_json::Value {
    serde_json::json!({
        "file": path_to_json_string(path),
        "text_source": source.name(),
    })
}

fn gitlab_provenance_item(path: &Path, source: vlie_lsp::session::TextSource) -> serde_json::Value {
    let path_str = path_to_json_string(path);
    let source_name = source.name();
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    hasher.update(&(path_str.len() as u64).to_le_bytes());
    hasher.update(path_str.as_bytes());
    hasher.update(b"text_source\0");
    hasher.update(source_name.as_bytes());
    let fingerprint = format!("{:016x}", hasher.digest());
    serde_json::json!({
        "description": format!("text_source={source_name}"),
        "check_name": "text_source",
        "fingerprint": fingerprint,
        "severity": "info",
        "location": {
            "path": path_str,
            "lines": {
                "begin": 1,
            },
        },
        "text_source": source_name,
    })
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
    if text_sources.is_empty() {
        return render_with_skipped_extensions(format, diagnostics, color, tool_version, skipped);
    }
    let mut rendered =
        render_with_skipped_extensions(format, diagnostics, color, tool_version, skipped);
    let mut sources = text_sources.to_vec();
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    sources.dedup();
    if matches!(format, OutputFormat::Json | OutputFormat::Agent) {
        let mut output = String::new();
        for line in rendered.lines() {
            if let Ok(mut object) = serde_json::from_str::<serde_json::Value>(line) {
                if let Some((_, source)) = sources
                    .iter()
                    .find(|(path, _)| object["file"] == path_to_json_string(path))
                {
                    object["text_source"] = serde_json::json!(source.name());
                }
                let _ = writeln!(output, "{object}");
            } else {
                let _ = writeln!(output, "{line}");
            }
        }
        for (path, source) in sources {
            let object = source_record(&path, source);
            let _ = writeln!(output, "{object}");
        }
        return output;
    }
    if format == OutputFormat::Sarif {
        if let Ok(mut log) = serde_json::from_str::<serde_json::Value>(&rendered) {
            let records: Vec<_> = sources
                .iter()
                .map(|(path, source)| source_record(path, *source))
                .collect();
            log["runs"][0]["properties"]["textSources"] = serde_json::json!(records);
            return format!("{log}\n");
        }
    } else if format == OutputFormat::Gitlab {
        if let Ok(mut items) = serde_json::from_str::<Vec<serde_json::Value>>(&rendered) {
            for item in &mut items {
                if let Some((_, source)) = sources
                    .iter()
                    .find(|(path, _)| item["location"]["path"] == path_to_json_string(path))
                {
                    item["text_source"] = serde_json::json!(source.name());
                }
            }
            for (path, source) in sources {
                items.push(gitlab_provenance_item(&path, source));
            }
            if let Ok(pretty) = serde_json::to_string_pretty(&items) {
                return format!("{pretty}\n");
            }
        }
    } else if format == OutputFormat::Github {
        for (path, source) in sources {
            let escaped = escape_github_property(&path_to_json_string(&path));
            let _ = writeln!(rendered, "{escaped}: text_source={}", source.name());
        }
    } else {
        for (path, source) in sources {
            let _ = writeln!(
                rendered,
                "{}: text_source={}",
                path_to_json_string(&path),
                source.name()
            );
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
    let one_indexed = |part: &str| start[part].as_u64().unwrap_or_default() + 1;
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
                    d.start_line + 1,
                    d.end_line + 1,
                    d.start_col + 1,
                    d.end_col + 1,
                );
            }
        }
    }
    out
}

fn severity_gitlab(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "major",
        Severity::Warning => "minor",
        Severity::Information | Severity::Hint => "info",
    }
}

fn gitlab_disambiguated_fingerprint(base: &str, description: &str, ordinal: u32) -> String {
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    hasher.update(&(base.len() as u64).to_le_bytes());
    hasher.update(base.as_bytes());
    hasher.update(&(description.len() as u64).to_le_bytes());
    hasher.update(description.as_bytes());
    hasher.update(&ordinal.to_le_bytes());
    format!("{:016x}", hasher.digest())
}

/// Renders diagnostics as a deterministic GitLab Code Quality JSON array
/// (`REQ-8857`).
pub fn format_gitlab(diagnostics: &[FileDiagnostic]) -> String {
    let mut seen_base: FxHashMap<String, u32> = FxHashMap::default();
    let mut used: FxHashSet<String> = FxHashSet::default();
    let items: Vec<serde_json::Value> = locate_all(diagnostics)
        .iter()
        .map(|d| {
            let description = match &d.module {
                Some(module) => format!("{} [module {module}]", d.message),
                None => d.message.clone(),
            };
            let begin = if d.module.is_some() {
                1
            } else {
                d.start_line + 1
            };
            let base = diagnostic_fingerprint(d);
            let count = seen_base.entry(base.clone()).or_insert(0);
            let fingerprint = if *count == 0 && used.insert(base.clone()) {
                *count = 1;
                base
            } else {
                let mut ordinal = (*count).max(1);
                let fp = loop {
                    let candidate = gitlab_disambiguated_fingerprint(&base, &description, ordinal);
                    ordinal += 1;
                    if used.insert(candidate.clone()) {
                        break candidate;
                    }
                };
                *count = ordinal;
                fp
            };
            serde_json::json!({
                "description": description,
                "check_name": d.code,
                "fingerprint": fingerprint,
                "severity": severity_gitlab(d.severity),
                "location": {
                    "path": path_to_json_string(&d.path),
                    "lines": {
                        "begin": begin,
                    },
                },
            })
        })
        .collect();
    serde_json::to_string_pretty(&items).unwrap_or_default()
}

/// Renders diagnostics as a single SARIF 2.1.0 log, deduplicating rules by
/// code into `runs[0].tool.driver.rules` (`REQ-3228`).
pub fn format_sarif(diagnostics: &[FileDiagnostic], tool_version: &str) -> String {
    let located = locate_all(diagnostics);

    let mut rules: Vec<(&'static str, &'static str, Severity)> = Vec::new();
    for d in &located {
        if !rules.iter().any(|(code, _, _)| *code == d.code) {
            rules.push((d.code, d.name, d.severity));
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
                            "startLine": r.start_line + 1,
                            "startColumn": r.start_col + 1,
                            "endLine": r.end_line + 1,
                            "endColumn": r.end_col + 1,
                        }
                    }
                })).collect::<Vec<_>>(),
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": path_to_json_string(&d.path) },
                        "region": {
                            "startLine": d.start_line + 1,
                            "startColumn": d.start_col + 1,
                            "endLine": d.end_line + 1,
                            "endColumn": d.end_col + 1,
                        }
                    }
                }]
            })
        })
        .collect();

    let doc = serde_json::json!({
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

    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

#[cfg(test)]
mod tests;
