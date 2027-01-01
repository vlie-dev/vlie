// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java source annotation resolution and mode-aware type enhancement for
//! Kotlin callers (JSpecify `@NullMarked`, JSR-305 `@ParametersAreNonnullByDefault`,
//! `@TypeQualifierNickname`, `@TypeQualifierDefault`, `@UnderMigration`, and
//! JetBrains `@Unmodifiable`/`@UnmodifiableView`).

use smol_str::SmolStr;
use vlie_common::{
    JavaAnnotationKind, JavaAnnotationReportLevel, JavaNullabilitySettings, is_jspecify_fqn,
};
use vlie_def::{Annotation, TypeRef};
use vlie_resolve::FileImportMap;
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;

pub(super) use super::source_scopes::collect_scope_defaults;
use super::source_scopes::resolve_java_annotation;
use super::{JavaTypeTarget, NullabilityDecision, apply_top_level_decisions};

/// Nullability or mutability fact resolved from one Java annotation.
#[derive(Clone, Debug)]
pub(super) struct ResolvedQualifier {
    /// None for mutability alone. Some(Unknown) overrides a default.
    pub(super) nullability: Option<Nullability>,
    pub(super) fqn: SmolStr,
    pub(super) kind: JavaAnnotationKind,
    pub(super) under_migration: Option<JavaAnnotationReportLevel>,
}

/// Active Java defaults after applying the enclosing scopes in order.
#[derive(Clone, Debug, Default)]
pub(super) struct ScopeDefaults {
    /// JSpecify `@NullMarked` (true) or `@NullUnmarked` (false), with FQN.
    pub(super) null_marked: Option<(bool, SmolStr)>,
    /// JSR-305 `@TypeQualifierDefault` / `@ParametersAreNonnullByDefault`
    /// default for parameters.
    pub(super) param_default: Option<ResolvedQualifier>,
    /// JSR-305 `@TypeQualifierDefault` default for method returns.
    pub(super) method_default: Option<ResolvedQualifier>,
    /// JSR-305 `@TypeQualifierDefault` default for fields.
    pub(super) field_default: Option<ResolvedQualifier>,
}

impl ScopeDefaults {
    fn for_target(&self, target: JavaTypeTarget) -> Option<&ResolvedQualifier> {
        match target {
            JavaTypeTarget::Parameter => self.param_default.as_ref(),
            JavaTypeTarget::MethodReturn => self.method_default.as_ref(),
            JavaTypeTarget::Field => self.field_default.as_ref(),
        }
    }
}

/// Shared context for enhancing a Java source member's types.
pub(super) struct SourceEnhanceEnv<'a, 'db> {
    pub(super) ctx: &'a InferenceContext<'db>,
    pub(super) owner_fim: &'a FileImportMap<'db>,
    pub(super) settings: &'a JavaNullabilitySettings,
    pub(super) defaults: &'a ScopeDefaults,
}

impl<'a, 'db> SourceEnhanceEnv<'a, 'db> {
    fn resolved(&self, ann: &Annotation) -> Option<ResolvedQualifier> {
        resolve_java_annotation(self.ctx.db, self.ctx.view, self.owner_fim, ann)
    }

    /// A Java parameter can carry its own qualifier defaults. In FIR,
    /// enhanceValueParameter merges these into the callable defaults for
    /// that parameter alone.
    pub(super) fn enhance_parameter(
        &self,
        ty: Type<'db>,
        type_ref: Option<&TypeRef>,
        annotations: &[Annotation],
    ) -> Type<'db> {
        let target = Some(JavaTypeTarget::Parameter);
        if annotations.is_empty() {
            return self.enhance_type(ty, type_ref, annotations, target);
        }
        let mut defaults = self.defaults.clone();
        super::source_scopes::apply_scope_annotations(
            self.ctx.db,
            self.ctx.view,
            self.owner_fim,
            annotations,
            &mut defaults,
        );
        SourceEnhanceEnv {
            defaults: &defaults,
            ..*self
        }
        .enhance_type(ty, type_ref, annotations, target)
    }

    pub(super) fn enhance_type(
        &self,
        ty: Type<'db>,
        type_ref: Option<&TypeRef>,
        decl_anns: &[Annotation],
        target: Option<JavaTypeTarget>,
    ) -> Type<'db> {
        let db = self.ctx.db;
        if matches!(
            ty.kind(db),
            TypeKind::Primitive(_) | TypeKind::Unit | TypeKind::Error | TypeKind::Never
        ) {
            return ty;
        }
        let (inner_ref, own_anns, element_forwarded_anns) =
            self.collect_position_annotations(type_ref, decl_anns);
        // Never weaken Java source JVM primitives (`int`, `boolean`, `void`, etc.)
        // after `canonicalize_type_in_view` mapped them to `kotlin.Int`/`kotlin.Unit`.
        if matches!(inner_ref, Some(TypeRef::Primitive(_))) {
            return ty;
        }

        let current = self.enhance_children(ty, inner_ref, &element_forwarded_anns);
        let (null_decision, mutability_decision) =
            self.resolve_position_decisions(current, &own_anns, target);

        // Reset any eagerly stamped simple-name nullability from `collector/types.rs`
        // back to flexible `Unknown`, then apply the resolved mode decision cleanly.
        let flex = current
            .without_warning_enhancement(db)
            .with_top_nullability(db, Nullability::Unknown);
        apply_top_level_decisions(self.ctx, flex, null_decision, mutability_decision)
    }

    /// Unwrap `TypeRef::Annotated` layers at `outward == 0` and split leading
    /// declaration annotations on Java arrays per JLS 9.7.4 (TYPE_USE JSpecify
    /// and JetBrains annotations forward to the element; declaration-only
    /// annotations stay on the array itself).
    fn collect_position_annotations<'r>(
        &self,
        type_ref: Option<&'r TypeRef>,
        decl_anns: &'r [Annotation],
    ) -> (Option<&'r TypeRef>, Vec<&'r Annotation>, Vec<Annotation>) {
        let mut own_anns: Vec<&'r Annotation> = Vec::new();
        let mut inner_ref = type_ref;
        while let Some(TypeRef::Annotated {
            annotations,
            outward,
            inner,
        }) = inner_ref
        {
            if *outward == 0 {
                own_anns.extend(annotations.iter());
            }
            inner_ref = Some(inner);
        }

        let is_array_ref = matches!(inner_ref, Some(TypeRef::Array { .. }));
        let mut element_forwarded_anns: Vec<Annotation> = Vec::new();
        if is_array_ref {
            for ann in decl_anns {
                if let Some(resolved) = self.resolved(ann) {
                    if is_jspecify_fqn(&resolved.fqn)
                        || resolved.fqn.starts_with("org.jetbrains.annotations.")
                    {
                        element_forwarded_anns.push(ann.clone());
                    } else {
                        own_anns.push(ann);
                    }
                }
            }
        } else {
            own_anns.extend(decl_anns.iter());
        }
        (inner_ref, own_anns, element_forwarded_anns)
    }

    /// Recursively enhance generic type arguments, enclosing types, and array
    /// element types.
    fn enhance_children(
        &self,
        ty: Type<'db>,
        inner_ref: Option<&TypeRef>,
        element_forwarded_anns: &[Annotation],
    ) -> Type<'db> {
        let db = self.ctx.db;
        match (ty.kind(db), inner_ref) {
            (
                TypeKind::Applied { base, args, outer },
                Some(TypeRef::Named {
                    qualifier,
                    type_args,
                    qualifier_args,
                    ..
                }),
            ) if (!args.is_empty() && args.len() == type_args.len()) || outer.is_some() => {
                let new_args: Box<[TypeArg<'db>]> =
                    if !args.is_empty() && args.len() == type_args.len() {
                        args.iter()
                            .zip(type_args.iter())
                            .map(|(arg, arg_ref)| {
                                let map_t = |t: Type<'db>, r: &TypeRef| {
                                    self.enhance_type(t, Some(r), &[], None)
                                };
                                match (arg, arg_ref.unannotated()) {
                                    (TypeArg::Invariant(t), _) => {
                                        TypeArg::Invariant(map_t(*t, arg_ref))
                                    }
                                    (
                                        TypeArg::Covariant(t),
                                        TypeRef::Wildcard {
                                            bound: Some((_, b)),
                                        },
                                    ) => TypeArg::Covariant(map_t(*t, b)),
                                    (TypeArg::Covariant(t), _) => {
                                        TypeArg::Covariant(map_t(*t, arg_ref))
                                    }
                                    (
                                        TypeArg::Contravariant(t),
                                        TypeRef::Wildcard {
                                            bound: Some((_, b)),
                                        },
                                    ) => TypeArg::Contravariant(map_t(*t, b)),
                                    (TypeArg::Contravariant(t), _) => {
                                        TypeArg::Contravariant(map_t(*t, arg_ref))
                                    }
                                    (TypeArg::Star, _) => TypeArg::Star,
                                }
                            })
                            .collect()
                    } else {
                        args.clone()
                    };
                let new_outer = outer.map(|outer_ty| {
                    let outer_ref = qualifier.split_last().map(|(outer_name, outer_qual)| {
                        let outer_type_args = if qualifier_args.len() == qualifier.len() {
                            qualifier_args.last().cloned().unwrap_or_default()
                        } else {
                            Box::default()
                        };
                        let outer_qual_args = if qualifier_args.len() == qualifier.len()
                            && qualifier_args.len() > 1
                        {
                            qualifier_args[..qualifier_args.len() - 1]
                                .to_vec()
                                .into_boxed_slice()
                        } else {
                            Box::default()
                        };
                        TypeRef::Named {
                            qualifier: outer_qual.to_vec().into_boxed_slice(),
                            name: outer_name.clone(),
                            type_args: outer_type_args,
                            qualifier_args: outer_qual_args,
                            nullable: Nullability::Unknown,
                        }
                    });
                    self.enhance_children(outer_ty, outer_ref.as_ref(), &[])
                });
                Type::new_with_warning(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args: new_args,
                        outer: new_outer,
                    },
                    ty.nullability(db),
                    ty.warning_enhancement(db),
                )
            }
            (TypeKind::Applied { base, args, outer }, Some(TypeRef::Array { element, .. }))
                if args.len() == 1 =>
            {
                let new_args: Box<[TypeArg<'db>]> = args
                    .iter()
                    .map(|arg| match arg {
                        TypeArg::Invariant(t) => TypeArg::Invariant(self.enhance_type(
                            *t,
                            Some(element),
                            element_forwarded_anns,
                            None,
                        )),
                        TypeArg::Covariant(t) => TypeArg::Covariant(self.enhance_type(
                            *t,
                            Some(element),
                            element_forwarded_anns,
                            None,
                        )),
                        other => other.clone(),
                    })
                    .collect();
                Type::new_with_warning(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args: new_args,
                        outer: *outer,
                    },
                    ty.nullability(db),
                    ty.warning_enhancement(db),
                )
            }
            (TypeKind::Flexible { lower, upper }, Some(TypeRef::Array { .. })) => {
                let lower = self.enhance_children(*lower, inner_ref, element_forwarded_anns);
                let upper = self.enhance_children(*upper, inner_ref, element_forwarded_anns);
                Type::new_with_warning(
                    db,
                    TypeKind::Flexible { lower, upper },
                    ty.nullability(db),
                    ty.warning_enhancement(db),
                )
            }
            (TypeKind::Array(elem), Some(TypeRef::Array { element, .. })) => {
                let new_elem =
                    self.enhance_type(*elem, Some(element), element_forwarded_anns, None);
                Type::new_with_warning(
                    db,
                    TypeKind::Array(new_elem),
                    ty.nullability(db),
                    ty.warning_enhancement(db),
                )
            }
            _ => ty,
        }
    }

    /// Resolve explicit annotations and scope defaults at the current position
    /// into `(null_decision, mutability_decision)`.
    fn resolve_position_decisions(
        &self,
        current: Type<'db>,
        own_anns: &[&Annotation],
        target: Option<JavaTypeTarget>,
    ) -> (
        Option<NullabilityDecision>,
        Option<JavaAnnotationReportLevel>,
    ) {
        let mut explicit: Option<ResolvedQualifier> = None;
        let mut mutability_fqn = None;
        for ann in own_anns {
            let Some(q) = self.resolved(ann) else {
                continue;
            };
            let Some(n) = q.nullability else {
                mutability_fqn = Some(q.fqn);
                continue;
            };
            // Concrete annotations take precedence over unspecified ones.
            // Nullable wins a conflict between concrete annotations.
            let replace = match explicit.as_ref().and_then(|prev| prev.nullability) {
                None | Some(Nullability::Unknown) => true,
                Some(Nullability::NotNull) => n == Nullability::Nullable,
                Some(Nullability::Nullable) => false,
            };
            if replace {
                explicit = Some(q);
            }
        }

        // Resolve precedence before interpreting Unknown as a flexible
        // type. It covers this position even in a NullMarked scope.
        let qualifier = explicit
            .as_ref()
            .or_else(|| target.and_then(|t| self.defaults.for_target(t)));
        let null_decision = if let Some(q) = qualifier {
            q.nullability
                .filter(|n| *n != Nullability::Unknown)
                .map(|n| {
                    let level = self
                        .settings
                        .report_level_for(&q.fqn, q.kind, q.under_migration);
                    NullabilityDecision {
                        nullability: n,
                        level,
                        definitely_non_null_type_param: true,
                    }
                })
        } else if let Some((true, ref fqn)) = self.defaults.null_marked {
            // Under `@NullMarked`, a concrete reference type is non-null, and
            // a bare type parameter is the variable itself (never `T & Any`),
            // as null as its argument is. Only a strict level makes that a
            // fact: a warning has nothing to say about the variable.
            let level =
                self.settings
                    .report_level_for(fqn, JavaAnnotationKind::JSpecifyDefault, None);
            let is_type_param = matches!(current.kind(self.ctx.db), TypeKind::TypeParam { .. });
            (!is_type_param || level == JavaAnnotationReportLevel::Strict).then_some(
                NullabilityDecision {
                    nullability: Nullability::NotNull,
                    level,
                    definitely_non_null_type_param: false,
                },
            )
        } else {
            None
        };

        let mutability_decision = mutability_fqn.as_deref().map(|fqn| {
            self.settings
                .report_level_for(fqn, JavaAnnotationKind::Mutability, None)
        });

        (null_decision, mutability_decision)
    }
}
