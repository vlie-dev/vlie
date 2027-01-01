// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finalization, type grounding, and ordering helpers for [`InferenceContext`].

use super::*;

impl<'db> InferenceContext<'db> {
    /// Consume the context, run fixup, and produce the final `InferenceResult`
    /// together with opt-in `crate::BodyLoweringFacts` when
    /// `record_lowering_facts` is `true`.
    pub fn fixup_with_lowering_facts(
        mut self,
        captured_subjects: Vec<ExprId<'db>>,
        discarded_lambdas: impl FnOnce(&Self, &[Option<Type<'db>>]) -> Vec<ExprId<'db>>,
        extract_facts: impl FnOnce(crate::state::LoweringFactsInput<'_, 'db>) -> crate::state::BodyLoweringFacts<'db>,
    ) -> (
        InferenceResult<'db>,
        Option<crate::state::BodyLoweringFacts<'db>>,
    ) {
        let db = self.db;
        let view = self.view;
        let kotlin = self.file_import_map.language.is_kotlin();
        // A callback may use its enclosing invocation's capture throughout
        // attribution. Project that capture only when publishing the body's
        // types, after the call and its callback have been checked together.
        let published_type = |ty: Type<'db>| publish_type(db, view, kotlin, ty);
        let solved_postponed = crate::pcla::complete_body_variables(&self);
        let mut missing_nested: Vec<_> = std::mem::take(&mut self.kotlin_nested_no_information)
            .into_iter()
            .collect();
        missing_nested.sort_by_key(|(expr, _)| expr.into_raw().into_u32());
        for (expr, missing) in missing_nested {
            let solved = self.in_progress.method_type_args.get(&expr);
            for (index, name) in missing {
                let postponed = u8::try_from(index)
                    .ok()
                    .map(|index| self.pcla.variable(expr, u16::from(index)));
                if !postponed.is_some_and(|id| solved_postponed.contains_key(&id))
                    && solved
                        .and_then(|(_, types)| types.get(index))
                        .is_none_or(|ty| {
                            ty.has_error(db)
                                || (self.pcla.committed(expr) && ty.has_solver_state(db))
                        })
                {
                    self.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter,
                            self.expr_diagnostic_range(expr),
                            [name],
                        ));
                }
            }
        }
        let mut expr_types: Vec<Option<Type<'db>>> = vec![None; self.bwsm.body.exprs.len()];

        let initializer_flow = self.initializer_flow(&solved_postponed);

        // Resolve all InferTy → Type.
        // Pass None as expected: literals default to Int/Double; expected-type
        // propagation via unification already happened during the walk.
        //
        // The `substitute_solved_infer_vars` pass always runs (not gated on
        // `solved_postponed` being non-empty) — an id that genuinely never
        // got any binding recorded (still needs converting to `Error`, never
        // left as a bare `Postponed` a diagnostic message could print
        // verbatim) is exactly the case `solved_postponed` being empty, or
        // simply not containing that one id, does not cover. The function
        // returns at once for a type without `HAS_INFER_VAR` (ADR-0872),
        // which is almost every expression's.
        for (id, infer_ty) in self.in_progress.expr_tys.iter() {
            let ty = self.table.resolve_completely(infer_ty.clone(), None, db);
            let ty = substitute_solved_infer_vars(db, ty, &solved_postponed);
            let ty = match self.captured_value(id, InferTy::Resolved(ty)) {
                InferTy::Resolved(captured) => captured,
                _ => ty,
            };
            let ty = ground(db, published_type(ty), "an expression type");
            let slot = id.into_raw().into_u32() as usize;
            if slot >= expr_types.len() {
                expr_types.resize(slot + 1, None);
            }
            expr_types[slot] = Some(ty);
        }

        let assignment_value_types = SparseMap::from_entries(
            std::mem::take(&mut self.assignment_values)
                .into_iter()
                .map(|(expr, value)| {
                    let ty = self.table.resolve_completely(value, None, db);
                    let ty = ground(
                        db,
                        published_type(substitute_solved_infer_vars(db, ty, &solved_postponed)),
                        "an assignment value",
                    );
                    self.record_capture_value(expr, Some(ty));
                    (expr, ty)
                })
                .collect(),
        );

        let discarded_lambda_values = discarded_lambdas(&self, &expr_types);
        let sam_rule = self.sam_rule();

        for (when, reads) in std::mem::take(&mut self.ruled_out_locals) {
            if reads.iter().any(|(owner, binding, read)| {
                self.local_read_unstable(*owner, *binding, read, |lambda| {
                    self.in_place_closures.contains(&lambda)
                })
            }) {
                self.ruled_out.remove(&when);
            }
        }

        // Settle K17005/K17006 local smart-cast stability now that
        // `in_place_closures` covers every call in the body (including calls
        // written after the read).
        let mut pending_locals: Vec<(ExprId<'db>, PendingLocalSmartcast<'db>)> =
            std::mem::take(&mut self.in_progress.pending_local_smartcasts)
                .into_iter()
                .collect();
        pending_locals.sort_by_key(|(expr, _)| expr.into_raw().into_u32());
        for (_, mut pending) in pending_locals {
            let expr = pending.read_expr;
            pending.read.narrowed = pending
                .read
                .narrowed
                .map(|ty| substitute_solved_infer_vars(db, ty, &solved_postponed));
            if self.local_read_unstable(pending.owner, pending.binding, &pending.read, |lambda| {
                self.in_place_closures.contains(&lambda)
            }) {
                if pending.recorded_smart_cast {
                    self.smart_casts.remove(&expr);
                }
                if pending.kind == vlie_diagnostics::DiagnosticKind::KCapturedVariableSmartcastImpossible
                {
                    // This is the original local read, not the result of an
                    // implicit invocation. An invalidated narrowing cannot
                    // remain the read's published type.
                    let declared = ground(
                        db,
                        published_type(substitute_solved_infer_vars(
                            db,
                            pending.declared,
                            &solved_postponed,
                        )),
                        "an unstable smart-cast declared type",
                    );
                    let slot = expr.into_raw().into_u32() as usize;
                    expr_types[slot] = Some(declared);
                }
                if !pending.suppress_diagnostic {
                    let narrowed =
                        substitute_solved_infer_vars(db, pending.narrowed, &solved_postponed);
                    // Never emit `<error>` into a diagnostic message.
                    if !narrowed.has_error(db) {
                        let display = self.type_printer().display_type(narrowed);
                        let name = if pending.owner == self.func {
                            self.bwsm.body.bindings[pending.binding].name.clone()
                        } else {
                            vlie_hir::function_body(db, pending.owner).body.bindings
                                [pending.binding]
                                .name
                                .clone()
                        };
                        let range = self.expr_diagnostic_range(expr);
                        self.in_progress.diagnostics.push(Diagnostic::with_args(
                            pending.kind,
                            range,
                            [smol_str::SmolStr::new(&display), name],
                        ));
                    }
                }
            }
        }

        // Convert resolution maps into compact sparse tables (ADR-0774).
        use vlie_hir::{
            DefId, DefKind, Expr, ExprTypeMap, InferenceExtras, SolvedTypeArgs, SparseMap,
            SparseSet,
        };

        let mut members = MemberKinds::default();
        let call_resolutions = SparseMap::from_entries(
            self.in_progress
                .call_resolutions
                .iter()
                .filter_map(|(id, resolution)| {
                    resolution.map(|(tid, idx)| {
                        (
                            id,
                            member_def_id(db, self.file, &mut members, tid, idx, DefKind::Function),
                        )
                    })
                })
                .collect(),
        );
        let field_resolutions = SparseMap::from_entries(
            self.in_progress
                .field_resolutions
                .iter()
                .filter_map(|(id, resolution)| {
                    resolution.map(|(tid, idx)| {
                        (
                            id,
                            member_def_id(db, self.file, &mut members, tid, idx, DefKind::Field),
                        )
                    })
                })
                .collect(),
        );
        let method_ref_resolutions = SparseMap::from_entries(
            self.in_progress
                .method_ref_resolutions
                .iter()
                .filter_map(|(id, resolution)| {
                    resolution.map(|(tid, idx)| {
                        (
                            id,
                            member_def_id(db, self.file, &mut members, tid, idx, DefKind::Function),
                        )
                    })
                })
                .collect(),
        );
        let mut operator_resolutions: Vec<_> = self
            .operator_resolutions
            .into_iter()
            .chain(self.invoked_operators)
            .chain(
                self.delegate_operators
                    .into_iter()
                    .flat_map(|(id, functions)| functions.into_iter().map(move |f| (id, f))),
            )
            .map(|(id, (tid, idx))| {
                (
                    id,
                    member_def_id(db, self.file, &mut members, tid, idx, DefKind::Function),
                )
            })
            .collect();
        // Stable, so the functions of one expression keep the order above.
        operator_resolutions.sort_by_key(|(id, _)| id.into_raw());
        let operator_resolutions = operator_resolutions.into_boxed_slice();
        let update_setters = SparseMap::from_entries(
            self.update_setters
                .into_iter()
                .map(|(id, (tid, idx))| {
                    (
                        id,
                        member_def_id(db, self.file, &mut members, tid, idx, DefKind::Function),
                    )
                })
                .collect(),
        );
        let binding_types = SparseMap::from_entries(
            self.binding_types
                .iter()
                .map(|(&b, infer_ty)| {
                    let ty = self.table.resolve_completely(infer_ty.clone(), None, db);
                    let ty = substitute_solved_infer_vars(db, ty, &solved_postponed);
                    (b, ground(db, published_type(ty), "a binding type"))
                })
                .collect(),
        );
        let path_resolutions = SparseMap::from_entries(
            self.in_progress
                .path_resolutions
                .iter()
                .filter_map(|(id, resolved)| {
                    let def_id = match resolved {
                        vlie_resolve::ResolvedName::Local(b) => Some(DefId::new(DefKind::Local {
                            body_owner: self.func,
                            binding: *b,
                        })),
                        vlie_resolve::ResolvedName::Captured { owner, binding } => {
                            Some(DefId::new(DefKind::Local {
                                body_owner: *owner,
                                binding: *binding,
                            }))
                        }
                        vlie_resolve::ResolvedName::Type(tid) => {
                            Some(DefId::new(DefKind::Type(*tid)))
                        }
                        // A bare name that resolves to a field or property of an
                        // enclosing class, or of an implicit extension receiver.
                        // `member_index` is in the owner's space either way.
                        vlie_resolve::ResolvedName::Member {
                            owner,
                            member_index,
                        }
                        | vlie_resolve::ResolvedName::Extension {
                            receiver: owner,
                            member_index,
                        } => Some(member_def_id(
                            db,
                            self.file,
                            &mut members,
                            *owner,
                            *member_index,
                            DefKind::Field,
                        )),
                        // A top-level function is a member of its file's facade
                        // class (SPC-0600).
                        vlie_resolve::ResolvedName::TopLevelFn { file, item_index } => db
                            .lookup_file(*file)
                            .and_then(|sf| vlie_def::source_facade(db, sf))
                            .map(|facade| {
                                member_def_id(
                                    db,
                                    self.file,
                                    &mut members,
                                    facade,
                                    *item_index,
                                    DefKind::Function,
                                )
                            }),
                        _ => None,
                    };
                    def_id.map(|d| (id, d))
                })
                .collect(),
        );

        let constructor_resolutions = SparseMap::from_entries(
            self.in_progress
                .constructor_resolutions
                .iter()
                .map(|(&id, &(tid, idx))| {
                    (
                        id,
                        member_def_id(db, self.file, &mut members, tid, idx, DefKind::Constructor),
                    )
                })
                .collect(),
        );

        let delegated_constructors = SparseMap::from_entries(
            self.in_progress
                .delegated_constructors
                .iter()
                .map(|(&id, &(tid, idx))| {
                    (
                        id,
                        member_def_id(db, self.file, &mut members, tid, idx, DefKind::Constructor),
                    )
                })
                .collect(),
        );

        // J01107: a name in parentheses that resolved to a type, which
        // javac's `Attr.visitParens` rejects, at the parentheses.
        let mut parenthesized_types: Vec<rowan::TextRange> = self
            .bwsm
            .source_map
            .parenthesized_expressions_in_body()
            .filter(|(expr, _)| self.in_progress.is_type_name(**expr))
            .map(|(_, range)| *range)
            .collect();
        parenthesized_types.sort_by_key(|range| range.start());
        self.in_progress
            .diagnostics
            .extend(parenthesized_types.into_iter().map(|range| {
                vlie_diagnostics::Diagnostic::new(
                    vlie_diagnostics::DiagnosticKind::JIllegalParenthesizedExpression,
                    range,
                )
            }));

        let mut type_ref_resolutions: Vec<_> = self
            .in_progress
            .type_ref_resolutions
            .into_iter()
            .map(|(source, ty)| {
                let ty = published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                (source, ground(db, ty, "a type reference"))
            })
            .collect();
        type_ref_resolutions.sort_by_key(|(k, _)| k.sort_key());

        let lambda_receivers: Vec<_> = self
            .lambda_receiver_scopes
            .iter()
            .filter_map(|(scope, literal)| {
                let ty = published_type(substitute_solved_infer_vars(
                    db,
                    literal.ty,
                    &solved_postponed,
                ));
                if ty.has_solver_state(db) {
                    return None;
                }
                let label = match self.bwsm.body.exprs[literal.lambda] {
                    vlie_hir::Expr::Lambda {
                        label: Some(written),
                        ..
                    } => Some(self.bwsm.body.labels[written].name.clone()),
                    _ => self.implicit_lambda_labels.get(&literal.lambda).cloned(),
                };
                Some((*scope, vlie_hir::LambdaReceiverEntry { ty, label }))
            })
            .collect();
        let method_type_args = SparseMap::from_entries(
            self.in_progress
                .method_type_args
                .into_iter()
                .map(|(call, (owner, args))| {
                    let args = args
                        .into_iter()
                        .map(|ty| {
                            let ty = published_type(substitute_solved_infer_vars(
                                db,
                                ty,
                                &solved_postponed,
                            ));
                            ground(db, ty, "a method type argument")
                        })
                        .collect();
                    (call, SolvedTypeArgs { owner, args })
                })
                .collect(),
        );
        let call_candidates = SparseMap::from_entries(
            self.in_progress
                .call_candidates
                .into_iter()
                .filter_map(|(expr, names)| {
                    let mut definitions = Vec::new();
                    for name in names {
                        let member = match name {
                            vlie_resolve::ResolvedName::Member {
                                owner,
                                member_index,
                            }
                            | vlie_resolve::ResolvedName::Extension {
                                receiver: owner,
                                member_index,
                            } => Some((owner, member_index)),
                            vlie_resolve::ResolvedName::TopLevelFn { file, item_index } => db
                                .lookup_file(file)
                                .and_then(|sf| vlie_def::source_facade(db, sf))
                                .map(|facade| (facade, item_index)),
                            _ => None,
                        };
                        if let Some((owner, index)) = member {
                            let def = member_def_id(
                                db,
                                self.file,
                                &mut members,
                                owner,
                                index,
                                DefKind::Function,
                            );
                            if matches!(def.kind, DefKind::Function(_) | DefKind::Constructor(_))
                                && !definitions.contains(&def)
                            {
                                definitions.push(def);
                            }
                        }
                    }
                    (!definitions.is_empty()).then(|| (expr, definitions.into_boxed_slice()))
                })
                .collect(),
        );
        let converted_lambda_params = SparseMap::from_entries(
            self.implicit_its
                .iter()
                .filter_map(|(&lambda, it)| {
                    let it = it.filter(|it| it.lambda == ParameterlessLambda::Own(lambda))?;
                    let ty = it.ty?;
                    let slot = lambda.into_raw().into_u32() as usize;
                    let function = expr_types
                        .get(slot)
                        .copied()
                        .flatten()
                        .is_some_and(|ty| matches!(ty.kind(db), TypeKind::Function { .. }));
                    let ty =
                        published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                    (!function).then(|| (lambda, ground(db, ty, "an implicit lambda parameter")))
                })
                .collect(),
        );
        let ground_implicit = |param| match param {
            ImplicitParam::Typed(ty) => {
                let ty = published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                if ty.has_solver_state(db) {
                    ImplicitParam::Unknown
                } else {
                    ImplicitParam::Typed(ty)
                }
            }
            undecided => undecided,
        };
        let class_implicit_params = self
            .class_implicit_params
            .into_iter()
            .map(|(class, mut params)| {
                params.read = ground_implicit(params.read);
                for candidate in &mut params.calls {
                    if let CapturedIt::Parameter { param, .. } = candidate {
                        *param = ground_implicit(*param);
                    }
                }
                (class, params)
            })
            .collect();

        let lowering_facts = if self.record_lowering_facts {
            let captured_mutable_locals = self.captured_mutable_locals.entries_for_lowering();
            Some(extract_facts(
                crate::state::LoweringFactsInput {
                    db,
                    file: self.file,
                    view: self.view,
                    sam_rule,
                    body: &self.bwsm.body,
                    expr_types: &expr_types,
                    solved_postponed: &solved_postponed,
                    members: &mut members,
                    method_type_args: &method_type_args,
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
                    captured_mutable_locals,
                    valid_conversions: self.valid_conversions,
                    call_arg_targets: self.call_arg_targets,
                    operator_targets: self.operator_targets,
                    sam_conversions: self.sam_conversions,
                    smart_casts: &self.smart_casts,
                    smart_cast_declared_types: self.smart_cast_declared_types,
                    contextual_integer_types: &self.in_progress.contextual_integer_types,
                    discarded_lambda_values: &discarded_lambda_values,
                },
            ))
        } else {
            None
        };

        let lambda_outcomes = self.refinements.lambda_outcomes();
        let nonlocal_loop_jumps = self.refinements.into_nonlocal_loop_jumps();
        let ty_of = |expr: ExprId<'db>| {
            expr_types
                .get(expr.into_raw().into_u32() as usize)
                .copied()
                .flatten()
        };
        let null_only_elvis_operands = if kotlin {
            SparseSet::from_keys(
                self.bwsm
                    .body
                    .exprs
                    .iter()
                    .filter_map(|(id, expr)| {
                        let Expr::Elvis { expr: lhs, .. } = expr else {
                            return None;
                        };
                        let null_only = ty_of(*lhs)
                            .is_some_and(|ty| crate::refinements::is_null_only_type(db, ty));
                        let completed_bottom = ty_of(id).is_some_and(|ty| ty.is_nothing(db));
                        (null_only
                            && (completed_bottom
                                || !branch_result_is_postponed(
                                    &self.bwsm.body,
                                    &self.postponed_branch_results,
                                    *lhs,
                                )))
                        .then_some(*lhs)
                    })
                    .collect(),
            )
        } else {
            SparseSet::default()
        };
        let dead_normal_exits = if kotlin {
            SparseSet::from_keys(
                self.bwsm
                    .body
                    .exprs
                    .iter()
                    .filter_map(|(id, expr)| {
                        if !expr.produces_own_value() {
                            return None;
                        }
                        if let Expr::Call { receiver, args, .. } = expr {
                            // A missing receiver cannot establish a Nothing result,
                            // and a non-local loop exit remains a jump to its target.
                            if receiver.is_some_and(|receiver| {
                                ty_of(receiver).is_none_or(|ty| ty.has_error(db))
                            }) || args.iter().any(|&arg| {
                                let mut arg = arg;
                                while let Expr::Annotated { expr, .. } = self.bwsm.body.exprs[arg] {
                                    arg = expr;
                                }
                                nonlocal_loop_jumps
                                    .get(arg)
                                    .is_some_and(|jumps| !jumps.is_empty())
                            }) {
                                return None;
                            }
                        }
                        ty_of(id).is_some_and(|ty| ty.is_nothing(db)).then_some(id)
                    })
                    .collect(),
            )
        } else {
            SparseSet::default()
        };
        let extras = InferenceExtras {
            schema_sources: SparseMap::from_entries(
                self.in_progress.schema_sources.into_iter().collect(),
            ),
            contextual_integer_types: SparseMap::from_entries(
                self.in_progress
                    .contextual_integer_types
                    .into_iter()
                    .collect(),
            ),
            dispatch_receiver_types: SparseMap::from_entries(
                self.in_progress
                    .dispatch_receiver_types
                    .into_iter()
                    .collect(),
            ),
            method_type_args,
            call_candidates,
            method_ref_resolutions,
            constructor_resolutions,
            delegated_constructors,
            type_ref_resolutions: type_ref_resolutions.into_boxed_slice(),
            type_names: SparseMap::from_entries(self.in_progress.type_names.into_iter().collect()),
            self_recursive_calls: SparseSet::from_keys(
                self.in_progress.self_recursive_calls.into_iter().collect(),
            ),
            final_bindings: SparseSet::from_keys(self.final_bindings.into_iter().collect()),
            lambda_invocations: SparseMap::from_entries(
                self.in_place_closures
                    .iter()
                    .map(|&lambda| (lambda, self.in_place_lambdas.get(&lambda).copied()))
                    .collect(),
            ),
            lambda_outcomes: SparseMap::from_entries(lambda_outcomes),
            when_coverage: SparseMap::empty(),
            java_exhaustive_switches: SparseSet::empty(),
            dead_normal_exits,
            null_only_elvis_operands,
            nonlocal_loop_jumps,
            record_component_types: SparseMap::from_entries(
                self.record_component_types
                    .into_iter()
                    .map(|(pat, ty)| {
                        let ty =
                            published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                        (pat, ground(db, ty, "a record component type"))
                    })
                    .collect(),
            ),
            anonymous_creation_throws: SparseMap::from_entries(
                self.in_progress
                    .anonymous_creation_throws
                    .into_iter()
                    .collect(),
            ),
            anonymous_supertypes: SparseMap::from_entries(
                self.in_progress
                    .anonymous_supertypes
                    .into_iter()
                    .map(|(at, ty)| {
                        let ty =
                            published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                        (at, ground(db, ty, "an anonymous class supertype"))
                    })
                    .collect(),
            ),
            serializable_functions: SparseSet::from_keys(
                self.serializable_functions.into_iter().collect(),
            ),
            smart_casts: SparseSet::from_keys(self.smart_casts.into_iter().collect()),
            value_callees: SparseMap::from_entries(
                self.value_callees
                    .into_iter()
                    .map(|(call, (body_owner, binding))| {
                        let local = DefKind::Local {
                            body_owner,
                            binding,
                        };
                        (call, DefId::new(local))
                    })
                    .collect(),
            ),
            implicit_returns_read: crate::utils::sorted_functions(
                self.implicit_returns_read
                    .into_inner()
                    .into_iter()
                    .collect(),
            ),
            implicit_return_calls: SparseMap::from_entries(
                self.implicit_return_calls.into_iter().collect(),
            ),
            ruled_out: SparseMap::from_entries(self.ruled_out.into_iter().collect()),
            captured_subjects: SparseSet::from_keys(captured_subjects),
            compound_assign_operators: SparseMap::from_entries(
                self.compound_assign_operators.into_iter().collect(),
            ),
            assignment_value_types,
            capture_value_types: self.captured_mutable_locals.value_types(),
            capture_in_place_closures: if self.captured_mutable_locals.is_empty() {
                SparseSet::from_keys(Vec::new())
            } else {
                SparseSet::from_keys(self.in_place_closures.iter().copied().collect())
            },
            has_capture_candidates: !self.captured_mutable_locals.is_empty(),
            operator_resolutions,
            update_setters,
            java_property_calls: SparseSet::from_keys(
                self.java_property_calls.into_iter().collect(),
            ),
            lambda_receivers: SparseMap::from_entries(lambda_receivers),
            discarded_lambda_values: SparseSet::from_keys(discarded_lambda_values),
            converted_lambda_params,
            class_facts: ground_class_facts(db, view, kotlin, self.class_facts, &solved_postponed),
            class_aliases: in_class_order(self.class_aliases.into_iter().collect()),
            class_implicit_params: in_class_order(class_implicit_params),
            initializer_flow,
        };

        let mut diagnostics = self.in_progress.diagnostics;
        let mut unsettled: Vec<(ExprId<'db>, UnstableSmartcast<'db>)> =
            self.in_progress.unstable_smartcasts.into_iter().collect();
        unsettled.sort_by_key(|(read, _)| read.into_raw().into_u32());
        diagnostics.extend(unsettled.into_iter().map(|(_, u)| u.report));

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
}

pub(super) fn captured_initializer_place(target: &vlie_hir::NarrowTarget<'_>) -> bool {
    use vlie_hir::{NarrowRoot, NarrowTarget};
    match target {
        NarrowTarget::Captured { .. } => true,
        NarrowTarget::Qualified { root, .. } => matches!(&**root, NarrowRoot::Captured { .. }),
        _ => false,
    }
}

impl<'db> InferenceContext<'db> {
    /// Remember the inherited captured environment before an anonymous
    /// initializer executes. The member has its own inference graph.
    pub fn remember_initializer_entry(&mut self) {
        if !self.func.inner_step(self.db).is_some_and(|step| {
            matches!(step.class, vlie_hir::InnerClass::Anonymous(_))
                && step.member == vlie_hir::InnerMember::ClassInit
        }) {
            return;
        }
        self.initializer_entry = Some(Self::captured_initializer_state(
            self.refinements.facts(),
            self.refinements.value_aliases(),
        ));
    }

    fn captured_initializer_state(
        facts: impl Iterator<Item = (vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
        aliases: vlie_hir::ValueAliases<'db>,
    ) -> vlie_hir::InitializerFlow<'db> {
        let facts = facts
            .filter(|(target, _)| captured_initializer_place(target))
            .collect();
        let aliases = aliases
            .into_vec()
            .into_iter()
            .filter(|(place, representative)| {
                captured_initializer_place(place) && captured_initializer_place(representative)
            })
            .collect();
        vlie_hir::InitializerFlow {
            cleared: Box::default(),
            facts,
            aliases,
        }
    }

    fn initializer_flow(
        &self,
        solved_postponed: &FxHashMap<vlie_types::InferVarId, Type<'db>>,
    ) -> Option<Box<vlie_hir::InitializerFlow<'db>>> {
        let entry = self.initializer_entry.as_ref()?;
        let (facts, aliases) = self
            .refinements
            .normal_exit_facts(self.bwsm.body.body_expr?)?;
        let mut exit = Self::captured_initializer_state(facts.into_vec().into_iter(), aliases);
        let mut cleared: Vec<_> = entry
            .facts
            .iter()
            .filter(|fact| !exit.facts.contains(fact))
            .map(|(target, _)| target.clone())
            .chain(
                entry
                    .aliases
                    .iter()
                    .filter(|alias| !exit.aliases.contains(alias))
                    .map(|(place, _)| place.clone()),
            )
            .collect();
        cleared.sort_by(|a, b| cmp_narrow_target(self.db, a, b));
        cleared.dedup();
        exit.cleared = cleared.into_boxed_slice();
        exit.facts = ground_flow_facts(
            self.db,
            self.view,
            self.file_import_map.language.is_kotlin(),
            exit.facts,
            solved_postponed,
        );
        Some(Box::new(exit))
    }
}

pub(super) fn publish_type<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kotlin: bool,
    ty: Type<'db>,
) -> Type<'db> {
    if kotlin && ty.has_transient_capture(db) {
        vlie_infer_solver_kt::approximate_exit_captures(db, view, ty)
    } else {
        ty
    }
}

/// The facts of `class_facts` a result may hold, in a fixed order: one whose
/// type inference has not decided says nothing outside the body. Both the
/// outer class list and each class's inner facts list are sorted
/// deterministically so `FxHashMap` iteration order never leaks into
/// `InferenceResult::PartialEq`.
pub(super) fn ground_class_facts<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kotlin: bool,
    class_facts: FxHashMap<vlie_hir::InnerClass, vlie_hir::Facts<'db>>,
    solved_postponed: &FxHashMap<vlie_types::InferVarId, Type<'db>>,
) -> Box<[(vlie_hir::InnerClass, vlie_hir::Facts<'db>)]> {
    in_class_order(
        class_facts
            .into_iter()
            .map(|(class, facts)| {
                (
                    class,
                    ground_flow_facts(db, view, kotlin, facts, solved_postponed),
                )
            })
            .collect(),
    )
}

pub(super) fn ground_flow_facts<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kotlin: bool,
    facts: vlie_hir::Facts<'db>,
    solved_postponed: &FxHashMap<vlie_types::InferVarId, Type<'db>>,
) -> vlie_hir::Facts<'db> {
    use vlie_hir::Narrowing;
    let mut entries: Vec<_> = facts
        .into_vec()
        .into_iter()
        .filter_map(|(target, fact)| {
            let fact = match fact {
                Narrowing::IsType(ty) => {
                    let ty = publish_type(
                        db,
                        view,
                        kotlin,
                        substitute_solved_infer_vars(db, ty, solved_postponed),
                    );
                    if ty.has_solver_state(db) {
                        return None;
                    }
                    Narrowing::IsType(ty)
                }
                Narrowing::IsNotType(ty) => {
                    let ty = publish_type(
                        db,
                        view,
                        kotlin,
                        substitute_solved_infer_vars(db, ty, solved_postponed),
                    );
                    if ty.has_solver_state(db) {
                        return None;
                    }
                    Narrowing::IsNotType(ty)
                }
                Narrowing::NotNull | Narrowing::Null | Narrowing::NotEqualTo(_) => fact,
            };
            let fact_key = narrowing_sort_key(db, &fact);
            Some((fact_key, target, fact))
        })
        .collect();
    entries.sort_by(|a, b| cmp_narrow_target(db, &a.1, &b.1).then_with(|| a.0.cmp(&b.0)));
    entries
        .into_iter()
        .map(|(_, target, fact)| (target, fact))
        .collect()
}

fn cmp_inner_class(a: vlie_salsa::InnerClass, b: vlie_salsa::InnerClass) -> std::cmp::Ordering {
    use vlie_salsa::InnerClass;
    let key = |c| match c {
        InnerClass::Anonymous(index) => (0_u8, index),
        InnerClass::Local(index) => (1_u8, index),
    };
    key(a).cmp(&key(b))
}

fn cmp_inner_member(a: vlie_salsa::InnerMember, b: vlie_salsa::InnerMember) -> std::cmp::Ordering {
    use vlie_salsa::InnerMember;
    let key = |m| match m {
        InnerMember::Method(index) => (0_u8, index, false),
        InnerMember::Field(index) => (1_u8, index, false),
        InnerMember::Initializer(index) => (2_u8, index, false),
        InnerMember::DefaultConstructor => (3_u8, 0, false),
        InnerMember::ClassInit => (4_u8, 0, false),
        InnerMember::Property(index) => (5_u8, index, false),
        InnerMember::Accessor { property, setter } => (6_u8, property, setter),
        InnerMember::Annotations => (7_u8, 0, false),
    };
    key(a).cmp(&key(b))
}

fn cmp_inner_steps(a: &[vlie_salsa::InnerStep], b: &[vlie_salsa::InnerStep]) -> std::cmp::Ordering {
    for (&x, &y) in a.iter().zip(b.iter()) {
        let ord =
            cmp_inner_class(x.class, y.class).then_with(|| cmp_inner_member(x.member, y.member));
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn cmp_annotated(a: vlie_salsa::Annotated, b: vlie_salsa::Annotated) -> std::cmp::Ordering {
    use vlie_salsa::Annotated;
    let key = |ann| match ann {
        Annotated::Member(index) => (0_u8, index),
        Annotated::RecordComponents => (1_u8, 0),
        Annotated::Package => (2_u8, 0),
    };
    key(a).cmp(&key(b))
}

fn cmp_body_owner(a: vlie_salsa::BodyOwner, b: vlie_salsa::BodyOwner) -> std::cmp::Ordering {
    use vlie_salsa::BodyOwner;
    let tag = |owner| match owner {
        BodyOwner::Script => 0_u8,
        BodyOwner::Member(_) => 1,
        BodyOwner::DefaultConstructor => 2,
        BodyOwner::Annotations(_) => 3,
        BodyOwner::ClassInit => 4,
        BodyOwner::Accessor { .. } => 5,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (BodyOwner::Member(x), BodyOwner::Member(y)) => x.cmp(&y),
        (BodyOwner::Annotations(x), BodyOwner::Annotations(y)) => cmp_annotated(x, y),
        (
            BodyOwner::Accessor {
                property: p1,
                setter: s1,
            },
            BodyOwner::Accessor {
                property: p2,
                setter: s2,
            },
        ) => p1.cmp(&p2).then_with(|| s1.cmp(&s2)),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_function_loc<'db>(
    db: &'db dyn Db,
    a: FunctionLoc<'db>,
    b: FunctionLoc<'db>,
) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    a.file(db)
        .index()
        .cmp(&b.file(db).index())
        .then_with(|| a.item_loc(db).cmp(&b.item_loc(db)))
        .then_with(|| cmp_body_owner(a.owner(db), b.owner(db)))
        .then_with(|| cmp_inner_steps(a.inner(db), b.inner(db)))
}

fn cmp_decl_origin(a: &vlie_salsa::DeclOrigin, b: &vlie_salsa::DeclOrigin) -> std::cmp::Ordering {
    use vlie_salsa::DeclOrigin;
    let tag = |origin: &DeclOrigin| match origin {
        DeclOrigin::Source(_) => 0_u8,
        DeclOrigin::Bytecode => 1,
        DeclOrigin::Anonymous { .. } => 2,
        DeclOrigin::Local { .. } => 3,
        DeclOrigin::MethodTypeParams { .. } => 4,
        DeclOrigin::BytecodeMethodTypeParams { .. } => 5,
        DeclOrigin::InnerMethodTypeParams { .. } => 6,
        DeclOrigin::Schema { .. } => 7,
        DeclOrigin::Error => 8,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (DeclOrigin::Source(f1), DeclOrigin::Source(f2)) => f1.index().cmp(&f2.index()),
        (
            DeclOrigin::Anonymous {
                file: f1,
                top_level: t1,
                nesting: n1,
                owner: o1,
                inner: i1,
                anon_index: a1,
            },
            DeclOrigin::Anonymous {
                file: f2,
                top_level: t2,
                nesting: n2,
                owner: o2,
                inner: i2,
                anon_index: a2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| cmp_body_owner(*o1, *o2))
            .then_with(|| cmp_inner_steps(i1, i2))
            .then_with(|| a1.cmp(a2)),
        (
            DeclOrigin::Local {
                file: f1,
                top_level: t1,
                nesting: n1,
                owner: o1,
                inner: i1,
                local_index: l1,
            },
            DeclOrigin::Local {
                file: f2,
                top_level: t2,
                nesting: n2,
                owner: o2,
                inner: i2,
                local_index: l2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| cmp_body_owner(*o1, *o2))
            .then_with(|| cmp_inner_steps(i1, i2))
            .then_with(|| l1.cmp(l2)),
        (
            DeclOrigin::MethodTypeParams {
                file: f1,
                top_level: t1,
                nesting: n1,
                member_index: m1,
            },
            DeclOrigin::MethodTypeParams {
                file: f2,
                top_level: t2,
                nesting: n2,
                member_index: m2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::BytecodeMethodTypeParams {
                jar_index: j1,
                class_path: c1,
                member_index: m1,
            },
            DeclOrigin::BytecodeMethodTypeParams {
                jar_index: j2,
                class_path: c2,
                member_index: m2,
            },
        ) => j1
            .cmp(j2)
            .then_with(|| c1.as_str().cmp(c2.as_str()))
            .then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::InnerMethodTypeParams {
                class_origin: o1,
                member_index: m1,
            },
            DeclOrigin::InnerMethodTypeParams {
                class_origin: o2,
                member_index: m2,
            },
        ) => cmp_decl_origin(o1, o2).then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::Schema {
                location: l1,
                columns: c1,
            },
            DeclOrigin::Schema {
                location: l2,
                columns: c2,
            },
        ) => l1
            .file
            .index()
            .cmp(&l2.file.index())
            .then_with(|| l1.top_level.cmp(&l2.top_level))
            .then_with(|| l1.nesting.as_ref().cmp(l2.nesting.as_ref()))
            .then_with(|| cmp_body_owner(l1.owner, l2.owner))
            .then_with(|| cmp_inner_steps(&l1.inner, &l2.inner))
            .then_with(|| l1.call.cmp(&l2.call))
            .then_with(|| c1.as_ref().cmp(c2.as_ref())),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_type_id<'db>(db: &'db dyn Db, a: TypeId<'db>, b: TypeId<'db>) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    let fa = a.fqn_ref(db);
    let fb = b.fqn_ref(db);
    fa.package
        .as_str()
        .cmp(fb.package.as_str())
        .then_with(|| fa.class_path.as_ref().cmp(fb.class_path.as_ref()))
        .then_with(|| cmp_decl_origin(a.origin_ref(db), b.origin_ref(db)))
}

fn cmp_property_receiver<'db>(
    db: &'db dyn Db,
    a: &vlie_hir::PropertyReceiver<'db>,
    b: &vlie_hir::PropertyReceiver<'db>,
) -> std::cmp::Ordering {
    use vlie_hir::PropertyReceiver;
    let tag = |receiver: &PropertyReceiver<'db>| match receiver {
        PropertyReceiver::Dispatch(_) => 0_u8,
        PropertyReceiver::Classifier(_) => 1,
        PropertyReceiver::Extension(_) => 2,
        PropertyReceiver::Lambda { .. } => 3,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (PropertyReceiver::Dispatch(t1), PropertyReceiver::Dispatch(t2))
        | (PropertyReceiver::Classifier(t1), PropertyReceiver::Classifier(t2)) => {
            cmp_type_id(db, *t1, *t2)
        }
        (PropertyReceiver::Extension(f1), PropertyReceiver::Extension(f2)) => {
            cmp_function_loc(db, *f1, *f2)
        }
        (
            PropertyReceiver::Lambda {
                owner: o1,
                scope: s1,
            },
            PropertyReceiver::Lambda {
                owner: o2,
                scope: s2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| s1.into_raw().into_u32().cmp(&s2.into_raw().into_u32())),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_parameterless_lambda<'db>(
    a: ParameterlessLambda<'db>,
    b: ParameterlessLambda<'db>,
) -> std::cmp::Ordering {
    let key = |it| match it {
        ParameterlessLambda::Own(e) => (0_u8, e.into_raw().into_u32()),
        ParameterlessLambda::Enclosing => (1_u8, 0),
    };
    key(a).cmp(&key(b))
}

fn cmp_narrow_root<'db>(
    db: &'db dyn Db,
    a: &vlie_hir::NarrowRoot<'db>,
    b: &vlie_hir::NarrowRoot<'db>,
) -> std::cmp::Ordering {
    use vlie_hir::NarrowRoot;
    let tag = |root: &NarrowRoot<'db>| match root {
        NarrowRoot::Local(_) => 0_u8,
        NarrowRoot::Captured { .. } => 1,
        NarrowRoot::ImplicitIt(_) => 2,
        NarrowRoot::Property { .. } => 3,
        NarrowRoot::Receiver(_) => 4,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (NarrowRoot::Local(b1), NarrowRoot::Local(b2)) => {
            b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())
        }
        (
            NarrowRoot::Captured {
                owner: o1,
                binding: b1,
            },
            NarrowRoot::Captured {
                owner: o2,
                binding: b2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())),
        (NarrowRoot::ImplicitIt(i1), NarrowRoot::ImplicitIt(i2)) => {
            cmp_parameterless_lambda(*i1, *i2)
        }
        (
            NarrowRoot::Property {
                receiver: r1,
                name: n1,
            },
            NarrowRoot::Property {
                receiver: r2,
                name: n2,
            },
        ) => cmp_property_receiver(db, r1, r2).then_with(|| n1.as_str().cmp(n2.as_str())),
        (NarrowRoot::Receiver(r1), NarrowRoot::Receiver(r2)) => cmp_property_receiver(db, r1, r2),
        _ => std::cmp::Ordering::Equal,
    })
}

/// Cmp narrow target.
pub fn cmp_narrow_target<'db>(
    db: &'db dyn Db,
    a: &vlie_hir::NarrowTarget<'db>,
    b: &vlie_hir::NarrowTarget<'db>,
) -> std::cmp::Ordering {
    use vlie_hir::NarrowTarget;
    let tag = |target: &NarrowTarget<'db>| match target {
        NarrowTarget::Local(_) => 0_u8,
        NarrowTarget::Captured { .. } => 1,
        NarrowTarget::ImplicitIt(_) => 2,
        NarrowTarget::Property { .. } => 3,
        NarrowTarget::Receiver(_) => 4,
        NarrowTarget::Qualified { .. } => 5,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (NarrowTarget::Local(b1), NarrowTarget::Local(b2)) => {
            b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())
        }
        (
            NarrowTarget::Captured {
                owner: o1,
                binding: b1,
            },
            NarrowTarget::Captured {
                owner: o2,
                binding: b2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())),
        (NarrowTarget::ImplicitIt(i1), NarrowTarget::ImplicitIt(i2)) => {
            cmp_parameterless_lambda(*i1, *i2)
        }
        (
            NarrowTarget::Property {
                receiver: r1,
                name: n1,
            },
            NarrowTarget::Property {
                receiver: r2,
                name: n2,
            },
        ) => cmp_property_receiver(db, r1, r2).then_with(|| n1.as_str().cmp(n2.as_str())),
        (NarrowTarget::Receiver(r1), NarrowTarget::Receiver(r2)) => {
            cmp_property_receiver(db, r1, r2)
        }
        (
            NarrowTarget::Qualified {
                root: r1,
                segments: s1,
            },
            NarrowTarget::Qualified {
                root: r2,
                segments: s2,
            },
        ) => cmp_narrow_root(db, r1, r2).then_with(|| s1.as_ref().cmp(s2.as_ref())),
        _ => std::cmp::Ordering::Equal,
    })
}

fn narrowing_sort_key<'db>(db: &'db dyn Db, fact: &vlie_hir::Narrowing<'db>) -> String {
    use vlie_hir::Narrowing;
    match fact {
        Narrowing::NotNull => "0".to_string(),
        Narrowing::Null => "1".to_string(),
        Narrowing::NotEqualTo(case) => match case {
            vlie_hir::WhenCase::Boolean(value) => format!("4:bool:{value}"),
            vlie_hir::WhenCase::Null => "4:null".to_string(),
            vlie_hir::WhenCase::Class(class) => {
                format!("4:class:{:?}:{:?}", class.fqn(db), class.origin(db))
            }
            vlie_hir::WhenCase::Enum(member) => format!(
                "4:enum:{:?}:{:?}:{}",
                member.owner.fqn(db),
                member.owner.origin(db),
                member.index
            ),
        },
        Narrowing::IsType(ty) => {
            format!(
                "2:{}",
                vlie_infer_solver::constraints::canonical_type_key(db, *ty)
            )
        }
        Narrowing::IsNotType(ty) => {
            format!(
                "3:{}",
                vlie_infer_solver::constraints::canonical_type_key(db, *ty)
            )
        }
    }
}

/// The entries of a table of a body's classes in a fixed order.
pub(super) fn in_class_order<T>(
    mut entries: Vec<(vlie_hir::InnerClass, T)>,
) -> Box<[(vlie_hir::InnerClass, T)]> {
    use vlie_hir::InnerClass;
    entries.sort_by_key(|(class, _)| match class {
        InnerClass::Anonymous(index) => (0, *index),
        InnerClass::Local(index) => (1, *index),
    });
    entries.into_boxed_slice()
}

/// `ty` as it may be stored in an `InferenceResult`: unchanged when it holds
/// no solver state, and `Error` otherwise, so a hover or a message never shows
/// an inference variable or a transient capture (REQ-2401, ADR-0872).
///
/// A debug build panics instead, because an escape is a defect in the walk
/// that let the type through, and the gold suite is where it should surface.
/// `what` names the table, for that message.
pub fn ground<'db>(db: &'db dyn Db, ty: Type<'db>, what: &str) -> Type<'db> {
    debug_assert!(
        !ty.has_solver_state(db),
        "{what} holds solver state at the fixup boundary: {:?} (SPC-0570 invariant 2)",
        ty.kind(db)
    );
    if !ty.has_solver_state(db) {
        return ty;
    }
    vlie_ty_base::counters::record_escaped_solver_state();
    Type::new_error(db)
}


/// Conditional operands and switch results share their enclosing invocation
/// or lambda result context (JLS 15.25.3, 15.28.1). Keep nested calls open
/// until the target is available, even across a mixture of the two forms.
pub(super) fn add_poly_operands<'db>(
    body: &vlie_hir::Body<'db>,
    kotlin: bool,
    exprs: &mut FxHashSet<ExprId<'db>>,
) {
    let mut stack: Vec<_> = exprs.iter().copied().collect();
    while let Some(e) = stack.pop() {
        let mut add = |arm| {
            if exprs.insert(arm) {
                stack.push(arm);
            }
        };
        match &body.exprs[e] {
            vlie_hir::Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } => {
                add(*then_branch);
                add(*other);
            }
            vlie_hir::Expr::Match { arms, .. } if kotlin => {
                for arm in arms {
                    add(arm.body);
                }
            }
            vlie_hir::Expr::Match {
                arms,
                is_expression: true,
                ..
            } => {
                for result in switch_results(body, arms) {
                    add(result);
                }
            }
            vlie_hir::Expr::Try { body, catches, .. } if kotlin => {
                add(*body);
                for catch in catches {
                    add(catch.body);
                }
            }
            vlie_hir::Expr::Elvis { expr, fallback } if kotlin => {
                add(*expr);
                add(*fallback);
            }
            vlie_hir::Expr::Block { tail: Some(t), .. } if kotlin => {
                add(*t);
            }
            vlie_hir::Expr::Annotated { expr, .. } if kotlin => {
                add(*expr);
            }
            _ => {}
        }
    }
}

/// The result expressions of a switch expression's `arms` (JLS 15.28.1):
/// each arm's expression, and the value of each `yield` its block holds, out
/// of a nested switch expression, lambda or class body. An arm that throws
/// gives none.
pub fn switch_results<'db>(
    body: &vlie_hir::Body<'db>,
    arms: &[vlie_hir::MatchArm<'db>],
) -> Vec<ExprId<'db>> {
    use vlie_hir::{Expr, HirNode, each_child};
    let mut results = Vec::new();
    for arm in arms {
        match &body.exprs[arm.body] {
            Expr::Throw(_) => {}
            Expr::Yield { value } => results.push(*value),
            Expr::Block { .. } => {
                let mut work = vec![HirNode::Expr(arm.body)];
                while let Some(node) = work.pop() {
                    if let HirNode::Expr(e) = node {
                        match &body.exprs[e] {
                            Expr::Yield { value } => {
                                results.push(*value);
                                continue;
                            }
                            Expr::Lambda { .. }
                            | Expr::NewAnonymous { .. }
                            | Expr::Match {
                                is_expression: true,
                                ..
                            } => continue,
                            _ => {}
                        }
                    }
                    each_child(body, node, |c| work.push(c));
                }
            }
            _ => results.push(arm.body),
        }
    }
    results
}

/// A written Kotlin block, distinguished from synthetic blocks that lower
/// value expressions such as `when (val x = e) { ... }`.
fn is_written_kotlin_block<'db>(bwsm: &BodyWithSourceMap<'db>, body: ExprId<'db>) -> bool {
    bwsm.source_map
        .expr_source(body)
        .and_then(|p| p.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_BLOCK)
}

/// The result expressions of every lambda in the body, excluding returns
/// belonging to nested lambdas.
pub(super) fn lambda_result_expressions<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    kotlin: bool,
) -> FxHashSet<ExprId<'db>> {
    use vlie_hir::{Expr, HirNode, each_child};
    let body = &bwsm.body;
    let mut results = FxHashSet::default();
    for (lambda, e) in body.exprs.iter() {
        let Expr::Lambda {
            body: lambda_body, ..
        } = e
        else {
            continue;
        };
        if !matches!(body.exprs[*lambda_body], Expr::Block { .. }) {
            results.insert(*lambda_body);
            continue;
        }
        if kotlin
            && !(bwsm.is_function_expression(lambda) && is_written_kotlin_block(bwsm, *lambda_body))
        {
            let mut tail = *lambda_body;
            while let Expr::Block {
                tail: Some(next), ..
            } = body.exprs[tail]
            {
                tail = next;
            }
            results.insert(tail);
        }
        let mut work = vec![HirNode::Expr(*lambda_body)];
        while let Some(node) = work.pop() {
            if let HirNode::Expr(e) = node {
                match &body.exprs[e] {
                    Expr::Lambda { .. } => continue,
                    Expr::Return { value: Some(v), .. } => {
                        results.insert(*v);
                    }
                    _ => {}
                }
            }
            each_child(body, node, |c| work.push(c));
        }
    }
    results
}

/// Every expression of `body` whose value a Kotlin branching expression can
/// have: the last expression of a block, and the block itself.
pub(super) fn branch_result_expressions<'db>(body: &vlie_hir::Body<'db>) -> FxHashSet<ExprId<'db>> {
    use vlie_hir::Expr;
    let mut results = FxHashSet::default();
    let mut work: Vec<ExprId<'db>> = Vec::new();
    for (_, e) in body.exprs.iter() {
        match e {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => work.extend([*then_branch, *else_branch]),
            Expr::Match { arms, .. } => work.extend(arms.iter().map(|arm| arm.body)),
            Expr::Elvis { expr, fallback } => work.extend([*expr, *fallback]),
            Expr::Try { body, catches, .. } => {
                work.push(*body);
                work.extend(catches.iter().map(|catch| catch.body));
            }
            _ => {}
        }
    }
    while let Some(result) = work.pop() {
        results.insert(result);
        if let Expr::Block {
            tail: Some(inner), ..
        }
        | Expr::Annotated { expr: inner, .. } = &body.exprs[result]
        {
            work.push(*inner);
        }
    }
    results
}

/// A transparent wrapper carries the completion state of its result.
pub fn branch_result_is_postponed<'db>(
    body: &vlie_hir::Body<'db>,
    postponed: &FxHashSet<ExprId<'db>>,
    mut expr: ExprId<'db>,
) -> bool {
    use vlie_hir::Expr;
    loop {
        match body.exprs[expr] {
            Expr::Block {
                tail: Some(inner), ..
            }
            | Expr::Annotated { expr: inner, .. } => expr = inner,
            _ => return postponed.contains(&expr),
        }
    }
}

