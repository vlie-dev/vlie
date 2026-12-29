// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Syntax analysis infrastructure.
//!
//! Runs language-rule checks on a finished Rowan tree after parsing completes.
//! Checks need tree context but no type information. See `project/specs/SPC-0480-cst-validator.md`.
//!
//! `run_checks` performs a **single pre-order traversal** of the tree and dispatches
//! each node only to checks that can inspect that node kind.

mod context;
pub mod java;
pub mod kotlin;

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind, TargetVersions};

use crate::parser::{SyntaxNode, SyntaxToken};

pub(crate) use context::JumpTarget;
pub use context::SyntaxContext;
use context::TraversalFrame;

/// The first token after `last` that isn't trivia.
pub(crate) fn token_after(
    last: &rowan::NodeOrToken<SyntaxNode, SyntaxToken>,
) -> Option<SyntaxToken> {
    // An empty node, such as a declarator recovery left without a name, has
    // no last token; the token after it is the first one starting at or
    // past its end.
    let first_after = match last {
        rowan::NodeOrToken::Node(node) => match node.last_token() {
            Some(token) => token.next_token(),
            None => node.ancestors().find_map(|a| {
                crate::positioning::token_at_offset(&a, node.text_range().end())
                    .right_biased()
                    .filter(|t| t.text_range().start() >= node.text_range().end())
            }),
        },
        rowan::NodeOrToken::Token(token) => token.next_token(),
    };
    std::iter::successors(first_after, |t| t.next_token()).find(|t| !t.kind().is_trivia())
}

/// Records that javac's parser makes the check `diagnostic` reports once it
/// has read the construct ending at `last` (ADR-0414), and reports it at the
/// diagnostic's own start. The parser's current token is then the one after
/// the construct, so the check follows any error javac's lexer or parser
/// finds at that token.
pub(crate) fn checked_after_construct(
    diagnostic: Diagnostic,
    last: &rowan::NodeOrToken<SyntaxNode, SyntaxToken>,
) -> Diagnostic {
    diagnostic.with_checked_at(offset_after(last))
}

/// [`checked_after_construct`] for a check javac reports at the token after
/// the construct, its parser's current token.
pub(crate) fn reported_after_construct(
    diagnostic: Diagnostic,
    last: &rowan::NodeOrToken<SyntaxNode, SyntaxToken>,
) -> Diagnostic {
    let offset = offset_after(last);
    diagnostic.with_checked_at(offset).with_reported_at(offset)
}

/// The start of the token after `last`, or its end where the file ends.
fn offset_after(last: &rowan::NodeOrToken<SyntaxNode, SyntaxToken>) -> rowan::TextSize {
    token_after(last).map_or(last.text_range().end(), |t| t.text_range().start())
}

/// Pre-computed ancestor map for efficient upward traversal during checks.
///
/// Wraps Rowan's built-in red-tree ancestor traversal behind a stable API.
/// Future implementations may precompute the map for performance.
pub struct ParentMap;

impl ParentMap {
    /// Build a parent map for the given syntax tree root.
    pub fn build(_root: &SyntaxNode) -> Self {
        Self
    }

    /// Return an iterator over ancestors of `node`, from parent to root.
    pub fn ancestors<'a>(&'a self, node: &'a SyntaxNode) -> impl Iterator<Item = SyntaxNode> + 'a {
        // Rowan's `ancestors` starts at the node itself, which no caller
        // means: a record pattern then counted as nested in itself.
        node.ancestors().skip(1)
    }
}

/// A single CST structural check using a visitor pattern.
///
/// `visit()` is called for matching nodes in a single pre-order tree walk.
///
/// Implementations must be `Send + Sync` — checks may run on Salsa snapshots.
/// Checks must not call any Salsa tracked queries.
pub trait SyntaxCheck: Send + Sync {
    /// Stable name for this check (used in test output and logs).
    fn name(&self) -> &'static str;

    /// Languages this check applies to. Run only when `language` is in this slice.
    fn languages(&self) -> &'static [Language];

    /// Node kinds this check can inspect.
    ///
    /// An empty slice means the check is interested in every node. Built-in checks
    /// should avoid that hot path unless they genuinely inspect many unrelated kinds.
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[]
    }

    /// The diagnostics this check reports, at least one.
    ///
    /// The check runs when any of them is enabled, so one whose codes are
    /// all configurable is skipped when configuration turns every one off
    /// and costs nothing (REQ-3915), and one with a code configuration can't
    /// turn off always runs.
    ///
    /// The walk raises each code's execution counter once per node it hands
    /// the check (REQ-3916). A configurable code is the exception: the check
    /// raises its counter itself, after configuration lets it run, so a check
    /// that is off counts zero (REQ-3915).
    fn codes(&self) -> &'static [DiagnosticKind];

    /// Visit one node from the single-pass traversal.
    ///
    /// Append any diagnostics found for this node to `out`.
    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    );

    /// Visit one node with the traversal context maintained by `run_checks`.
    ///
    /// Checks that do not need ancestor summaries can implement only `visit()`.
    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        context: &SyntaxContext,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        let _ = context;
        self.visit(node, parent_map, file, language, out);
    }
}

struct KindScopedCheck<C> {
    check: C,
    kinds: &'static [SyntaxKind],
}

impl<C> SyntaxCheck for KindScopedCheck<C>
where
    C: SyntaxCheck,
{
    fn name(&self) -> &'static str {
        self.check.name()
    }

    fn languages(&self) -> &'static [Language] {
        self.check.languages()
    }

    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        self.kinds
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        self.check.codes()
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.check.visit(node, parent_map, file, language, out);
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        context: &SyntaxContext,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.check
            .visit_with_context(node, parent_map, context, file, language, out);
    }
}

pub(crate) fn kind_scoped_check<C>(check: C, kinds: &'static [SyntaxKind]) -> Box<dyn SyntaxCheck>
where
    C: SyntaxCheck + 'static,
{
    Box::new(KindScopedCheck { check, kinds })
}

/// Indices into the applicable checks, so the walk can count each check's
/// visits in a slot of its own.
struct DispatchTable<'a> {
    checks: Vec<&'a dyn SyntaxCheck>,
    universal: Vec<usize>,
    by_kind: Vec<Vec<usize>>,
}

enum WalkEvent {
    Enter(SyntaxNode),
    Exit(TraversalFrame),
}

/// Walk `root` once in pre-order, dispatching every node to interested checks.
///
/// Skips checks whose `languages()` slice does not contain `language`.
/// Collects every diagnostic without a per-file cap (REQ-1864, REQ-1273)
/// and sorts the result by `(range.start(), code)` for determinism.
pub fn run_checks(
    root: &SyntaxNode,
    parent_map: &ParentMap,
    file: FileId,
    language: Language,
    checks: &[Box<dyn SyntaxCheck>],
    target_versions: TargetVersions,
) -> Vec<Diagnostic> {
    run_enabled_checks(
        root,
        parent_map,
        file,
        language,
        checks,
        target_versions,
        &|_| true,
    )
}

/// [`run_checks`], skipping every check whose
/// [`codes`](SyntaxCheck::codes) `enabled` all turns off.
pub fn run_enabled_checks(
    root: &SyntaxNode,
    parent_map: &ParentMap,
    file: FileId,
    language: Language,
    checks: &[Box<dyn SyntaxCheck>],
    target_versions: TargetVersions,
    enabled: &dyn Fn(DiagnosticKind) -> bool,
) -> Vec<Diagnostic> {
    let applicable: Vec<&dyn SyntaxCheck> = checks
        .iter()
        .map(Box::as_ref)
        .filter(|check| check.languages().contains(&language))
        .filter(|check| {
            let codes = check.codes();
            debug_assert!(!codes.is_empty(), "a check reports at least one code");
            codes.iter().any(|kind| enabled(*kind))
        })
        .collect();

    let max_kind = applicable
        .iter()
        .flat_map(|check| check.interested_kinds())
        .map(|kind| *kind as usize)
        .max();

    let mut dispatch = DispatchTable {
        checks: Vec::with_capacity(applicable.len()),
        universal: Vec::new(),
        by_kind: max_kind
            .map(|max_kind| vec![Vec::<usize>::new(); max_kind + 1])
            .unwrap_or_default(),
    };

    for (i, check) in applicable.into_iter().enumerate() {
        dispatch.checks.push(check);
        let kinds = check.interested_kinds();
        if kinds.is_empty() {
            dispatch.universal.push(i);
            continue;
        }
        for kind in kinds {
            dispatch.by_kind[*kind as usize].push(i);
        }
    }

    let mut context = SyntaxContext::new(target_versions);
    let mut diagnostics = Vec::new();
    let mut visits = vec![0u64; dispatch.checks.len()];
    walk_iterative(
        root,
        parent_map,
        &dispatch,
        &mut context,
        file,
        language,
        &mut diagnostics,
        &mut visits,
    );
    crate::counters::SYNTAX_CHECK_VISITS.add(visits.iter().sum());
    for (check, &count) in dispatch.checks.iter().zip(&visits) {
        vlie_common::counters::record_stage(check.codes(), count);
    }
    diagnostics.sort_by(|a, b| {
        a.range
            .start()
            .cmp(&b.range.start())
            .then_with(|| a.code().cmp(b.code()))
    });
    diagnostics
}

/// Counts each check's visits into its slot of `visits`, which the caller adds
/// to the shared counters once rather than raising them per node.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn walk_iterative(
    root: &SyntaxNode,
    parent_map: &ParentMap,
    dispatch: &DispatchTable<'_>,
    context: &mut SyntaxContext,
    file: FileId,
    language: Language,
    diagnostics: &mut Vec<Diagnostic>,
    visits: &mut [u64],
) {
    let mut stack = vec![WalkEvent::Enter(root.clone())];
    while let Some(event) = stack.pop() {
        match event {
            WalkEvent::Exit(frame) => context.exit(frame),
            WalkEvent::Enter(node) => {
                let frame = context.enter(&node);
                let kind_index = node.kind() as usize;
                let indices = dispatch.by_kind.get(kind_index).into_iter().flatten();
                for &i in dispatch.universal.iter().chain(indices) {
                    visits[i] += 1;
                    let check = dispatch.checks[i];
                    let before = diagnostics.len();
                    check.visit_with_context(
                        &node,
                        parent_map,
                        context,
                        file,
                        language,
                        diagnostics,
                    );
                    vlie_common::debug_assert_declared_codes(
                        check.name(),
                        check.codes(),
                        diagnostics.get(before..).unwrap_or_default(),
                    );
                }
                stack.push(WalkEvent::Exit(frame));
                for child in node.children().collect::<Vec<_>>().into_iter().rev() {
                    stack.push(WalkEvent::Enter(child));
                }
            }
        }
    }
}

/// Return the built-in check set for `language`.
pub fn builtin_syntax_checks(language: Language) -> &'static [Box<dyn SyntaxCheck>] {
    match language {
        Language::Java => java::all_checks(),
        Language::Kotlin | Language::KotlinScript => kotlin::all_checks(),
        _ => &[],
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use vlie_common::{Diagnostic, FileId, Language, TargetVersions};

    use super::{ParentMap, SyntaxCheck, run_checks};
    use crate::parser::{AstNode, ParseMode, parse_kotlin};

    /// Parse `source` as Kotlin and run `check` against the resulting CST,
    /// against the latest target Kotlin version.
    pub fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        check_kotlin_with_version(source, check, TargetVersions::default())
    }

    /// Like [`check_kotlin`], but against an explicit target version — used by
    /// version-gating tests (see `project/specs/SPC-0180-target-language-versions.md`).
    pub fn check_kotlin_with_version(
        source: &str,
        check: impl SyntaxCheck + 'static,
        target_versions: TargetVersions,
    ) -> Vec<Diagnostic> {
        let parse = parse_kotlin(source, ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = ParentMap::build(&root);
        run_checks(
            &root,
            &parent_map,
            FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            target_versions,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parking_lot::Mutex;
    use proptest::prelude::*;
    use proptest::test_runner::RngSeed;
    use vlie_common::{JavaVersion, KotlinVersion};

    use super::*;
    use crate::{AstNode, ParseMode, parse_java, parse_kotlin, parse_kotlin_script};

    const JAVA_SOURCE: &str = "class C { abstract native void f() {} void g() { break; continue; while (true) { Runnable r = () -> { break; }; } } }";
    const KOTLIN_SOURCE: &str = "class C { const val x = 1; abstract fun f() {} fun g() { break; continue; while (true) { fun nested() { break } } } }";

    fn root(source: &str, language: Language, mode: ParseMode) -> SyntaxNode {
        match language {
            Language::Java => parse_java(source, mode).tree().syntax().clone(),
            Language::Kotlin => parse_kotlin(source, mode).tree().syntax().clone(),
            Language::KotlinScript => parse_kotlin_script(source, mode).tree().syntax().clone(),
            _ => unreachable!("fixture language"),
        }
    }

    fn validate(
        root: &SyntaxNode,
        language: Language,
        checks: &[Box<dyn SyntaxCheck>],
        versions: TargetVersions,
    ) -> Vec<Diagnostic> {
        run_checks(
            root,
            &ParentMap::build(root),
            FileId::new(0),
            language,
            checks,
            versions,
        )
    }

    fn fixtures() -> [(Language, &'static [&'static str]); 2] {
        [
            (
                Language::Java,
                &[
                    JAVA_SOURCE,
                    include_str!(
                        "../../../../tests/diagnostics/java/02-modifiers-and-declaration/ConflictingModifiers.java"
                    ),
                    include_str!(
                        "../../../../tests/diagnostics/java/19-control-flow-jumps/BreakOutsideSwitchOrLoop.java"
                    ),
                    include_str!(
                        "../../../../tests/diagnostics/java/27-version-gates/FeatureBelowMinVersion.java"
                    ),
                ],
            ),
            (
                Language::Kotlin,
                &[
                    KOTLIN_SOURCE,
                    include_str!(
                        "../../../../tests/diagnostics/kotlin/02-modifiers-and-declaration/MixedModifierErrorsReportOncePerModifier.kt"
                    ),
                    include_str!(
                        "../../../../tests/diagnostics/kotlin/19-control-flow-jumps/NonLocalBreakInNonInlineLambda_local_function.kt"
                    ),
                    include_str!(
                        "../../../../tests/diagnostics/kotlin/14-class-kind-semantics/AnnotationClassMember_function.kt"
                    ),
                ],
            ),
        ]
    }

    fn versions() -> [TargetVersions; 2] {
        [
            TargetVersions::default(),
            TargetVersions {
                java: JavaVersion::MIN,
                kotlin: KotlinVersion::V2_0,
                ..TargetVersions::default()
            },
        ]
    }

    // Attribute emissions to the actual check, even when two checks declare
    // the same diagnostic code. Delegate with the same shared walk context.
    struct RecordingCheck {
        check: &'static dyn SyntaxCheck,
        diagnostics: Arc<Mutex<Vec<Diagnostic>>>,
    }

    impl SyntaxCheck for RecordingCheck {
        fn name(&self) -> &'static str {
            self.check.name()
        }
        fn languages(&self) -> &'static [Language] {
            self.check.languages()
        }
        fn interested_kinds(&self) -> &'static [SyntaxKind] {
            self.check.interested_kinds()
        }
        fn codes(&self) -> &'static [DiagnosticKind] {
            self.check.codes()
        }

        fn visit(
            &self,
            node: &SyntaxNode,
            parent_map: &ParentMap,
            file: FileId,
            language: Language,
            out: &mut Vec<Diagnostic>,
        ) {
            let before = out.len();
            self.check.visit(node, parent_map, file, language, out);
            self.diagnostics.lock().extend_from_slice(&out[before..]);
        }

        fn visit_with_context(
            &self,
            node: &SyntaxNode,
            parent_map: &ParentMap,
            context: &SyntaxContext,
            file: FileId,
            language: Language,
            out: &mut Vec<Diagnostic>,
        ) {
            let before = out.len();
            self.check
                .visit_with_context(node, parent_map, context, file, language, out);
            self.diagnostics.lock().extend_from_slice(&out[before..]);
        }
    }

    #[test]
    fn syntax_validator_checks_are_independent() {
        for (language, sources) in fixtures() {
            let checks = builtin_syntax_checks(language);
            for source in sources {
                let root = root(source, language, ParseMode::Full);
                for versions in versions() {
                    let recordings: Vec<_> = checks
                        .iter()
                        .map(|_| Arc::new(Mutex::new(Vec::new())))
                        .collect();
                    let recording_checks: Vec<Box<dyn SyntaxCheck>> = checks
                        .iter()
                        .zip(&recordings)
                        .map(|(check, diagnostics)| {
                            Box::new(RecordingCheck {
                                check: check.as_ref(),
                                diagnostics: Arc::clone(diagnostics),
                            }) as Box<dyn SyntaxCheck>
                        })
                        .collect();
                    let full = validate(&root, language, &recording_checks, versions);
                    assert_eq!(full, validate(&root, language, checks, versions));
                    for (check, recorded) in checks.iter().zip(recordings) {
                        let alone =
                            validate(&root, language, std::slice::from_ref(check), versions);
                        let mut together = recorded.lock().clone();
                        together.sort_by(|a, b| {
                            a.range
                                .start()
                                .cmp(&b.range.start())
                                .then_with(|| a.code().cmp(b.code()))
                        });
                        assert_eq!(alone, together, "{} on {source}", check.name());
                    }
                }
            }
        }
    }

    #[test]
    fn syntax_validator_output_is_deterministic() {
        for (language, sources) in fixtures() {
            let checks = builtin_syntax_checks(language);
            for source in sources {
                let root = root(source, language, ParseMode::Full);
                for versions in versions() {
                    let first = validate(&root, language, checks, versions);
                    assert_eq!(first, validate(&root, language, checks, versions));
                    assert!(first.windows(2).all(|pair| {
                        (pair[0].range.start(), pair[0].code())
                            <= (pair[1].range.start(), pair[1].code())
                    }));
                }
            }
        }
    }

    #[test]
    fn syntax_validator_diagnostics_are_uncapped() {
        for (language, source) in [
            (
                Language::Java,
                format!("class C {{ void f() {{ {} }} }}", "break;".repeat(120)),
            ),
            (
                Language::Kotlin,
                format!("fun f() {{ {} }}", "break;".repeat(120)),
            ),
        ] {
            let root = root(&source, language, ParseMode::Full);
            let diagnostics = validate(
                &root,
                language,
                builtin_syntax_checks(language),
                TargetVersions::default(),
            );
            assert_eq!(
                diagnostics
                    .iter()
                    .filter(|d| matches!(d.code(), "J19001" | "K19001"))
                    .count(),
                120
            );
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 128,
            rng_seed: RngSeed::Fixed(7605),
            ..ProptestConfig::default()
        })]

        #[test]
        fn syntax_validator_handles_malformed_sources(
            arbitrary in prop::collection::vec(any::<char>(), 0..160),
            offset in any::<usize>(),
            removed in 0usize..32,
            inserted in "[a-z{}();@<>/=\\n ]{0,32}",
        ) {
            let arbitrary: String = arbitrary.into_iter().collect();
            for (language, seed) in [
                (Language::Java, JAVA_SOURCE),
                (Language::Kotlin, KOTLIN_SOURCE),
                (Language::KotlinScript, KOTLIN_SOURCE),
            ] {
                let start = offset % (seed.len() + 1);
                let end = (start + removed).min(seed.len());
                let mut mutated = seed.to_owned();
                mutated.replace_range(start..end, &inserted);
                for source in [&arbitrary, &mutated] {
                    for mode in [ParseMode::Full, ParseMode::Diet] {
                        let root = root(source, language, mode);
                        for versions in versions() {
                            validate(&root, language, builtin_syntax_checks(language), versions);
                        }
                    }
                }
            }
        }
    }

    /// Every built-in syntax check reports a code, so configuration can
    /// turn it off (REQ-3915).
    #[test]
    fn every_syntax_check_reports_a_code() {
        for language in [Language::Java, Language::Kotlin] {
            for check in builtin_syntax_checks(language) {
                assert!(
                    !check.codes().is_empty(),
                    "{} reports no code",
                    check.name()
                );
            }
        }
    }
}
