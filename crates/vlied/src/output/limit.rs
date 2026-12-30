// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The result limit of `vlie check --limit`: how many diagnostics a format
//! lists by default, which ones a cut keeps and what it says it left out.

use std::cmp::Ordering;
use std::fmt;
use std::num::NonZeroUsize;
use std::path::Path;

use rustc_hash::FxHashSet;
use vlie::cli::OutputFormat;

use super::labelled_message;
use crate::FileDiagnostic;

/// How many diagnostics a format read by a person or an agent lists without
/// `--limit` (REQ-0727): the bound the owner set, so that one root cause
/// can't flood a terminal or an agent's context.
const DEFAULT_LIMIT: NonZeroUsize = NonZeroUsize::MIN.saturating_add(49);

/// The limit a `--format format` report is cut to, where `None` lists every
/// diagnostic. `requested` is `--limit`: `0` lifts the limit, and without the
/// flag a code-scanning format is whole, because a scanning system closes
/// each alert an upload leaves out.
#[must_use]
pub fn result_limit(requested: Option<usize>, format: OutputFormat) -> Option<NonZeroUsize> {
    match requested {
        Some(limit) => NonZeroUsize::new(limit),
        None => match format {
            OutputFormat::Text
            | OutputFormat::Compact
            | OutputFormat::Json
            | OutputFormat::Agent => Some(DEFAULT_LIMIT),
            OutputFormat::Sarif | OutputFormat::Github | OutputFormat::Gitlab => None,
        },
    }
}

/// What a limit left out of a report. Its `Display` is the line `vlie check`
/// writes to stderr (REQ-0730).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Omitted {
    /// The number of diagnostics left out.
    pub diagnostics: usize,
    /// The number of files that hold at least one of them.
    pub files: usize,
}

impl fmt::Display for Omitted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let plural = |count| if count == 1 { "" } else { "s" };
        write!(
            f,
            "vlie: {} more diagnostic{} in {} file{} not shown; pass --limit 0 or narrow the paths",
            self.diagnostics,
            plural(self.diagnostics),
            self.files,
            plural(self.files),
        )
    }
}

/// Cuts `diagnostics` to the `limit` most severe ones, and says what it
/// dropped, or `None` when everything fits.
///
/// Among equal severities the earlier in report order stays: file, line,
/// column and code, then the end of the range, message and module
/// (REQ-0728, REQ-3216). The kept diagnostics stay in the order they were
/// passed in, which every formatter replaces with report order.
pub fn cut(diagnostics: &mut Vec<FileDiagnostic>, limit: Option<NonZeroUsize>) -> Option<Omitted> {
    let limit = limit?.get();
    if diagnostics.len() <= limit {
        return None;
    }
    let mut ranked: Vec<usize> = (0..diagnostics.len()).collect();
    ranked.select_nth_unstable_by(limit, |&a, &b| {
        let (da, db) = (&diagnostics[a], &diagnostics[b]);
        da.severity
            .cmp(&db.severity)
            .then_with(|| report_order(da, db))
            .then(a.cmp(&b))
    });
    let mut keep = vec![true; diagnostics.len()];
    let mut files: FxHashSet<&Path> = FxHashSet::default();
    for &index in &ranked[limit..] {
        keep[index] = false;
        files.insert(&diagnostics[index].path);
    }
    let omitted = Omitted {
        diagnostics: ranked.len() - limit,
        files: files.len(),
    };
    let mut keep = keep.into_iter();
    diagnostics.retain(|_| keep.next() == Some(true));
    Some(omitted)
}

/// The order the formatters print in. Byte offsets order as the line and
/// column they resolve to, so no line index is built here.
pub(super) fn report_order(a: &FileDiagnostic, b: &FileDiagnostic) -> Ordering {
    let (first, second) = (a.diagnostic.range, b.diagnostic.range);
    a.path
        .cmp(&b.path)
        .then_with(|| first.start().cmp(&second.start()))
        .then_with(|| a.diagnostic.code().cmp(b.diagnostic.code()))
        .then_with(|| first.end().cmp(&second.end()))
        .then_with(|| labelled_message(a).cmp(&labelled_message(b)))
        .then_with(|| a.module.cmp(&b.module))
}

#[cfg(test)]
mod tests;
