// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parsers for the diagnostic lines `javac`, `kotlinc` and `vlie check` print.
//!
//! Each parser keeps errors and warnings, each with its level, because the
//! oracle compares warnings as well as errors and counts a compiler warning
//! that Vlie reports as an error as a false positive (ADR-0395). Notes, hints
//! and summary lines are dropped.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// The level of one diagnostic, on the scale both compilers share.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
}

/// One diagnostic a tool reported, with a 1-based line and column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolDiagnostic {
    /// The path as the tool printed it.
    pub file: String,
    pub line: u32,
    pub column: u32,
    /// The full javac key such as `compiler.err.prob.found.req`, the kotlinc
    /// diagnostic name or the Vlie code.
    pub key: String,
    pub level: Level,
    /// The first `compiler.misc` fragment javac prints in the arguments, such
    /// as `compiler.misc.inconvertible.types`.
    pub fragment: Option<String>,
    /// The symbol kind javac prints as the first argument, such as `variable`
    /// for `kindname.variable`.
    pub kind: Option<String>,
    /// Vlie's range past its start and the position it records as javac's;
    /// `None` for a compiler, which reports a position only.
    pub span: Option<Span>,
    /// The related locations Vlie gives the diagnostic, such as each call a
    /// this-escape warning follows; empty for a compiler, which reports each
    /// such location as a diagnostic of its own.
    pub related: Vec<Related>,
    /// The build module Vlie names for a diagnostic of a compilation as a
    /// whole, which has no position; `None` for every other diagnostic.
    pub module: Option<String>,
}

/// One related location of a Vlie diagnostic, 1-based like
/// [`ToolDiagnostic`]'s position, with its exclusive end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Related {
    /// The path as Vlie printed it.
    pub file: String,
    pub start: (u32, u32),
    pub end: (u32, u32),
}

impl Related {
    /// Whether the location marks the position `(line, column)` in `file`:
    /// its range holds it, or its empty range starts at it.
    pub fn marks(&self, file: &str, at: (u32, u32)) -> bool {
        self.file == file
            && ((self.start <= at && at < self.end) || (self.start == self.end && at == self.start))
    }
}

/// The rest of a Vlie diagnostic's range, 1-based like [`ToolDiagnostic`]'s
/// start: the exclusive end, and the position it records as javac's when it
/// records one apart from its start (ADR-0531).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub end: (u32, u32),
    pub reported: Option<(u32, u32)>,
}

impl ToolDiagnostic {
    /// Whether the diagnostic marks javac's position `(line, column)`: its
    /// range holds it, its empty range starts at it, or it records it. A
    /// diagnostic with no span, a compiler's, marks its own position only.
    pub fn marks(&self, at: (u32, u32)) -> bool {
        let start = (self.line, self.column);
        match self.span {
            None => start == at,
            Some(span) => {
                (start <= at && at < span.end)
                    || (start == span.end && at == start)
                    || span.reported == Some(at)
            }
        }
    }
}

impl ToolDiagnostic {
    /// A diagnostic with no javac fragment or symbol kind, as kotlinc and
    /// Vlie report them.
    pub fn new(file: String, line: u32, column: u32, key: String, level: Level) -> Self {
        ToolDiagnostic {
            file,
            line,
            column,
            key,
            level,
            fragment: None,
            kind: None,
            span: None,
            related: Vec::new(),
            module: None,
        }
    }
}

/// Parses one line of `javac -XDrawDiagnostics` output.
///
/// The line reads `Name.java:2:22: compiler.err.prob.found.req: (...)` or
/// `/p/Name.java:3:14: compiler.warn.raw.class.use: ...`, with the file's
/// base name or, from the project oracle's launcher, its full path, which
/// may itself hold a `:`. The arguments after the key may hold a
/// `compiler.misc` fragment and, first, a `kindname` symbol kind, which the
/// result keeps.
pub fn parse_javac_line(line: &str) -> Option<ToolDiagnostic> {
    let (head, _) = line.split_once(": compiler.")?;
    let mut parts = head.rsplitn(3, ':');
    let column = parts.next()?.trim().parse().ok()?;
    let line_no = parts.next()?.trim().parse().ok()?;
    let file = parts.next()?.trim();
    let rest = &line[head.len() + 2..];
    let level = if rest.starts_with("compiler.err.") {
        Level::Error
    } else if rest.starts_with("compiler.warn.") {
        Level::Warning
    } else {
        return None;
    };
    let (key, args) = match rest.split_once(':') {
        Some((key, args)) => (key.trim(), args.trim()),
        None => (rest.trim(), ""),
    };
    Some(ToolDiagnostic {
        file: file.to_string(),
        line: line_no,
        column,
        key: key.to_string(),
        level,
        fragment: javac_fragment(args),
        kind: javac_kind(args),
        span: None,
        related: Vec::new(),
        module: None,
    })
}

/// The first `compiler.misc.*` fragment in javac's arguments.
fn javac_fragment(args: &str) -> Option<String> {
    let start = args.find("compiler.misc.")?;
    let fragment = &args[start..];
    let end = fragment
        .find(|c: char| c == ':' || c == ')' || c == ',' || c.is_whitespace())
        .unwrap_or(fragment.len());
    Some(fragment[..end].to_string())
}

/// The symbol kind javac prints as the first argument, as in
/// `kindname.variable, undefinedVar, ...`.
fn javac_kind(args: &str) -> Option<String> {
    let first = args.split(',').next()?.trim();
    let kind = first.strip_prefix("kindname.")?;
    (!kind.is_empty()).then(|| kind.to_string())
}

/// Parses one line of `kotlinc -Xrender-internal-diagnostic-names` output.
///
/// The line reads `src/C.kt:2:14: error: [INITIALIZER_TYPE_MISMATCH] ...` or
/// `src/C.kt:4:4: warning: [UNNECESSARY_NOT_NULL_ASSERTION] ...`.
pub fn parse_kotlinc_line(line: &str) -> Option<ToolDiagnostic> {
    let (location, level, message) = split_kotlinc_line(line)?;
    let (key, _) = message.strip_prefix('[')?.split_once(']')?;
    let (file, line_no, column) = kotlinc_position(location)?;
    Some(ToolDiagnostic::new(
        file.to_string(),
        line_no,
        column,
        key.to_string(),
        level,
    ))
}

/// The key that a kotlinc error or warning at no position counts by, or
/// `None` for a line that is no such diagnostic: the name in brackets, or for
/// a message without one, as `warning: language version 2.1 is deprecated`,
/// its level.
pub fn unplaced_kotlinc_key(line: &str) -> Option<String> {
    let (location, level, message) = split_kotlinc_line(line)?;
    // Another line quotes source text, which may read as anything.
    if !location.is_empty() && kotlinc_position(location).is_none() {
        return None;
    }
    let name = message
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .map(|(name, _)| name);
    let unnamed = match level {
        Level::Error => "error",
        Level::Warning => "warning",
    };
    Some(name.unwrap_or(unnamed).to_string())
}

/// `line` cut at its level, the first one in it: a message may quote another.
fn split_kotlinc_line(line: &str) -> Option<(&str, Level, &str)> {
    [("error: ", Level::Error), ("warning: ", Level::Warning)]
        .into_iter()
        .filter_map(|(word, level)| {
            let at = line
                .match_indices(word)
                .map(|(at, _)| at)
                .find(|&at| at == 0 || line[..at].ends_with(": "))?;
            let location = line[..at].strip_suffix(": ").unwrap_or_default();
            Some((location, level, &line[at + word.len()..]))
        })
        .min_by_key(|(location, _, _)| location.len())
}

/// The file, line and column of `C:\src\A.kt:2:14`.
fn kotlinc_position(location: &str) -> Option<(&str, u32, u32)> {
    let mut parts = location.rsplitn(3, ':');
    let column = parts.next()?.trim().parse().ok()?;
    let line = parts.next()?.trim().parse().ok()?;
    Some((parts.next()?, line, column))
}

#[derive(Deserialize)]
struct VlieDiagnostic {
    file: String,
    range: VlieRange,
    severity: String,
    code: String,
    #[serde(rename = "reportedAt")]
    reported_at: Option<VliePosition>,
    #[serde(rename = "relatedInformation", default)]
    related: Vec<VlieRelated>,
    /// The build module of a diagnostic of a compilation as a whole, which
    /// has no position (ADR-0545).
    #[serde(default)]
    module: Option<String>,
}

#[derive(Deserialize)]
struct VlieRelated {
    file: String,
    range: VlieRange,
}

#[derive(Deserialize)]
struct VlieRange {
    start: VliePosition,
    end: VliePosition,
}

#[derive(Deserialize)]
struct VliePosition {
    line: u32,
    character: u32,
}

/// The fields that tell the records `vlie check --format json` prints beside
/// its diagnostics: a file whose text isn't on disk, and the workspace's own
/// extensions that it didn't load because nobody trusted them.
const VLIE_RECORDS: [&str; 2] = ["text_source", "skipped_extensions"];

/// Parses one line of `vlie check --format json` output.
///
/// Vlie numbers lines and columns from 0; the result numbers them from 1, as
/// the compilers do, and gives a diagnostic of a compilation as a whole line
/// 0. An information or hint diagnostic has no compiler level to compare
/// with and gives `None`, as does a record that is no diagnostic.
///
/// # Errors
///
/// A line that is neither is one the comparison would lose.
pub fn parse_vlie_line(line: &str) -> Result<Option<ToolDiagnostic>> {
    let diagnostic: VlieDiagnostic = match serde_json::from_str(line) {
        Ok(diagnostic) => diagnostic,
        Err(error) => {
            let record: serde_json::Value = serde_json::from_str(line).unwrap_or_default();
            if VLIE_RECORDS.iter().any(|field| record.get(field).is_some()) {
                return Ok(None);
            }
            return Err(error.into());
        }
    };
    let level = match diagnostic.severity.as_str() {
        "error" => Level::Error,
        "warning" => Level::Warning,
        "information" | "hint" => return Ok(None),
        other => bail!("unknown severity {other:?}"),
    };
    // A compilation-level diagnostic has no position, which line 0 stands
    // for, as it does for javac's (REQ-9998).
    if let Some(module) = diagnostic.module {
        return Ok(Some(ToolDiagnostic {
            module: Some(module),
            ..ToolDiagnostic::new(diagnostic.file, 0, 0, diagnostic.code, level)
        }));
    }
    let one_based = |p: &VliePosition| (p.line + 1, p.character + 1);
    let mut parsed = ToolDiagnostic::new(
        diagnostic.file,
        diagnostic.range.start.line + 1,
        diagnostic.range.start.character + 1,
        diagnostic.code,
        level,
    );
    parsed.span = Some(Span {
        end: one_based(&diagnostic.range.end),
        reported: diagnostic.reported_at.as_ref().map(one_based),
    });
    parsed.related = diagnostic
        .related
        .iter()
        .map(|r| Related {
            file: r.file.clone(),
            start: one_based(&r.range.start),
            end: one_based(&r.range.end),
        })
        .collect();
    Ok(Some(parsed))
}

