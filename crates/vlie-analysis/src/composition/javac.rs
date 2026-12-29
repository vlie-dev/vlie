// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac reports of the findings of one Java file: its log and its
//! parser drop some errors, and it reports some conditions once a file or
//! once a compilation (SPC-0240).

use std::sync::Arc;

use rowan::{NodeOrToken, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, JavacStage, Language, Severity, SyntaxKind};
use vlie_def::same_compilation;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

use super::file_availability;
use crate::semantic::semantic_diagnostics;

/// Keep one Error for each position javac reports at, the earlier stage
/// winning, so syntax comes first, as javac's `Log.shouldReport` does
/// (REQ-1272). Nothing is dropped for its count: `-Xmaxerrs` and `-Xmaxwarns`
/// count a whole compilation's output (REQ-1273).
pub(super) fn keep_one_error_per_position(out: &mut Vec<Diagnostic>) {
    let mut error_starts = FxHashSet::default();
    out.retain(|d| {
        d.kind.default_severity() != Severity::Error || error_starts.insert(d.reported_at())
    });
}

/// Drops from `out[..syntax_len]`, the syntax stage's findings with their
/// ranges trimmed, each syntax error javac's parser doesn't report
/// (REQ-9787), and returns how many syntax findings are left.
///
/// javac drops a syntax error unless it stands past one mark, a position
/// its lexer and its parser share: each lexer error moves the mark to its
/// position, and so does each syntax error, kept or dropped, which can lower
/// it. javac reports a syntax error where it finds it, except the few it
/// checks only once it has read their whole construct, such as
/// `var a = 1, ;`, whose `restricted.type.not.allowed.compound` at `var`
/// follows the missing name after the comma.
pub(super) fn drop_syntax_errors_javac_drops(
    out: &mut Vec<Diagnostic>,
    syntax_len: usize,
) -> usize {
    let is_error = |d: &Diagnostic| d.kind.default_severity() == Severity::Error;
    let stage = |d: &Diagnostic| d.javac_stage().unwrap_or(JavacStage::Attribution);
    // javac's report order: by the offset it reports at, and at one offset
    // the lexer's error first, then the parser's syntax errors there, then
    // the checks it makes once it has read a construct ending there.
    let mut order: Vec<usize> = (0..syntax_len)
        .filter(|&i| {
            is_error(&out[i]) && matches!(stage(&out[i]), JavacStage::Lexer | JavacStage::Syntax)
        })
        .collect();
    order.sort_by_key(|&i| {
        let d = &out[i];
        let reported_at = d.reported_at().max(d.range.start());
        let rank = match stage(d) {
            JavacStage::Lexer => 0,
            _ if reported_at > d.range.start() => 2,
            _ => 1,
        };
        (reported_at, rank, d.range.start())
    });
    let mut dropped = vec![false; out.len()];
    let mut mark = None;
    for i in order {
        let start = out[i].range.start();
        if stage(&out[i]) == JavacStage::Syntax && mark.is_some_and(|mark| start <= mark) {
            dropped[i] = true;
        }
        mark = Some(start);
    }
    let removed = dropped.iter().filter(|&&d| d).count();
    let mut dropped = dropped.into_iter();
    out.retain(|_| !dropped.next().unwrap_or(false));
    syntax_len - removed
}

/// Keep only the first use of each feature a version gate reports.
///
/// javac reports a feature its release lacks once per file, the first time
/// it meets one, and it parses the whole file before it attributes any of it.
/// So a use the syntax stage finds, which javac's parser finds, wins over
/// one the semantic validator finds from a type, such as a switch on an
/// `Object`, wherever the two stand; within a stage the earlier use wins.
/// The syntax stage's findings are the first `syntax_len` entries of `out`.
/// A gate's code and its first argument, the feature's name, identify the
/// feature.
pub(super) fn keep_first_use_of_each_feature(out: &mut Vec<Diagnostic>, syntax_len: usize) {
    // A feature javac reports at every use, not the first, isn't deduplicated.
    let every_use = |d: &Diagnostic| {
        vlie_common::JAVA_FEATURES.iter().any(|row| {
            row.every_use
                && row.code == d.kind
                && d.args.first().map(|a| a.as_str()) == Some(row.name)
        })
    };
    let is_gate = |d: &Diagnostic| {
        (d.kind == DiagnosticKind::JPreviewFeatureDisabled
            || vlie_common::JAVA_FEATURES
                .iter()
                .any(|row| row.code == d.kind))
            && !every_use(d)
    };
    let key = |d: &Diagnostic| (d.code(), d.args.first().cloned());
    let mut first: FxHashMap<_, (bool, TextSize, usize)> = FxHashMap::default();
    for (index, d) in out.iter().enumerate().filter(|(_, d)| is_gate(d)) {
        let rank = (index >= syntax_len, d.range.start(), index);
        let best = first.entry(key(d)).or_insert(rank);
        *best = (*best).min(rank);
    }
    let mut index = 0;
    out.retain(|d| {
        let at = index;
        index += 1;
        !is_gate(d) || first.get(&key(d)).is_some_and(|best| best.2 == at)
    });
}

/// Record where javac reports `not.stmt`: at the `pos` of the expression's
/// tree, such as the `+` of `x + 1;`, and not at the expression's start.
///
/// javac wraps the expression in an erroneous tree and goes on to attribute
/// it, so the names inside it get their own errors. At the expression's start
/// the syntax error would take that position, and the one-Error-per-position
/// rule would drop the name's error.
pub(super) fn place_not_a_statement(
    db: &dyn Db,
    file: SourceFile,
    out: &mut [Diagnostic],
    syntax_len: usize,
) {
    use vlie_common::DiagnosticKind::JNotAStatement;
    if !out[..syntax_len].iter().any(|d| d.kind == JNotAStatement) {
        return;
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    for d in out[..syntax_len]
        .iter_mut()
        .filter(|d| d.kind == JNotAStatement)
    {
        let covering = match root.covering_element(d.range) {
            NodeOrToken::Node(n) => Some(n),
            NodeOrToken::Token(t) => t.parent(),
        };
        let expr = covering
            .into_iter()
            .flat_map(|n| n.ancestors())
            .find(|n| n.kind() == SyntaxKind::EXPR_STMT)
            .and_then(|statement| statement.children().next());
        if let Some(expr) = expr {
            let at = vlie_parser::positioning::javac_expression_position(&expr);
            *d = d.clone().with_reported_at(at);
        }
    }
}

/// The classes `file`'s stages report as `J06010`, each once, in
/// no particular order, before [`keep_first_source_path_miss`] keeps one a
/// compilation.
#[salsa::tracked(returns(clone))]
fn source_path_misses(db: &dyn Db, file: SourceFile) -> Arc<[SmolStr]> {
    let mut classes: Vec<SmolStr> = vlie_infer::type_diagnostics(db, file)
        .iter()
        .chain(semantic_diagnostics(db, file).iter())
        .filter(|d| d.kind == DiagnosticKind::SourceFileWithoutClass)
        .filter_map(|d| d.args.first().cloned())
        .collect();
    classes.sort();
    classes.dedup();
    classes.into()
}

/// Whether `file`'s diagnostic stages report any `J06010`
/// (`SourceFileWithoutClass`) finding before compilation-wide deduplication.
///
/// Returns `false` without forcing type or semantic stages for non-Java files,
/// source-path-only files, databases below `FullSemantic`, or parse-capped
/// files.
pub fn has_source_path_miss(db: &dyn Db, file: SourceFile) -> bool {
    if file.language(db) != Language::Java
        || vlie_salsa::is_source_path_file(db, file.file_id(db))
        || file_availability(db, file, db.availability()) < AvailabilityLevel::FullSemantic
    {
        return false;
    }
    !source_path_misses(db, file).is_empty()
}

/// Keep `J06010` where javac reports it, once a compilation.
///
/// javac completes a class from a source path file once, and the class it
/// failed to complete stays failed, so it reports `cant.access` at the first
/// reference it completes and at no later one. Within a file that is the
/// first reference in a declaration's signature, which `MemberEnter`
/// completes before `Attr` reaches any body, and otherwise the first in a
/// body; across files it is the first file of the compilation, in the order
/// the build hands them to javac, that refers to the class.
pub(super) fn keep_first_source_path_miss(
    db: &dyn Db,
    file: SourceFile,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_common::DiagnosticKind::SourceFileWithoutClass;
    if !out.iter().any(|d| d.kind == SourceFileWithoutClass) {
        return;
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    // javac's `MemberEnter` completes the types of a member's signature, and
    // `Attr` later reaches the bodies and the field initializers.
    let in_body = |d: &Diagnostic| {
        let at = match root.covering_element(d.range) {
            NodeOrToken::Node(n) => Some(n),
            NodeOrToken::Token(t) => t.parent(),
        };
        at.into_iter().flat_map(|n| n.ancestors()).any(|a| {
            a.kind() == SyntaxKind::BLOCK
                || (a
                    .parent()
                    .is_some_and(|p| p.kind() == SyntaxKind::DECLARATOR)
                    && std::iter::successors(a.prev_sibling_or_token(), |e| {
                        e.prev_sibling_or_token()
                    })
                    .any(|e| e.kind() == SyntaxKind::EQ))
        })
    };
    let mut first: FxHashMap<SmolStr, (bool, TextSize, usize)> = FxHashMap::default();
    for (index, d) in out.iter().enumerate() {
        if d.kind != SourceFileWithoutClass {
            continue;
        }
        let Some(class) = d.args.first() else {
            continue;
        };
        let rank = (in_body(d), d.range.start(), index);
        let best = first.entry(class.clone()).or_insert(rank);
        *best = (*best).min(rank);
    }
    let earlier = earlier_files_of_compilation(db, file);
    first.retain(|class, _| {
        let simple = class.rsplit('.').next().unwrap_or(class);
        !earlier.iter().any(|&other| {
            other.content(db).contains(simple)
                && file_availability(db, other, AvailabilityLevel::FullSemantic)
                    == AvailabilityLevel::FullSemantic
                && source_path_misses(db, other).contains(class)
        })
    });
    let mut index = 0;
    out.retain(|d| {
        let at = index;
        index += 1;
        d.kind != SourceFileWithoutClass
            || d.args
                .first()
                .and_then(|class| first.get(class))
                .is_some_and(|best| best.2 == at)
    });
}

/// The Java files of `file`'s compilation that the workspace lists before
/// it, the order a build hands them to javac as far as Vlie knows it: the
/// files of its compilation, or of its build module when it has none, or of
/// the whole workspace when it has no module either, less the files that
/// report no error of their own: a source path file, which no compilation
/// compiles, and one the default build leaves out (REQ-9760).
fn earlier_files_of_compilation(db: &dyn Db, file: SourceFile) -> Vec<SourceFile> {
    let Some(workspace) = db.workspace() else {
        return Vec::new();
    };
    let own = file.file_id(db);
    workspace
        .files(db)
        .iter()
        .copied()
        .take_while(|&f| f != own)
        .filter(|&f| !vlie_salsa::is_source_path_file(db, f))
        .filter(|&f| db.default_build().is_none_or(|build| build.builds(db, f)))
        .filter(|&f| same_compilation(db, own, f))
        .filter_map(|f| db.lookup_file(f))
        .filter(|sf| sf.language(db) == Language::Java)
        .collect()
}
