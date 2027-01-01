// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java source annotation resolution and mode-aware type enhancement for
//! Kotlin callers (JSpecify `@NullMarked`, JSR-305 `@ParametersAreNonnullByDefault`,
//! `@TypeQualifierNickname`, `@TypeQualifierDefault`, `@UnderMigration`, and
//! JetBrains `@Unmodifiable`/`@UnmodifiableView`).

use vlie_core::{JavaNullabilitySettings, JavaQualifier, JavaScopeDefaults, JavaTypePosition};
use vlie_item_tree::{Annotation, TypeRef};
use vlie_name_resolution::FileImportMap;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use super::NullabilityScope;

use super::inherited::Flexibility;
pub(super) use super::source_scopes::collect_scope_defaults;
use super::source_scopes::{is_type_use_annotation, resolve_java_annotation};
use super::{Enhanced, Qualifiers, VariableBounds, flexibility_inside};

/// Shared context for enhancing a Java source member's types.
pub(super) struct SourceEnhanceEnv<'a, 'db> {
    pub(super) ctx: NullabilityScope<'a, 'db>,
    pub(super) owner_fim: &'a FileImportMap<'db>,
    pub(super) settings: &'a JavaNullabilitySettings,
    pub(super) defaults: &'a JavaScopeDefaults,
}

impl<'a, 'db> SourceEnhanceEnv<'a, 'db> {
    fn resolved(&self, ann: &Annotation) -> Option<Qualifiers> {
        resolve_java_annotation(
            self.ctx.db,
            self.ctx.view,
            self.owner_fim,
            ann,
            self.settings,
        )
    }

    /// A Java parameter can carry its own qualifier defaults. In FIR,
    /// enhanceValueParameter merges these into the callable defaults for
    /// that parameter alone.
    pub(super) fn enhance_parameter(
        &self,
        ty: Type<'db>,
        type_ref: Option<&TypeRef>,
        annotations: &[Annotation],
    ) -> Enhanced<'db> {
        let position = JavaTypePosition::Parameter;
        if annotations.is_empty() {
            return self.enhance_type(ty, type_ref, annotations, position);
        }
        let mut defaults = *self.defaults;
        super::source_scopes::apply_scope_annotations(
            self.ctx.db,
            self.ctx.view,
            self.owner_fim,
            self.settings,
            annotations,
            &mut defaults,
        );
        SourceEnhanceEnv {
            defaults: &defaults,
            ..*self
        }
        .enhance_type(ty, type_ref, annotations, position)
    }

    pub(super) fn enhance_type(
        &self,
        ty: Type<'db>,
        type_ref: Option<&TypeRef>,
        decl_anns: &[Annotation],
        position: JavaTypePosition,
    ) -> Enhanced<'db> {
        let db = self.ctx.db;
        if matches!(
            ty.kind(db),
            TypeKind::Primitive(_) | TypeKind::Unit | TypeKind::Error | TypeKind::Never
        ) {
            return ty.into();
        }
        let (inner_ref, resolved, element_forwarded_anns) =
            self.collect_position_annotations(type_ref, decl_anns);
        // Never weaken Java source JVM primitives (`int`, `boolean`, `void`, etc.)
        // after `canonicalize_type_in_view` mapped them to `kotlin.Int`/`kotlin.Unit`.
        if matches!(inner_ref, Some(TypeRef::Primitive(_))) {
            return ty.into();
        }

        let (current, inside) = self.enhance_children(ty, inner_ref, &element_forwarded_anns);
        let qualifiers = Qualifiers {
            nullness: JavaQualifier::agreed(resolved.iter().filter_map(|q| q.nullness)),
            read_only: JavaQualifier::agreed(resolved.iter().filter_map(|q| q.read_only)),
        };

        // Reset any eagerly stamped simple-name nullability from `collector/types.rs`
        // back to flexible `Unknown`, then apply the qualifiers cleanly.
        let flex = current
            .without_warning_enhancement(db)
            .with_top_nullability(db, Nullability::Unknown);
        qualifiers.apply(
            self.ctx,
            flex,
            self.defaults.get(position),
            VariableBounds::Annotated,
            flexibility_inside(self.defaults, inside),
        )
    }

    /// The type inside the `TypeRef::Annotated` layers of `type_ref`, the
    /// qualifiers of the position itself, those of the declaration before
    /// those of the type as a class file has them, and the declaration's
    /// annotations that a Java array forwards to its element. A type-use
    /// annotation is on the element (JLS 9.7.4), also when it is a
    /// declaration annotation too, and any other is about the array.
    fn collect_position_annotations<'r>(
        &self,
        type_ref: Option<&'r TypeRef>,
        decl_anns: &'r [Annotation],
    ) -> (Option<&'r TypeRef>, Vec<Qualifiers>, Vec<Annotation>) {
        let mut type_anns: Vec<&'r Annotation> = Vec::new();
        let mut inner_ref = type_ref;
        while let Some(TypeRef::Annotated {
            annotations,
            outward,
            inner,
        }) = inner_ref
        {
            if *outward == 0 {
                type_anns.extend(annotations.iter());
            }
            inner_ref = Some(inner);
        }

        let is_array_ref = matches!(inner_ref, Some(TypeRef::Array { .. }));
        let mut resolved = Vec::new();
        let mut element_forwarded_anns = Vec::new();
        for ann in decl_anns {
            if is_array_ref
                && is_type_use_annotation(self.ctx.db, self.ctx.view, self.owner_fim, ann)
            {
                element_forwarded_anns.push(ann.clone());
            } else if let Some(q) = self.resolved(ann) {
                resolved.push(q);
            }
        }
        resolved.extend(type_anns.into_iter().filter_map(|ann| self.resolved(ann)));
        (inner_ref, resolved, element_forwarded_anns)
    }

    /// Recursively enhance type arguments, enclosing types and array elements,
    /// and list which of their positions stay platform types.
    fn enhance_children(
        &self,
        ty: Type<'db>,
        inner_ref: Option<&TypeRef>,
        element_forwarded_anns: &[Annotation],
    ) -> (Type<'db>, Vec<Flexibility>) {
        let db = self.ctx.db;
        if let Some(TypeRef::Array { element, .. }) = inner_ref {
            let Some(of) = vlie_type_views::kotlin_view::array_element(db, self.ctx.view, ty)
            else {
                return (ty, Vec::new());
            };
            let enhanced = self.enhance_type(
                of,
                Some(element),
                element_forwarded_anns,
                JavaTypePosition::Nested,
            );
            return (
                vlie_type_views::kotlin_view::with_array_element(db, ty, enhanced.ty),
                vec![enhanced.flexibility],
            );
        }
        let (TypeKind::Applied { base, args, outer }, Some(TypeRef::Named { type_args, .. })) =
            (ty.kind(db), inner_ref)
        else {
            return (ty, Vec::new());
        };
        if outer.is_none() && (args.is_empty() || args.len() != type_args.len()) {
            return (ty, Vec::new());
        }
        let mut inside = Vec::with_capacity(args.len());
        let mut enhance = |ty: Type<'db>, type_ref: &TypeRef| {
            let enhanced = self.enhance_type(ty, Some(type_ref), &[], JavaTypePosition::Nested);
            inside.push(enhanced.flexibility);
            enhanced.ty
        };
        let args = if args.len() == type_args.len() {
            args.iter()
                .zip(type_args.iter())
                .map(|(arg, arg_ref)| {
                    let bound = match arg_ref.unannotated() {
                        TypeRef::Wildcard {
                            bound: Some((_, bound)),
                        } => bound,
                        _ => arg_ref,
                    };
                    match arg {
                        TypeArg::Invariant(t) => TypeArg::Invariant(enhance(*t, arg_ref)),
                        TypeArg::Covariant(t) => TypeArg::Covariant(enhance(*t, bound)),
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(enhance(*t, bound)),
                        // Holds the place of its position, which has no type.
                        TypeArg::Star => {
                            enhance(Type::new_error(db), arg_ref);
                            TypeArg::Star
                        }
                    }
                })
                .collect::<Box<[_]>>()
        } else {
            args.clone()
        };
        // The enclosing type follows the arguments in the flexibility
        // list. Only its arguments carry nested type-use annotations.
        let outer = outer.map(|outer_ty| {
            let outer_ref = inner_ref.and_then(TypeRef::qualifier_type_ref);
            let (enhanced, nested) = self.enhance_children(outer_ty, outer_ref.as_ref(), &[]);
            inside.resize_with(args.len(), Flexibility::default);
            inside.push(flexibility_inside(self.defaults, nested));
            enhanced
        });
        let kind = TypeKind::Applied {
            base: *base,
            args,
            outer,
        };
        (
            Type::new_with_warning(db, kind, ty.nullability(db), ty.warning_enhancement(db)),
            inside,
        )
    }
}
