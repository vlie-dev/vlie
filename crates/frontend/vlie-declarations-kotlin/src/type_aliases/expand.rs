// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-tracked expansion of source and member Kotlin typealiases into
//! [`ExpandedAliasType`].

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_salsa::{Db, FileId, TypeId};
use vlie_type_model::Nullability;

use vlie_declaration_index::decl_queries::{ClassViewKey, enclosing_instance_class_in};
use vlie_item_tree::item_tree::{Name, TypeRef, WildcardBound};

use super::enclosing::{enclosing_from_qualifier, implicit_enclosing_type};
use super::expanded::{
    AliasError, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg, ExpansionBudget,
    MAX_ALIAS_EXPANSION_DEPTH,
};
use super::lookup::{ClassifierLookup, ClassifierScope, lookup_kotlin_classifier_with_path};
use super::{TypeAliasLoc, class_and_enclosing, expanded_alias_decl, type_alias_decl};

/// Tracked result of expanding a source or member typealias: the resolved DAG
/// plus its alias-chain hop depth so chains deeper than
/// [`MAX_ALIAS_EXPANSION_DEPTH`] terminate deterministically with
/// [`AliasError::LimitExceeded`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub(super) struct TrackedExpansion<'db> {
    pub(super) body: Arc<ExpandedAliasType<'db>>,
    pub(super) chain_depth: u16,
    /// Whether the alias is on a cycle itself, and doesn't only name an alias
    /// that is.
    pub(super) on_cycle: bool,
}

/// The resolved expansion of the source or member typealias `loc` in its
/// declaring file `declaring`.
///
/// Resolving the classifiers an alias names expands nested aliases on the way,
/// so an alias can reach itself directly or through a supertype, import, or
/// nested alias. Matching kotlinc, an alias on a cycle stands for no type
/// ([`AliasError::Recursive`]).
#[salsa::tracked(returns(ref), cycle_result = recursive_alias_expansion)]
pub(super) fn source_alias_expansion<'db>(
    db: &'db dyn Db,
    declaring: vlie_salsa::SourceFile,
    loc: TypeAliasLoc<'db>,
) -> TrackedExpansion<'db> {
    let file = declaring.file_id(db);
    let Some(alias) = type_alias_decl(db, file, loc) else {
        return TrackedExpansion {
            body: Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)),
            chain_depth: 0,
            on_cycle: false,
        };
    };
    let enclosing = match loc {
        TypeAliasLoc::Member { owner, .. } => class_and_enclosing(db, owner),
        TypeAliasLoc::Source { .. } | TypeAliasLoc::Library { .. } => Vec::new(),
    };
    let mut budget = ExpansionBudget::new();
    let mut max_chain_depth: u16 = 0;
    let mut scope = AliasScope {
        db,
        file,
        enclosing: &enclosing,
        params: &alias.type_params,
        app_memo: FxHashMap::default(),
    };
    let body = scope.expand_type(&alias.aliased, &mut budget, &mut max_chain_depth);

    if body.error_kind().is_none()
        && (usize::from(max_chain_depth) > MAX_ALIAS_EXPANSION_DEPTH || !body.within_bounds())
    {
        return TrackedExpansion {
            body: Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded)),
            chain_depth: MAX_ALIAS_EXPANSION_DEPTH as u16 + 1,
            on_cycle: false,
        };
    }
    TrackedExpansion {
        body,
        chain_depth: max_chain_depth,
        on_cycle: false,
    }
}

fn recursive_alias_expansion<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _declaring: vlie_salsa::SourceFile,
    _loc: TypeAliasLoc<'db>,
) -> TrackedExpansion<'db> {
    TrackedExpansion {
        body: Arc::new(ExpandedAliasType::Error(AliasError::Recursive)),
        chain_depth: 0,
        on_cycle: true,
    }
}

type AliasAppKey<'db> = (TypeAliasLoc<'db>, Arc<[ExpandedTypeArg<'db>]>, Nullability);

/// Where a source typealias's right-hand side resolves its names.
struct AliasScope<'a, 'db> {
    db: &'db dyn Db,
    file: FileId,
    /// The classes around the alias, innermost first.
    enclosing: &'a [TypeId<'db>],
    params: &'a [Name],
    /// Memo of repeated identical alias applications within one RHS expansion
    /// so generic doubling chains share one `Arc` DAG subgraph.
    app_memo: FxHashMap<AliasAppKey<'db>, (Arc<ExpandedAliasType<'db>>, u16)>,
}

impl<'db> AliasScope<'_, 'db> {
    /// Resolve and expand `ty` in this alias's declaring scope into an
    /// [`ExpandedAliasType`], preserving resolved class and enclosing
    /// identities, arguments, nullability, and remaining lexical parameters.
    fn expand_type(
        &mut self,
        ty: &TypeRef,
        budget: &mut ExpansionBudget,
        max_chain: &mut u16,
    ) -> Arc<ExpandedAliasType<'db>> {
        if !budget.allocate() {
            return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
        }
        match ty {
            TypeRef::Annotated { inner, .. } => self.expand_type(inner, budget, max_chain),
            TypeRef::Named { .. } => self.expand_named(ty, budget, max_chain),
            TypeRef::Array { element, nullable } => {
                let elem = self.expand_type(element, budget, max_chain);
                if elem.error_kind() == Some(AliasError::LimitExceeded) {
                    return elem;
                }
                Arc::new(ExpandedAliasType::Array {
                    element: elem,
                    nullable: *nullable,
                })
            }
            TypeRef::Primitive(p) => Arc::new(ExpandedAliasType::Primitive(*p)),
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend,
                nullable,
            } => {
                let Some(context) = self.expand_slice(context, budget, max_chain) else {
                    return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
                };
                let receiver = match receiver.as_deref() {
                    Some(r) => {
                        let expanded = self.expand_type(r, budget, max_chain);
                        if expanded.error_kind() == Some(AliasError::LimitExceeded) {
                            return expanded;
                        }
                        Some(expanded)
                    }
                    None => None,
                };
                let Some(params) = self.expand_slice(params, budget, max_chain) else {
                    return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
                };
                let ret = self.expand_type(ret, budget, max_chain);
                if ret.error_kind() == Some(AliasError::LimitExceeded) {
                    return ret;
                }
                Arc::new(ExpandedAliasType::Function(Arc::new(
                    ExpandedFunctionType {
                        context,
                        receiver,
                        params,
                        ret,
                        suspend: *suspend,
                        nullable: *nullable,
                    },
                )))
            }
            TypeRef::DefinitelyNonNull(inner) => {
                let inner = self.expand_type(inner, budget, max_chain);
                if inner.error_kind() == Some(AliasError::LimitExceeded) {
                    return inner;
                }
                Arc::new(ExpandedAliasType::DefinitelyNonNull(inner))
            }
            TypeRef::Intersection(parts) => {
                let Some(parts) = self.expand_slice(parts, budget, max_chain) else {
                    return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
                };
                Arc::new(ExpandedAliasType::Intersection(parts))
            }
            TypeRef::TypeVariable { name, nullable } => {
                if let Some(index) = self.params.iter().position(|p| p == name) {
                    Arc::new(ExpandedAliasType::AliasParam {
                        index: index as u16,
                        name: name.clone(),
                        nullable: *nullable,
                    })
                } else {
                    Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
                }
            }
            TypeRef::Wildcard { .. } | TypeRef::Error => {
                Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
            }
        }
    }

    fn expand_named(
        &mut self,
        written: &TypeRef,
        budget: &mut ExpansionBudget,
        max_chain: &mut u16,
    ) -> Arc<ExpandedAliasType<'db>> {
        let TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable,
        } = written
        else {
            return Arc::new(ExpandedAliasType::Error(AliasError::Unresolved));
        };
        let nullable = *nullable;
        let scope = ClassifierScope {
            file: self.file,
            enclosing: self.enclosing,
            type_params: self.params,
            header: None,
            // Nested aliases are static: they see enclosing classifiers but
            // do not capture enclosing class type parameters.
            type_parameters: vlie_declaration_index::TypeParameterScope::Hidden,
        };
        let resolved = lookup_kotlin_classifier_with_path(self.db, scope, qualifier, name);
        match resolved.lookup {
            ClassifierLookup::LexicalTypeParam { index } => {
                Arc::new(ExpandedAliasType::AliasParam {
                    index,
                    name: name.clone(),
                    nullable,
                })
            }
            ClassifierLookup::EnclosingTypeParam { owner, index } => {
                Arc::new(ExpandedAliasType::EnclosingTypeParam {
                    owner,
                    index,
                    name: name.clone(),
                    nullable,
                })
            }
            ClassifierLookup::Alias(alias) => {
                if !budget.enter_depth() {
                    return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
                }
                let args = self.expand_args(type_args, budget, max_chain);
                let result = match args {
                    Some(args) => {
                        let key = (alias, Arc::clone(&args), nullable);
                        if let Some((cached, cached_depth)) = self.app_memo.get(&key) {
                            if *cached_depth > *max_chain {
                                *max_chain = *cached_depth;
                            }
                            Arc::clone(cached)
                        } else {
                            let (body, child_depth) = match alias {
                                TypeAliasLoc::Source { file, .. } => {
                                    self.db.lookup_file(file).map(|sf| {
                                        let tracked = source_alias_expansion(self.db, sf, alias);
                                        (Arc::clone(&tracked.body), tracked.chain_depth)
                                    })
                                }
                                TypeAliasLoc::Member { owner, .. } => match owner.origin(self.db) {
                                    vlie_salsa::DeclOrigin::Source(file) => {
                                        self.db.lookup_file(file).map(|sf| {
                                            let tracked =
                                                source_alias_expansion(self.db, sf, alias);
                                            (Arc::clone(&tracked.body), tracked.chain_depth)
                                        })
                                    }
                                    _ => None,
                                },
                                TypeAliasLoc::Library { .. } => {
                                    expanded_alias_decl(self.db, self.file, alias)
                                        .map(|decl| (decl.body, 0))
                                }
                            }
                            .unwrap_or_else(|| {
                                (
                                    Arc::new(ExpandedAliasType::Error(AliasError::Unresolved)),
                                    0,
                                )
                            });
                            let next_depth = child_depth.saturating_add(1);
                            if next_depth > *max_chain {
                                *max_chain = next_depth;
                            }
                            let substituted = if usize::from(next_depth) > MAX_ALIAS_EXPANSION_DEPTH
                            {
                                Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded))
                            } else if let Some(err) = body.error_kind() {
                                Arc::new(ExpandedAliasType::Error(err))
                            } else {
                                body.substitute_with_budget(&args, nullable, budget)
                            };
                            if substituted.error_kind() != Some(AliasError::LimitExceeded) {
                                self.app_memo
                                    .insert(key, (Arc::clone(&substituted), next_depth));
                            }
                            substituted
                        }
                    }
                    None => Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded)),
                };
                budget.leave_depth();
                result
            }
            ClassifierLookup::Class {
                type_id,
                via_enclosing,
            } => {
                let Some(args) = self.expand_args(type_args, budget, max_chain) else {
                    return Arc::new(ExpandedAliasType::Error(AliasError::LimitExceeded));
                };
                let view = ClassViewKey::of_file(self.db, self.file);
                let outer = if let Some(enclosing_owner) =
                    enclosing_instance_class_in(self.db, view, type_id)
                {
                    if !resolved.qualifier_classes.is_empty() {
                        match self.build_qualifier_type(
                            view,
                            &resolved.qualifier_classes,
                            resolved.head_via_enclosing,
                            qualifier_args,
                            budget,
                            max_chain,
                        ) {
                            Ok(qual_expanded) => match enclosing_from_qualifier(
                                self.db,
                                view,
                                &qual_expanded,
                                enclosing_owner,
                                budget,
                            ) {
                                Ok(outer) => outer,
                                Err(err) => return Arc::new(ExpandedAliasType::Error(err)),
                            },
                            Err(err) => return Arc::new(ExpandedAliasType::Error(err)),
                        }
                    } else if qualifier.is_empty() {
                        let start = via_enclosing
                            .or_else(|| self.enclosing.first().copied())
                            .unwrap_or(enclosing_owner);
                        match implicit_enclosing_type(
                            self.db,
                            view,
                            start,
                            enclosing_owner,
                            self.enclosing,
                            budget,
                        ) {
                            Ok(outer) => outer,
                            Err(err) => return Arc::new(ExpandedAliasType::Error(err)),
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                Arc::new(ExpandedAliasType::Class {
                    type_id,
                    args,
                    outer,
                    nullable,
                })
            }
            ClassifierLookup::Ambiguous | ClassifierLookup::Unresolved => {
                Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
            }
        }
    }

    /// Build the [`ExpandedAliasType`] for the exact qualifier class chain
    /// selected by [`lookup_kotlin_classifier_with_path`], attaching each
    /// segment's `qualifier_args` without re-resolving qualifier names.
    fn build_qualifier_type(
        &mut self,
        view: ClassViewKey<'db>,
        chain: &[(usize, TypeId<'db>)],
        head_via_enclosing: Option<TypeId<'db>>,
        qualifier_args: &[Box<[TypeRef]>],
        budget: &mut ExpansionBudget,
        max_chain: &mut u16,
    ) -> Result<Arc<ExpandedAliasType<'db>>, AliasError> {
        let mut current: Option<Arc<ExpandedAliasType<'db>>> = None;
        for (pos, &(seg_idx, seg_tid)) in chain.iter().enumerate() {
            if !budget.allocate() {
                return Err(AliasError::LimitExceeded);
            }
            let seg_arg_refs = qualifier_args
                .get(seg_idx)
                .map(|slice| slice.as_ref())
                .unwrap_or(&[]);
            let Some(args) = self.expand_args(seg_arg_refs, budget, max_chain) else {
                return Err(AliasError::LimitExceeded);
            };
            let outer = match enclosing_instance_class_in(self.db, view, seg_tid) {
                Some(seg_owner) => {
                    if let Some(prev) = current.as_ref() {
                        enclosing_from_qualifier(self.db, view, prev, seg_owner, budget)?
                    } else if pos == 0 {
                        let start = head_via_enclosing
                            .or_else(|| self.enclosing.first().copied())
                            .unwrap_or(seg_owner);
                        implicit_enclosing_type(
                            self.db,
                            view,
                            start,
                            seg_owner,
                            self.enclosing,
                            budget,
                        )?
                    } else {
                        None
                    }
                }
                None => None,
            };
            current = Some(Arc::new(ExpandedAliasType::Class {
                type_id: seg_tid,
                args,
                outer,
                nullable: Nullability::NotNull,
            }));
        }
        current.ok_or(AliasError::Unresolved)
    }

    fn expand_slice(
        &mut self,
        types: &[TypeRef],
        budget: &mut ExpansionBudget,
        max_chain: &mut u16,
    ) -> Option<Arc<[Arc<ExpandedAliasType<'db>>]>> {
        let mut out = Vec::with_capacity(types.len());
        for ty in types {
            let expanded = self.expand_type(ty, budget, max_chain);
            if expanded.error_kind() == Some(AliasError::LimitExceeded) {
                return None;
            }
            out.push(expanded);
        }
        Some(Arc::from(out))
    }

    fn expand_args(
        &mut self,
        args: &[TypeRef],
        budget: &mut ExpansionBudget,
        max_chain: &mut u16,
    ) -> Option<Arc<[ExpandedTypeArg<'db>]>> {
        let mut out = Vec::with_capacity(args.len());
        for arg in args {
            let mapped = match arg.unannotated() {
                TypeRef::Wildcard { bound: None } => ExpandedTypeArg::Star,
                TypeRef::Wildcard {
                    bound: Some((WildcardBound::Extends, inner)),
                } => {
                    let expanded = self.expand_type(inner, budget, max_chain);
                    if expanded.error_kind() == Some(AliasError::LimitExceeded) {
                        return None;
                    }
                    ExpandedTypeArg::Covariant(expanded)
                }
                TypeRef::Wildcard {
                    bound: Some((WildcardBound::Super, inner)),
                } => {
                    let expanded = self.expand_type(inner, budget, max_chain);
                    if expanded.error_kind() == Some(AliasError::LimitExceeded) {
                        return None;
                    }
                    ExpandedTypeArg::Contravariant(expanded)
                }
                _ => {
                    let expanded = self.expand_type(arg, budget, max_chain);
                    if expanded.error_kind() == Some(AliasError::LimitExceeded) {
                        return None;
                    }
                    ExpandedTypeArg::Invariant(expanded)
                }
            };
            out.push(mapped);
        }
        Some(Arc::from(out))
    }
}

/// Match written top-level signatures using the same scoped classifier and
/// alias expansion as alias right-hand sides. Compare class identities in
/// the actual's view after each type has resolved in its declaring file.
pub(crate) fn top_level_callable_matches(
    db: &dyn Db,
    actual: &vlie_item_tree::expect_actual::ExpectActualDecl,
    expected: &vlie_item_tree::expect_actual::ExpectActualDecl,
) -> bool {
    if actual.type_parameters() != expected.type_parameters() {
        return false;
    }
    let mut actual_scope = AliasScope {
        db,
        file: actual.file,
        enclosing: &[],
        params: actual.type_parameters(),
        app_memo: FxHashMap::default(),
    };
    let mut expected_scope = AliasScope {
        db,
        file: expected.file,
        enclosing: &[],
        params: expected.type_parameters(),
        app_memo: FxHashMap::default(),
    };
    let view = ClassViewKey::of_file(db, actual.file);
    actual.fulfills_with(expected, |a, b| {
        let a = actual_scope.expand_type(a, &mut ExpansionBudget::new(), &mut 0);
        let b = expected_scope.expand_type(b, &mut ExpansionBudget::new(), &mut 0);
        a.within_bounds() && b.within_bounds() && a.equivalent_in_view(db, view, &b)
    })
}
