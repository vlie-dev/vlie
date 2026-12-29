// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Syntax analysis infrastructure.
//!
//! Runs language-rule checks on a finished Rowan tree after parsing completes.
//! Checks need tree context but no type information. See `project/specs/SPC-0480-cst-validator.md`.
//!
//! `run_checks` performs a **single pre-order traversal** of the tree and dispatches
//! each node only to checks that can inspect that node kind.

pub mod java;
pub mod kotlin;

use vlie_common::{
    Diagnostic, DiagnosticKind, FileId, JavaVersion, KotlinVersion, Language, SyntaxKind,
    TargetVersions,
};

use crate::parser::{SyntaxNode, SyntaxToken};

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

/// The statements a Java jump inside one method, lambda or class body can
/// reach, innermost last, and whether `return` is allowed there.
#[derive(Clone, Debug, Default)]
struct JavaJumpFrame {
    targets: Vec<JumpTarget>,
    return_allowed: bool,
}

/// A statement enclosing a Java jump that the jump may target or must not
/// cross (JLS 14.15, 14.16, 14.17).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum JumpTarget {
    /// A `for`, enhanced `for`, `while` or `do` statement.
    Loop,
    /// A `switch` statement.
    SwitchStatement,
    /// A `switch` expression, which no `break`, `continue` or `return`
    /// may leave.
    SwitchExpression,
    /// A labeled statement, with its label and whether the statement it
    /// labels is a loop.
    Labeled {
        label: smol_str::SmolStr,
        is_loop: bool,
    },
}

fn is_java_loop(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::FOR_STMT
            | SyntaxKind::FOR_EACH_STMT
            | SyntaxKind::WHILE_STMT
            | SyntaxKind::DO_WHILE_STMT
    )
}

/// The jump target a labeled statement makes, or `None` when recovery left
/// it without a label. Only a label written directly on a loop labels a
/// loop: in `A: B: for (...)`, `A` labels the statement `B: for (...)`.
fn labeled_target(node: &SyntaxNode) -> Option<JumpTarget> {
    let label = java::label::label_name(node)?;
    let is_loop = node
        .children()
        .find(|c| c.kind() != SyntaxKind::NAME)
        .is_some_and(|inner| is_java_loop(inner.kind()));
    Some(JumpTarget::Labeled { label, is_loop })
}

#[derive(Copy, Clone, Debug, Default)]
struct KotlinJumpFrame {
    loop_depth: usize,
    return_allowed: bool,
}

#[derive(Copy, Clone, Debug, Default)]
struct KotlinDeclFrame {
    const_scope_valid: bool,
    abstract_or_interface_scope: Option<bool>,
    init_block_allowed: bool,
}

/// Stack-derived ancestor summaries for the current traversal position.
pub struct SyntaxContext {
    java_jump_stack: Vec<JavaJumpFrame>,
    java_type_stack: Vec<SyntaxKind>,
    kotlin_jump_stack: Vec<KotlinJumpFrame>,
    kotlin_decl_stack: Vec<KotlinDeclFrame>,
    target_versions: TargetVersions,
}

impl SyntaxContext {
    pub(crate) fn new(target_versions: TargetVersions) -> Self {
        Self {
            java_jump_stack: vec![JavaJumpFrame::default()],
            java_type_stack: Vec::new(),
            kotlin_jump_stack: vec![KotlinJumpFrame::default()],
            kotlin_decl_stack: vec![KotlinDeclFrame {
                const_scope_valid: true,
                abstract_or_interface_scope: Some(false),
                ..KotlinDeclFrame::default()
            }],
            target_versions,
        }
    }

    /// Target Java version checks should gate against (see
    /// `project/specs/SPC-0180-target-language-versions.md`).
    pub(crate) fn java_version(&self) -> JavaVersion {
        self.target_versions.java
    }

    /// Whether the module enables Java preview features.
    pub(crate) fn java_preview(&self) -> bool {
        self.target_versions.java_preview
    }

    /// The target versions checks gate against, `-XDforcePreview` included.
    pub(crate) fn target_versions(&self) -> &vlie_common::TargetVersions {
        &self.target_versions
    }

    /// Target Kotlin version checks should gate against.
    pub(crate) fn kotlin_version(&self) -> KotlinVersion {
        self.target_versions.kotlin
    }

    fn enter(&mut self, node: &SyntaxNode) -> TraversalFrame {
        let mut frame = TraversalFrame::default();
        match node.kind() {
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL => {
                self.java_type_stack.push(node.kind());
                frame.pushed_java_type = true;
            }
            // Anonymous class bodies (new Foo() { ... }) act as a type boundary:
            // members inside them must not be diagnosed as annotation/record members.
            SyntaxKind::NEW_EXPR if node.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY) => {
                self.java_type_stack.push(SyntaxKind::CLASS_DECL);
                frame.pushed_java_type = true;
            }
            _ => {}
        }

        frame.java_jump = match node.kind() {
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::LAMBDA_EXPR => {
                self.java_jump_stack.push(JavaJumpFrame {
                    return_allowed: true,
                    ..JavaJumpFrame::default()
                });
                JavaJumpAction::Pushed
            }
            // A class body starts afresh: no jump leaves it, and its
            // initializers allow no `return`.
            _ if frame.pushed_java_type => {
                self.java_jump_stack.push(JavaJumpFrame::default());
                JavaJumpAction::Pushed
            }
            kind => {
                let target = match kind {
                    _ if is_java_loop(kind) => Some(JumpTarget::Loop),
                    SyntaxKind::SWITCH_STMT => Some(JumpTarget::SwitchStatement),
                    // Groups whose `switch` is missing (`ERROR`) still take
                    // the `break` that ends them.
                    SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE
                        if node.parent().is_some_and(|p| p.kind() == SyntaxKind::ERROR) =>
                    {
                        Some(JumpTarget::SwitchStatement)
                    }
                    SyntaxKind::SWITCH_EXPR => Some(JumpTarget::SwitchExpression),
                    SyntaxKind::LABELED_STMT => labeled_target(node),
                    _ => None,
                };
                match target {
                    Some(target) => {
                        self.current_java_jump_mut().targets.push(target);
                        JavaJumpAction::Target
                    }
                    None => JavaJumpAction::None,
                }
            }
        };

        frame.kotlin_jump = match node.kind() {
            SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_GETTER
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR => {
                self.kotlin_jump_stack.push(KotlinJumpFrame {
                    return_allowed: true,
                    ..KotlinJumpFrame::default()
                });
                KotlinJumpAction::Pushed
            }
            SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_OBJECT_LITERAL => {
                self.kotlin_jump_stack.push(KotlinJumpFrame::default());
                KotlinJumpAction::Pushed
            }
            SyntaxKind::KT_FOR_STMT | SyntaxKind::KT_WHILE_STMT | SyntaxKind::KT_DO_WHILE_STMT => {
                self.current_kotlin_jump_mut().loop_depth += 1;
                KotlinJumpAction::Loop
            }
            _ => KotlinJumpAction::None,
        };

        match node.kind() {
            SyntaxKind::KT_CLASS_DECL => {
                let is_interface = kotlin_has_token(node, SyntaxKind::KT_INTERFACE_KW);
                let is_abstract = kotlin_has_modifier(node, "abstract");
                // Enum classes allow abstract members (entries must override them)
                let is_enum = kotlin_has_modifier(node, "enum");
                // Sealed classes are implicitly abstract
                let is_sealed = kotlin_has_modifier(node, "sealed");
                self.kotlin_decl_stack.push(KotlinDeclFrame {
                    const_scope_valid: false,
                    abstract_or_interface_scope: Some(
                        is_interface || is_abstract || is_enum || is_sealed,
                    ),
                    init_block_allowed: !is_interface,
                });
                frame.pushed_kotlin_decl = true;
            }
            SyntaxKind::KT_OBJECT_DECL => {
                self.kotlin_decl_stack.push(KotlinDeclFrame {
                    const_scope_valid: true,
                    abstract_or_interface_scope: Some(false),
                    init_block_allowed: true,
                });
                frame.pushed_kotlin_decl = true;
            }
            SyntaxKind::KT_OBJECT_LITERAL => {
                self.kotlin_decl_stack.push(KotlinDeclFrame {
                    const_scope_valid: false,
                    abstract_or_interface_scope: Some(false),
                    init_block_allowed: true,
                });
                frame.pushed_kotlin_decl = true;
            }
            SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_ANONYMOUS_FUN_EXPR => {
                self.kotlin_decl_stack.push(KotlinDeclFrame::default());
                frame.pushed_kotlin_decl = true;
            }
            _ => {}
        }
        frame
    }

    fn exit(&mut self, frame: TraversalFrame) {
        match frame.kotlin_jump {
            KotlinJumpAction::None => {}
            KotlinJumpAction::Pushed => {
                self.kotlin_jump_stack.pop();
            }
            KotlinJumpAction::Loop => self.current_kotlin_jump_mut().loop_depth -= 1,
        }
        if frame.pushed_kotlin_decl {
            self.kotlin_decl_stack.pop();
        }
        match frame.java_jump {
            JavaJumpAction::None => {}
            JavaJumpAction::Pushed => {
                self.java_jump_stack.pop();
            }
            JavaJumpAction::Target => {
                self.current_java_jump_mut().targets.pop();
            }
        }
        if frame.pushed_java_type {
            self.java_type_stack.pop();
        }
    }

    fn current_java_jump(&self) -> &JavaJumpFrame {
        self.java_jump_stack
            .last()
            .expect("invariant: Java jump stack always has a root frame")
    }

    fn current_java_jump_mut(&mut self) -> &mut JavaJumpFrame {
        self.java_jump_stack
            .last_mut()
            .expect("invariant: Java jump stack always has a root frame")
    }

    fn current_kotlin_jump(&self) -> &KotlinJumpFrame {
        self.kotlin_jump_stack
            .last()
            .expect("invariant: Kotlin jump stack always has a root frame")
    }

    fn current_kotlin_jump_mut(&mut self) -> &mut KotlinJumpFrame {
        self.kotlin_jump_stack
            .last_mut()
            .expect("invariant: Kotlin jump stack always has a root frame")
    }

    /// The statements a Java jump at this position may target or must not
    /// cross, innermost first, up to the enclosing method, lambda or class
    /// body.
    pub(crate) fn java_jump_targets(&self) -> impl Iterator<Item = &JumpTarget> {
        self.current_java_jump().targets.iter().rev()
    }

    pub(crate) fn java_has_switch_expression(&self) -> bool {
        self.java_jump_targets()
            .any(|t| *t == JumpTarget::SwitchExpression)
    }

    pub(crate) fn java_return_allowed(&self) -> bool {
        self.current_java_jump().return_allowed
    }

    pub(crate) fn java_enclosing_type(&self) -> Option<SyntaxKind> {
        self.java_type_stack.last().copied()
    }

    pub(crate) fn kotlin_has_loop(&self) -> bool {
        self.current_kotlin_jump().loop_depth > 0
    }

    pub(crate) fn kotlin_return_allowed(&self) -> bool {
        self.current_kotlin_jump().return_allowed
    }

    fn current_kotlin_decl(&self) -> &KotlinDeclFrame {
        self.kotlin_decl_stack
            .last()
            .expect("invariant: Kotlin declaration stack always has a root frame")
    }

    pub(crate) fn kotlin_const_scope_valid(&self) -> bool {
        self.current_kotlin_decl().const_scope_valid
    }

    pub(crate) fn kotlin_abstract_or_interface_scope(&self) -> bool {
        self.kotlin_decl_stack
            .iter()
            .rev()
            .find_map(|frame| frame.abstract_or_interface_scope)
            .unwrap_or(false)
    }

    pub(crate) fn kotlin_init_block_allowed(&self) -> bool {
        self.current_kotlin_decl().init_block_allowed
    }
}

#[derive(Copy, Clone, Debug, Default)]
struct TraversalFrame {
    java_jump: JavaJumpAction,
    kotlin_jump: KotlinJumpAction,
    pushed_java_type: bool,
    pushed_kotlin_decl: bool,
}

#[derive(Copy, Clone, Debug, Default)]
enum JavaJumpAction {
    #[default]
    None,
    Pushed,
    Target,
}

#[derive(Copy, Clone, Debug, Default)]
enum KotlinJumpAction {
    #[default]
    None,
    Pushed,
    Loop,
}

fn kotlin_has_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens().any(|element| {
        element
            .into_token()
            .map(|token| token.kind() == kind)
            .unwrap_or(false)
    })
}

fn kotlin_has_modifier(node: &SyntaxNode, keyword: &str) -> bool {
    node.children()
        .filter(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|modifier_list| {
            modifier_list.children_with_tokens().any(|element| {
                element
                    .into_token()
                    .map(|token| token.kind() == SyntaxKind::IDENT && token.text() == keyword)
                    .unwrap_or(false)
            })
        })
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
/// Stops collecting once the global budget is reached and sorts the result
/// by `(range.start(), code)` for determinism.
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
    use vlie_common::Language;

    use super::builtin_syntax_checks;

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
