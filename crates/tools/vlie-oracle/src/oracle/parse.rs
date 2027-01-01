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
pub(crate) enum Level {
    Error,
    Warning,
}

/// One diagnostic a tool reported, with a 1-based line and column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolDiagnostic {
    /// The path as the tool printed it.
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) column: u32,
    /// The full javac key such as `compiler.err.prob.found.req`, the kotlinc
    /// diagnostic name or the Vlie code.
    pub(crate) key: String,
    pub(crate) level: Level,
    /// The first `compiler.misc` fragment javac prints in the arguments, such
    /// as `compiler.misc.inconvertible.types`.
    pub(crate) fragment: Option<String>,
    /// The symbol kind javac prints as the first argument, such as `variable`
    /// for `kindname.variable`.
    pub(crate) kind: Option<String>,
    /// Vlie's range past its start and the position it records as javac's;
    /// `None` for a compiler, which reports a position only.
    pub(crate) span: Option<Span>,
    /// The related locations Vlie gives the diagnostic, such as each call a
    /// this-escape warning follows; empty for a compiler, which reports each
    /// such location as a diagnostic of its own.
    pub(crate) related: Vec<Related>,
    /// The build module Vlie names for a diagnostic of a compilation as a
    /// whole, which has no position; `None` for every other diagnostic.
    pub(crate) module: Option<String>,
}

/// One related location of a Vlie diagnostic, 1-based like
/// [`ToolDiagnostic`]'s position, with its exclusive end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Related {
    /// The path as Vlie printed it.
    pub(crate) file: String,
    pub(crate) start: (u32, u32),
    pub(crate) end: (u32, u32),
}

impl Related {
    /// Whether the location marks the position `(line, column)` in `file`:
    /// its range holds it, or its empty range starts at it.
    pub(crate) fn marks(&self, file: &str, at: (u32, u32)) -> bool {
        self.file == file
            && ((self.start <= at && at < self.end) || (self.start == self.end && at == self.start))
    }
}

/// The rest of a Vlie diagnostic's range, 1-based like [`ToolDiagnostic`]'s
/// start: the exclusive end, and the position it records as javac's when it
/// records one apart from its start (ADR-0531).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) end: (u32, u32),
    pub(crate) reported: Option<(u32, u32)>,
}

impl ToolDiagnostic {
    /// Whether the diagnostic marks javac's position `(line, column)`: its
    /// range holds it, its empty range starts at it, or it records it. A
    /// diagnostic with no span, a compiler's, marks its own position only.
    pub(crate) fn marks(&self, at: (u32, u32)) -> bool {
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
    pub(crate) fn new(file: String, line: u32, column: u32, key: String, level: Level) -> Self {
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
pub(crate) fn parse_javac_line(line: &str) -> Option<ToolDiagnostic> {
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
pub(crate) fn parse_kotlinc_line(line: &str) -> Option<ToolDiagnostic> {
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
pub(crate) fn unplaced_kotlinc_key(line: &str) -> Option<String> {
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
pub(crate) fn parse_vlie_line(line: &str) -> Result<Option<ToolDiagnostic>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn javac_error_line_gives_file_position_key_and_fragment() {
        let line = "A.java:2:22: compiler.err.prob.found.req: (compiler.misc.inconvertible.types: java.lang.String, int)";
        assert_eq!(
            parse_javac_line(line),
            Some(ToolDiagnostic {
                file: "A.java".to_string(),
                line: 2,
                column: 22,
                key: "compiler.err.prob.found.req".to_string(),
                level: Level::Error,
                fragment: Some("compiler.misc.inconvertible.types".to_string()),
                kind: None,
                span: None,
                related: Vec::new(),
                module: None,
            })
        );
    }

    #[test]
    fn javac_error_line_gives_symbol_kind() {
        let line = "A.java:4:14: compiler.err.cant.resolve.location: kindname.variable, undefinedVar, , , (compiler.misc.location: kindname.class, A, null)";
        let diagnostic = parse_javac_line(line).unwrap();
        assert_eq!(diagnostic.key, "compiler.err.cant.resolve.location");
        assert_eq!(diagnostic.kind.as_deref(), Some("variable"));
        assert_eq!(
            diagnostic.fragment.as_deref(),
            Some("compiler.misc.location")
        );
    }

    #[test]
    fn javac_warning_line_is_kept_at_warning_level() {
        let line = "A.java:3:14: compiler.warn.raw.class.use: java.util.List, java.util.List<E>";
        assert_eq!(
            parse_javac_line(line),
            Some(ToolDiagnostic {
                file: "A.java".to_string(),
                line: 3,
                column: 14,
                key: "compiler.warn.raw.class.use".to_string(),
                level: Level::Warning,
                fragment: None,
                kind: None,
                span: None,
                related: Vec::new(),
                module: None,
            })
        );
    }

    /// REQ-9949: a full path, one holding a `:` included, is the file.
    #[test]
    fn javac_line_with_a_full_path_gives_the_path() {
        let line =
            "C:\\p\\x\\A.java:3:14: compiler.warn.raw.class.use: java.util.List, java.util.List<E>";
        let diagnostic = parse_javac_line(line).unwrap();
        assert_eq!(diagnostic.file, "C:\\p\\x\\A.java");
        assert_eq!((diagnostic.line, diagnostic.column), (3, 14));
        assert_eq!(diagnostic.key, "compiler.warn.raw.class.use");
    }

    #[test]
    fn javac_warning_without_arguments_is_kept() {
        let diagnostic =
            parse_javac_line("P.java:1:65: compiler.warn.finally.cannot.complete").unwrap();
        assert_eq!(diagnostic.key, "compiler.warn.finally.cannot.complete");
        assert_eq!(diagnostic.level, Level::Warning);
        assert_eq!(diagnostic.fragment, None);
    }

    #[test]
    fn javac_note_and_summary_lines_are_ignored() {
        assert_eq!(
            parse_javac_line("- compiler.note.unchecked.filename: A.java"),
            None
        );
        assert_eq!(parse_javac_line("4 errors"), None);
        assert_eq!(parse_javac_line("7 warnings"), None);
    }

    #[test]
    fn kotlinc_error_line_gives_file_position_and_factory() {
        let line = "src/C.kt:2:14: error: [INITIALIZER_TYPE_MISMATCH] Initializer type mismatch: expected 'Int', actual 'String'.";
        assert_eq!(
            parse_kotlinc_line(line),
            Some(ToolDiagnostic::new(
                "src/C.kt".to_string(),
                2,
                14,
                "INITIALIZER_TYPE_MISMATCH".to_string(),
                Level::Error,
            ))
        );
    }

    #[test]
    fn kotlinc_warning_line_is_kept_at_warning_level() {
        let line = "W.kt:4:4: warning: [UNNECESSARY_NOT_NULL_ASSERTION] Unnecessary non-null assertion (!!) on a non-null receiver of type 'String'.";
        assert_eq!(
            parse_kotlinc_line(line),
            Some(ToolDiagnostic::new(
                "W.kt".to_string(),
                4,
                4,
                "UNNECESSARY_NOT_NULL_ASSERTION".to_string(),
                Level::Warning,
            ))
        );
    }

    /// The level is the one before the diagnostic's name, not one the
    /// message quotes.
    #[test]
    fn a_kotlinc_message_quoting_a_level_keeps_its_own() {
        let line = "W.kt:4:4: warning: [DEPRECATION] 'f' is deprecated. Prints: error: [X] y";
        let parsed = parse_kotlinc_line(line).unwrap();
        assert_eq!(
            (parsed.file.as_str(), parsed.key.as_str(), parsed.level),
            ("W.kt", "DEPRECATION", Level::Warning)
        );
    }

    #[test]
    fn kotlinc_source_and_caret_lines_are_ignored() {
        assert_eq!(parse_kotlinc_line("  z!!.length"), None);
        assert_eq!(parse_kotlinc_line("             ^"), None);
    }

    #[test]
    fn vlie_error_line_moves_to_one_based_position() {
        let line = r#"{"code":"J08001","file":"A.java","codeActions":[],"message":"m","range":{"end":{"character":24,"line":1},"start":{"character":20,"line":1}},"rule":null,"severity":"error"}"#;
        let mut expected = ToolDiagnostic::new(
            "A.java".to_string(),
            2,
            21,
            "J08001".to_string(),
            Level::Error,
        );
        expected.span = Some(Span {
            end: (2, 25),
            reported: None,
        });
        assert_eq!(parse_vlie_line(line).unwrap(), Some(expected));
    }

    #[test]
    fn vlie_related_locations_are_kept_one_based() {
        let line = r#"{"code":"J24011","file":"A.java","codeActions":[],"message":"m","range":{"end":{"character":19,"line":7},"start":{"character":8,"line":7}},"relatedInformation":[{"file":"A.java","message":"via","range":{"end":{"character":23,"line":11},"start":{"character":8,"line":11}}}],"rule":null,"severity":"warning"}"#;
        let parsed = parse_vlie_line(line).unwrap().unwrap();
        assert_eq!(
            parsed.related,
            [Related {
                file: "A.java".to_string(),
                start: (12, 9),
                end: (12, 24),
            }]
        );
        assert!(parsed.related[0].marks("A.java", (12, 22)));
        assert!(!parsed.related[0].marks("A.java", (12, 24)));
        assert!(!parsed.related[0].marks("B.java", (12, 22)));
    }

    #[test]
    fn vlie_range_marks_what_it_holds_and_what_it_records() {
        let line = r#"{"code":"J02009","file":"A.java","codeActions":[],"message":"m","range":{"end":{"character":24,"line":1},"start":{"character":20,"line":1}},"reportedAt":{"character":31,"line":1},"rule":null,"severity":"error"}"#;
        let parsed = parse_vlie_line(line).unwrap().unwrap();
        assert!(parsed.marks((2, 21)));
        assert!(parsed.marks((2, 24)));
        assert!(!parsed.marks((2, 25)), "the end is exclusive");
        assert!(parsed.marks((2, 32)), "the recorded position counts");
        assert!(!parsed.marks((2, 20)));
    }

    #[test]
    fn vlie_warning_is_kept_at_warning_level() {
        let line = r#"{"code":"K46001","file":"A.kt","codeActions":[],"message":"m","range":{"end":{"character":2,"line":0},"start":{"character":1,"line":0}},"rule":null,"severity":"warning"}"#;
        let parsed = parse_vlie_line(line).unwrap();
        assert_eq!(parsed.map(|d| d.level), Some(Level::Warning));
    }

    #[test]
    fn vlie_hint_is_ignored() {
        let line = r#"{"code":"K46001","file":"A.kt","codeActions":[],"message":"m","range":{"end":{"character":2,"line":0},"start":{"character":1,"line":0}},"rule":null,"severity":"hint"}"#;
        assert_eq!(parse_vlie_line(line).unwrap(), None);
    }

    /// A line that is neither a diagnostic nor a record the report knows is
    /// one the comparison would lose.
    #[test]
    fn a_vlie_line_that_is_no_diagnostic_is_an_error_unless_a_known_record() {
        for record in [
            r#"{"file":"A.java","text_source":"class file"}"#,
            r#"{"skipped_extensions":[".vlie/extensions/own"],"message":"not trusted"}"#,
        ] {
            assert_eq!(parse_vlie_line(record).unwrap(), None, "{record}");
        }
        let unknown = r#"{"file":"A.java","severity":"fatal","code":"J05014","range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}}}"#;
        for line in [r#"{"file":"A.java","seve"#, "{}", "panicked", unknown] {
            assert!(parse_vlie_line(line).is_err(), "{line}");
        }
    }

    #[test]
    fn a_kotlinc_message_at_no_position_is_counted_by_its_name_or_level() {
        for (line, key) in [
            (
                "warning: language version 2.1 is deprecated",
                Some("warning"),
            ),
            ("error: [NO_MAIN] no main", Some("NO_MAIN")),
            ("A.kt:1:2: warning: unnamed", Some("warning")),
            ("    println(\"x: error: y\")", None),
            ("exception: java.lang.Error", None),
        ] {
            assert_eq!(unplaced_kotlinc_key(line).as_deref(), key, "{line}");
        }
    }
}
