// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parsers for the diagnostic lines `javac`, `kotlinc` and `vlie check` print.
//!
//! Each parser keeps errors and warnings, each with its level, because the
//! oracle compares warnings as well as errors and counts a compiler warning
//! that Vlie reports as an error as a false positive (ADR-0395). Notes, hints
//! and summary lines are dropped.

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
    let (location, level, rest) = if let Some((location, rest)) = line.split_once(": error: [") {
        (location, Level::Error, rest)
    } else {
        let (location, rest) = line.split_once(": warning: [")?;
        (location, Level::Warning, rest)
    };
    let (key, _) = rest.split_once(']')?;
    let mut location = location.rsplitn(3, ':');
    let column = location.next()?.trim().parse().ok()?;
    let line_no = location.next()?.trim().parse().ok()?;
    let file = location.next()?;
    Some(ToolDiagnostic::new(
        file.to_string(),
        line_no,
        column,
        key.to_string(),
        level,
    ))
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

/// Parses one line of `vlie check --format json` output.
///
/// Vlie numbers lines and columns from 0; the result numbers them from 1, as
/// the compilers do, and gives a diagnostic of a compilation as a whole line
/// 0. An information or hint diagnostic has no compiler level to compare
/// with and is dropped.
pub(crate) fn parse_vlie_line(line: &str) -> Option<ToolDiagnostic> {
    let diagnostic: VlieDiagnostic = serde_json::from_str(line).ok()?;
    let level = match diagnostic.severity.as_str() {
        "error" => Level::Error,
        "warning" => Level::Warning,
        _ => return None,
    };
    // A compilation-level diagnostic has no position, which line 0 stands
    // for, as it does for javac's (REQ-9998).
    if let Some(module) = diagnostic.module {
        return Some(ToolDiagnostic {
            module: Some(module),
            ..ToolDiagnostic::new(diagnostic.file, 0, 0, diagnostic.code, level)
        });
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
    Some(parsed)
}

/// Reads the version a compiler prints, such as `javac 21.0.2` or
/// `info: kotlinc-jvm 2.4.20 (JRE 21.0.2+13-58)`.
pub(crate) fn parse_version(output: &str) -> Option<String> {
    let line = output.lines().find(|l| !l.trim().is_empty())?;
    let line = line.trim().trim_start_matches("info:").trim();
    Some(line.to_string())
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

    #[test]
    fn kotlinc_source_and_caret_lines_are_ignored() {
        assert_eq!(parse_kotlinc_line("  z!!.length"), None);
        assert_eq!(parse_kotlinc_line("             ^"), None);
    }

    #[test]
    fn vlie_error_line_moves_to_one_based_position() {
        let line = r#"{"code":"J08001","file":"A.java","fixes":[],"message":"m","range":{"end":{"character":24,"line":1},"start":{"character":20,"line":1}},"rule":null,"severity":"error"}"#;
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
        assert_eq!(parse_vlie_line(line), Some(expected));
    }

    #[test]
    fn vlie_related_locations_are_kept_one_based() {
        let line = r#"{"code":"J24011","file":"A.java","fixes":[],"message":"m","range":{"end":{"character":19,"line":7},"start":{"character":8,"line":7}},"relatedInformation":[{"file":"A.java","message":"via","range":{"end":{"character":23,"line":11},"start":{"character":8,"line":11}}}],"rule":null,"severity":"warning"}"#;
        let parsed = parse_vlie_line(line).unwrap();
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
        let line = r#"{"code":"J02009","file":"A.java","fixes":[],"message":"m","range":{"end":{"character":24,"line":1},"start":{"character":20,"line":1}},"reportedAt":{"character":31,"line":1},"rule":null,"severity":"error"}"#;
        let parsed = parse_vlie_line(line).unwrap();
        assert!(parsed.marks((2, 21)));
        assert!(parsed.marks((2, 24)));
        assert!(!parsed.marks((2, 25)), "the end is exclusive");
        assert!(parsed.marks((2, 32)), "the recorded position counts");
        assert!(!parsed.marks((2, 20)));
    }

    #[test]
    fn vlie_warning_is_kept_at_warning_level() {
        let line = r#"{"code":"K46001","file":"A.kt","fixes":[],"message":"m","range":{"end":{"character":2,"line":0},"start":{"character":1,"line":0}},"rule":null,"severity":"warning"}"#;
        assert_eq!(parse_vlie_line(line).map(|d| d.level), Some(Level::Warning));
    }

    #[test]
    fn vlie_hint_is_ignored() {
        let line = r#"{"code":"K46001","file":"A.kt","fixes":[],"message":"m","range":{"end":{"character":2,"line":0},"start":{"character":1,"line":0}},"rule":null,"severity":"hint"}"#;
        assert_eq!(parse_vlie_line(line), None);
    }

    #[test]
    fn compiler_versions_are_read() {
        assert_eq!(
            parse_version("javac 21.0.2\n").as_deref(),
            Some("javac 21.0.2")
        );
        assert_eq!(
            parse_version("info: kotlinc-jvm 2.4.20 (JRE 21.0.2+13-58)\n").as_deref(),
            Some("kotlinc-jvm 2.4.20 (JRE 21.0.2+13-58)")
        );
    }
}
