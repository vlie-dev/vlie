// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac reports of the findings of one Java file: its log and its
//! parser drop some errors, and it reports some conditions once a file or
//! once a compilation (SPC-0240).

use std::sync::Arc;

use rowan::{NodeOrToken, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_item_tree::same_compilation;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage, Severity};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::file_availability;
use crate::semantic::semantic_diagnostics;

/// Keep one Error for each position javac reports at, the earlier stage
/// winning, so syntax comes first, as javac's `Log.shouldReport` does
/// (ADR-0530, REQ-1272). A check javac makes before it attributes the tree
/// there wins over all but an error of the parse. Doclint reports outside
/// javac's `Log` check, so its errors neither hide nor are hidden. Nothing
/// is dropped for its count: `-Xmaxerrs` and `-Xmaxwarns` count a whole
/// compilation's output (ADR-0579, REQ-1273).
pub(super) fn keep_one_error_per_position(out: &mut Vec<Diagnostic>) {
    let competes = |d: &Diagnostic| {
        d.kind.default_severity() == Severity::Error && d.kind.doclint_group().is_none()
    };
    let mut kept = FxHashMap::default();
    for (i, d) in out.iter().enumerate().filter(|(_, d)| competes(d)) {
        let first = *kept.entry(d.reported_at()).or_insert(i);
        if d.before_attribution()
            && !out[first].before_attribution()
            && !found_by_the_parse(&out[first])
        {
            kept.insert(d.reported_at(), i);
        }
    }
    let mut indices = 0..out.len();
    out.retain(|d| {
        let index = indices.next();
        !competes(d) || kept.get(&d.reported_at()).copied() == index
    });
}

/// Whether javac's lexer or parser reports `d`, before it attributes anything.
fn found_by_the_parse(d: &Diagnostic) -> bool {
    matches!(
        d.javac_stage(),
        Some(JavacStage::Lexer | JavacStage::Parser | JavacStage::Syntax)
    )
}

/// Each `;` the parser found missing in `file`: the start of the token it
/// should stand before, and where it is missing, the end of the token before
/// that one.
pub(super) fn missing_semicolons(
    db: &dyn Db,
    file: SourceFile,
) -> rustc_hash::FxHashMap<rowan::TextSize, rowan::TextSize> {
    let errors = vlie_parse_queries::queries::full_parser_diagnostics(db, file);
    let mut missing = errors
        .iter()
        .filter(|d| d.kind == vlie_diagnostics::DiagnosticKind::JExpectedSemicolon)
        .map(|d| d.range.start())
        .peekable();
    if missing.peek().is_none() {
        return Default::default();
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    missing
        .filter_map(|at| {
            let after = vlie_parse_queries::positioning::token_at_offset(&root, at).right_biased()?;
            let next = std::iter::successors(Some(after), |t| t.next_token())
                .find(|t| t.text_range().start() >= at && !t.kind().is_trivia())?;
            Some((next.text_range().start(), at))
        })
        .collect()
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
///
/// Every error a parse reports, held back by the mark or not, also yields to
/// one reported before it at the same offset, because javac's log keeps one
/// error per offset: a missing name is found before the declaration it is
/// missing from proves to stand where none may. That offset is where the
/// error is reported, while the mark is where it was found, which for a
/// missing token are the end of the token before it and the token there.
///
/// A literal with a second fractional part is one the lexer reports here and
/// javac's parser finds, so the mark holds it back too, and it moves the mark
/// to the end of the literal, where javac misses the token between the two.
///
/// A check on a construct a `;` should follow comes before the `;` is found
/// missing. `missing_semicolons` maps the token each `;` the parser found
/// missing should stand before to where it is missing. The parser finds one
/// missing only where no error of its own covers it, so nothing it found at
/// that token was part of the construct.
pub(super) fn drop_syntax_errors_javac_drops(
    out: &mut Vec<Diagnostic>,
    syntax_len: usize,
    missing_semicolons: &rustc_hash::FxHashMap<rowan::TextSize, rowan::TextSize>,
) -> usize {
    let is_error = |d: &Diagnostic| d.kind.default_severity() == vlie_diagnostics::Severity::Error;
    let stage = |d: &Diagnostic| d.javac_stage().unwrap_or(JavacStage::Attribution);
    // javac's report order: what the parse finds before what attribution
    // does, by the offset its parser stands at, and at one offset the
    // lexer's error first, then the parser's syntax errors there, then the
    // checks it makes once it has read a construct ending there.
    let mut order: Vec<usize> = (0..syntax_len).filter(|&i| is_error(&out[i])).collect();
    order.sort_by_key(|&i| {
        let d = &out[i];
        let start = u32::from(d.range.start());
        let reported_at = d.reported_at().max(d.range.start());
        let (found_at, rank, start) = match (stage(d), d.checked_at()) {
            (JavacStage::Lexer, _) => (reported_at, 0, start),
            // Of the checks on constructs that end together, javac makes the
            // innermost construct's first, which starts last.
            (_, Some(token)) => match missing_semicolons.get(&token) {
                Some(&end) => (end, 1, u32::MAX - start),
                None => (token, 3, u32::MAX - start),
            },
            _ if reported_at > d.range.start() => (reported_at, 3, start),
            _ => (reported_at, 2, start),
        };
        (!found_by_the_parse(d), found_at, rank, start)
    });
    let mut dropped = vec![false; out.len()];
    let mut mark = None;
    let mut reported = FxHashSet::default();
    for i in order {
        // A check stands where javac reports it.
        let start = match out[i].checked_at() {
            Some(_) => out[i].reported_at(),
            None => out[i].range.start(),
        };
        let stage = stage(&out[i]);
        // javac reads each fractional part of `1.2.3.4` as a literal of its
        // own, and its parser finds the first one that nothing separates from
        // the literal before it.
        let fraction = out[i].kind == DiagnosticKind::JMalformedFpLit;
        if (stage == JavacStage::Syntax || fraction) && mark.is_some_and(|mark| start <= mark) {
            dropped[i] = true;
        }
        if matches!(stage, JavacStage::Lexer | JavacStage::Syntax) {
            mark = Some(if fraction {
                out[i].reported_at()
            } else {
                start
            });
        }
        if !dropped[i] && !reported.insert(out[i].reported_at()) {
            dropped[i] = true;
        }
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
        vlie_core::JAVA_FEATURES.iter().any(|row| {
            row.every_use
                && vlie_diagnostics::java_feature_code(row.feature) == d.kind
                && d.args.first().map(|a| a.as_str()) == Some(row.name)
        })
    };
    let is_gate = |d: &Diagnostic| {
        (d.kind == DiagnosticKind::JPreviewFeatureDisabled
            || vlie_core::JAVA_FEATURES
                .iter()
                .any(|row| vlie_diagnostics::java_feature_code(row.feature) == d.kind))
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
    use vlie_diagnostics::DiagnosticKind::JNotAStatement;
    if !out[..syntax_len].iter().any(|d| d.kind == JNotAStatement) {
        return;
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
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
            .find_map(|n| match n.kind() {
                SyntaxKind::EXPR_STMT => n.children().next(),
                // A `for` initializer holds its expression itself.
                _ => (n.parent()?.kind() == SyntaxKind::FOR_STMT).then_some(n),
            });
        if let Some(expr) = expr {
            let at = vlie_parse_queries::positioning::javac_expression_position(&expr);
            *d = d.clone().with_reported_at(at);
        }
    }
}

/// The classes `file`'s stages report as `J06010`, each once, in
/// no particular order, before [`keep_first_source_path_miss`] keeps one a
/// compilation.
#[salsa::tracked(returns(clone))]
fn source_path_misses(db: &dyn Db, file: SourceFile) -> Arc<[SmolStr]> {
    let mut classes: Vec<SmolStr> = vlie_inference_bodies::type_diagnostics(db, file)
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
pub fn has_source_path_miss(db: &vlie_salsa::VlieDatabase, file: SourceFile) -> bool {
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
    use vlie_diagnostics::DiagnosticKind::SourceFileWithoutClass;
    if !out.iter().any(|d| d.kind == SourceFileWithoutClass) {
        return;
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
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
    // Check an earlier file's availability and read its findings at most
    // once, even if it mentions many of the same missing classes.
    for other in earlier_files_of_compilation(db, file) {
        if first.is_empty() {
            break;
        }
        let text = other.content(db);
        if first
            .keys()
            .any(|class| text.contains(class.rsplit('.').next().unwrap_or(class)))
            && file_availability(db, other, AvailabilityLevel::FullSemantic)
                == AvailabilityLevel::FullSemantic
        {
            for class in source_path_misses(db, other).iter() {
                first.remove(class);
            }
        }
    }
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

#[test]
fn earlier_source_path_misses_remove_only_the_shared_classes() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java("class First { p.Z z; p.A a; }");
    let (second, _) = db.add_java("class Second { p.A a; p.M m; p.Z z; }");
    let paths = ["A", "M", "Z"].map(|name| {
        db.add_file_at(
            &format!("sourcepath/p/{name}.java"),
            &format!("package other; class {name} {{}}"),
            Language::Java,
        )
        .1
    });
    db.seal_workspace();
    let source_paths = vlie_salsa::SourcePaths::new(
        db.db(),
        Default::default(),
        Some(vec!["sourcepath".into()]),
        paths.into_iter().collect(),
    );
    db.db_mut().set_source_paths(source_paths);
    let diagnostics = super::all_diagnostics(db.db(), second);
    let reported: Vec<_> = diagnostics
        .iter()
        .filter(|finding| finding.kind == DiagnosticKind::SourceFileWithoutClass)
        .map(|finding| finding.args[0].as_str())
        .collect();
    assert_eq!(reported, ["p.M"]);
}
