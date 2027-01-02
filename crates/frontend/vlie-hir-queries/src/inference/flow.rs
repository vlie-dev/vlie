// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-dependent flow decisions published by body inference.

use super::InferenceResult;
use crate::{
    ExprId, HirNode, NonLocalLoopJump, SparseMap, SparseSet,
    flow::{FlowControl, FlowEdge, FlowEdgeKind as Edge, FlowPoint, FlowSkeleton, WhenCoverage},
};
use vlie_binary_declarations::InvocationKind;

/// A read-only view of the attributed control-flow graph. The skeleton and
/// the inference result are memoized independently; materializers receive
/// only their flow interface and never inspect type-dependent side tables.
#[derive(Clone, Copy)]
pub struct TypedFlow<'a, 'db> {
    skeleton: &'a FlowSkeleton<'db>,
    inference: &'a InferenceResult<'db>,
}

impl<'a, 'db> TypedFlow<'a, 'db> {
    /// Form the typed stage over this body's structural graph.
    pub fn new(skeleton: &'a FlowSkeleton<'db>, inference: &'a InferenceResult<'db>) -> Self {
        Self {
            skeleton,
            inference,
        }
    }

    /// Structural instructions and unchanged graph identities.
    pub fn skeleton(self) -> &'a FlowSkeleton<'db> {
        self.skeleton
    }

    /// Outgoing attributed edges, including any closed structural edges.
    pub fn successors(self, point: FlowPoint<'db>) -> smallvec::SmallVec<[FlowEdge<'db>; 3]> {
        self.inference.typed_successors(self.skeleton, point)
    }

    /// The typed counterpart of the first structural edge of `kind`. A
    /// closed edge keeps its original port, so a client can materialize it
    /// as a dead continuation even when the kind is now `Dead`.
    pub fn structural_edge(self, point: FlowPoint<'db>, kind: Edge) -> Option<FlowEdge<'db>> {
        let index = self
            .skeleton
            .successors(point)
            .iter()
            .position(|edge| edge.kind == kind)?;
        self.successors(point).get(index).copied()
    }

    /// The exceptional edge added to a value's own exit during attribution.
    /// A structural transfer from a jump's operand remains in the structural
    /// prefix and is materialized by the enclosing jump instruction.
    pub fn value_exception(self, expr: ExprId<'db>) -> Option<FlowEdge<'db>> {
        let point = FlowPoint::Exit(HirNode::Expr(expr));
        let structural_count = self.skeleton.successors(point).len();
        self.successors(point)
            .into_iter()
            .skip(structural_count)
            .find(|edge| edge.kind == Edge::Throw)
    }

    /// Reachable non-local jumps attributed to the literal's invocation.
    pub fn nonlocal_loop_jumps(self, lambda: ExprId<'db>) -> &'a [NonLocalLoopJump<'db>] {
        self.inference.nonlocal_loop_jumps(lambda)
    }
}

impl<'db> InferenceResult<'db> {
    /// Attach type-dependent match decisions before publishing inference.
    pub fn with_match_flow(
        mut self,
        when_coverage: Vec<(ExprId<'db>, WhenCoverage)>,
        java_exhaustive_switches: Vec<ExprId<'db>>,
    ) -> Self {
        if when_coverage.is_empty() && java_exhaustive_switches.is_empty() {
            if let Some(extras) = self.extras.as_mut() {
                extras.when_coverage = SparseMap::empty();
                extras.java_exhaustive_switches = SparseSet::empty();
            }
        } else {
            let extras = self.extras.get_or_insert_with(Default::default);
            extras.when_coverage = SparseMap::from_entries(when_coverage);
            extras.java_exhaustive_switches = SparseSet::from_keys(java_exhaustive_switches);
        }
        self
    }

    /// The Kotlin subject coverage inferred for this body.
    pub fn when_coverage(&self) -> &[(ExprId<'db>, WhenCoverage)] {
        self.extras
            .as_deref()
            .map_or(&[], |extras| extras.when_coverage.as_slice())
    }

    /// The Java switches with no possible default bypass by their type.
    pub fn java_exhaustive_switches(&self) -> &[ExprId<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |extras| extras.java_exhaustive_switches.as_slice())
    }

    /// The expression exits that type inference proves dead.
    pub fn dead_normal_exits(&self) -> &[ExprId<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |extras| extras.dead_normal_exits.as_slice())
    }

    /// Whether a contract requires this literal to run at least once.
    pub fn is_called_in_place(&self, lambda: ExprId<'db>) -> bool {
        matches!(
            self.lambda_invocation(lambda),
            Some(Some(
                InvocationKind::ExactlyOnce | InvocationKind::AtLeastOnce
            ))
        )
    }

    /// A known in-place literal and its invocation bound. The inner `None`
    /// denotes an unknown bound; the outer `None` denotes an escaping literal.
    pub fn lambda_invocation(&self, lambda: ExprId<'db>) -> Option<Option<InvocationKind>> {
        self.extras
            .as_deref()?
            .lambda_invocations
            .get(lambda)
            .copied()
    }

    /// Whether the attributed body of a literal completes normally, including
    /// a reachable local return. An unresolved literal has no outcome yet.
    pub fn lambda_completes_normally(&self, lambda: ExprId<'db>) -> Option<bool> {
        self.extras.as_deref()?.lambda_outcomes.get(lambda).copied()
    }

    /// Outgoing edges of the typed stage. The skeleton is immutable; types
    /// close value exits, null-only Elvis bypasses, unmatched branches and
    /// required invocation bypasses, and invocation bounds introduce the
    /// repeat edge. The structural prefix retains each edge in its original
    /// order, followed by any new edges.
    pub fn typed_successors(
        &self,
        skeleton: &FlowSkeleton<'db>,
        point: FlowPoint<'db>,
    ) -> smallvec::SmallVec<[FlowEdge<'db>; 3]> {
        let dead_exit = match point {
            FlowPoint::Exit(HirNode::Expr(expr)) => self
                .extras
                .as_deref()
                .is_some_and(|extras| extras.dead_normal_exits.contains(expr)),
            FlowPoint::LambdaReturn(lambda) => {
                self.lambda_completes_normally(lambda) == Some(false)
            }
            _ => false,
        };
        let mut edges = smallvec::SmallVec::new();
        for &edge in skeleton.successors(point) {
            let mut typed = edge;
            if dead_exit && edge.kind != Edge::Dead {
                typed.kind = Edge::Dead;
            }
            if let FlowPoint::Exit(HirNode::Expr(expr)) = point
                && edge.kind == Edge::NonNull
                && self
                    .extras
                    .as_deref()
                    .is_some_and(|extras| extras.null_only_elvis_operands.contains(expr))
            {
                typed.kind = Edge::Dead;
            }
            if let FlowPoint::MatchMiss(expr) = point
                && self.extras.as_deref().is_some_and(|extras| {
                    // JLS 14.22: an empty switch block completes normally even
                    // when its selector type makes the switch statement enhanced.
                    let empty_statement = matches!(
                        skeleton.control(HirNode::Expr(expr)),
                        Some(FlowControl::Match {
                            arms,
                            is_expression: false,
                            ..
                        }) if arms.is_empty()
                    );
                    (extras.java_exhaustive_switches.contains(expr) && !empty_statement)
                        || extras.when_coverage.get(expr) == Some(&WhenCoverage::Exhaustive)
                })
            {
                typed.kind = Edge::Dead;
            }
            if let FlowPoint::InvokeLambda(lambda) = point
                && edge.kind == Edge::Normal
                && self.is_called_in_place(lambda)
            {
                // The literal has already been created and every call
                // argument evaluated. Only the invocation bypass is dead.
                typed.kind = Edge::Dead;
            }
            let invocation = match point {
                FlowPoint::InvokeLambda(lambda) => Some(lambda),
                FlowPoint::Enter(HirNode::Expr(lambda))
                    if skeleton.lambda_body(lambda).is_some()
                        && skeleton.lambda_call(lambda).is_none() =>
                {
                    Some(lambda)
                }
                _ => None,
            };
            if edge.kind == Edge::LambdaEntry
                && invocation.is_some_and(|lambda| self.lambda_invocation(lambda).is_none())
            {
                typed.kind = Edge::Dead;
            }
            if edge.kind == Edge::LambdaExit
                && let FlowPoint::LambdaReturn(lambda) = point
                && self.lambda_invocation(lambda).is_none()
            {
                // An escaping literal's body is a separate callable. Its
                // completion cannot supply a fact to the enclosing expression.
                typed.kind = Edge::Dead;
            }
            if let FlowPoint::LambdaAbruptExit(lambda) = point
                && self.lambda_invocation(lambda).is_none()
            {
                typed.kind = Edge::Dead;
            }
            edges.push(typed);
        }
        if dead_exit && let FlowPoint::Exit(HirNode::Expr(expr)) = point {
            edges.push(FlowEdge {
                target: skeleton.exception_exit(expr),
                kind: Edge::Throw,
            });
        }
        if let FlowPoint::LambdaReturn(lambda) = point
            && !dead_exit
            && matches!(
                self.lambda_invocation(lambda),
                Some(None | Some(InvocationKind::AtLeastOnce))
            )
            && let Some(entry) = skeleton.lambda_entry(lambda)
        {
            edges.push(FlowEdge {
                target: entry,
                kind: Edge::Back,
            });
        }
        edges
    }

    /// Reachable Kotlin jumps that cross this literal into its enclosing CFG.
    pub fn nonlocal_loop_jumps(&self, lambda: ExprId<'db>) -> &[NonLocalLoopJump<'db>] {
        self.extras
            .as_ref()
            .and_then(|extras| extras.nonlocal_loop_jumps.get(lambda))
            .map_or(&[], |jumps| jumps.as_ref())
    }
}
