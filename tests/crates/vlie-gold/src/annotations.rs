// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expected diagnostics written beside the lines they mark (ADR-0407).
//!
//! A fixture states each diagnostic it expects in a comment next to the code,
//! so an edit elsewhere in the fixture never moves the expectation (REQ-9439):
//!
//! ```text
//! int x = "a";
//! //      ^^^ J08001 incompatible-initializer
//! ```
//!
//! - A caret line, `// ^^^ CODE [condition]`, marks the column of its first
//!   caret on the nearest line above it that isn't itself an annotation.
//! - `//~^ CODE`, `//~^^ CODE` and so on mark the line one, two or more lines
//!   above; `//~v CODE` marks lines below; a trailing `//~ CODE` after code
//!   marks its own line. These match by line, at any column.
//! - The optional condition, a lowercase word such as `jar-declaration`,
//!   names the condition of the code's rule the fixture targets (REQ-9434).
//!
//! A header `//! at: CODE@line:column` states a diagnostic where no line can
//! carry a marker, such as one at the end of the file.

use std::fmt;

use vlie_diagnostics::DiagnosticKind;

use crate::diag::LineCol;

/// One diagnostic a fixture expects.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Expectation {
    /// The diagnostic code, such as `J08001`.
    pub code: String,
    /// The one-based fixture line the diagnostic's range starts on.
    pub line: usize,
    /// The one-based column it starts at, or `None` to match any column.
    pub column: Option<usize>,
    /// The rule condition the fixture targets, if it names one.
    pub condition: Option<String>,
}

impl fmt::Display for Expectation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.column {
            Some(column) => write!(f, "{}@{}:{}", self.code, self.line, column)?,
            None => write!(f, "{}@{}", self.code, self.line)?,
        }
        if let Some(condition) = &self.condition {
            write!(f, " ({condition})")?;
        }
        Ok(())
    }
}

/// An annotation the parser rejects, with its one-based line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationError {
    /// The one-based fixture line of the rejected annotation.
    pub line: usize,
    /// What is wrong with it.
    pub message: String,
}

impl fmt::Display for AnnotationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fixture line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for AnnotationError {}

/// Reads every annotation in `source`, in line order.
pub fn parse_annotations(source: &str) -> Result<Vec<Expectation>, AnnotationError> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        let error = |message: String| AnnotationError {
            line: number,
            message,
        };
        if let Some((column, rest)) = caret_line(line) {
            let target = (0..index)
                .rev()
                .find(|&i| !is_annotation(lines[i]))
                .ok_or_else(|| error("a caret annotation has no line above it".into()))?;
            let (code, condition) = code_and_condition(rest).map_err(error)?;
            out.push(Expectation {
                code,
                line: target + 1,
                column: Some(column),
                condition,
            });
        } else if let Some(at) = line.find("//~") {
            let after = &line[at + 3..];
            let ups = after.chars().take_while(|&c| c == '^').count();
            let downs = after.chars().take_while(|&c| c == 'v').count();
            let target = if ups > 0 {
                number
                    .checked_sub(ups)
                    .filter(|&t| t > 0)
                    .ok_or_else(|| error(format!("`//~{}` points above line 1", "^".repeat(ups))))?
            } else if downs > 0 {
                number + downs
            } else {
                if line[..at].trim().is_empty() {
                    return Err(error(
                        "a same-line `//~` annotation needs code before it; use `//~^` for the line above".into(),
                    ));
                }
                number
            };
            let (code, condition) = code_and_condition(&after[ups + downs..]).map_err(error)?;
            out.push(Expectation {
                code,
                line: target,
                column: None,
                condition,
            });
        }
    }
    Ok(out)
}

/// Whether `line` is an annotation, so a caret line skips it to find the line
/// it marks.
fn is_annotation(line: &str) -> bool {
    caret_line(line).is_some() || line.trim_start().starts_with("//~")
}

/// The one-based column of the first caret and the text after the carets, for
/// a line of the form `// ^^^ rest`.
fn caret_line(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let comment = trimmed.strip_prefix("//")?;
    let carets = comment.trim_start();
    if !carets.starts_with('^') {
        return None;
    }
    let caret_byte = line.len() - carets.len();
    let column = line[..caret_byte].chars().count() + 1;
    let rest = carets.trim_start_matches('^');
    Some((column, rest))
}

/// Reads `CODE [condition]`, checking the code is a descriptor's.
fn code_and_condition(text: &str) -> Result<(String, Option<String>), String> {
    let mut words = text.split_whitespace();
    let code = words
        .next()
        .ok_or_else(|| "an annotation names no diagnostic code".to_string())?;
    if DiagnosticKind::from_code(code).is_none() {
        return Err(format!("no diagnostic has the code {code:?}"));
    }
    let condition = words.next().map(str::to_string);
    if let Some(condition) = &condition
        && !condition
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(format!(
            "condition {condition:?} must be lowercase words joined by hyphens"
        ));
    }
    if let Some(extra) = words.next() {
        return Err(format!("unexpected {extra:?} after the condition"));
    }
    Ok((code.to_string(), condition))
}

/// Where a fixture's expectations and Vlie's diagnostics disagree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Mismatch {
    /// Expectations no reported diagnostic satisfies.
    missing: Vec<Expectation>,
    /// Reported diagnostics, as code and start, no expectation states.
    unstated: Vec<(String, LineCol)>,
}

impl Mismatch {
    /// Whether the two sides agree.
    fn is_empty(&self) -> bool {
        self.missing.is_empty() && self.unstated.is_empty()
    }
}

/// Pairs each reported diagnostic with an expectation of its code on its line,
/// preferring one that names its column, and returns what is left on each side.
fn match_expectations(expected: &[Expectation], reported: &[(String, LineCol)]) -> Mismatch {
    let mut used = vec![false; expected.len()];
    let mut unstated = Vec::new();
    for (code, start) in reported {
        let fits = |e: &Expectation| &e.code == code && e.line == start.line;
        let exact = expected
            .iter()
            .enumerate()
            .position(|(i, e)| !used[i] && fits(e) && e.column == Some(start.column));
        let any = || {
            expected
                .iter()
                .enumerate()
                .position(|(i, e)| !used[i] && fits(e) && e.column.is_none())
        };
        match exact.or_else(any) {
            Some(i) => used[i] = true,
            None => unstated.push((code.clone(), *start)),
        }
    }
    let missing = expected
        .iter()
        .zip(&used)
        .filter(|(_, used)| !**used)
        .map(|(e, _)| e.clone())
        .collect();
    Mismatch { missing, unstated }
}

/// The line that opens a stated edit: `// ===== after edit =====` for the
/// analyzed file, or `// ===== after edit: <name> =====` for another embedded
/// file.
pub const AFTER_EDIT: &str = "// ===== after edit";

/// One edit a fixture states: the file it changes, by marker name or `None`
/// for the analyzed file, and that file's whole text after the edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatedEdit {
    /// Embedded file marker name, or `None` for the analyzed primary file.
    pub file: Option<String>,
    /// Whole replacement text of the target file after the edit.
    pub text: String,
}

/// Splits a fixture into the text analyzed first and the edits it states
/// after it (REQ-9445).
///
/// # Errors
///
/// Returns an error when an edit marker is missing its closing `=====`, holds
/// text that no `:` introduces, or uses `:` with an empty file name.
pub fn split_edits(source: &str) -> Result<(&str, Vec<StatedEdit>), String> {
    let Some(start) = source
        .match_indices(AFTER_EDIT)
        .map(|(i, _)| i)
        .find(|&i| i == 0 || source.as_bytes()[i - 1] == b'\n')
    else {
        return Ok((source, Vec::new()));
    };
    let mut edits: Vec<StatedEdit> = Vec::new();
    for line in source[start..].split_inclusive('\n') {
        if let Some(rest) = line.trim_end().strip_prefix(AFTER_EDIT) {
            let malformed = || format!("malformed edit marker {line:?}");
            let rest = rest.strip_suffix("=====").ok_or_else(malformed)?.trim();
            let file = if rest.is_empty() {
                None
            } else {
                let name = rest.strip_prefix(':').ok_or_else(malformed)?.trim();
                if name.is_empty() {
                    return Err(format!("edit marker names no file: {line:?}"));
                }
                Some(name.to_string())
            };
            edits.push(StatedEdit {
                file,
                text: String::new(),
            });
        } else if let Some(edit) = edits.last_mut() {
            edit.text.push_str(line);
        }
    }
    Ok((&source[..start], edits))
}

/// Names each stated diagnostic Vlie didn't report and each reported one the
/// fixture doesn't state.
fn expectation_mismatch(mismatch: &Mismatch) -> String {
    use std::fmt::Write as _;

    let mut message = String::from("diagnostics differ from the fixture's expectations");
    if !mismatch.missing.is_empty() {
        let missing: Vec<String> = mismatch.missing.iter().map(ToString::to_string).collect();
        let _ = write!(
            message,
            "\n  stated but not reported: {}",
            missing.join(", ")
        );
    }
    if !mismatch.unstated.is_empty() {
        let unstated: Vec<String> = mismatch
            .unstated
            .iter()
            .map(|(code, start)| format!("{code}@{start}"))
            .collect();
        let _ = write!(
            message,
            "\n  reported but not stated: {}",
            unstated.join(", ")
        );
    }
    message
}

/// Checks a fixture's file-level diagnostic expectations against `reported`,
/// accounting for `//! expect: none` and `//! compilation:` headers.
///
/// Returns `Some(problem)` when the fixture's header and annotations are
/// contradictory, absent, or disagree with `reported`.
pub fn check_fixture_expectations(
    expect_none: bool,
    stated_compilation: bool,
    expected: &[Expectation],
    reported: &[(String, LineCol)],
) -> Option<String> {
    if expect_none && (!expected.is_empty() || stated_compilation) {
        return Some("`//! expect: none` can't be combined with expected diagnostics".into());
    }
    if !expect_none && expected.is_empty() && stated_compilation {
        // The compilation's diagnostics are the fixture's expectation, and
        // its files report nothing.
        let mismatch = match_expectations(&[], reported);
        return (!mismatch.is_empty()).then(|| expectation_mismatch(&mismatch));
    }
    if !expect_none && expected.is_empty() {
        return Some(
            "the fixture states no expectation: annotate each diagnostic it expects beside its \
             line, or start it with `//! expect: none`"
                .into(),
        );
    }
    let mismatch = match_expectations(expected, reported);
    (!mismatch.is_empty()).then(|| expectation_mismatch(&mismatch))
}
