// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completion of an [`InferenceContext`] to the result of its body.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BindingId, Body, DefKind, Expr, ExprId, ExprTypeMap, Facts, InferenceExtras, InferenceResult,
    InitializerFlow, InnerClass, InnerMember, NarrowRoot, NarrowTarget, Narrowing,
    NonLocalLoopJump, SparseMap, SparseSet, ValueAliases,
};
use vlie_inference_flow_facts::{cmp_narrow_target, is_null_only_type};
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type};

use super::InferenceContext;
use super::definitions::{Definitions, Member};
use super::extras::{sorted_map, sorted_set};
use super::publication::Publication;
use super::result_expressions::branch_result_is_postponed;
use crate::state::{BodyLoweringFacts, LoweringFactsInput};

/// Where the published type of `expr` stands among those of its body.
pub(super) fn slot(expr: ExprId<'_>) -> usize {
    expr.into_raw().into_u32() as usize
}

impl<'db> InferenceContext<'db> {
    /// Consume the context, run fixup, and produce the final `InferenceResult`
    /// together with opt-in `crate::BodyLoweringFacts` when
    /// `record_lowering_facts` is `true`.
    pub fn fixup_with_lowering_facts(
        mut self,
        captured_subjects: Vec<ExprId<'db>>,
        discarded_lambdas: impl FnOnce(&Self, &[Option<Type<'db>>]) -> Vec<ExprId<'db>>,
        extract_facts: impl FnOnce(LoweringFactsInput<'_, 'db>) -> BodyLoweringFacts<'db>,
    ) -> (InferenceResult<'db>, Option<BodyLoweringFacts<'db>>) {
        let db = self.db;
        let kotlin = self.file_import_map.language.is_kotlin();
        let solved_postponed = crate::pcla::complete_body_variables(&self);
        let publication = Publication {
            db,
            view: self.view,
            kotlin,
            solved: &solved_postponed,
        };
        self.report_undecided_type_arguments(&solved_postponed);
        let initializer_flow = self.initializer_flow(&publication).map(Box::new);
        let mut expr_types = self.published_expression_types(&publication);
        let assignment_value_types = self.published_assignment_values(&publication);
        let discarded_lambda_values = discarded_lambdas(&self, &expr_types);
        let sam_rule = self.sam_rule();
        self.settle_ruled_out();
        self.settle_local_smart_casts(&publication, &mut expr_types);
        self.report_parenthesized_types();

        let mut extras = InferenceExtras {
            assignment_value_types,
            captured_subjects: SparseSet::from_keys(captured_subjects),
            initializer_flow,
            ..InferenceExtras::default()
        };
        let mut definitions = Definitions::new(db, self.func);
        self.publish_members(&mut definitions, &mut extras);
        self.publish_types(&publication, &mut extras);
        self.publish_lambdas(&publication, &expr_types, &mut extras);
        self.publish_class_facts(&publication, &mut extras);
        let call_resolutions = definitions.members_by_expr(
            selected(self.in_progress.call_resolutions.iter()),
            DefKind::Function,
        );
        let field_resolutions = definitions.members_by_expr(
            selected(self.in_progress.field_resolutions.iter()),
            DefKind::Field,
        );
        let path_resolutions = SparseMap::from_entries(
            self.in_progress
                .path_resolutions
                .iter()
                .filter_map(|(id, resolved)| Some((id, definitions.named(resolved)?)))
                .collect(),
        );
        let binding_types = self.published_binding_types(&publication);

        let lowering_facts = self.record_lowering_facts.then(|| {
            extract_facts(LoweringFactsInput {
                db,
                file: self.file,
                view: self.view,
                sam_rule,
                body: &self.bwsm.body,
                expr_types: &expr_types,
                solved_postponed: &solved_postponed,
                members: &mut definitions.members,
                method_type_args: &extras.method_type_args,
                java_invocations: self.in_progress.invocations,
                kotlin_invocations: self.kotlin_invocations,
                intrinsic_signatures: self.intrinsic_signatures,
                polymorphic_cast_targets: &self.polymorphic_cast_targets,
                assignment_targets: self.in_progress.assignment_targets,
                functional_targets: self.functional_targets,
                lambda_targets: self.lambda_targets,
                reference_sites: self.reference_sites,
                raw_method_ref_qualifiers: &self.in_progress.raw_method_ref_qualifiers,
                kotlin_callable_refs: self.kotlin_callable_refs,
                kotlin_reference_sites: self.kotlin_reference_sites,
                lambda_receiver_scopes: &self.lambda_receiver_scopes,
                implicit_lambda_labels: &self.implicit_lambda_labels,
                captured_mutable_locals: self.captured_mutable_locals.entries_for_lowering(),
                valid_conversions: self.valid_conversions,
                call_arg_targets: self.call_arg_targets,
                operator_targets: self.operator_targets,
                sam_conversions: self.sam_conversions,
                smart_casts: &self.smart_casts,
                smart_cast_declared_types: self.smart_cast_declared_types,
                contextual_integer_types: &self.in_progress.contextual_integer_types,
                discarded_lambda_values: &discarded_lambda_values,
            })
        });

        extras.contextual_integer_types = sorted_map(self.in_progress.contextual_integer_types);
        extras.smart_casts = sorted_set(self.smart_casts);
        extras.discarded_lambda_values = SparseSet::from_keys(discarded_lambda_values);
        extras.lambda_outcomes = SparseMap::from_entries(self.refinements.lambda_outcomes());
        extras.nonlocal_loop_jumps = self.refinements.into_nonlocal_loop_jumps();
        if kotlin {
            let types = PublishedTypes {
                db,
                body: &self.bwsm.body,
                types: &expr_types,
            };
            extras.null_only_elvis_operands =
                types.null_only_elvis_operands(&self.postponed_branch_results);
            extras.dead_normal_exits = types.dead_normal_exits(&extras.nonlocal_loop_jumps);
        }

        // A stability report that no consumer settled stands.
        let mut diagnostics = self.in_progress.diagnostics;
        let mut unsettled: Vec<_> = self.in_progress.unstable_smartcasts.into_iter().collect();
        unsettled.sort_by_key(|(read, _)| slot(*read));
        diagnostics.extend(unsettled.into_iter().map(|(_, cast)| cast.report));

        let result = InferenceResult::new(
            ExprTypeMap::from_slots(expr_types),
            call_resolutions,
            path_resolutions,
            field_resolutions,
            binding_types,
            diagnostics,
            extras,
        );
        (result, lowering_facts)
    }

    /// Report each type parameter of a nested Kotlin call that neither the
    /// call nor the completion of an enclosing one decided.
    fn report_undecided_type_arguments(&mut self, solved: &FxHashMap<InferVarId, Type<'db>>) {
        let db = self.db;
        let mut undecided: Vec<_> = std::mem::take(&mut self.kotlin_nested_no_information)
            .into_iter()
            .collect();
        undecided.sort_by_key(|(call, _)| slot(*call));
        for (call, parameters) in undecided {
            let arguments = self.in_progress.method_type_args.get(&call);
            for (index, name) in parameters {
                let completed = u8::try_from(index).is_ok_and(|index| {
                    solved.contains_key(&self.pcla.variable(call, u16::from(index)))
                });
                let argument = arguments.and_then(|(_, types)| types.get(index));
                let decided = argument.is_some_and(|ty| {
                    !ty.has_error(db) && !(self.pcla.committed(call) && ty.has_solver_state(db))
                });
                if !completed && !decided {
                    self.in_progress.diagnostics.push(Diagnostic::with_args(
                        DiagnosticKind::KNoInformationForTypeParameter,
                        self.expr_diagnostic_range(call),
                        [name],
                    ));
                }
            }
        }
    }

    /// The published type of each expression the walk reached.
    ///
    /// Solved variables are replaced even when none was solved: a variable
    /// that never got a binding becomes `Error` here, and a type without any
    /// is returned at once (ADR-0872), which is almost every expression's.
    fn published_expression_types(
        &mut self,
        publication: &Publication<'_, 'db>,
    ) -> Vec<Option<Type<'db>>> {
        let mut types = vec![None; self.bwsm.body.exprs.len()];
        for (id, recorded) in self.in_progress.expr_tys.iter() {
            // Literals default to `Int` and `Double`: an expected type was
            // propagated during the walk.
            let ty = self
                .table
                .resolve_completely(recorded.clone(), None, self.db);
            let value = self.captured_value(id, publication.solve(ty));
            types[slot(id)] = Some(publication.ground(value, "an expression type"));
        }
        types
    }

    /// The published type of each value an assignment stores, which the
    /// capture relation records too.
    fn published_assignment_values(
        &mut self,
        publication: &Publication<'_, 'db>,
    ) -> SparseMap<ExprId<'db>, Type<'db>> {
        SparseMap::from_entries(
            std::mem::take(&mut self.assignment_values)
                .into_iter()
                .map(|(expr, value)| {
                    let ty = self.table.resolve_completely(value, None, self.db);
                    let ty = publication.ground(ty, "an assignment value");
                    self.record_capture_value(expr, Some(ty));
                    (expr, ty)
                })
                .collect(),
        )
    }

    /// The published type of each local whose type the walk found.
    fn published_binding_types(
        &mut self,
        publication: &Publication<'_, 'db>,
    ) -> SparseMap<BindingId<'db>, Type<'db>> {
        SparseMap::from_entries(
            std::mem::take(&mut self.binding_types)
                .into_iter()
                .map(|(binding, ty)| {
                    let ty = self.table.resolve_completely(ty, None, self.db);
                    (binding, publication.ground(ty, "a binding type"))
                })
                .collect(),
        )
    }

    /// Drop what data flow ruled out for a `when` whose subject a closure can
    /// write in between, now that `in_place_closures` covers the whole body.
    fn settle_ruled_out(&mut self) {
        for (when, reads) in std::mem::take(&mut self.ruled_out_locals) {
            let unstable = reads.iter().any(|(owner, binding, read)| {
                self.local_read_unstable(*owner, *binding, read, |lambda| {
                    self.in_place_closures.contains(&lambda)
                })
            });
            if unstable {
                self.ruled_out.remove(&when);
            }
        }
    }

    /// Settle the stability of each narrowed local read (K17005/K17006) now
    /// that `in_place_closures` covers every call in the body, also one
    /// written after the read.
    fn settle_local_smart_casts(
        &mut self,
        publication: &Publication<'_, 'db>,
        expr_types: &mut [Option<Type<'db>>],
    ) {
        let db = self.db;
        let mut pending: Vec<_> = std::mem::take(&mut self.in_progress.pending_local_smartcasts)
            .into_iter()
            .collect();
        pending.sort_by_key(|(read, _)| slot(*read));
        for (_, mut pending) in pending {
            let expr = pending.read_expr;
            pending.read.narrowed = pending.read.narrowed.map(|ty| publication.solve(ty));
            let unstable =
                self.local_read_unstable(pending.owner, pending.binding, &pending.read, |lambda| {
                    self.in_place_closures.contains(&lambda)
                });
            if !unstable {
                continue;
            }
            if pending.recorded_smart_cast {
                self.smart_casts.remove(&expr);
            }
            if pending.kind == DiagnosticKind::KCapturedVariableSmartcastImpossible {
                // This is the original local read, not the result of an
                // implicit invocation. An invalidated narrowing cannot
                // remain the read's published type.
                expr_types[slot(expr)] = Some(
                    publication.ground(pending.declared, "an unstable smart-cast declared type"),
                );
            }
            let narrowed = publication.solve(pending.narrowed);
            // Never emit `<error>` into a diagnostic message.
            if pending.suppress_diagnostic || narrowed.has_error(db) {
                continue;
            }
            let display = self.type_printer().display_type(narrowed);
            let name = if pending.owner == self.func {
                self.bwsm.body.bindings[pending.binding].name.clone()
            } else {
                vlie_hir_queries::function_body(db, pending.owner)
                    .body
                    .bindings[pending.binding]
                    .name
                    .clone()
            };
            self.in_progress.diagnostics.push(Diagnostic::with_args(
                pending.kind,
                self.expr_diagnostic_range(expr),
                [smol_str::SmolStr::new(&display), name],
            ));
        }
    }

    /// J01107: a name in parentheses that resolved to a type, which javac's
    /// `Attr.visitParens` rejects, at the parentheses.
    fn report_parenthesized_types(&mut self) {
        let mut ranges: Vec<rowan::TextRange> = self
            .bwsm
            .source_map
            .parenthesized_expressions_in_body()
            .filter(|(expr, _)| self.in_progress.is_type_name(**expr))
            .map(|(_, range)| *range)
            .collect();
        ranges.sort_by_key(|range| range.start());
        self.in_progress.diagnostics.extend(
            ranges.into_iter().map(|range| {
                Diagnostic::new(DiagnosticKind::JIllegalParenthesizedExpression, range)
            }),
        );
    }

    /// Remember the inherited captured environment before an anonymous
    /// initializer executes. The member has its own inference graph.
    pub fn remember_initializer_entry(&mut self) {
        if self.func.inner_step(self.db).is_some_and(|step| {
            matches!(step.class, InnerClass::Anonymous(_)) && step.member == InnerMember::ClassInit
        }) {
            self.initializer_entry = Some(captured_state(
                self.refinements.facts(),
                self.refinements.value_aliases(),
            ));
        }
    }

    /// What an anonymous initializer that completes normally leaves of the
    /// captured places' facts and identities.
    fn initializer_flow(&self, publication: &Publication<'_, 'db>) -> Option<InitializerFlow<'db>> {
        let entry = self.initializer_entry.as_ref()?;
        let (facts, aliases) = self
            .refinements
            .normal_exit_facts(self.bwsm.body.body_expr?)?;
        let mut exit = captured_state(facts.into_vec().into_iter(), aliases);
        let lost_facts = entry
            .facts
            .iter()
            .filter(|fact| !exit.facts.contains(fact))
            .map(|(place, _)| place);
        let lost_aliases = entry
            .aliases
            .iter()
            .filter(|alias| !exit.aliases.contains(alias))
            .map(|(place, _)| place);
        let mut cleared: Vec<_> = lost_facts.chain(lost_aliases).cloned().collect();
        cleared.sort_by(|a, b| cmp_narrow_target(self.db, a, b));
        cleared.dedup();
        exit.cleared = cleared.into_boxed_slice();
        exit.facts = publication.facts(exit.facts);
        Some(exit)
    }
}

/// The calls of `resolved` that selected a member.
pub(super) fn selected<'a, 'db: 'a>(
    resolved: impl Iterator<Item = (ExprId<'db>, &'a Option<Member<'db>>)>,
) -> impl Iterator<Item = (ExprId<'db>, Member<'db>)> {
    resolved.filter_map(|(expr, member)| Some((expr, (*member)?)))
}

/// Whether `place` is or belongs to a local of an enclosing body.
fn is_captured_place(place: &NarrowTarget<'_>) -> bool {
    match place {
        NarrowTarget::Captured { .. } => true,
        NarrowTarget::Qualified { root, .. } => matches!(**root, NarrowRoot::Captured { .. }),
        _ => false,
    }
}

/// The facts and identities of captured places alone.
fn captured_state<'db>(
    facts: impl Iterator<Item = (NarrowTarget<'db>, Narrowing<'db>)>,
    aliases: ValueAliases<'db>,
) -> InitializerFlow<'db> {
    let facts: Facts<'db> = facts
        .filter(|(place, _)| is_captured_place(place))
        .collect();
    let aliases = aliases
        .into_vec()
        .into_iter()
        .filter(|(place, representative)| {
            is_captured_place(place) && is_captured_place(representative)
        })
        .collect();
    InitializerFlow {
        cleared: Box::default(),
        facts,
        aliases,
    }
}

/// The published types of a Kotlin body, and what follows from them alone.
struct PublishedTypes<'a, 'db> {
    db: &'db dyn Db,
    body: &'a Body<'db>,
    types: &'a [Option<Type<'db>>],
}

impl<'db> PublishedTypes<'_, 'db> {
    fn of(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        self.types[slot(expr)]
    }

    fn is_nothing(&self, expr: ExprId<'db>) -> bool {
        self.of(expr).is_some_and(|ty| ty.is_nothing(self.db))
    }

    /// See [`InferenceExtras::null_only_elvis_operands`].
    fn null_only_elvis_operands(
        &self,
        postponed: &FxHashSet<ExprId<'db>>,
    ) -> SparseSet<ExprId<'db>> {
        SparseSet::from_keys(
            self.body
                .exprs
                .iter()
                .filter_map(|(id, expr)| {
                    let Expr::Elvis { expr: left, .. } = expr else {
                        return None;
                    };
                    let null_only = self
                        .of(*left)
                        .is_some_and(|ty| is_null_only_type(self.db, ty));
                    (null_only
                        && (self.is_nothing(id)
                            || !branch_result_is_postponed(self.body, postponed, *left)))
                    .then_some(*left)
                })
                .collect(),
        )
    }

    /// See [`InferenceExtras::dead_normal_exits`].
    fn dead_normal_exits(
        &self,
        jumps: &SparseMap<ExprId<'db>, Box<[NonLocalLoopJump<'db>]>>,
    ) -> SparseSet<ExprId<'db>> {
        // A missing receiver cannot establish a Nothing result, and a
        // non-local loop exit remains a jump to its target.
        let undecided = |expr: &Expr<'db>| {
            let Expr::Call { receiver, args, .. } = expr else {
                return false;
            };
            receiver
                .is_some_and(|receiver| self.of(receiver).is_none_or(|ty| ty.has_error(self.db)))
                || args.iter().any(|&arg| {
                    let mut arg = arg;
                    while let Expr::Annotated { expr, .. } = self.body.exprs[arg] {
                        arg = expr;
                    }
                    jumps.get(arg).is_some_and(|jumps| !jumps.is_empty())
                })
        };
        SparseSet::from_keys(
            self.body
                .exprs
                .iter()
                .filter(|(id, expr)| {
                    expr.produces_own_value() && self.is_nothing(*id) && !undecided(expr)
                })
                .map(|(id, _)| id)
                .collect(),
        )
    }
}
