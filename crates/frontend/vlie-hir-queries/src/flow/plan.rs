// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-independent control instructions projected from HIR once.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{FlowEdgeKind, FlowPoint, JumpTargets, enter, exit};
use crate::{
    BinaryOp, Body, BodyWithSourceMap, Expr, ExprId, HirNode, InnerClass, LabelId, Pat, PatId,
    SafeSelector, StmtId, UnaryOp, WalkStep, each_child, each_pat_expr,
};

/// The graph's input contains only structural instructions. Changing a type
/// annotation does not invalidate this projection's consumers unless its
/// topology changes too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FlowPlan<'db> {
    pub(super) nodes: Vec<Instruction<'db>>,
    indices: FxHashMap<HirNode<'db>, usize>,
    pub(super) jump_targets: JumpTargets<'db>,
    pub(super) tested: FxHashSet<ExprId<'db>>,
    pub(super) root: Option<ExprId<'db>>,
    pub(super) defaults: Vec<ExprId<'db>>,
    pub(super) exceptions: Vec<FlowTransfer<'db>>,
    pub(super) exception_indices: FxHashMap<ExprId<'db>, usize>,
    pub(super) lambda_calls: FxHashMap<ExprId<'db>, ExprId<'db>>,
    pub(super) call_lambdas: FxHashMap<ExprId<'db>, Vec<ExprId<'db>>>,
}

impl<'db> FlowPlan<'db> {
    pub(super) fn instruction(&self, node: HirNode<'db>) -> Option<&Instruction<'db>> {
        self.indices
            .get(&node)
            .and_then(|&index| self.nodes.get(index))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Instruction<'db> {
    pub(super) node: HirNode<'db>,
    pub(super) control: FlowControl<'db>,
    pub(super) children: Box<[HirNode<'db>]>,
}

/// The kind of an abrupt control transfer before it takes its finally routes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FlowJumpKind {
    /// A break from a loop, labeled statement or switch.
    Break,
    /// A continue to a loop condition or update.
    Continue,
    /// A return from a function or lambda.
    Return,
    /// A Java switch expression result.
    Yield,
    /// A thrown exception.
    Throw,
}

impl FlowJumpKind {
    pub(super) fn edge(self) -> FlowEdgeKind {
        match self {
            Self::Break | Self::Continue | Self::Yield => FlowEdgeKind::Jump,
            Self::Return => FlowEdgeKind::Return,
            Self::Throw => FlowEdgeKind::Throw,
        }
    }
}

/// A destination and the finally clauses that the path must pass through on
/// the way, stored from innermost to outermost.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FlowTransfer<'db> {
    pub(super) target: FlowPoint<'db>,
    pub(super) finally: Vec<ExprId<'db>>,
    pub(super) abandoned: Vec<ExprId<'db>>,
}

impl<'db> FlowTransfer<'db> {
    /// The ultimate destination, after any finally clauses.
    pub fn target(&self) -> FlowPoint<'db> {
        self.target
    }

    /// The finally clauses, innermost first, executed by this transfer.
    pub fn finally_clauses(&self) -> &[ExprId<'db>] {
        &self.finally
    }

    pub(super) fn direct(target: FlowPoint<'db>) -> Self {
        Self {
            target,
            finally: Vec::new(),
            abandoned: Vec::new(),
        }
    }
}

/// Type-independent control instructions consumed by the graph materializer
/// and by JLS statement completion where language reachability is different
/// from runtime execution paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowControl<'db> {
    /// Evaluate children in order.
    Sequence(Vec<(FlowPoint<'db>, FlowPoint<'db>)>),
    /// Evaluate a statement list and optional value, with class declarations
    /// represented by their own points in the sequence.
    Block {
        /// The statements in lexical order.
        stmts: Box<[StmtId<'db>]>,
        /// The last expression, if present.
        tail: Option<ExprId<'db>>,
        /// A target of labeled breaks.
        label: Option<LabelId>,
        /// Evaluation points including class declarations.
        points: Vec<(FlowPoint<'db>, FlowPoint<'db>)>,
    },
    /// Resolve a condition and evaluate its selected arm.
    If {
        /// The boolean test.
        condition: ExprId<'db>,
        /// The branch where the test succeeds.
        then_branch: ExprId<'db>,
        /// The branch where the test fails.
        else_branch: Option<ExprId<'db>>,
    },
    /// Repeated evaluation with a separate optional step.
    Loop {
        /// The repeated body.
        body: ExprId<'db>,
        /// An update or test preceding the next iteration.
        step: Option<ExprId<'db>>,
        /// A target of labeled jumps.
        label: Option<LabelId>,
    },
    /// Evaluate a value, then exit its normal path.
    Jump {
        /// The kind of jump.
        kind: FlowJumpKind,
        /// The evaluated return, yield, or throw value.
        value: Option<ExprId<'db>>,
        /// Its structural destination and finally continuations.
        transfer: FlowTransfer<'db>,
    },
    /// A nested callable and its optional parameter defaults.
    Lambda {
        /// The callable body.
        body: ExprId<'db>,
        /// Defaults evaluated if their corresponding arguments were omitted.
        defaults: Vec<ExprId<'db>>,
    },
    /// A short-circuit boolean operator.
    Boolean {
        /// The first operand, always tested.
        lhs: ExprId<'db>,
        /// The second operand, tested only when needed.
        rhs: ExprId<'db>,
        /// True for conjunction, false for disjunction.
        and: bool,
    },
    /// A boolean negation.
    Not(ExprId<'db>),
    /// A nullability branch (`?.` or `?:`).
    NullBranch {
        /// The tested operand.
        first: ExprId<'db>,
        /// The selector or fallback.
        second: ExprId<'db>,
        /// A safe call selects on non-null, Elvis selects on null.
        run_when_non_null: bool,
    },
    /// A Java switch or Kotlin when.
    Match {
        /// The selector evaluated once.
        scrutinee: ExprId<'db>,
        /// The branches in source order.
        arms: Vec<FlowArm<'db>>,
        /// Whether an unguarded pattern already covers the selector.
        default: bool,
        /// Whether tests in the branches are evaluated in sequence.
        kotlin: bool,
        /// Whether the match provides a result rather than being a statement.
        is_expression: bool,
    },
    /// A try block with exceptional alternatives and a shared finally.
    Try {
        /// The protected body.
        body: ExprId<'db>,
        /// Handler bodies.
        catches: Vec<ExprId<'db>>,
        /// The shared finally body.
        finally: Option<ExprId<'db>>,
        /// Where an exception unhandled by the catches propagates.
        unhandled: FlowTransfer<'db>,
    },
    /// Evaluate a monitor's lock and then its protected body.
    Synchronized {
        /// The lock expression.
        lock: ExprId<'db>,
        /// The protected body.
        body: ExprId<'db>,
    },
    /// Evaluate an assertion when enabled, and its message only on failure.
    Assert {
        /// The assertion test.
        condition: ExprId<'db>,
        /// A lazily evaluated error message.
        message: Option<ExprId<'db>>,
        /// The exception route if the assertion fails.
        failure: FlowTransfer<'db>,
    },
}

/// One alternative of a switch or when, with its operands and outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternTest<'db> {
    pub(super) pat: PatId<'db>,
    pub(super) operands: Vec<ExprId<'db>>,
    pub(super) irrefutable: bool,
    pub(super) boolean_test: Option<ExprId<'db>>,
}

impl<'db> PatternTest<'db> {
    /// The pattern tested by this alternative.
    pub fn pattern(&self) -> PatId<'db> {
        self.pat
    }

    /// The first evaluation point of this alternative.
    pub fn entry(&self) -> FlowPoint<'db> {
        self.operands
            .first()
            .copied()
            .map_or(FlowPoint::Pattern(self.pat), enter)
    }

    /// The condition used directly as a boolean test in a Kotlin branch
    /// whose subject is `true`. Its short-circuit outcomes remain separate.
    pub fn boolean_test(&self) -> Option<ExprId<'db>> {
        self.boolean_test
    }
}

/// Structural control of one switch or when arm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowArm<'db> {
    /// The pattern that owns all its label alternatives.
    pub pat: PatId<'db>,
    /// The guard evaluated after a successful test.
    pub guard: Option<ExprId<'db>>,
    /// The arm's own body.
    pub body: ExprId<'db>,
    /// Whether normal completion enters the next arm's body directly.
    pub falls_through: bool,
    pub(super) alternatives: Vec<PatternTest<'db>>,
    pub(super) entry: FlowPoint<'db>,
}

impl<'db> FlowArm<'db> {
    /// The first evaluation point of this arm's label or patterns.
    pub fn entry(&self) -> FlowPoint<'db> {
        self.entry
    }

    /// Pattern tests in their evaluation order. A disjunction is flattened
    /// here once so later stages need not rediscover its alternatives.
    pub fn alternatives(&self) -> &[PatternTest<'db>] {
        &self.alternatives
    }
}

type ClassesByBlock = FxHashMap<rowan::TextRange, Vec<(rowan::TextSize, InnerClass)>>;

fn span<'db>(node: HirNode<'db>) -> (FlowPoint<'db>, FlowPoint<'db>) {
    (FlowPoint::Enter(node), FlowPoint::Exit(node))
}

/// Active lexical frames maintained on `Enter`/`Exit` of `walk_body`, avoiding
/// `O(N)` scans over the full ancestor stack on every jump or return.
struct ActiveFrames<'db> {
    /// Full ancestor chain with its instruction index, for O(1) lexical
    /// parent and child lookup.
    ancestors: Vec<(HirNode<'db>, usize)>,
    /// Enclosing `try` expressions with a `finally` clause: `(depth, clause)`.
    trys: Vec<(usize, ExprId<'db>)>,
    /// Enclosing function literals / local functions: `(depth, expr)`.
    lambdas: Vec<(usize, ExprId<'db>)>,
    /// Enclosing loops, labeled blocks, matches, and lambdas: `(depth, expr)`.
    jump_targets: Vec<(usize, ExprId<'db>)>,
}

impl<'db> ActiveFrames<'db> {
    fn new() -> Self {
        Self {
            ancestors: Vec::new(),
            trys: Vec::new(),
            lambdas: Vec::new(),
            jump_targets: Vec::new(),
        }
    }

    fn push(&mut self, node: HirNode<'db>, index: usize, control: &FlowControl<'db>) {
        let depth = self.ancestors.len();
        self.ancestors.push((node, index));
        let Some(id) = node.as_expr() else { return };
        match control {
            FlowControl::Try {
                finally: Some(clause),
                ..
            } => self.trys.push((depth, *clause)),
            FlowControl::Lambda { .. } => {
                self.lambdas.push((depth, id));
                self.jump_targets.push((depth, id));
            }
            FlowControl::Loop { .. }
            | FlowControl::Block { label: Some(_), .. }
            | FlowControl::Match { .. } => {
                self.jump_targets.push((depth, id));
            }
            _ => {}
        }
    }

    fn pop(&mut self) {
        self.ancestors.pop();
        let depth = self.ancestors.len();
        if self.trys.last().is_some_and(|(at, _)| *at == depth) {
            self.trys.pop();
        }
        if self.lambdas.last().is_some_and(|(at, _)| *at == depth) {
            self.lambdas.pop();
        }
        if self.jump_targets.last().is_some_and(|(at, _)| *at == depth) {
            self.jump_targets.pop();
        }
    }
}

/// The transfer crosses exactly those try regions between the jump and its
/// owner. A jump inside a finally replaces the continuation of that clause.
fn transfer_to<'db>(
    frames: &ActiveFrames<'db>,
    from: ExprId<'db>,
    stop_depth: Option<usize>,
    target: FlowPoint<'db>,
) -> FlowTransfer<'db> {
    let mut transfer = FlowTransfer::direct(target);
    for &(try_depth, clause) in frames.trys.iter().rev() {
        if stop_depth.is_some_and(|stop| try_depth <= stop) {
            break;
        }
        if frames
            .ancestors
            .get(try_depth + 1)
            .map_or(Some(from), |(node, _)| node.as_expr())
            == Some(clause)
        {
            transfer.abandoned.push(clause);
        } else {
            transfer.finally.push(clause);
        }
    }
    transfer
}

fn structural_jump_owner<'db>(
    body: &Body<'db>,
    jump_targets: &[(usize, ExprId<'db>)],
    label: Option<LabelId>,
    continues: bool,
    kotlin: bool,
    is_function_expression: impl Fn(ExprId<'db>) -> bool,
) -> Option<(usize, ExprId<'db>)> {
    // javac Attr.findJumpTargetNoError reports crossing a switch expression
    // but still resolves an enclosing jump target for its subsequent flow
    // analysis. Syntax analysis owns that error; flow retains the target.
    for &(depth, id) in jump_targets.iter().rev() {
        match &body.exprs[id] {
            // JLS 14.15-16 and Kotlin local/anonymous functions form lexical
            // boundaries. A Kotlin lambda is a candidate for a non-local
            // jump until inference resolves the inline call.
            Expr::Lambda { .. } if !kotlin || is_function_expression(id) => return None,
            Expr::Loop { label: target, .. } if label.is_none() || label == *target => {
                return Some((depth, id));
            }
            Expr::Block { label: target, .. }
                if !continues && label.is_some() && label == *target =>
            {
                return Some((depth, id));
            }
            Expr::Match {
                is_expression: false,
                ..
            } if !continues && !kotlin && label.is_none() => return Some((depth, id)),
            _ => {}
        }
    }
    None
}

/// Entering a callable, protected body, catch or finally changes the
/// exception continuation. Ordinary descendant expressions reuse it.
fn child_exception<'db>(
    parent: ExprId<'db>,
    control: &FlowControl<'db>,
    child: HirNode<'db>,
    outer: &FlowTransfer<'db>,
) -> Option<FlowTransfer<'db>> {
    match control {
        FlowControl::Lambda { .. } => {
            Some(FlowTransfer::direct(FlowPoint::LambdaAbruptExit(parent)))
        }
        FlowControl::Try {
            body,
            catches,
            finally,
            ..
        } => {
            if child.as_expr() == Some(*body) && !catches.is_empty() {
                return Some(FlowTransfer::direct(FlowPoint::CatchDispatch(parent)));
            }
            let clause = (*finally)?;
            let mut transfer = outer.clone();
            if child.as_expr() == Some(clause) {
                transfer.abandoned.insert(0, clause);
            } else {
                transfer.finally.insert(0, clause);
            }
            Some(transfer)
        }
        _ => None,
    }
}

fn invalid_jump<'db>(frames: &ActiveFrames<'db>, from: ExprId<'db>) -> FlowTransfer<'db> {
    let boundary = frames.lambdas.last().copied();
    transfer_to(
        frames,
        from,
        boundary.map(|(depth, _)| depth),
        boundary.map_or(FlowPoint::AbruptExit, |(_, id)| {
            FlowPoint::LambdaAbruptExit(id)
        }),
    )
}

fn expr_exists<'db>(body: &Body<'db>, expr: ExprId<'db>) -> bool {
    (expr.into_raw().into_u32() as usize) < body.exprs.len()
}

fn pat_exists<'db>(body: &Body<'db>, pat: PatId<'db>) -> bool {
    (pat.into_raw().into_u32() as usize) < body.pats.len()
}

fn alternatives<'db>(
    body: &Body<'db>,
    root: PatId<'db>,
    subject_true: bool,
) -> Vec<PatternTest<'db>> {
    let mut pending = vec![root];
    let mut visited = FxHashSet::default();
    let mut found = Vec::new();
    while let Some(pat) = pending.pop() {
        if !pat_exists(body, pat) || !visited.insert(pat) {
            continue;
        }
        if let Pat::Or(parts) = &body.pats[pat]
            && !parts.is_empty()
        {
            pending.extend(parts.iter().rev().copied());
            continue;
        }
        let mut operands = Vec::new();
        each_pat_expr(body, pat, |expr| operands.push(expr));
        let boolean_test = match body.pats[pat] {
            Pat::Literal(_) if subject_true => operands.first().copied(),
            _ => None,
        };
        found.push(PatternTest {
            pat,
            operands,
            irrefutable: body.pattern_is_irrefutable(pat),
            boolean_test,
        });
    }
    // A cyclic disjunction without a usable alternative still has its written
    // pattern point. Its success and failure are both structurally possible.
    if found.is_empty() {
        found.push(PatternTest {
            pat: root,
            operands: Vec::new(),
            irrefutable: false,
            boolean_test: None,
        });
    }
    found
}

fn block_points<'db>(
    source: Option<&BodyWithSourceMap<'db>>,
    classes: &ClassesByBlock,
    id: ExprId<'db>,
    stmts: &[StmtId<'db>],
    tail: Option<ExprId<'db>>,
) -> Vec<(FlowPoint<'db>, FlowPoint<'db>)> {
    let declarations = source
        .and_then(|source| classes.get(&source.source_map.block_scope_range_in_body(id)))
        .map_or(&[][..], Vec::as_slice);
    let mut declarations = declarations.iter().peekable();
    let mut points = Vec::new();
    for &stmt in stmts {
        let position = source
            .and_then(|source| source.source_map.stmt_source(stmt))
            .and_then(Option::as_ref)
            .map(|ptr| ptr.range_in_body().start());
        while declarations
            .peek()
            .is_some_and(|(at, _)| position.is_some_and(|pos| *at <= pos))
        {
            if let Some(&(_, class)) = declarations.next() {
                let point = FlowPoint::Class(class);
                points.push((point, point));
            }
        }
        points.push(span(HirNode::Stmt(stmt)));
    }
    for &(_, class) in declarations {
        let point = FlowPoint::Class(class);
        points.push((point, point));
    }
    points.extend(tail.map(|expr| span(HirNode::Expr(expr))));
    points
}

struct JumpResolver<'a, 'db> {
    body: &'a Body<'db>,
    source: Option<&'a BodyWithSourceMap<'db>>,
    kotlin: bool,
    labels: Option<FxHashMap<ExprId<'db>, &'a smol_str::SmolStr>>,
}

impl<'db> JumpResolver<'_, 'db> {
    fn control(
        &mut self,
        frames: &ActiveFrames<'db>,
        id: ExprId<'db>,
        instructions: &[Instruction<'db>],
        jumps: &mut JumpTargets<'db>,
        exception: &FlowTransfer<'db>,
    ) -> FlowControl<'db> {
        let body = self.body;
        let source = self.source;
        let kotlin = self.kotlin;
        let unresolved =
            source.is_some_and(|source| source.source_map.unresolved_jump_label(&id).is_some());
        let (kind, value, transfer) = match &body.exprs[id] {
            Expr::Break { label, .. } | Expr::Continue { label } => {
                let (kind, value) = match body.exprs[id] {
                    Expr::Break { value, .. } => (FlowJumpKind::Break, value),
                    _ => (FlowJumpKind::Continue, None),
                };
                let owner = if unresolved {
                    None
                } else {
                    structural_jump_owner(
                        body,
                        &frames.jump_targets,
                        *label,
                        kind == FlowJumpKind::Continue,
                        kotlin,
                        |literal| {
                            source.map_or(
                                matches!(
                                    body.exprs[literal],
                                    Expr::Lambda {
                                        signature: Some(_),
                                        ..
                                    }
                                ),
                                |source| source.is_function_expression(literal),
                            )
                        },
                    )
                };
                let transfer = if let Some((owner_depth, owner)) = owner {
                    jumps.owners.insert(id, owner);
                    let (_, owner_index) = frames.ancestors[owner_depth];
                    let target = match (kind, &instructions[owner_index].control) {
                        (FlowJumpKind::Continue, FlowControl::Loop { body, step, .. }) => {
                            enter(step.unwrap_or(*body))
                        }
                        _ => exit(owner),
                    };
                    transfer_to(frames, id, Some(owner_depth), target)
                } else {
                    invalid_jump(frames, id)
                };
                (kind, value, transfer)
            }
            Expr::Return { value, target } => {
                let literal = if frames.lambdas.is_empty() {
                    None
                } else if let Some(source) = source {
                    let labels = kotlin.then(|| {
                        self.labels
                            .get_or_insert_with(|| body.call_argument_labels().collect())
                    });
                    let scopes: Vec<_> = frames
                        .lambdas
                        .iter()
                        .map(|&(_, literal)| {
                            if let Some(labels) = labels.as_deref() {
                                source.kotlin_return_scope(literal, labels.get(&literal).copied())
                            } else {
                                crate::ReturnScope::JavaLambda
                            }
                        })
                        .collect();
                    source
                        .returned_scope(id, scopes.iter())
                        .and_then(|index| frames.lambdas.get(index).copied())
                } else if kotlin {
                    let mut found = None;
                    for &(depth, literal) in frames.lambdas.iter().rev() {
                        let Expr::Lambda {
                            label,
                            ref signature,
                            ..
                        } = body.exprs[literal]
                        else {
                            continue;
                        };
                        if target.is_some_and(|target| label == Some(target))
                            || (target.is_none() && signature.is_some())
                        {
                            found = Some((depth, literal));
                            break;
                        }
                        if signature.is_some() {
                            break;
                        }
                    }
                    found
                } else {
                    frames.lambdas.last().copied()
                };
                let transfer = if let Some((literal_depth, literal)) = literal {
                    transfer_to(
                        frames,
                        id,
                        Some(literal_depth),
                        FlowPoint::LambdaReturn(literal),
                    )
                } else if target.is_some() || unresolved {
                    invalid_jump(frames, id)
                } else {
                    transfer_to(frames, id, None, FlowPoint::ReturnExit)
                };
                (FlowJumpKind::Return, *value, transfer)
            }
            Expr::Yield { value } => {
                let owner = frames
                    .jump_targets
                    .iter()
                    .rev()
                    .copied()
                    .take_while(|&(_, expr)| !matches!(body.exprs[expr], Expr::Lambda { .. }))
                    .find(|&(_, expr)| {
                        matches!(
                            body.exprs[expr],
                            Expr::Match {
                                is_expression: true,
                                ..
                            }
                        )
                    });
                let transfer = owner.map_or_else(
                    || invalid_jump(frames, id),
                    |(owner_depth, owner)| transfer_to(frames, id, Some(owner_depth), exit(owner)),
                );
                (FlowJumpKind::Yield, Some(*value), transfer)
            }
            Expr::Throw(value) => (FlowJumpKind::Throw, Some(*value), exception.clone()),
            _ => unreachable!("jump control requires a jump expression"),
        };
        FlowControl::Jump {
            kind,
            value: value.filter(|&value| expr_exists(body, value)),
            transfer,
        }
    }
}

/// Assign evaluation sites only for instructions in the lexical body walk.
/// A safe-call split evaluates its receiver before the selector, and a call
/// invokes its function literals after all its argument expressions.
fn finish_evaluation_sites<'db>(body: &Body<'db>, plan: &mut FlowPlan<'db>) {
    let mut evaluated = FxHashMap::default();
    for instruction in &plan.nodes {
        let Some(id) = instruction.node.as_expr() else {
            continue;
        };
        match &body.exprs[id] {
            Expr::SafeCall { receiver, call } => match body.safe_selector(*receiver, *call) {
                Some(SafeSelector::Property | SafeSelector::Method { .. }) => {
                    evaluated.insert(*call, *receiver);
                }
                Some(SafeSelector::Invoke {
                    receiver: asserted, ..
                }) => {
                    evaluated.insert(asserted, *receiver);
                }
                None => {}
            },
            Expr::Call { args, .. } => {
                let lambdas: Vec<_> = args
                    .iter()
                    .filter_map(|&arg| {
                        let literal = body.unannotated(arg)?;
                        let instruction = plan.instruction(HirNode::Expr(literal))?;
                        matches!(instruction.control, FlowControl::Lambda { .. }).then_some(literal)
                    })
                    .collect();
                if !lambdas.is_empty() {
                    for &lambda in &lambdas {
                        plan.lambda_calls.insert(lambda, id);
                    }
                    plan.call_lambdas.insert(id, lambdas);
                }
            }
            _ => {}
        }
    }
    for (selector, receiver) in evaluated {
        if let Some(&index) = plan.indices.get(&HirNode::Expr(selector))
            && let FlowControl::Sequence(points) = &mut plan.nodes[index].control
        {
            points.retain(|(entry, _)| *entry != enter(receiver));
        }
    }
}

pub(super) fn project<'db>(
    source: &BodyWithSourceMap<'db>,
    classes: &ClassesByBlock,
    anonymous: &FxHashMap<vlie_salsa::TypeId<'db>, InnerClass>,
    kotlin: bool,
) -> FlowPlan<'db> {
    project_body(&source.body, Some(source), classes, anonymous, kotlin)
}

pub(super) fn project_raw<'db>(body: &Body<'db>, kotlin: bool) -> FlowPlan<'db> {
    project_body(
        body,
        None,
        &FxHashMap::default(),
        &FxHashMap::default(),
        kotlin,
    )
}

fn project_body<'db>(
    body: &Body<'db>,
    source: Option<&BodyWithSourceMap<'db>>,
    classes: &ClassesByBlock,
    anonymous: &FxHashMap<vlie_salsa::TypeId<'db>, InnerClass>,
    kotlin: bool,
) -> FlowPlan<'db> {
    let mut resolver = JumpResolver {
        body,
        source,
        kotlin,
        labels: None,
    };
    let valid = |&expr: &ExprId<'db>| expr_exists(body, expr);
    let mut plan = FlowPlan {
        root: body.body_expr.filter(valid),
        defaults: body
            .param_defaults
            .iter()
            .map(|&(_, default)| default)
            .filter(valid)
            .collect(),
        exceptions: vec![FlowTransfer::direct(FlowPoint::AbruptExit)],
        ..FlowPlan::default()
    };
    let mut frames = ActiveFrames::new();
    let mut exceptions = vec![0];
    let mut exception_groups = FxHashMap::from_iter([(plan.exceptions[0].clone(), 0)]);
    crate::walk_body(body, |step| {
        let node = match step {
            WalkStep::Exit(_) => {
                frames.pop();
                exceptions.pop();
                return;
            }
            WalkStep::Enter(node) => node,
        };
        let mut active = exceptions.last().copied().unwrap_or_default();
        if let Some(&(parent, parent_index)) = frames.ancestors.last()
            && let Some(parent) = parent.as_expr()
            && let Some(transfer) = child_exception(
                parent,
                &plan.nodes[parent_index].control,
                node,
                &plan.exceptions[active],
            )
        {
            active = *exception_groups.entry(transfer.clone()).or_insert_with(|| {
                let index = plan.exceptions.len();
                plan.exceptions.push(transfer);
                index
            });
        }
        exceptions.push(active);
        let index = if let Some(&index) = plan.indices.get(&node) {
            index
        } else {
            if let Some(expr) = node.as_expr() {
                plan.exception_indices.insert(expr, active);
            }
            let mut children = Vec::new();
            each_child(body, node, |child| children.push(child));
            let points = || children.iter().copied().map(span).collect::<Vec<_>>();
            // A malformed synthetic operand has no evaluation point.
            // With a missing required role, the remaining children form an
            // ordinary recovery sequence. Optional roles simply disappear.
            let control = match node {
                HirNode::Stmt(_) => FlowControl::Sequence(points()),
                HirNode::Expr(id) => match &body.exprs[id] {
                    Expr::If {
                        condition,
                        then_branch,
                        else_branch,
                    } if valid(condition) && valid(then_branch) => FlowControl::If {
                        condition: *condition,
                        then_branch: *then_branch,
                        else_branch: else_branch.filter(valid),
                    },
                    Expr::Loop { body, step, label } if valid(body) => FlowControl::Loop {
                        body: *body,
                        step: step.filter(valid),
                        label: *label,
                    },
                    Expr::Break { .. }
                    | Expr::Continue { .. }
                    | Expr::Return { .. }
                    | Expr::Throw(_)
                    | Expr::Yield { .. } => resolver.control(
                        &frames,
                        id,
                        &plan.nodes,
                        &mut plan.jump_targets,
                        &plan.exceptions[active],
                    ),
                    Expr::Lambda {
                        body, signature, ..
                    } if valid(body) => FlowControl::Lambda {
                        body: *body,
                        defaults: signature
                            .iter()
                            .flat_map(|signature| {
                                signature.param_defaults.iter().map(|&(_, default)| default)
                            })
                            .filter(valid)
                            .collect(),
                    },
                    Expr::Lambda { .. } => FlowControl::Sequence(Vec::new()),
                    Expr::SafeCall { receiver, call } if valid(receiver) && valid(call) => {
                        FlowControl::NullBranch {
                            first: *receiver,
                            second: *call,
                            run_when_non_null: true,
                        }
                    }
                    Expr::Elvis { expr, fallback } if valid(expr) && valid(fallback) => {
                        FlowControl::NullBranch {
                            first: *expr,
                            second: *fallback,
                            run_when_non_null: false,
                        }
                    }
                    Expr::BinaryOp {
                        lhs,
                        rhs,
                        op: op @ (BinaryOp::And | BinaryOp::Or),
                    } if valid(lhs) && valid(rhs) => FlowControl::Boolean {
                        lhs: *lhs,
                        rhs: *rhs,
                        and: *op == BinaryOp::And,
                    },
                    Expr::UnaryOp {
                        expr,
                        op: UnaryOp::Not,
                    } if valid(expr) => FlowControl::Not(*expr),
                    Expr::Match {
                        scrutinee,
                        arms,
                        is_expression,
                    } if valid(scrutinee) => {
                        let subject_true = kotlin
                            && matches!(
                                body.exprs[*scrutinee],
                                Expr::Literal(crate::Literal {
                                    kind: crate::LiteralKind::Bool(true)
                                })
                            );
                        let arms: Vec<_> = arms
                            .iter()
                            .filter(|arm| {
                                pat_exists(body, arm.pat)
                                    && valid(&arm.body)
                                    && arm.guard.is_none_or(|guard| valid(&guard))
                            })
                            .map(|arm| {
                                let alternatives = alternatives(body, arm.pat, subject_true);
                                let entry = if kotlin {
                                    alternatives
                                        .first()
                                        .map_or(FlowPoint::Pattern(arm.pat), PatternTest::entry)
                                } else {
                                    alternatives
                                        .iter()
                                        .flat_map(|test| test.operands.iter())
                                        .next()
                                        .copied()
                                        .map_or(FlowPoint::Pattern(arm.pat), enter)
                                };
                                FlowArm {
                                    pat: arm.pat,
                                    alternatives,
                                    entry,
                                    guard: arm.guard,
                                    body: arm.body,
                                    falls_through: arm.falls_through,
                                }
                            })
                            .collect();
                        let default = arms.iter().any(|arm| {
                            arm.guard.is_none()
                                && arm.alternatives.iter().any(|test| test.irrefutable)
                        });
                        FlowControl::Match {
                            scrutinee: *scrutinee,
                            arms,
                            default,
                            kotlin,
                            is_expression: *is_expression,
                        }
                    }
                    Expr::Try {
                        body: protected,
                        catches,
                        finally,
                        ..
                    } if valid(protected) => {
                        let finally = finally.filter(valid);
                        let mut unhandled = plan.exceptions[active].clone();
                        if let Some(clause) = finally {
                            unhandled.finally.insert(0, clause);
                        }
                        FlowControl::Try {
                            body: *protected,
                            catches: catches
                                .iter()
                                .map(|catch| catch.body)
                                .filter(valid)
                                .collect(),
                            finally,
                            unhandled,
                        }
                    }
                    Expr::NewAnonymous {
                        anonymous_type_id, ..
                    } if anonymous.contains_key(anonymous_type_id) => {
                        let point = FlowPoint::Class(anonymous[anonymous_type_id]);
                        let mut points = points();
                        points.push((point, point));
                        FlowControl::Sequence(points)
                    }
                    Expr::Block { label, .. } => {
                        // Use the model's validated child projection so
                        // malformed block lists cannot publish dangling IDs.
                        let stmts: Box<[_]> = children
                            .iter()
                            .filter_map(|child| match *child {
                                HirNode::Stmt(stmt) => Some(stmt),
                                HirNode::Expr(_) => None,
                            })
                            .collect();
                        let tail = children.last().and_then(|child| child.as_expr());
                        FlowControl::Block {
                            points: block_points(source, classes, id, &stmts, tail),
                            stmts,
                            tail,
                            label: *label,
                        }
                    }
                    Expr::Synchronized { lock, body } if valid(lock) && valid(body) => {
                        FlowControl::Synchronized {
                            lock: *lock,
                            body: *body,
                        }
                    }
                    Expr::Assert { condition, message } if valid(condition) => {
                        FlowControl::Assert {
                            condition: *condition,
                            message: message.filter(valid),
                            failure: plan.exceptions[active].clone(),
                        }
                    }
                    _ => FlowControl::Sequence(points()),
                },
            };
            let index = plan.nodes.len();
            plan.indices.insert(node, index);
            plan.nodes.push(Instruction {
                node,
                control,
                children: children.into_boxed_slice(),
            });
            index
        };
        frames.push(node, index, &plan.nodes[index].control);
    });
    finish_evaluation_sites(body, &mut plan);
    collect_tests(&mut plan);
    plan
}

/// Separate boolean outcomes only where control needs them. A conjunction
/// or disjunction always tests its operands; a tested composite forwards
/// its own arm's outcome instead of first joining it with the other arm.
fn collect_tests<'db>(plan: &mut FlowPlan<'db>) {
    let mut pending = Vec::new();
    for instruction in &plan.nodes {
        match &instruction.control {
            FlowControl::If { condition, .. } | FlowControl::Assert { condition, .. } => {
                pending.push(*condition);
            }
            FlowControl::Boolean { lhs, rhs, .. } => pending.extend([*lhs, *rhs]),
            FlowControl::Match { arms, .. } => {
                for arm in arms {
                    pending.extend(arm.guard);
                    pending.extend(arm.alternatives.iter().filter_map(|test| test.boolean_test));
                }
            }
            _ => {}
        }
    }
    while let Some(expr) = pending.pop() {
        if plan.tested.insert(expr)
            && let Some(instruction) = plan.instruction(HirNode::Expr(expr))
        {
            match &instruction.control {
                FlowControl::Not(inner) => pending.push(*inner),
                FlowControl::If {
                    then_branch,
                    else_branch: Some(other),
                    ..
                } => pending.extend([*then_branch, *other]),
                FlowControl::Block {
                    tail: Some(tail), ..
                } => pending.push(*tail),
                _ => {}
            }
        }
    }
}
