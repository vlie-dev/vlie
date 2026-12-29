// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java source annotation resolution and mode-aware type enhancement for
//! Kotlin callers (JSpecify `@NullMarked`, JSR-305 `@ParametersAreNonnullByDefault`,
//! `@TypeQualifierNickname`, `@TypeQualifierDefault`, `@UnderMigration`, and
//! JetBrains `@Unmodifiable`/`@UnmodifiableView`).

use smol_str::SmolStr;
use vlie_common::{
    JavaAnnotationKind, JavaAnnotationReportLevel, JavaNullabilitySettings, is_jspecify_fqn,
    is_known_jsr305_qualifier_fqn, is_mutability_annotation_fqn,
};
use vlie_def::{Annotation, ClassItem, TypeRef};
use vlie_resolve::FileImportMap;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;

use super::{JavaTypeTarget, apply_top_level_decisions, fqn_dotted};

/// Nullability or mutability fact resolved from one Java annotation.
#[derive(Clone, Debug)]
struct ResolvedQualifier {
    nullability: Option<Nullability>,
    fqn: SmolStr,
    kind: JavaAnnotationKind,
    under_migration: Option<JavaAnnotationReportLevel>,
    nullness_unspecified: bool,
    mutability_fqn: Option<SmolStr>,
}

/// Active class/enclosing-class scope defaults for a Java source class.
#[derive(Clone, Debug, Default)]
pub(super) struct ScopeDefaults {
    /// JSpecify `@NullMarked` (true) or `@NullUnmarked` (false), with FQN.
    null_marked: Option<(bool, SmolStr)>,
    /// JSR-305 `@TypeQualifierDefault` / `@ParametersAreNonnullByDefault`
    /// default for parameters.
    param_default: Option<ResolvedQualifier>,
    /// JSR-305 `@TypeQualifierDefault` default for method returns.
    method_default: Option<ResolvedQualifier>,
    /// JSR-305 `@TypeQualifierDefault` default for fields.
    field_default: Option<ResolvedQualifier>,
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
                if let Some(resolved) = resolve_java_annotation(self.ctx, self.owner_fim, ann) {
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

    /// Recursively enhance generic type arguments and array element types.
    fn enhance_children(
        &self,
        ty: Type<'db>,
        inner_ref: Option<&TypeRef>,
        element_forwarded_anns: &[Annotation],
    ) -> Type<'db> {
        let db = self.ctx.db;
        match (ty.kind(db), inner_ref) {
            (TypeKind::Applied { base, args, outer }, Some(TypeRef::Named { type_args, .. }))
                if !args.is_empty() && args.len() == type_args.len() =>
            {
                let new_args: Box<[TypeArg<'db>]> = args
                    .iter()
                    .zip(type_args.iter())
                    .map(|(arg, arg_ref)| {
                        let map_t =
                            |t: Type<'db>, r: &TypeRef| self.enhance_type(t, Some(r), &[], None);
                        match (arg, arg_ref.unannotated()) {
                            (TypeArg::Invariant(t), _) => TypeArg::Invariant(map_t(*t, arg_ref)),
                            (
                                TypeArg::Covariant(t),
                                TypeRef::Wildcard {
                                    bound: Some((_, b)),
                                },
                            ) => TypeArg::Covariant(map_t(*t, b)),
                            (TypeArg::Covariant(t), _) => TypeArg::Covariant(map_t(*t, arg_ref)),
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
                    .collect();
                Type::new(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args: new_args,
                        outer: *outer,
                    },
                    ty.nullability(db),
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
                Type::new(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args: new_args,
                        outer: *outer,
                    },
                    ty.nullability(db),
                )
            }
            (TypeKind::Array(elem), Some(TypeRef::Array { element, .. })) => {
                let new_elem =
                    self.enhance_type(*elem, Some(element), element_forwarded_anns, None);
                Type::new(db, TypeKind::Array(new_elem), ty.nullability(db))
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
        Option<(Nullability, JavaAnnotationReportLevel)>,
        Option<JavaAnnotationReportLevel>,
    ) {
        let mut explicit_null: Option<ResolvedQualifier> = None;
        let mut explicit_unspecified = false;
        let mut mutability_fqn: Option<SmolStr> = None;

        for ann in own_anns {
            let Some(q) = resolve_java_annotation(self.ctx, self.owner_fim, ann) else {
                continue;
            };
            if q.nullness_unspecified {
                explicit_unspecified = true;
            }
            if let Some(m) = q.mutability_fqn.clone() {
                mutability_fqn = Some(m);
            }
            if let Some(n) = q.nullability {
                let replace = match &explicit_null {
                    None => true,
                    // Nullable wins on conflicting annotations, matching kotlinc.
                    Some(prev) => {
                        n == Nullability::Nullable
                            && prev.nullability != Some(Nullability::Nullable)
                    }
                };
                if replace {
                    explicit_null = Some(q);
                }
            }
        }

        let null_decision = if let Some(q) = explicit_null {
            let n = q.nullability.unwrap_or(Nullability::Unknown);
            let level = self
                .settings
                .report_level_for(&q.fqn, q.kind, q.under_migration);
            Some((n, level))
        } else if explicit_unspecified {
            None
        } else if let Some(t) = target
            && let Some(def) = self.defaults.for_target(t)
            && let Some(n) = def.nullability
        {
            let level = self
                .settings
                .report_level_for(&def.fqn, def.kind, def.under_migration);
            Some((n, level))
        } else if let Some((true, ref fqn)) = self.defaults.null_marked {
            // Under `@NullMarked`, bare type-parameter usages stay unspecified
            // unless explicitly annotated, while concrete reference types become
            // non-null.
            if !matches!(current.kind(self.ctx.db), TypeKind::TypeParam { .. }) {
                let level =
                    self.settings
                        .report_level_for(fqn, JavaAnnotationKind::JSpecifyDefault, None);
                Some((Nullability::NotNull, level))
            } else {
                None
            }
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

/// Collect `@NullMarked` / `@NullUnmarked` and JSR-305 `@TypeQualifierDefault`
/// defaults from `owner` and its lexically enclosing classes (innermost wins).
pub(super) fn collect_scope_defaults<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    owner_fim: &FileImportMap<'db>,
) -> ScopeDefaults {
    let mut chain: Vec<TypeId<'db>> = Vec::new();
    let mut cur = Some(owner);
    while let Some(c) = cur {
        chain.push(c);
        cur = crate::supertypes::lexically_enclosing_class(ctx.db, c);
    }
    // Walk outermost -> innermost so inner annotations override outer ones.
    let mut defaults = ScopeDefaults::default();
    for tid in chain.into_iter().rev() {
        let DeclOrigin::Source(file_id) = tid.origin(ctx.db) else {
            continue;
        };
        let Some(sf) = ctx.db.lookup_file(file_id) else {
            continue;
        };
        let tree = ctx.declarations(sf);
        let Some(cls) = vlie_def::class_item_for_fqn(tree, &tid.fqn(ctx.db)) else {
            continue;
        };
        apply_class_scope_annotations(ctx, owner_fim, &cls.annotations, &mut defaults);
    }
    defaults
}

fn apply_class_scope_annotations<'db>(
    ctx: &InferenceContext<'db>,
    owner_fim: &FileImportMap<'db>,
    annotations: &[Annotation],
    defaults: &mut ScopeDefaults,
) {
    for ann in annotations {
        let Some((tid, fqn)) = resolve_annotation_target(ctx, owner_fim, ann) else {
            continue;
        };
        if matches!(
            fqn.as_str(),
            "org.jspecify.annotations.NullMarked" | "org.jspecify.nullness.NullMarked"
        ) {
            defaults.null_marked = Some((true, fqn));
            continue;
        }
        if matches!(
            fqn.as_str(),
            "org.jspecify.annotations.NullUnmarked" | "org.jspecify.nullness.NullUnmarked"
        ) {
            defaults.null_marked = Some((false, fqn));
            continue;
        }
        if matches!(
            fqn.as_str(),
            "javax.annotation.ParametersAreNonnullByDefault"
                | "jakarta.annotation.ParametersAreNonnullByDefault"
                | "org.jetbrains.annotations.ParametersAreNonnullByDefault"
        ) {
            let kind = if is_known_jsr305_qualifier_fqn(&fqn) {
                JavaAnnotationKind::Jsr305Qualifier
            } else {
                JavaAnnotationKind::DirectNullability
            };
            defaults.param_default = Some(ResolvedQualifier {
                nullability: Some(Nullability::NotNull),
                fqn,
                kind,
                under_migration: None,
                nullness_unspecified: false,
                mutability_fqn: None,
            });
            continue;
        }
        if fqn == "javax.annotation.ParametersAreNullableByDefault" {
            defaults.param_default = Some(ResolvedQualifier {
                nullability: Some(Nullability::Nullable),
                fqn,
                kind: JavaAnnotationKind::Jsr305Qualifier,
                under_migration: None,
                nullness_unspecified: false,
                mutability_fqn: None,
            });
            continue;
        }
        if fqn == "org.springframework.lang.NonNullApi" {
            let q = ResolvedQualifier {
                nullability: Some(Nullability::NotNull),
                fqn,
                kind: JavaAnnotationKind::Jsr305Qualifier,
                under_migration: None,
                nullness_unspecified: false,
                mutability_fqn: None,
            };
            defaults.param_default = Some(q.clone());
            defaults.method_default = Some(q);
            continue;
        }
        if fqn == "org.springframework.lang.NonNullFields" {
            defaults.field_default = Some(ResolvedQualifier {
                nullability: Some(Nullability::NotNull),
                fqn,
                kind: JavaAnnotationKind::Jsr305Qualifier,
                under_migration: None,
                nullness_unspecified: false,
                mutability_fqn: None,
            });
            continue;
        }
        // Check custom JSR-305 `@TypeQualifierDefault` meta-annotations in workspace source.
        if let Some(ann_tid) = tid
            && let Some((q, targets)) = resolve_custom_type_qualifier_default(ctx, ann_tid, &fqn)
        {
            for t in targets {
                match t {
                    JavaTypeTarget::Parameter => defaults.param_default = Some(q.clone()),
                    JavaTypeTarget::MethodReturn => defaults.method_default = Some(q.clone()),
                    JavaTypeTarget::Field => defaults.field_default = Some(q.clone()),
                }
            }
        }
    }
}

/// Resolve a Java source annotation usage to its `(Option<TypeId>, FQN)`.
fn resolve_annotation_target<'db>(
    ctx: &InferenceContext<'db>,
    owner_fim: &FileImportMap<'db>,
    ann: &Annotation,
) -> Option<(Option<TypeId<'db>>, SmolStr)> {
    let qualifier = ann.qualifier.clone().unwrap_or_default();
    let tr = TypeRef::Named {
        qualifier: qualifier.clone(),
        name: ann.name.clone(),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable: Nullability::Unknown,
    };
    let resolved = crate::context::resolve_type_ref_impl(ctx.db, owner_fim, &tr);
    if let TypeKind::Applied { base, .. } = resolved.kind(ctx.db)
        && !matches!(base.origin(ctx.db), DeclOrigin::Error)
    {
        return Some((Some(*base), fqn_dotted(ctx.db, *base)));
    }
    // Fall back to explicit qualification or explicit import when the annotation
    // class itself isn't on the classpath.
    if !qualifier.is_empty() {
        let dotted = qualifier
            .iter()
            .map(vlie_def::Name::as_str)
            .chain([ann.name.as_str()])
            .collect::<Vec<_>>()
            .join(".");
        return Some((None, SmolStr::new(&dotted)));
    }
    if let Some(targets) = owner_fim.explicit.get(ann.name.as_str()) {
        for target in targets {
            if let vlie_resolve::ImportTarget::Type(tid) = target {
                return Some((Some(*tid), fqn_dotted(ctx.db, *tid)));
            }
        }
    }
    // Check unresolved explicit imports in the file's ItemTree directly.
    if let Some(sf) = ctx.db.lookup_file(owner_fim.file) {
        let tree = ctx.declarations(sf);
        for imp in &tree.imports {
            if let vlie_def::ImportItem::Named { path, .. } = imp
                && path
                    .last()
                    .is_some_and(|last| last.as_str() == ann.name.as_str())
            {
                let dotted = path
                    .iter()
                    .map(vlie_def::Name::as_str)
                    .collect::<Vec<_>>()
                    .join(".");
                return Some((None, SmolStr::new(&dotted)));
            }
        }
    }
    None
}

/// Whether an annotation applies in a Java type context (JLS 9.6.4.1).
/// An annotation without an explicit target applies to declarations only.
pub(super) fn is_type_use_annotation<'db>(
    ctx: &InferenceContext<'db>,
    owner_fim: &FileImportMap<'db>,
    ann: &Annotation,
) -> bool {
    let Some((Some(tid), _)) = resolve_annotation_target(ctx, owner_fim, ann) else {
        return false;
    };
    if let Some((fim, class)) = source_annotation_class(ctx, tid) {
        return class.annotations.iter().any(|meta| {
            resolve_annotation_target(ctx, &fim, meta)
                .is_some_and(|(_, fqn)| fqn == "java.lang.annotation.Target")
                && meta.arguments.iter().any(|arg| {
                    let is_type_use = |arg: &vlie_def::AnnotationArgument| {
                        arg.enum_constant
                            .as_ref()
                            .is_some_and(|name| name.as_str() == "TYPE_USE")
                    };
                    is_type_use(arg)
                        || arg
                            .elements
                            .as_ref()
                            .is_some_and(|items| items.iter().any(is_type_use))
                })
        });
    }
    ctx.type_decl(tid)
        .class_file_targets(ctx.db)
        .is_some_and(|targets| targets.iter().any(|target| target == "TYPE_USE"))
}

/// Resolve a Java source annotation usage into a nullability/mutability fact.
fn resolve_java_annotation<'db>(
    ctx: &InferenceContext<'db>,
    owner_fim: &FileImportMap<'db>,
    ann: &Annotation,
) -> Option<ResolvedQualifier> {
    let (tid, fqn) = resolve_annotation_target(ctx, owner_fim, ann)?;

    if matches!(
        fqn.as_str(),
        "org.jspecify.annotations.NullnessUnspecified"
            | "org.jspecify.nullness.NullnessUnspecified"
    ) {
        return Some(ResolvedQualifier {
            nullability: None,
            fqn,
            kind: JavaAnnotationKind::DirectNullability,
            under_migration: None,
            nullness_unspecified: true,
            mutability_fqn: None,
        });
    }

    if is_mutability_annotation_fqn(&fqn) {
        return Some(ResolvedQualifier {
            nullability: None,
            fqn: fqn.clone(),
            kind: JavaAnnotationKind::Mutability,
            under_migration: None,
            nullness_unspecified: false,
            mutability_fqn: Some(fqn),
        });
    }

    if fqn == "javax.annotation.Nonnull" {
        let nullability = match jsr305_when_arg(ann) {
            Some("MAYBE" | "NEVER") => Some(Nullability::Nullable),
            Some("UNKNOWN") => None,
            _ => Some(Nullability::NotNull),
        };
        return Some(ResolvedQualifier {
            nullability,
            fqn,
            kind: JavaAnnotationKind::DirectNullability,
            under_migration: None,
            nullness_unspecified: false,
            mutability_fqn: None,
        });
    }

    if let Some(n) = classify_direct_nullability_fqn(&fqn) {
        let kind = if is_known_jsr305_qualifier_fqn(&fqn) {
            JavaAnnotationKind::Jsr305Qualifier
        } else {
            JavaAnnotationKind::DirectNullability
        };
        return Some(ResolvedQualifier {
            nullability: Some(n),
            fqn,
            kind,
            under_migration: None,
            nullness_unspecified: false,
            mutability_fqn: None,
        });
    }

    // Check custom JSR-305 `@TypeQualifierNickname` in workspace source.
    if let Some(ann_tid) = tid {
        return resolve_custom_type_qualifier_nickname(ctx, ann_tid, &fqn);
    }

    None
}

fn jsr305_when_arg(ann: &Annotation) -> Option<&str> {
    ann.arguments.iter().find_map(|arg| {
        let matches_when = arg.name.as_ref().is_none_or(|n| n.as_str() == "when");
        matches_when
            .then(|| arg.enum_constant.as_ref().map(vlie_def::Name::as_str))
            .flatten()
    })
}

fn classify_direct_nullability_fqn(fqn: &str) -> Option<Nullability> {
    match fqn {
        "javax.annotation.Nullable"
        | "javax.annotation.CheckForNull"
        | "jakarta.annotation.Nullable"
        | "android.annotation.Nullable"
        | "android.annotation.RecentlyNullable"
        | "androidx.annotation.Nullable"
        | "androidx.annotation.RecentlyNullable"
        | "android.support.annotation.Nullable"
        | "org.jetbrains.annotations.Nullable"
        | "org.jspecify.annotations.Nullable"
        | "org.jspecify.nullness.Nullable"
        | "edu.umd.cs.findbugs.annotations.Nullable"
        | "edu.umd.cs.findbugs.annotations.CheckForNull"
        | "org.eclipse.jdt.annotation.Nullable"
        | "org.checkerframework.checker.nullness.qual.Nullable"
        | "org.checkerframework.checker.nullness.compatqual.NullableDecl"
        | "com.google.errorprone.annotations.Nullable"
        | "io.reactivex.rxjava3.annotations.Nullable"
        | "org.springframework.lang.Nullable" => Some(Nullability::Nullable),
        "javax.annotation.Nonnull"
        | "jakarta.annotation.Nonnull"
        | "android.annotation.NonNull"
        | "android.annotation.RecentlyNonNull"
        | "androidx.annotation.NonNull"
        | "androidx.annotation.RecentlyNonNull"
        | "android.support.annotation.NonNull"
        | "org.jetbrains.annotations.NotNull"
        | "org.jetbrains.annotations.NonNull"
        | "org.jspecify.annotations.NonNull"
        | "org.jspecify.nullness.NonNull"
        | "edu.umd.cs.findbugs.annotations.NonNull"
        | "org.eclipse.jdt.annotation.NonNull"
        | "org.checkerframework.checker.nullness.qual.NonNull"
        | "org.checkerframework.checker.nullness.compatqual.NonNullDecl"
        | "com.google.errorprone.annotations.NonNull"
        | "io.reactivex.rxjava3.annotations.NonNull"
        | "org.springframework.lang.NonNull"
        | "lombok.NonNull" => Some(Nullability::NotNull),
        _ => None,
    }
}

fn source_annotation_class<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
) -> Option<(std::sync::Arc<FileImportMap<'db>>, ClassItem)> {
    let DeclOrigin::Source(file_id) = tid.origin(ctx.db) else {
        return None;
    };
    let sf = ctx.db.lookup_file(file_id)?;
    let tree = ctx.declarations(sf);
    let cls = vlie_def::class_item_for_fqn(tree, &tid.fqn(ctx.db))?.clone();
    let fim = vlie_resolve::file_import_map(ctx.db, sf);
    Some((fim, cls))
}

fn extract_under_migration<'db>(
    ctx: &InferenceContext<'db>,
    fim: &FileImportMap<'db>,
    anns: &[Annotation],
) -> Option<JavaAnnotationReportLevel> {
    for ann in anns {
        let Some((_, fqn)) = resolve_annotation_target(ctx, fim, ann) else {
            continue;
        };
        if fqn == "kotlin.annotations.jvm.UnderMigration" {
            for arg in &ann.arguments {
                if let Some(c) = &arg.enum_constant {
                    return match c.as_str() {
                        "STRICT" => Some(JavaAnnotationReportLevel::Strict),
                        "WARN" => Some(JavaAnnotationReportLevel::Warn),
                        "IGNORE" => Some(JavaAnnotationReportLevel::Ignore),
                        _ => None,
                    };
                }
            }
        }
    }
    None
}

fn resolve_custom_type_qualifier_nickname<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    fqn: &SmolStr,
) -> Option<ResolvedQualifier> {
    let (fim, cls) = source_annotation_class(ctx, tid)?;
    let mut has_nickname = false;
    let mut nullability = None;
    for meta in &cls.annotations {
        let Some((_, meta_fqn)) = resolve_annotation_target(ctx, &fim, meta) else {
            continue;
        };
        if meta_fqn == "javax.annotation.meta.TypeQualifierNickname" {
            has_nickname = true;
        } else if meta_fqn == "javax.annotation.Nonnull" {
            nullability = match jsr305_when_arg(meta) {
                Some("MAYBE" | "NEVER") => Some(Nullability::Nullable),
                Some("UNKNOWN") => None,
                _ => Some(Nullability::NotNull),
            };
        } else if let Some(n) = classify_direct_nullability_fqn(&meta_fqn) {
            nullability = Some(n);
        }
    }
    if !has_nickname {
        return None;
    }
    let nullability = nullability?;
    let under_migration = extract_under_migration(ctx, &fim, &cls.annotations);
    Some(ResolvedQualifier {
        nullability: Some(nullability),
        fqn: fqn.clone(),
        kind: JavaAnnotationKind::Jsr305Qualifier,
        under_migration,
        nullness_unspecified: false,
        mutability_fqn: None,
    })
}

fn resolve_custom_type_qualifier_default<'db>(
    ctx: &InferenceContext<'db>,
    tid: TypeId<'db>,
    fqn: &SmolStr,
) -> Option<(ResolvedQualifier, Vec<JavaTypeTarget>)> {
    let (fim, cls) = source_annotation_class(ctx, tid)?;
    let mut targets = Vec::new();
    let mut nullability = None;
    for meta in &cls.annotations {
        let Some((meta_tid, meta_fqn)) = resolve_annotation_target(ctx, &fim, meta) else {
            continue;
        };
        if meta_fqn == "javax.annotation.meta.TypeQualifierDefault" {
            for arg in &meta.arguments {
                collect_element_type_targets(arg, &mut targets);
            }
        } else if meta_fqn == "javax.annotation.Nonnull" {
            nullability = match jsr305_when_arg(meta) {
                Some("MAYBE" | "NEVER") => Some(Nullability::Nullable),
                Some("UNKNOWN") => None,
                _ => Some(Nullability::NotNull),
            };
        } else if let Some(n) = classify_direct_nullability_fqn(&meta_fqn) {
            nullability = Some(n);
        } else if let Some(m_tid) = meta_tid
            && let Some(nick) = resolve_custom_type_qualifier_nickname(ctx, m_tid, &meta_fqn)
        {
            nullability = nick.nullability;
        }
    }
    if targets.is_empty() {
        return None;
    }
    let nullability = nullability?;
    let under_migration = extract_under_migration(ctx, &fim, &cls.annotations);
    Some((
        ResolvedQualifier {
            nullability: Some(nullability),
            fqn: fqn.clone(),
            kind: JavaAnnotationKind::Jsr305Qualifier,
            under_migration,
            nullness_unspecified: false,
            mutability_fqn: None,
        },
        targets,
    ))
}

fn collect_element_type_targets(arg: &vlie_def::AnnotationArgument, out: &mut Vec<JavaTypeTarget>) {
    if let Some(c) = &arg.enum_constant {
        match c.as_str() {
            "PARAMETER" => out.push(JavaTypeTarget::Parameter),
            "METHOD" => out.push(JavaTypeTarget::MethodReturn),
            "FIELD" => out.push(JavaTypeTarget::Field),
            _ => {}
        }
    }
    if let Some(elements) = &arg.elements {
        for elem in elements {
            collect_element_type_targets(elem, out);
        }
    }
}
