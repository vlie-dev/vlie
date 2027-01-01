// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collect syntactic local writes, closure placements and structural
//! continuations before inference assigns a type to any of their values.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use vlie_hir_queries::flow::FlowPoint;
use vlie_hir_queries::{
    BindingId, BodyScopes, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, InnerClass,
    InnerMember, ScopeIdx,
};
use vlie_salsa::Db;

use vlie_inference_refinements::resolve_local;
use super::{
    Capture, CapturedLocals, CapturingClosure, InitializerPlacement, LaterWrite, Stored, in_lambda,
    lambdas_within, unwrapped_target, written_target,
};

/// The captured locals of `bwsm`, the body of the Kotlin function `func`.
///
/// A write is a simple or compound assignment or an increment or decrement
/// of a local `var` of `func`. It captures the variable when it can run
/// after the code around it, as kotlinc's capture analysis decides:
///
/// - inside a lambda or local function (both lower to `Expr::Lambda`) that
///   the variable's declaring scope strictly encloses;
/// - in a method of an anonymous object, at any depth of nested objects;
/// - in any member body of a local class;
/// - inside a closure within any of those member bodies, or inside an
///   anonymous object that a closure of an enclosing body creates.
///
/// A write directly in an anonymous object's `init` block, property
/// initializer or accessor runs in place and captures nothing: kotlinc
/// records no capture for those bodies
/// (`CapturedVariableSmartcastImpossible_anonymous_object_in_place_write.kt`).
///
/// kotlinc's `allAssignmentsPreserveType` keeps a smart cast whose
/// capturing writes all store a subtype of the narrowed type. The scan
/// records the write identities, and inference supplies their value types.
///
/// The members of a class declared in the body are bodies of their own,
/// which [`vlie_hir_queries::inner_class_bodies`] lists. A name in one resolves as
/// Kotlin resolves it: to a local of the member body first, then to the
/// nearest local of the bodies around the class
/// ([`vlie_name_resolution::captured_local`]), before any member of an implicit
/// receiver. Only the scope trees are read, never a member body's
/// inference, which reads this body's own.
pub fn compute_captured_mutated_locals<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> CapturedLocals<'db> {
    let closures = Closures::of(bwsm);
    let mut captured = CapturedLocals {
        owner: Some(func),
        delayed: delayed_arguments(bwsm),
        ..CapturedLocals::default()
    };
    for (id, expr) in bwsm.body.exprs.iter() {
        let Some(target) = written_target(expr) else {
            continue;
        };
        // Only a write inside a lambda can capture, so resolve no other.
        let scope = bwsm.scopes.scope_of(id);
        if !in_lambda(&bwsm.scopes, scope) {
            continue;
        }
        let target = unwrapped_target(&bwsm.body, target);
        let Some(binding) = resolve_local(target, &bwsm.body, &bwsm.scopes) else {
            continue;
        };
        if !bwsm.body.bindings[binding].is_mutable {
            continue;
        }
        if let Some(closure) = closures.capturing_closure(bwsm, binding, scope) {
            captured.record(
                binding,
                Capture {
                    closure,
                    site: (func, id),
                    available_at: bwsm.source_map.expr_range_in_body(id).end(),
                },
                Stored::Unknown,
            );
        }
    }
    // HIR class indices are u32; only representable sites can have a
    // corresponding body identity.
    let anonymous = (0..bwsm.body.anonymous_classes.len())
        .filter_map(|index| u32::try_from(index).ok())
        .map(InnerClass::Anonymous);
    let local = (0..bwsm.body.local_classes.len())
        .filter_map(|index| u32::try_from(index).ok())
        .map(InnerClass::Local);
    for class in anonymous.chain(local) {
        for member in vlie_hir_queries::inner_class_bodies(db, func, class) {
            let member_body = vlie_hir_queries::function_body(db, member);
            if let Some(placement) = MemberPlacement::of(db, func, bwsm, member) {
                captured
                    .delayed
                    .extend(delayed_arguments(&member_body).into_iter().map(|argument| {
                        DelayedArgument {
                            range: argument.range + placement.offset,
                            after: argument.after + placement.offset,
                        }
                    }));
                if member.parent(db) == func
                    && member.inner_step(db).is_some_and(|step| {
                        matches!(step.class, InnerClass::Anonymous(_))
                            && step.member == InnerMember::ClassInit
                    })
                    && member_body.body.exprs.iter().any(|(expr, value)| {
                        let Expr::Path(path) = value else {
                            return false;
                        };
                        let [name] = &path.segments[..] else {
                            return false;
                        };
                        member_body.scopes.local_named(expr, name).is_none()
                            && vlie_name_resolution::captured_local(db, member, name).is_some()
                    })
                {
                    captured.initializers.insert(
                        placement.class,
                        InitializerPlacement {
                            member,
                            writes: Vec::new(),
                        },
                    );
                }
                captured.members.insert(member, placement);
                record_member_writes(db, func, bwsm, &closures, member, &mut captured);
            }
        }
    }
    captured.delayed.sort_by_key(|argument| {
        (
            argument.range.start(),
            std::cmp::Reverse(argument.range.end()),
        )
    });
    captured.delayed.dedup();
    record_later_writes(db, func, bwsm, &closures, &mut captured);
    captured.declared_in = captured
        .captures
        .keys()
        .chain(captured.later.keys())
        .filter_map(|&binding| Some((binding, *closures.declared_in.get(&binding)?)))
        .collect();
    captured.lambdas = closures
        .lambdas
        .iter()
        .map(|(&scope, lambda)| (scope, lambda.expr))
        .collect();
    captured
}

// A closure can run after assignments on its continuation, even when those
// assignments are not themselves captured. The compiler's pre-resolution
// assignment analysis follows lexical continuations of jumps as well.
fn record_later_writes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    closures: &Closures<'db>,
    captured: &mut CapturedLocals<'db>,
) {
    if closures.lambdas.is_empty() && captured.members.is_empty() {
        return;
    }
    let mut forks: FxHashMap<_, _> = closures
        .lambdas
        .iter()
        .map(|(&scope, lambda)| (FlowPoint::Exit(HirNode::Expr(lambda.expr)), scope))
        .collect();
    for member in captured.members.values() {
        forks.insert(FlowPoint::Class(member.class), member.scope);
    }
    if forks.is_empty() {
        return;
    }
    let captures_binding = |closure: FlowPoint<'db>,
                            scope: ScopeIdx<'db>,
                            binding: BindingId<'db>| {
        closures.declared_in.get(&binding).is_some_and(|&declared| {
            bwsm.scopes.strictly_encloses(declared, scope)
                || (matches!(closure, FlowPoint::Class(_)) && bwsm.scopes.encloses(declared, scope))
        })
    };
    let writes: Vec<_> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            let target = unwrapped_target(&bwsm.body, written_target(expr)?);
            let binding = resolve_local(target, &bwsm.body, &bwsm.scopes)?;
            if !bwsm.body.bindings[binding].is_mutable {
                return None;
            }
            forks
                .iter()
                .any(|(&closure, &scope)| captures_binding(closure, scope, binding))
                .then_some((id, binding))
        })
        .collect();
    if writes.is_empty() {
        return;
    }
    let graph = vlie_hir_queries::flow::flow_skeleton(db, func);
    for (closure, scope) in forks {
        if !writes
            .iter()
            .any(|&(_, binding)| captures_binding(closure, scope, binding))
        {
            continue;
        }
        let reached = graph.reachable_with_potential_exceptions(closure);
        if reached.budget_exhausted {
            continue;
        }
        for &(expr, binding) in &writes {
            if !captures_binding(closure, scope, binding)
                || !reached.contains(&FlowPoint::Exit(HirNode::Expr(expr)))
            {
                continue;
            }
            captured.later.entry(binding).or_default().push(LaterWrite {
                closure,
                expr,
                available_at: bwsm.source_map.expr_range_in_body(expr).end(),
            });
            captured
                .stored
                .entry((func, expr))
                .or_insert(Stored::Unknown);
        }
    }
    // The map's equality is a Salsa dependency. Normalize the order of its
    // values independently of hash-map iteration.
    for writes in captured.later.values_mut() {
        writes.sort_by_key(|write| {
            let closure = match write.closure {
                FlowPoint::Exit(HirNode::Expr(lambda)) => (0, lambda.into_raw().into_u32()),
                FlowPoint::Class(InnerClass::Local(index)) => (1, index),
                FlowPoint::Class(InnerClass::Anonymous(index)) => (2, index),
                _ => (3, 0),
            };
            (write.expr.into_raw().into_u32(), closure)
        });
    }
}

/// A lambda of the body under scan.
struct Lambda<'db> {
    expr: ExprId<'db>,
    /// Its written start, translated into resolution order at a read.
    entered_at: TextSize,
}

/// The lambdas of the body under scan, by the scope each one's parameters
/// and top-level locals live in, and the declaring scope of each binding.
struct Closures<'db> {
    lambdas: FxHashMap<ScopeIdx<'db>, Lambda<'db>>,
    declared_in: FxHashMap<BindingId<'db>, ScopeIdx<'db>>,
}

impl<'db> Closures<'db> {
    fn of(bwsm: &BodyWithSourceMap<'db>) -> Self {
        let lambdas = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, expr)| match expr {
                Expr::Lambda { body, .. } => {
                    let start = bwsm.source_map.expr_range_in_body(id).start();
                    let entered_at = start;
                    Some((
                        lambda_boundary_scope(*body, &bwsm.scopes)?,
                        Lambda {
                            expr: id,
                            entered_at,
                        },
                    ))
                }
                _ => None,
            })
            .collect();
        let declared_in = bwsm
            .scopes
            .iter()
            .flat_map(|(scope, data)| data.bindings.iter().map(move |&b| (b, scope)))
            .collect();
        Self {
            lambdas,
            declared_in,
        }
    }

    /// The lambdas around `scope` that the declaring scope of `binding`
    /// strictly encloses, the outermost first, each with where it is entered.
    fn enclosing_lambdas(
        &self,
        bwsm: &BodyWithSourceMap<'db>,
        binding: BindingId<'db>,
        scope: ScopeIdx<'db>,
    ) -> SmallVec<[(ExprId<'db>, TextSize); 2]> {
        let Some(&declared) = self.declared_in.get(&binding) else {
            return SmallVec::new();
        };
        let mut lambdas: SmallVec<[(ExprId<'db>, TextSize); 2]> =
            lambdas_within(&bwsm.scopes, declared, scope)
                .filter_map(|at| self.lambdas.get(&at))
                .map(|lambda| (lambda.expr, lambda.entered_at))
                .collect();
        lambdas.reverse();
        lambdas
    }

    /// The lambdas around `scope` that the declaring scope of `binding`
    /// strictly encloses, the outermost first, which a write at `scope`
    /// reassigns `binding` from. `None` when no such lambda exists.
    fn capturing_closure(
        &self,
        bwsm: &BodyWithSourceMap<'db>,
        binding: BindingId<'db>,
        scope: ScopeIdx<'db>,
    ) -> Option<CapturingClosure<'db>> {
        let lambdas = self.enclosing_lambdas(bwsm, binding, scope);
        (!lambdas.is_empty()).then_some(CapturingClosure::Lambdas(lambdas))
    }
}

/// A lambda argument whose body is resolved after the ordinary arguments.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DelayedArgument {
    pub range: TextRange,
    pub after: TextSize,
}

fn delayed_arguments(bwsm: &BodyWithSourceMap<'_>) -> Vec<DelayedArgument> {
    arguments_end_by_lambda(bwsm)
        .into_iter()
        .map(|(lambda, after)| DelayedArgument {
            range: bwsm.source_map.expr_range_in_body(lambda),
            after,
        })
        .collect()
}

/// For each lambda passed as a call or constructor argument, where the
/// call's other arguments end: kotlinc enters a call's lambda arguments
/// after its other arguments.
fn arguments_end_by_lambda<'db>(bwsm: &BodyWithSourceMap<'db>) -> FxHashMap<ExprId<'db>, TextSize> {
    let body = &bwsm.body;
    let lambda_of = |mut arg: ExprId<'db>| {
        while let Expr::Annotated { expr, .. } = &body.exprs[arg] {
            arg = *expr;
        }
        matches!(body.exprs[arg], Expr::Lambda { .. }).then_some(arg)
    };
    let mut out = FxHashMap::default();
    for (_, expr) in body.exprs.iter() {
        let (Expr::Call { args, .. } | Expr::New { args, .. }) = expr else {
            continue;
        };
        let others_end = args
            .iter()
            .filter(|&&arg| lambda_of(arg).is_none())
            .map(|&arg| bwsm.source_map.expr_range_in_body(arg).end())
            .max();
        let Some(others_end) = others_end else {
            continue;
        };
        for lambda in args.iter().filter_map(|&arg| lambda_of(arg)) {
            out.insert(lambda, others_end);
        }
    }
    out
}

/// Record the locals of `func` that the writes of `member`, a body inside
/// a class `func`'s body declares, capture.
fn record_member_writes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    closures: &Closures<'db>,
    member: FunctionLoc<'db>,
    captured: &mut CapturedLocals<'db>,
) {
    let member_body = vlie_hir_queries::function_body(db, member);
    let Some(placement) = captured.members.get(&member).cloned() else {
        return;
    };
    let offset = placement.offset;
    for (id, expr) in member_body.body.exprs.iter() {
        let Some(target) = written_target(expr) else {
            continue;
        };
        // A `LocalRef` names a local of the member body itself, and a
        // qualified target such as `this.x` names no local at all.
        let target = unwrapped_target(&member_body.body, target);
        let Expr::Path(path) = &member_body.body.exprs[target] else {
            continue;
        };
        let [name] = &path.segments[..] else {
            continue;
        };
        if member_body.scopes.local_named(target, name).is_some() {
            continue;
        }
        let Some(local) = vlie_name_resolution::captured_local(db, member, name) else {
            continue;
        };
        let in_closure = in_lambda(&member_body.scopes, member_body.scopes.scope_of(id));
        if !in_closure
            && let Some(initializer) = captured.initializers.get_mut(&placement.class)
            && initializer.member == member
        {
            initializer.writes.push((
                id,
                super::NarrowTarget::Captured {
                    owner: local.owner,
                    binding: local.binding,
                },
            ));
        }
        if local.owner != func || !bwsm.body.bindings[local.binding].is_mutable {
            continue;
        }
        let lambdas = closures.enclosing_lambdas(bwsm, local.binding, placement.scope);
        if placement.deferred || in_closure {
            captured.record(
                local.binding,
                Capture {
                    closure: CapturingClosure::Member {
                        lambdas,
                        class_start: placement.class_start,
                    },
                    site: (member, id),
                    available_at: member_body.source_map.expr_range_in_body(id).end() + offset,
                },
                Stored::Deferred,
            );
        } else if !lambdas.is_empty() {
            // A direct anonymous-object `init` block or property initializer
            // runs in place when the object is constructed, so it captures
            // only if an enclosing lambda does not run in place.
            captured.record(
                local.binding,
                Capture {
                    closure: CapturingClosure::Lambdas(lambdas),
                    site: (member, id),
                    available_at: member_body.source_map.expr_range_in_body(id).end() + offset,
                },
                Stored::Deferred,
            );
        }
    }
}

/// Where a member body sits relative to the body under scan, which
/// declares the outermost class around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberPlacement<'db> {
    pub class: InnerClass,
    /// The scope of the body under scan where that class is declared.
    pub scope: ScopeIdx<'db>,
    /// Where that class's declaration or creation starts.
    class_start: TextSize,
    /// What a position in the member body adds to be one in the body under
    /// scan.
    pub offset: TextSize,
    /// Whether the member body runs later than that declaration: it is a
    /// method of an anonymous object, a member of a local class, or a body
    /// of a class that a closure of an intermediate body creates, or it
    /// lies inside such a body.
    pub deferred: bool,
}

impl<'db> MemberPlacement<'db> {
    fn of(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &BodyWithSourceMap<'db>,
        member: FunctionLoc<'db>,
    ) -> Option<Self> {
        let mut deferred = false;
        let mut inner = member;
        // The path from `member` up to `func` is as long as the classes
        // around `member` inside `func` are deep, so this loop ends.
        loop {
            let step = inner.inner_step(db)?;
            deferred |= matches!(step.class, InnerClass::Local(_))
                || matches!(step.member, InnerMember::Method(_));
            let site = vlie_name_resolution::capture_site(db, inner)?;
            if site.owner == func {
                let class_start = class_declaration_start(bwsm, site.class)?;
                return Some(Self {
                    class: site.class,
                    scope: site.scope,
                    class_start,
                    offset: vlie_hir_queries::body_offset_in_ancestor(db, member, func)?,
                    deferred,
                });
            }
            deferred |= in_lambda(&site.body.scopes, site.scope);
            inner = site.owner;
        }
    }
}

/// Where `class`, a class `bwsm` declares, is created or declared.
fn class_declaration_start(bwsm: &BodyWithSourceMap<'_>, class: InnerClass) -> Option<TextSize> {
    let site = match class {
        InnerClass::Anonymous(i) => bwsm
            .body
            .anonymous_classes
            .get(i as usize)?
            .declaration_site
            .as_ref()?,
        InnerClass::Local(i) => &bwsm.body.local_classes.get(i as usize)?.declaration_site,
    };
    Some(site.start_in_body())
}

/// The `ScopeKind::Lambda` scope that owns `lambda_body`'s bindings (its
/// parameters and any top-level `val`/`var` in its body): the nearest lambda
/// scope at or around the body's own scope, which may be a nested `Block`
/// scope, read from the scope index.
fn lambda_boundary_scope<'db>(
    lambda_body: ExprId<'db>,
    scopes: &BodyScopes<'db>,
) -> Option<ScopeIdx<'db>> {
    let scope = *scopes.expr_scopes.get(&lambda_body)?;
    scopes.lambda_scopes(scope).next()
}

#[cfg(test)]
mod tests {
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::flow::{FlowPoint, flow_skeleton};
    use vlie_hir_queries::{Expr, HirNode, file_functions, function_body};
    use vlie_salsa::TestDb;

    use super::*;

    fn nested_try_finally_kotlin(depth: usize) -> String {
        let mut inner = String::from("x = 1");
        for _ in 0..depth {
            inner = format!("while (c) {{ try {{ if (c) break }} finally {{ {inner} }}; break }}");
        }
        format!(
            "fun f(c: Boolean) {{\n    var x: Any? = \"\"\n    val lam = {{ x }}\n    {inner}\n}}\n"
        )
    }

    #[test]
    fn later_writes_record_exact_routes_and_skip_on_budget_exhaustion() {
        // Shallow graph: exact context-sensitive walk records the later write.
        let shallow_src = nested_try_finally_kotlin(1);
        let (mut shallow_db, shallow_file) = TestDb::single_kotlin(&shallow_src);
        shallow_db.seal_workspace();
        let db = shallow_db.db();
        let func = file_functions(db, shallow_file)[0];
        let bwsm = function_body(db, func);
        let graph = flow_skeleton(db, func);
        let lambda = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
            .expect("lambda");
        let reached =
            graph.reachable_with_potential_exceptions(FlowPoint::Exit(HirNode::Expr(lambda)));
        assert!(!reached.is_budget_exhausted());
        let captured = compute_captured_mutated_locals(db, func, &bwsm);
        assert!(
            !captured.later.is_empty(),
            "exact non-exhausted route must record later write"
        );

        // Deeply nested try/finally graph: budget exhaustion skips later writes
        // so infeasible context-free routes cannot emit false-positive errors.
        let deep_src = nested_try_finally_kotlin(17);
        let (mut deep_db, deep_file) = TestDb::single_kotlin(&deep_src);
        deep_db.seal_workspace();
        let db = deep_db.db();
        let func = file_functions(db, deep_file)[0];
        let bwsm = function_body(db, func);
        let graph = flow_skeleton(db, func);
        let lambda = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
            .expect("lambda");
        let reached =
            graph.reachable_with_potential_exceptions(FlowPoint::Exit(HirNode::Expr(lambda)));
        assert!(
            reached.is_budget_exhausted(),
            "17-deep try/finally must exhaust reachability budget"
        );
        let captured = compute_captured_mutated_locals(db, func, &bwsm);
        assert!(
            captured.later.is_empty(),
            "budget-exhausted closure must not record speculative later writes"
        );
    }

    #[test]
    fn member_body_delayed_lambda_offsets_are_shifted_to_enclosing_body() {
        let (mut db, file) = TestDb::single_kotlin(
            "fun take(fn: () -> Unit, n: Int) {}\n\
             fun f() {\n\
                 val prefix = \"padding before local class\"\n\
                 class Local {\n\
                     fun m() {\n\
                         take({ }, 1)\n\
                     }\n\
                 }\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(1), 0);
        let bwsm = vlie_hir_queries::function_body(db, func);
        let captured = compute_captured_mutated_locals(db, func, &bwsm);

        let members = vlie_hir_queries::inner_class_bodies(db, func, InnerClass::Local(0));
        let (member, member_delayed) = members
            .into_iter()
            .find_map(|member| {
                let body = vlie_hir_queries::function_body(db, member);
                let delayed = delayed_arguments(&body);
                (!delayed.is_empty()).then_some((member, delayed))
            })
            .expect("member body with delayed lambda argument");
        let placement = MemberPlacement::of(db, func, &bwsm, member).expect("member placement");
        assert!(placement.offset > TextSize::from(0));
        for arg in member_delayed {
            let shifted = DelayedArgument {
                range: arg.range + placement.offset,
                after: arg.after + placement.offset,
            };
            assert!(
                captured.delayed.contains(&shifted),
                "expected shifted delayed argument {shifted:?} in {:?}",
                captured.delayed
            );
            assert!(
                !captured.delayed.contains(&arg),
                "unshifted member-local delayed argument {arg:?} leaked into {:?}",
                captured.delayed
            );
        }
    }
}
