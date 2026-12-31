// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Mode-aware Java nullability/mutability type enhancement and warning-mode
//! mismatch checks for Kotlin callers (`K12013`–`K12017`).
//!
//! Kotlin reads Java nullability annotations (JSpecify, JSR-305, Jakarta,
//! Android, Eclipse, Checker Framework, FindBugs, JetBrains, RxJava 3, Spring,
//! Lombok) and JetBrains mutability annotations (`@Unmodifiable`,
//! `@UnmodifiableView`) in one of three modes per compilation: `strict`,
//! `warn`, or `ignore`, computed by [`vlie_salsa::java_nullability_settings_of`].
//!
//! In `warn` mode, inference continues to see the flexible Java type while
//! [`Type::warning_enhancement`] carries the enhanced type checked by the
//! mismatch and receiver helpers in [`checks`].

mod checks;
mod inherited;
mod sam;
mod source;
mod source_scopes;

use smol_str::SmolStr;
use vlie_common::{
    JavaAnnotationKind, JavaAnnotationReportLevel, JavaNullabilitySettings, KotlincChange,
    is_known_jsr305_qualifier_fqn,
};
use vlie_def::{Annotation, JavaNullabilityAnnotation, MemberItem, MemberNullability, TypeRef};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind, WarningEnhancementOrigin};

use crate::context::InferenceContext;

pub(crate) use checks::{
    SelectedReceiverTarget, check_call_arguments_for_warning_mismatch,
    check_enhanced_builtin_operator_receiver, check_enhanced_dispatch_receiver,
    check_enhanced_type_mismatch, check_kotlin_lambda_returns,
};
pub(crate) use sam::infer_sam_constructor_call;
pub use source_scopes::java_null_marked;

/// Mode-aware nullability decision for one Java type position.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct NullabilityDecision {
    pub(super) nullability: Nullability,
    pub(super) level: JavaAnnotationReportLevel,
    /// Whether `NotNull` on a `TypeParam` promotes to `T & Any` (true for
    /// explicit `@NonNull` and JSR-305 defaults; false for JSpecify
    /// `@NullMarked`, where a bare type variable stays `T`, as null as its
    /// argument).
    pub(super) definitely_non_null_type_param: bool,
}

/// Which Java declaration position a type belongs to, governing JSR-305
/// `@TypeQualifierDefault` applicability (`PARAMETER`, `METHOD`, `FIELD`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum JavaTypeTarget {
    Parameter,
    MethodReturn,
    Field,
}

/// Apply mode-aware Java nullability/mutability enhancement to a Java
/// method/constructor's resolved parameter types and return type when read
/// from a Kotlin file.
pub(crate) fn enhance_java_member_signature<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    param_refs: &[TypeRef],
    ret_ref: Option<&TypeRef>,
    params: &mut [Type<'db>],
    ret: &mut Option<Type<'db>>,
) {
    if ctx.file_import_map.language == vlie_common::Language::Java
        || vlie_def::declaring_language(ctx.db, ctx.view, owner)
            != Some(vlie_common::Language::Java)
    {
        return;
    }
    let settings = vlie_salsa::java_nullability_settings_of(ctx.db, ctx.file);
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file_id) => {
            let Some(sf) = ctx.db.lookup_file(file_id) else {
                return;
            };
            if sf.language(ctx.db) != vlie_common::Language::Java {
                return;
            }
            let tree = ctx.declarations(sf);
            let owner_fim = vlie_resolve::file_import_map(ctx.db, sf);
            let Some(class_item) = vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db)) else {
                return;
            };
            let Some(member) = class_item.members.get(member_index as usize) else {
                return;
            };
            // The component contributes type-use annotations to the implicit
            // source accessor. Declaration annotations acquire an accessor
            // target when javac writes the class-file signature.
            let component_annotations: Vec<_> = match member {
                MemberItem::Method(m)
                    if class_item.kind == vlie_def::ClassKind::Record
                        && m.ast_id == class_item.ast_id =>
                {
                    class_item
                        .record_components
                        .iter()
                        .find(|c| c.name == m.name)
                        .into_iter()
                        .flat_map(|c| c.annotations.iter())
                        .filter(|ann| {
                            source_scopes::is_type_use_annotation(ctx.db, ctx.view, &owner_fim, ann)
                        })
                        .cloned()
                        .collect()
                }
                _ => Vec::new(),
            };
            let (member_anns, param_anns): (&[Annotation], Vec<&[Annotation]>) = match member {
                MemberItem::Method(m) => (
                    if component_annotations.is_empty() {
                        &m.annotations
                    } else {
                        &component_annotations
                    },
                    m.params.iter().map(|p| p.annotations.as_ref()).collect(),
                ),
                MemberItem::Constructor(c) => (
                    &c.annotations,
                    c.params.iter().map(|p| p.annotations.as_ref()).collect(),
                ),
                _ => return,
            };
            let defaults =
                source::collect_scope_defaults(ctx.db, ctx.view, owner, &owner_fim, member_anns);
            let env = source::SourceEnhanceEnv {
                ctx,
                owner_fim: &owner_fim,
                settings: &settings,
                defaults: &defaults,
            };
            for (i, param_ty) in params.iter_mut().enumerate() {
                let p_ref = param_refs.get(i);
                let p_anns = param_anns.get(i).copied().unwrap_or(&[]);
                *param_ty = env.enhance_parameter(*param_ty, p_ref, p_anns);
            }
            if let Some(ret_ty) = ret.as_mut() {
                *ret_ty = env.enhance_type(
                    *ret_ty,
                    ret_ref,
                    member_anns,
                    Some(JavaTypeTarget::MethodReturn),
                );
            }
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(owner);
            if let Some(info) = decl.java_member_nullability_info(ctx.db, member_index) {
                for (i, param_ty) in params.iter_mut().enumerate() {
                    if info.params_are_primitive.get(i).copied().unwrap_or(false) {
                        continue;
                    }
                    let ann = info.params.get(i).and_then(Option::as_ref);
                    *param_ty = enhance_bytecode_type(
                        ctx,
                        &settings,
                        *param_ty,
                        ann,
                        info.class_default_fqn.as_deref(),
                        info.params_default_fqn.as_deref(),
                    );
                }
                if let Some(ret_ty) = ret.as_mut()
                    && !info.return_is_primitive
                {
                    *ret_ty = enhance_bytecode_type(
                        ctx,
                        &settings,
                        *ret_ty,
                        info.member.as_ref(),
                        info.class_default_fqn.as_deref(),
                        None,
                    );
                }
            }
        }
        _ => {}
    }
    inherited::enhance(ctx, owner, member_index, params, ret);
}

/// Apply mode-aware Java nullability/mutability enhancement to a Java field's
/// resolved type when read from a Kotlin file.
pub(crate) fn enhance_java_field_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    ty: Type<'db>,
) -> Type<'db> {
    if ctx.file_import_map.language == vlie_common::Language::Java
        || vlie_def::declaring_language(ctx.db, ctx.view, owner)
            != Some(vlie_common::Language::Java)
    {
        return ty;
    }
    let settings = vlie_salsa::java_nullability_settings_of(ctx.db, ctx.file);
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file_id) => {
            let Some(sf) = ctx.db.lookup_file(file_id) else {
                return ty;
            };
            if sf.language(ctx.db) != vlie_common::Language::Java {
                return ty;
            }
            let tree = ctx.declarations(sf);
            let owner_fim = vlie_resolve::file_import_map(ctx.db, sf);
            let Some(class_item) = vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db)) else {
                return ty;
            };
            let Some(MemberItem::Field(field)) = class_item.members.get(member_index as usize)
            else {
                return ty;
            };
            let field_anns: &[Annotation] = if field.annotations.is_empty()
                && class_item.kind == vlie_def::ClassKind::Record
                && let Some(rc) = class_item
                    .record_components
                    .iter()
                    .find(|c| c.name == field.name)
            {
                &rc.annotations
            } else {
                &field.annotations
            };
            let defaults =
                source::collect_scope_defaults(ctx.db, ctx.view, owner, &owner_fim, field_anns);
            let env = source::SourceEnhanceEnv {
                ctx,
                owner_fim: &owner_fim,
                settings: &settings,
                defaults: &defaults,
            };
            env.enhance_type(
                ty,
                Some(&field.type_ref),
                field_anns,
                Some(JavaTypeTarget::Field),
            )
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(owner);
            let Some(info) = decl.java_member_nullability_info(ctx.db, member_index) else {
                return ty;
            };
            if info.return_is_primitive {
                return ty;
            }
            enhance_bytecode_type(
                ctx,
                &settings,
                ty,
                info.member.as_ref(),
                info.class_default_fqn.as_deref(),
                None,
            )
        }
        _ => ty,
    }
}

/// Apply Kotlin's `-XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible`
/// rule to explicit type arguments of a Java generic call: before Kotlin 2.4
/// (or when the feature is disabled), an explicit nullable type argument `T?`
/// is made flexible (`T!`) with an [`WarningEnhancementOrigin::ExplicitTypeArgument`]
/// enhancement carrying `T?` so downstream mismatches report `K12016`. A
/// compiler without [`KotlincChange::ExplicitNullableJavaTypeArgument`] warns
/// about none of them.
pub(crate) fn adapt_explicit_java_type_args<'db>(
    ctx: &InferenceContext<'db>,
    callee_is_java: bool,
    witnesses: &[Type<'db>],
) -> Vec<Type<'db>> {
    if !callee_is_java || ctx.file_import_map.language == vlie_common::Language::Java {
        return witnesses.to_vec();
    }
    let versions = vlie_salsa::resolve_target_versions(ctx.db, ctx.file);
    if versions.kotlin_feature_enabled("DontMakeExplicitNullableJavaTypeArgumentsFlexible") {
        return witnesses.to_vec();
    }
    witnesses
        .iter()
        .map(|&w| {
            if w.nullability(ctx.db) != Nullability::Nullable {
                return w;
            }
            let flexible = w
                .without_warning_enhancement(ctx.db)
                .with_top_nullability(ctx.db, Nullability::Unknown);
            if !versions.kotlinc_has(KotlincChange::ExplicitNullableJavaTypeArgument) {
                return flexible;
            }
            flexible.with_warning_enhancement(
                ctx.db,
                w,
                WarningEnhancementOrigin::ExplicitTypeArgument,
            )
        })
        .collect()
}

// ── Bytecode enhancement ────────────────────────────────────────────────────

fn enhance_bytecode_type<'db>(
    ctx: &InferenceContext<'db>,
    settings: &JavaNullabilitySettings,
    ty: Type<'db>,
    ann: Option<&JavaNullabilityAnnotation>,
    class_default_fqn: Option<&str>,
    params_default_fqn: Option<&str>,
) -> Type<'db> {
    let db = ctx.db;
    if matches!(
        ty.kind(db),
        TypeKind::Primitive(_) | TypeKind::Unit | TypeKind::Error | TypeKind::Never
    ) {
        return ty;
    }

    // First adapt nested type arguments and nested array dimensions if
    // `@NullMarked` stamped `NotNull` on them at bytecode stub decode time
    // (or stamp `NotNull` on any remaining `Unknown` nested positions in
    // `Strict` mode, e.g. when a bytecode array type reached Kotlin without
    // pre-stamped array dimensions).
    let mut current = if let Some(default_fqn) = class_default_fqn {
        let level =
            settings.report_level_for(default_fqn, JavaAnnotationKind::JSpecifyDefault, None);
        adapt_null_marked_children(db, ty, level)
    } else {
        ty
    };

    // Determine effective top-level nullability qualifier and mode.
    let (null_decision, mutability_decision) = if let Some(a) = ann {
        let null_dec = match a.nullability {
            MemberNullability::NonNull => {
                let kind = if a.is_jsr305_qualifier {
                    JavaAnnotationKind::Jsr305Qualifier
                } else {
                    JavaAnnotationKind::DirectNullability
                };
                let level = settings.report_level_for(&a.fqn, kind, None);
                Some(NullabilityDecision {
                    nullability: Nullability::NotNull,
                    level,
                    definitely_non_null_type_param: true,
                })
            }
            MemberNullability::Nullable => {
                let kind = if a.is_jsr305_qualifier {
                    JavaAnnotationKind::Jsr305Qualifier
                } else {
                    JavaAnnotationKind::DirectNullability
                };
                let level = settings.report_level_for(&a.fqn, kind, None);
                Some(NullabilityDecision {
                    nullability: Nullability::Nullable,
                    level,
                    definitely_non_null_type_param: false,
                })
            }
            MemberNullability::Unknown if a.explicitly_unspecified() => Some(NullabilityDecision {
                nullability: Nullability::Unknown,
                level: JavaAnnotationReportLevel::Strict,
                definitely_non_null_type_param: false,
            }),
            MemberNullability::Unknown | MemberNullability::Checked => None,
        };
        let mut_dec = a
            .mutability_fqn
            .as_deref()
            .map(|fqn| settings.report_level_for(fqn, JavaAnnotationKind::Mutability, None));
        (null_dec, mut_dec)
    } else {
        (None, None)
    };

    let null_decision = null_decision.or_else(|| {
        if let Some(p_fqn) = params_default_fqn {
            let kind = if is_known_jsr305_qualifier_fqn(p_fqn) {
                JavaAnnotationKind::Jsr305Qualifier
            } else {
                JavaAnnotationKind::DirectNullability
            };
            let level = settings.report_level_for(p_fqn, kind, None);
            let default_null = if p_fqn == "javax.annotation.ParametersAreNullableByDefault" {
                Nullability::Nullable
            } else {
                Nullability::NotNull
            };
            return Some(NullabilityDecision {
                nullability: default_null,
                level,
                definitely_non_null_type_param: true,
            });
        }
        if let Some(c_fqn) = class_default_fqn
            && !matches!(current.kind(db), TypeKind::TypeParam { .. })
        {
            let level = settings.report_level_for(c_fqn, JavaAnnotationKind::JSpecifyDefault, None);
            return Some(NullabilityDecision {
                nullability: Nullability::NotNull,
                level,
                definitely_non_null_type_param: false,
            });
        }
        None
    });

    if null_decision.is_none() && mutability_decision.is_none() {
        return current;
    }

    current = apply_top_level_decisions(ctx, current, null_decision, mutability_decision);
    current
}

/// Adapt nested type arguments and nested array dimensions under a `@NullMarked`
/// scope according to its configured report level:
/// - In `Strict` mode, stamp `NotNull` on any nested `Unknown` reference or
///   array position (preserving explicit `Nullable` and `TypeParam` positions).
/// - In `Warn` / `Ignore` mode, restore nested `NotNull` (and `Unknown` in
///   `Warn`) positions to flexible `Unknown`, attaching `WarningEnhancement` in
///   `Warn` mode.
fn adapt_null_marked_children<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    level: JavaAnnotationReportLevel,
) -> Type<'db> {
    let adapt_child = |child: Type<'db>| -> Type<'db> {
        let child = adapt_null_marked_children(db, child, level);
        if matches!(
            child.kind(db),
            TypeKind::Primitive(_)
                | TypeKind::Unit
                | TypeKind::Error
                | TypeKind::Never
                | TypeKind::TypeParam { .. }
        ) {
            return child;
        }
        let null = child.nullability(db);
        match level {
            JavaAnnotationReportLevel::Strict => {
                if null == Nullability::Unknown {
                    child.with_top_nullability(db, Nullability::NotNull)
                } else {
                    child
                }
            }
            JavaAnnotationReportLevel::Warn => {
                if null == Nullability::Nullable {
                    return child;
                }
                let strict_child = child
                    .without_warning_enhancement(db)
                    .with_top_nullability(db, Nullability::NotNull);
                let flex = strict_child.with_top_nullability(db, Nullability::Unknown);
                flex.with_warning_enhancement(
                    db,
                    strict_child,
                    WarningEnhancementOrigin::JavaAnnotation,
                )
            }
            JavaAnnotationReportLevel::Ignore => {
                if null == Nullability::NotNull {
                    child
                        .without_warning_enhancement(db)
                        .with_top_nullability(db, Nullability::Unknown)
                } else {
                    child
                }
            }
        }
    };
    let kind = match ty.kind(db) {
        TypeKind::Applied { base, args, outer } if !args.is_empty() || outer.is_some() => {
            TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(t) => TypeArg::Invariant(adapt_child(*t)),
                        TypeArg::Covariant(t) => TypeArg::Covariant(adapt_child(*t)),
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(adapt_child(*t)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(adapt_child),
            }
        }
        TypeKind::Array(elem) => TypeKind::Array(adapt_child(*elem)),
        TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
            lower: adapt_null_marked_children(db, *lower, level),
            upper: adapt_null_marked_children(db, *upper, level),
        },
        _ => return ty,
    };
    Type::new_with_warning(db, kind, ty.nullability(db), ty.warning_enhancement(db))
}

/// Apply resolved nullability and optional `mutability` mode decisions to a
/// flexible Java type `base`.
pub(super) fn apply_top_level_decisions<'db>(
    ctx: &InferenceContext<'db>,
    base: Type<'db>,
    null_decision: Option<NullabilityDecision>,
    mutability_decision: Option<JavaAnnotationReportLevel>,
) -> Type<'db> {
    let db = ctx.db;
    let flex_base = base
        .without_warning_enhancement(db)
        .with_top_nullability(db, Nullability::Unknown);

    // 1. Determine base-type nullability and optional warning-mode nullability.
    let (base_null, warn_null, dnn) = match null_decision {
        Some(NullabilityDecision {
            nullability: n,
            level: JavaAnnotationReportLevel::Strict,
            definitely_non_null_type_param,
        }) => (n, None, definitely_non_null_type_param),
        Some(NullabilityDecision {
            nullability: n,
            level: JavaAnnotationReportLevel::Warn,
            definitely_non_null_type_param,
        }) => (
            Nullability::Unknown,
            Some(n),
            definitely_non_null_type_param,
        ),
        Some(NullabilityDecision {
            level: JavaAnnotationReportLevel::Ignore,
            ..
        })
        | None => (Nullability::Unknown, None, false),
    };

    // 2. Determine whether mutability converts a Java collection to read-only.
    let read_only_base = match mutability_decision {
        Some(JavaAnnotationReportLevel::Strict | JavaAnnotationReportLevel::Warn) => {
            checks::read_only_collection_type(ctx, flex_base)
        }
        _ => None,
    };

    // Build the actual (inference) type.
    let mut actual_ty = match (mutability_decision, read_only_base) {
        (Some(JavaAnnotationReportLevel::Strict), Some(ro)) => ro,
        _ => flex_base,
    };
    actual_ty = apply_nullability(db, ctx.view, actual_ty, base_null, dnn);

    // Build the warning-enhanced type if either nullability or mutability is in Warn mode.
    let has_warn_null = warn_null.is_some();
    let has_warn_mut =
        mutability_decision == Some(JavaAnnotationReportLevel::Warn) && read_only_base.is_some();
    if !has_warn_null && !has_warn_mut {
        return actual_ty;
    }

    let mut enhanced_ty = match (mutability_decision, read_only_base) {
        (Some(JavaAnnotationReportLevel::Strict | JavaAnnotationReportLevel::Warn), Some(ro)) => ro,
        _ => flex_base,
    };
    let enhanced_null = warn_null.unwrap_or(base_null);
    enhanced_ty = apply_nullability(db, ctx.view, enhanced_ty, enhanced_null, dnn);

    actual_ty.with_warning_enhancement(db, enhanced_ty, WarningEnhancementOrigin::JavaAnnotation)
}

fn apply_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
    nullability: Nullability,
    definitely_non_null_type_param: bool,
) -> Type<'db> {
    if definitely_non_null_type_param
        && nullability == Nullability::NotNull
        && matches!(ty.kind(db), TypeKind::TypeParam { .. })
    {
        // `@NonNull T` in Kotlin is `T & Any` so substituting `T -> String?`
        // settles to non-null `String`.
        return crate::kotlin_view::definitely_non_null(db, view, ty);
    }
    with_java_top_nullability(db, view, ty.without_warning_enhancement(db), nullability)
}

/// A Java reference array has flexible Kotlin projections even when its
/// nullability is rigid. Enhance both ends of that interval, because Kotlin
/// subtyping and receiver checking read the bounds themselves. Unknown
/// restores the ordinary platform interval without changing its elements.
fn with_java_top_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
    nullability: Nullability,
) -> Type<'db> {
    if let TypeKind::Flexible { lower, upper } = ty.kind(db)
        && crate::kotlin_view::array_element(db, view, *lower).is_some()
        && crate::kotlin_view::array_element(db, view, *upper).is_some()
    {
        let (lower_nullability, upper_nullability) = match nullability {
            Nullability::Unknown => (Nullability::NotNull, Nullability::Nullable),
            rigid => (rigid, rigid),
        };
        return Type::new_with_warning(
            db,
            TypeKind::Flexible {
                lower: lower.with_top_nullability(db, lower_nullability),
                upper: upper.with_top_nullability(db, upper_nullability),
            },
            nullability,
            ty.warning_enhancement(db),
        );
    }
    ty.with_top_nullability(db, nullability)
}

pub(super) fn fqn_dotted(db: &dyn Db, tid: TypeId<'_>) -> SmolStr {
    let fqn = tid.fqn_ref(db);
    let mut out = String::new();
    if !fqn.package.is_empty() {
        out.push_str(fqn.package.as_str());
        out.push('.');
    }
    for (i, seg) in fqn.class_path.iter().enumerate() {
        if i > 0 {
            out.push('.');
        }
        out.push_str(seg.as_str());
    }
    SmolStr::new(&out)
}
