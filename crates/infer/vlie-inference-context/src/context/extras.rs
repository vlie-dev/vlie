// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rare tables of an inference result, each filled from the walk's own.
//!
//! A method takes what it publishes out of the context. A table that the
//! lowering facts read as well stays until they are extracted.

use std::mem::take;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{
    CapturedIt, DefId, DefKind, Expr, InferenceExtras, LambdaReceiverEntry, Narrowing,
    ParameterlessLambda, SolvedTypeArgs, SparseKey, SparseMap, SparseSet,
};
use vlie_type_model::{Type, TypeKind};

use super::InferenceContext;
use super::definitions::Definitions;
use super::fixup::{selected, slot};
use super::publication::{Publication, in_class_order};

/// The entries of `map` in the order of their keys.
pub(super) fn sorted_map<K: SparseKey, V>(map: FxHashMap<K, V>) -> SparseMap<K, V> {
    SparseMap::from_entries(map.into_iter().collect())
}

/// The keys of `set` in their order.
pub(super) fn sorted_set<K: SparseKey>(set: FxHashSet<K>) -> SparseSet<K> {
    SparseSet::from_keys(set.into_iter().collect())
}

impl<'db> InferenceContext<'db> {
    /// The members that references, creations and operators call, and the
    /// other names the walk resolved.
    pub(super) fn publish_members(
        &mut self,
        definitions: &mut Definitions<'db>,
        extras: &mut InferenceExtras<'db>,
    ) {
        extras.method_ref_resolutions = definitions.members_by_expr(
            selected(self.in_progress.method_ref_resolutions.iter()),
            DefKind::Function,
        );
        extras.constructor_resolutions = definitions.members_by_expr(
            take(&mut self.in_progress.constructor_resolutions).into_iter(),
            DefKind::Constructor,
        );
        extras.delegated_constructors = definitions.members_by_expr(
            take(&mut self.in_progress.delegated_constructors).into_iter(),
            DefKind::Constructor,
        );
        extras.update_setters = definitions.members_by_expr(
            take(&mut self.update_setters).into_iter(),
            DefKind::Function,
        );
        let mut operators: Vec<_> = take(&mut self.operator_resolutions)
            .into_iter()
            .chain(take(&mut self.invoked_operators))
            .chain(
                take(&mut self.delegate_operators)
                    .into_iter()
                    .flat_map(|(id, functions)| functions.into_iter().map(move |f| (id, f))),
            )
            .map(|(id, function)| (id, definitions.member(function, DefKind::Function)))
            .collect();
        // Stable, so the functions of one expression keep the order above.
        operators.sort_by_key(|(id, _)| id.into_raw());
        extras.operator_resolutions = operators.into_boxed_slice();
        extras.call_candidates = SparseMap::from_entries(
            take(&mut self.in_progress.call_candidates)
                .into_iter()
                .map(|(call, names)| (call, definitions.candidates(&names)))
                .filter(|(_, candidates)| !candidates.is_empty())
                .collect(),
        );
        extras.value_callees = SparseMap::from_entries(
            take(&mut self.value_callees)
                .into_iter()
                .map(|(call, (body_owner, binding))| {
                    let local = DefKind::Local {
                        body_owner,
                        binding,
                    };
                    (call, DefId::new(local))
                })
                .collect(),
        );
        extras.type_names = sorted_map(take(&mut self.in_progress.type_names));
        extras.self_recursive_calls = sorted_set(take(&mut self.in_progress.self_recursive_calls));
        extras.schema_sources = sorted_map(take(&mut self.in_progress.schema_sources));
        extras.compound_assign_operators = sorted_map(take(&mut self.compound_assign_operators));
        extras.java_property_calls = sorted_set(take(&mut self.java_property_calls));
        extras.implicit_returns_read =
            crate::utils::sorted_functions(self.implicit_returns_read.take().into_iter().collect());
        extras.implicit_return_calls = sorted_map(take(&mut self.implicit_return_calls));
    }

    /// The types of calls, written types, patterns and anonymous classes.
    pub(super) fn publish_types(
        &mut self,
        publication: &Publication<'_, 'db>,
        extras: &mut InferenceExtras<'db>,
    ) {
        extras.method_type_args = SparseMap::from_entries(
            take(&mut self.in_progress.method_type_args)
                .into_iter()
                .map(|(call, (owner, args))| {
                    let args = args
                        .into_iter()
                        .map(|ty| publication.ground(ty, "a method type argument"))
                        .collect();
                    (call, SolvedTypeArgs { owner, args })
                })
                .collect(),
        );
        extras.dispatch_receiver_types = publication.ground_map(
            take(&mut self.in_progress.dispatch_receiver_types),
            "a dispatch receiver",
        );
        extras.record_component_types = publication.ground_map(
            take(&mut self.record_component_types),
            "a record component type",
        );
        extras.anonymous_supertypes = publication.ground_map(
            take(&mut self.in_progress.anonymous_supertypes),
            "an anonymous class supertype",
        );
        let mut written: Vec<_> = take(&mut self.in_progress.type_ref_resolutions)
            .into_iter()
            .map(|(source, ty)| (source, publication.ground(ty, "a type reference")))
            .collect();
        written.sort_by_key(|(source, _)| source.sort_key());
        extras.type_ref_resolutions = written.into_boxed_slice();
        extras.anonymous_creation_throws =
            sorted_map(take(&mut self.in_progress.anonymous_creation_throws));
        extras.final_bindings = sorted_set(take(&mut self.final_bindings));
    }

    /// What a function literal takes and how it runs.
    pub(super) fn publish_lambdas(
        &mut self,
        publication: &Publication<'_, 'db>,
        expr_types: &[Option<Type<'db>>],
        extras: &mut InferenceExtras<'db>,
    ) {
        let db = self.db;
        extras.lambda_receivers = SparseMap::from_entries(
            self.lambda_receiver_scopes
                .iter()
                .filter_map(|(scope, literal)| {
                    let ty = publication.decided(literal.ty)?;
                    let label = match self.bwsm.body.exprs[literal.lambda] {
                        Expr::Lambda {
                            label: Some(written),
                            ..
                        } => Some(self.bwsm.body.labels[written].name.clone()),
                        _ => self.implicit_lambda_labels.get(&literal.lambda).cloned(),
                    };
                    Some((*scope, LambdaReceiverEntry { ty, label }))
                })
                .collect(),
        );
        extras.converted_lambda_params = SparseMap::from_entries(
            take(&mut self.implicit_its)
                .into_iter()
                .filter_map(|(lambda, it)| {
                    let it = it.filter(|it| it.lambda == ParameterlessLambda::Own(lambda))?;
                    let ty = it.ty?;
                    // A function type says what its parameter is.
                    let function = expr_types[slot(lambda)]
                        .is_some_and(|ty| matches!(ty.kind(db), TypeKind::Function { .. }));
                    (!function).then(|| {
                        (
                            lambda,
                            publication.ground(ty, "an implicit lambda parameter"),
                        )
                    })
                })
                .collect(),
        );
        extras.serializable_functions = sorted_set(take(&mut self.serializable_functions));
        extras.lambda_invocations = SparseMap::from_entries(
            self.in_place_closures
                .iter()
                .map(|&lambda| (lambda, self.in_place_lambdas.get(&lambda).copied()))
                .collect(),
        );
        extras.capture_value_types = self.captured_mutable_locals.value_types();
        extras.has_capture_candidates = !self.captured_mutable_locals.is_empty();
        if extras.has_capture_candidates {
            extras.capture_in_place_closures = sorted_set(take(&mut self.in_place_closures));
        }
    }

    /// The facts in force where the body declares a class or reads the
    /// subject of a `when`.
    pub(super) fn publish_class_facts(
        &mut self,
        publication: &Publication<'_, 'db>,
        extras: &mut InferenceExtras<'db>,
    ) {
        let facts = take(&mut self.class_facts)
            .into_iter()
            .map(|(class, facts)| (class, publication.facts(facts)))
            .collect();
        extras.class_facts = in_class_order(facts);
        extras.class_aliases = in_class_order(take(&mut self.class_aliases).into_iter().collect());
        let params = take(&mut self.class_implicit_params)
            .into_iter()
            .map(|(class, mut params)| {
                params.read = publication.implicit_param(params.read);
                for candidate in &mut params.calls {
                    if let CapturedIt::Parameter { param, .. } = candidate {
                        *param = publication.implicit_param(*param);
                    }
                }
                (class, params)
            })
            .collect();
        extras.class_implicit_params = in_class_order(params);
        extras.ruled_out = SparseMap::from_entries(
            take(&mut self.ruled_out)
                .into_iter()
                .map(|(when, facts)| {
                    let facts: Box<[Narrowing<'db>]> = facts
                        .into_vec()
                        .into_iter()
                        .filter_map(|fact| publication.narrowing(fact))
                        .collect();
                    (when, facts)
                })
                .filter(|(_, facts)| !facts.is_empty())
                .collect(),
        );
    }
}
