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
    AliasError, ExpandedAliasType, ExpandedFunctionType, ExpandedTypeArg, Expansion,
    ExpansionBudget, MAX_ALIAS_EXPANSION_DEPTH,
};
use super::lookup::{ClassifierLookup, ClassifierScope, lookup_kotlin_classifier_with_path};
use super::subst::subst_dag;
use super::{TypeAliasLoc, class_and_enclosing, expanded_alias_decl, source_alias_item};

/// Tracked result of expanding a source or member typealias: the resolved DAG
/// plus its alias-chain hop depth so chains deeper than
/// [`MAX_ALIAS_EXPANSION_DEPTH`] terminate deterministically with
/// [`AliasError::LimitExceeded`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub(super) struct TrackedExpansion<'db> {
    pub(super) body: Arc<ExpandedAliasType<'db>>,
    /// How many aliases the longest chain below this one goes through.
    chain_depth: usize,
    /// Whether the alias is on a cycle itself, and doesn't only name an alias
    /// that is.
    pub(super) on_cycle: bool,
}

impl TrackedExpansion<'_> {
    fn failed(error: AliasError) -> Self {
        Self {
            body: Arc::new(ExpandedAliasType::Error(error)),
            chain_depth: 0,
            on_cycle: error == AliasError::Recursive,
        }
    }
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
    let Some((_, alias)) = source_alias_item(db, loc) else {
        return TrackedExpansion::failed(AliasError::Unresolved);
    };
    let enclosing = match loc {
        TypeAliasLoc::Member { owner, .. } => class_and_enclosing(db, owner),
        TypeAliasLoc::Source { .. } | TypeAliasLoc::Library { .. } => Vec::new(),
    };
    let params: Vec<Name> = alias.type_params.iter().map(|p| p.name.clone()).collect();
    let mut scope = AliasScope {
        db,
        file: declaring.file_id(db),
        enclosing: &enclosing,
        params: &params,
        budget: ExpansionBudget::new(),
        chain_depth: 0,
        applications: FxHashMap::default(),
    };
    match scope.expand_type(&alias.aliased_type) {
        Ok(body) if body.within_bounds() => TrackedExpansion {
            body,
            chain_depth: scope.chain_depth,
            on_cycle: false,
        },
        _ => TrackedExpansion::failed(AliasError::LimitExceeded),
    }
}

fn recursive_alias_expansion<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _declaring: vlie_salsa::SourceFile,
    _loc: TypeAliasLoc<'db>,
) -> TrackedExpansion<'db> {
    TrackedExpansion::failed(AliasError::Recursive)
}

type AliasAppKey<'db> = (TypeAliasLoc<'db>, Arc<[ExpandedTypeArg<'db>]>, Nullability);

/// Where a source typealias's right-hand side resolves its names, and how far
/// its expansion went.
struct AliasScope<'a, 'db> {
    db: &'db dyn Db,
    file: FileId,
    /// The classes around the alias, innermost first.
    enclosing: &'a [TypeId<'db>],
    params: &'a [Name],
    budget: ExpansionBudget,
    /// How many aliases the longest chain so far goes through.
    chain_depth: usize,
    /// Memo of repeated identical alias applications within one RHS expansion
    /// so generic doubling chains share one `Arc` DAG subgraph.
    applications: FxHashMap<AliasAppKey<'db>, Arc<ExpandedAliasType<'db>>>,
}

impl<'db> AliasScope<'_, 'db> {
    /// Resolve and expand `ty` in this alias's declaring scope into an
    /// [`ExpandedAliasType`], preserving resolved class and enclosing
    /// identities, arguments, nullability, and remaining lexical parameters.
    fn expand_type(&mut self, ty: &TypeRef) -> Expansion<'db> {
        if !self.budget.allocate() {
            return Err(AliasError::LimitExceeded);
        }
        Ok(match ty {
            TypeRef::Annotated { inner, .. } => self.expand_type(inner)?,
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                nullable,
            } => self.expand_named(qualifier, name, type_args, qualifier_args, *nullable)?,
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend,
                nullable,
            } => Arc::new(ExpandedAliasType::Function(Arc::new(
                ExpandedFunctionType {
                    context: self.expand_slice(context)?,
                    receiver: receiver
                        .as_deref()
                        .map(|receiver| self.expand_type(receiver))
                        .transpose()?,
                    params: self.expand_slice(params)?,
                    ret: self.expand_type(ret)?,
                    suspend: *suspend,
                    nullable: *nullable,
                },
            ))),
            TypeRef::DefinitelyNonNull(inner) => Arc::new(ExpandedAliasType::DefinitelyNonNull(
                self.expand_type(inner)?,
            )),
            // The other forms are Java's or a class file's. Kotlin source
            // writes each of their types as one of the forms above.
            TypeRef::Array { .. }
            | TypeRef::Primitive(_)
            | TypeRef::Intersection(_)
            | TypeRef::TypeVariable { .. }
            | TypeRef::Wildcard { .. }
            | TypeRef::Error => unresolved(),
        })
    }

    fn expand_named(
        &mut self,
        qualifier: &[Name],
        name: &Name,
        type_args: &[TypeRef],
        qualifier_args: &[Box<[TypeRef]>],
        nullable: Nullability,
    ) -> Expansion<'db> {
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
                Ok(Arc::new(ExpandedAliasType::AliasParam {
                    index,
                    name: name.clone(),
                    nullable,
                }))
            }
            ClassifierLookup::Alias(alias) => {
                if !self.budget.enter_depth() {
                    return Err(AliasError::LimitExceeded);
                }
                let args = self.expand_args(type_args)?;
                let applied = self.expand_application(alias, args, nullable)?;
                self.budget.leave_depth();
                Ok(applied)
            }
            ClassifierLookup::Class {
                type_id,
                via_enclosing,
            } => {
                let args = self.expand_args(type_args)?;
                let view = ClassViewKey::of_file(self.db, self.file);
                let outer = match enclosing_instance_class_in(self.db, view, type_id) {
                    None => None,
                    Some(owner) if resolved.qualifier_classes.is_empty() => {
                        self.implicit_outer(view, via_enclosing, owner)?
                    }
                    Some(owner) => {
                        let qualifier = self.qualifier_type(
                            view,
                            &resolved.qualifier_classes,
                            resolved.head_via_enclosing,
                            qualifier_args,
                        )?;
                        enclosing_from_qualifier(
                            self.db,
                            view,
                            &qualifier,
                            owner,
                            &mut self.budget,
                        )?
                    }
                };
                Ok(Arc::new(ExpandedAliasType::Class {
                    type_id,
                    args,
                    outer,
                    nullable,
                }))
            }
            ClassifierLookup::EnclosingTypeParam { .. }
            | ClassifierLookup::Ambiguous
            | ClassifierLookup::Unresolved => Ok(unresolved()),
        }
    }

    /// The expansion of `alias` applied to `args`.
    fn expand_application(
        &mut self,
        alias: TypeAliasLoc<'db>,
        args: Arc<[ExpandedTypeArg<'db>]>,
        nullable: Nullability,
    ) -> Expansion<'db> {
        let key = (alias, args, nullable);
        if let Some(applied) = self.applications.get(&key) {
            return Ok(Arc::clone(applied));
        }
        let source = source_alias_item(self.db, alias);
        let (body, depth) = match source.and_then(|(file, _)| self.db.lookup_file(file)) {
            Some(declaring) => {
                let tracked = source_alias_expansion(self.db, declaring, alias);
                (Arc::clone(&tracked.body), tracked.chain_depth + 1)
            }
            None => {
                let declared = expanded_alias_decl(self.db, self.file, alias);
                (declared.map_or_else(unresolved, |decl| decl.body), 1)
            }
        };
        if depth > MAX_ALIAS_EXPANSION_DEPTH {
            return Err(AliasError::LimitExceeded);
        }
        let body = body.or_halt()?;
        let applied = if body.error_kind().is_some() {
            body
        } else {
            subst_dag(
                self.db,
                self.file,
                &body,
                &key.1,
                nullable,
                &mut self.budget,
            )?
        };
        self.chain_depth = self.chain_depth.max(depth);
        self.applications.insert(key, Arc::clone(&applied));
        Ok(applied)
    }

    /// The enclosing type of an inner class of `owner` that is named without
    /// it, from the class around the alias that has it in scope.
    fn implicit_outer(
        &mut self,
        view: ClassViewKey<'db>,
        via_enclosing: Option<TypeId<'db>>,
        owner: TypeId<'db>,
    ) -> Result<Option<Arc<ExpandedAliasType<'db>>>, AliasError> {
        implicit_enclosing_type(
            self.db,
            view,
            via_enclosing.unwrap_or(owner),
            owner,
            self.enclosing,
            &mut self.budget,
        )
    }

    /// Build the [`ExpandedAliasType`] for the exact qualifier class chain
    /// selected by [`lookup_kotlin_classifier_with_path`], attaching each
    /// segment's `qualifier_args` without re-resolving qualifier names.
    fn qualifier_type(
        &mut self,
        view: ClassViewKey<'db>,
        chain: &[(usize, TypeId<'db>)],
        head_via_enclosing: Option<TypeId<'db>>,
        qualifier_args: &[Box<[TypeRef]>],
    ) -> Expansion<'db> {
        let mut current: Option<Arc<ExpandedAliasType<'db>>> = None;
        for &(segment, type_id) in chain {
            if !self.budget.allocate() {
                return Err(AliasError::LimitExceeded);
            }
            let args = qualifier_args.get(segment).map_or(&[][..], |args| args);
            let args = self.expand_args(args)?;
            let outer = match (
                enclosing_instance_class_in(self.db, view, type_id),
                &current,
            ) {
                (None, _) => None,
                (Some(owner), None) => self.implicit_outer(view, head_via_enclosing, owner)?,
                (Some(owner), Some(outer)) => {
                    enclosing_from_qualifier(self.db, view, outer, owner, &mut self.budget)?
                }
            };
            current = Some(Arc::new(ExpandedAliasType::Class {
                type_id,
                args,
                outer,
                nullable: Nullability::NotNull,
            }));
        }
        Ok(current.unwrap_or_else(unresolved))
    }

    fn expand_slice(
        &mut self,
        types: &[TypeRef],
    ) -> Result<Arc<[Arc<ExpandedAliasType<'db>>]>, AliasError> {
        types.iter().map(|ty| self.expand_type(ty)).collect()
    }

    fn expand_args(&mut self, args: &[TypeRef]) -> Result<Arc<[ExpandedTypeArg<'db>]>, AliasError> {
        args.iter()
            .map(|arg| {
                Ok(match arg.unannotated() {
                    TypeRef::Wildcard { bound: None } => ExpandedTypeArg::Star,
                    TypeRef::Wildcard {
                        bound: Some((WildcardBound::Extends, inner)),
                    } => ExpandedTypeArg::Covariant(self.expand_type(inner)?),
                    TypeRef::Wildcard {
                        bound: Some((WildcardBound::Super, inner)),
                    } => ExpandedTypeArg::Contravariant(self.expand_type(inner)?),
                    written => ExpandedTypeArg::Invariant(self.expand_type(written)?),
                })
            })
            .collect()
    }
}

fn unresolved<'db>() -> Arc<ExpandedAliasType<'db>> {
    Arc::new(ExpandedAliasType::Error(AliasError::Unresolved))
}
