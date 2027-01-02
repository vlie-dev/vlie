// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java declaration nullability enhancement.
//!
//! Kotlin reads Java nullability annotations (JSpecify, JSR-305, Jakarta,
//! Android, Eclipse, Checker Framework, FindBugs, JetBrains, RxJava, Vert.x,
//! Spring, Lombok) and JetBrains mutability annotations (`@Unmodifiable`,
//! `@UnmodifiableView`) in one of three modes per compilation: `strict`,
//! `warn`, or `ignore`, computed by [`vlie_salsa::java_nullability_settings_of`].
//!
//! In `warn` mode, inference continues to see the flexible Java type
//! while its [`vlie_type_model::WarningEnhancement`] carries the enhanced
//! type checked by the mismatch and receiver helpers in the call
//! checks.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Module, package, enclosing-class, method, and parameter JSpecify/JSR-305 scope defaults cascade outermost to innermost. | pure data structure or algorithm | REQ-2004 | `tests/it/source_scopes/defaults_and_type_use.rs::scope_defaults_cascade_across_module_package_class_method_and_parameter` |
//! | Conflicting `@NullMarked` and `@NullUnmarked` in the same scope resolve to unmarked regardless of annotation order. | pure data structure or algorithm | REQ-2004 | `tests/it/source_scopes/null_marked_hierarchy.rs::same_scope_conflicting_null_marked_and_null_unmarked_stays_unmarked_regardless_of_order` |
//! | Legacy `org.jspecify.nullness.NullMarked` marks scopes while nonexistent `org.jspecify.nullness.NullUnmarked` is ignored across source and bytecode, matching `kotlinc`. | pure data structure or algorithm | REQ-2004 | `tests/it/source_scopes/null_marked_hierarchy.rs::legacy_jspecify_null_marked_and_nonexistent_legacy_null_unmarked_match_kotlinc` |
//! | A bare Java type variable under `@NullMarked` keeps its argument's nullability while explicit non-null and JSR-305 qualifiers require `T & Any`. | pure data structure or algorithm | REQ-2004 | `tests/it/source_enhancement/annotations_and_nesting.rs::null_marked_keeps_bare_type_variable_distinct_from_explicit_non_null_and_bounds` |
//! | Java source record implicit accessors propagate component `TYPE_USE` annotations and enclosing record scope defaults. | pure data structure or algorithm | REQ-2004 | `tests/it/source_enhancement/mutability_modes_and_records.rs::java_record_implicit_accessor_propagates_component_type_use_and_record_scope_annotations` |
//! | Bytecode record accessors read `javac`-written declaration annotations (`@CheckForNull`) cleanly. | pure data structure or algorithm | REQ-2004 | `tests/it/bytecode_and_inherited/bytecode_annotations.rs::bytecode_record_accessor_with_check_for_null_annotation_enhances_to_nullable` |
//! | Bytecode type-use annotations on returns, parameters, fields, and nested type-argument paths enhance platform positions accurately. | pure data structure or algorithm | REQ-2004 | `tests/it/bytecode_and_inherited/bytecode_annotations.rs::bytecode_type_annotations_return_param_field_and_nested_paths` |
//! | Inherited predefined JDK signatures enhance both direct and subclassed Java methods without dropping modeled builtins. | pure data structure or algorithm | REQ-2004 | `tests/it/bytecode_and_inherited/inherited_predefined_and_bytecode.rs::inherited_predefined_jdk_signatures_direct_and_subclassed` |
//! | Explicit nullable Java type arguments become flexible with `ExplicitTypeArgument` warning projections before Kotlin 2.4. | pure data structure or algorithm | REQ-2004 | `tests/it/collections_and_explicit_args/explicit_type_args.rs::adapt_explicit_java_type_args_makes_nullable_flexible_with_explicit_type_arg_warning` |
//! | `read_only_collection_type` maps all fourteen mutable/Java collection inputs across every nullability. | pure data structure or algorithm | REQ-2004 | `tests/it/collections_and_explicit_args/fqn_and_collections.rs::read_only_collection_type_maps_all_fourteen_inputs_across_nullabilities` |

mod inherited;
use inherited::Flexibility;
mod source;
mod source_scopes;

use smol_str::SmolStr;
use vlie_binary_declarations::JavaTypeAnnotation;
use vlie_core::{
    JavaAnnotationReportLevel, JavaNullabilitySettings, JavaNullness, JavaQualifier,
    JavaScopeDefault, JavaScopeDefaults, JavaTypePosition, KotlincChange,
};
use vlie_declaration_index::ClassViewKey;
use vlie_item_tree::{Annotation, MemberItem, TypeRef};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind, WarningEnhancementOrigin};

/// Read-only scope for Java nullability enhancement queries.
#[derive(Copy, Clone)]
pub struct NullabilityScope<'a, 'db> {
    /// The Salsa database.
    pub db: &'db dyn Db,
    /// The caller's class view.
    pub view: ClassViewKey<'db>,
    /// The caller's source file id.
    pub file: vlie_salsa::FileId,
    /// The caller's file import map.
    pub fim: &'a FileImportMap<'db>,
}

impl<'a, 'db> NullabilityScope<'a, 'db> {
    /// Declarations of `sf` in this scope's class view.
    pub(crate) fn declarations(&self, sf: vlie_salsa::SourceFile) -> &'db vlie_item_tree::ItemTree {
        vlie_declaration_index::declarations_in(self.db, self.view, sf)
    }

    /// Type declaration of `owner` in this scope's class view.
    pub(crate) fn type_decl(
        &self,
        owner: TypeId<'db>,
    ) -> std::sync::Arc<vlie_declaration_index::TypeDecl> {
        vlie_declaration_index::type_decl_in(self.db, self.view, owner)
    }

    /// The caller's file import map.
    pub(crate) fn fim(&self) -> &'a FileImportMap<'db> {
        self.fim
    }
}

pub use source_scopes::java_null_marked;

/// Map a Java collection type (`java.util.List<T>`) to its read-only Kotlin
/// interface (`kotlin.collections.List<T>`), keeping type arguments and
/// nullability.
pub fn read_only_collection_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
        return None;
    };
    let fqn = fqn_dotted(db, *base);
    let ro_name = match fqn.as_str() {
        "java.lang.Iterable" | "kotlin.collections.MutableIterable" => "Iterable",
        "java.util.Collection" | "kotlin.collections.MutableCollection" => "Collection",
        "java.util.List" | "kotlin.collections.MutableList" => "List",
        "java.util.Set" | "kotlin.collections.MutableSet" => "Set",
        "java.util.Map" | "kotlin.collections.MutableMap" => "Map",
        "java.util.Iterator" | "kotlin.collections.MutableIterator" => "Iterator",
        "java.util.ListIterator" | "kotlin.collections.MutableListIterator" => "ListIterator",
        _ => return None,
    };
    let ro_base = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, ro_name)?;
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: ro_base,
            args: args.clone(),
            outer: *outer,
        },
        ty.nullability(db),
    ))
}

/// Mode-aware nullability decision for one Java type position.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct NullabilityDecision {
    nullability: Nullability,
    level: JavaAnnotationReportLevel,
    /// Whether `NotNull` on a `TypeParam` promotes to `T & Any` (true for
    /// explicit `@NonNull` and JSR-305 defaults; false for JSpecify
    /// `@NullMarked`, where a bare type variable stays `T`, as null as its
    /// argument). A non-null source bound can also require `T & Any`.
    definitely_non_null_type_param: bool,
}

/// Apply mode-aware Java nullability/mutability enhancement to a Java
/// method/constructor's resolved parameter types and return type when read
/// from a Kotlin file.
pub fn enhance_java_member_signature<'db>(
    ctx: NullabilityScope<'_, 'db>,
    owner: TypeId<'db>,
    member_index: u32,
    param_refs: &[TypeRef],
    ret_ref: Option<&TypeRef>,
    params: &mut [Type<'db>],
    ret: &mut Option<Type<'db>>,
) {
    if ctx.fim.language == vlie_core::Language::Java
        || vlie_declaration_index::declaring_language(ctx.db, ctx.view, owner)
            != Some(vlie_core::Language::Java)
    {
        return;
    }
    let settings = vlie_salsa::java_nullability_settings_of(ctx.db, ctx.file);
    let mut flexible = inherited::FlexibleSignature::default();
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file_id) => {
            let Some(sf) = ctx.db.lookup_file(file_id) else {
                return;
            };
            if sf.language(ctx.db) != vlie_core::Language::Java {
                return;
            }
            let tree = ctx.declarations(sf);
            let owner_fim = vlie_name_resolution::file_import_map(ctx.db, sf);
            let Some(class_item) =
                vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db))
            else {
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
                    if class_item.kind == vlie_item_tree::ClassKind::Record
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
                MemberItem::Method(m) => {
                    let anns: &[Annotation] = if component_annotations.is_empty() {
                        &m.annotations
                    } else {
                        &component_annotations
                    };
                    (
                        anns,
                        m.params.iter().map(|p| p.annotations.as_ref()).collect(),
                    )
                }
                MemberItem::Constructor(c) => (
                    &c.annotations,
                    c.params.iter().map(|p| p.annotations.as_ref()).collect(),
                ),
                _ => return,
            };
            let defaults = source::collect_scope_defaults(
                ctx.db,
                ctx.view,
                owner,
                &owner_fim,
                &settings,
                member_anns,
            );
            let env = source::SourceEnhanceEnv {
                ctx,
                owner_fim: &owner_fim,
                settings: &settings,
                defaults: &defaults,
            };
            for (i, param_ty) in params.iter_mut().enumerate() {
                let p_ref = param_refs.get(i);
                let p_anns = param_anns.get(i).copied().unwrap_or(&[]);
                let enhanced = env.enhance_parameter(*param_ty, p_ref, p_anns);
                *param_ty = enhanced.ty;
                flexible.params.push(enhanced.flexibility);
            }
            if let Some(ret_ty) = ret.as_mut() {
                let enhanced = env.enhance_type(
                    *ret_ty,
                    ret_ref,
                    member_anns,
                    JavaTypePosition::MethodReturn,
                );
                *ret_ty = enhanced.ty;
                flexible.ret = enhanced.flexibility;
            }
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(owner);
            if let Some(info) = decl.java_member_nullability_info(ctx.db, member_index) {
                let env = BytecodeEnhanceEnv::new(ctx, &settings, &info.scopes);
                for (i, param_ty) in params.iter_mut().enumerate() {
                    let primitive = info.params_are_primitive.get(i).copied().unwrap_or(false);
                    let annotations = info.params.get(i).map_or(&[][..], Vec::as_slice);
                    let enhanced = if primitive {
                        (*param_ty).into()
                    } else {
                        env.enhance_type(*param_ty, annotations, JavaTypePosition::Parameter)
                    };
                    *param_ty = enhanced.ty;
                    flexible.params.push(enhanced.flexibility);
                }
                if let Some(ret_ty) = ret.as_mut()
                    && !info.return_is_primitive
                {
                    let enhanced =
                        env.enhance_type(*ret_ty, &info.member, JavaTypePosition::MethodReturn);
                    *ret_ty = enhanced.ty;
                    flexible.ret = enhanced.flexibility;
                }
            }
        }
        _ => {}
    }
    inherited::enhance(ctx, owner, member_index, params, ret, &flexible);
}

/// Apply mode-aware Java nullability/mutability enhancement to a Java field's
/// resolved type when read from a Kotlin file.
pub fn enhance_java_field_type<'db>(
    ctx: NullabilityScope<'_, 'db>,
    owner: TypeId<'db>,
    member_index: u32,
    ty: Type<'db>,
) -> Type<'db> {
    if ctx.fim.language == vlie_core::Language::Java
        || vlie_declaration_index::declaring_language(ctx.db, ctx.view, owner)
            != Some(vlie_core::Language::Java)
    {
        return ty;
    }
    let settings = vlie_salsa::java_nullability_settings_of(ctx.db, ctx.file);
    match owner.origin(ctx.db) {
        DeclOrigin::Source(file_id) => {
            let Some(sf) = ctx.db.lookup_file(file_id) else {
                return ty;
            };
            if sf.language(ctx.db) != vlie_core::Language::Java {
                return ty;
            }
            let tree = ctx.declarations(sf);
            let owner_fim = vlie_name_resolution::file_import_map(ctx.db, sf);
            let Some(class_item) =
                vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db))
            else {
                return ty;
            };
            let Some(MemberItem::Field(field)) = class_item.members.get(member_index as usize)
            else {
                return ty;
            };
            let field_anns: &[Annotation] = if field.annotations.is_empty()
                && class_item.kind == vlie_item_tree::ClassKind::Record
                && let Some(rc) = class_item
                    .record_components
                    .iter()
                    .find(|c| c.name == field.name)
            {
                &rc.annotations
            } else {
                &field.annotations
            };
            let defaults = source::collect_scope_defaults(
                ctx.db, ctx.view, owner, &owner_fim, &settings, field_anns,
            );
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
                JavaTypePosition::Field,
            )
            .ty
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(owner);
            let Some(info) = decl.java_member_nullability_info(ctx.db, member_index) else {
                return ty;
            };
            if info.return_is_primitive {
                return ty;
            }
            BytecodeEnhanceEnv::new(ctx, &settings, &info.scopes)
                .enhance_type(ty, &info.member, JavaTypePosition::Field)
                .ty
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
pub fn adapt_explicit_java_type_args<'db>(
    ctx: NullabilityScope<'_, 'db>,
    callee_is_java: bool,
    witnesses: &[Type<'db>],
) -> Vec<Type<'db>> {
    if !callee_is_java || ctx.fim.language == vlie_core::Language::Java {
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

// ── Qualifiers of one position ──────────────────────────────────────────────

/// The type of a Java declaration at one position, and which of its positions
/// stay platform types even where an overridden declaration states a
/// nullability.
pub(crate) struct Enhanced<'db> {
    pub(crate) ty: Type<'db>,
    flexibility: Flexibility,
}

impl<'db> From<Type<'db>> for Enhanced<'db> {
    fn from(ty: Type<'db>) -> Self {
        Self {
            ty,
            flexibility: Flexibility::default(),
        }
    }
}

/// Whether the bounds of a declaration's type variables show the annotations
/// written on them. Those of a class file don't.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum VariableBounds {
    Annotated,
    Bare,
}

/// What the annotations of one Java type come to in the compilation that
/// reads it, before the default of its scope.
pub(crate) struct Qualifiers {
    pub(crate) nullness: Option<JavaQualifier<JavaNullness>>,
    pub(crate) read_only: Option<JavaQualifier<()>>,
}

impl Qualifiers {
    /// Give `base`, a type of platform nullability, these qualifiers, or the
    /// nullability of `default` where its annotations come to none. `inside`
    /// has the positions inside it that stay platform types.
    pub(crate) fn apply<'db>(
        &self,
        ctx: NullabilityScope<'_, 'db>,
        base: Type<'db>,
        default: Option<&JavaScopeDefault>,
        bounds: VariableBounds,
        inside: Flexibility,
    ) -> Enhanced<'db> {
        let db = ctx.db;
        let nullness = self.nullness.or(default.map(|default| default.nullness));
        let stated = nullness.and_then(|qualifier| {
            let nullability = match qualifier.value {
                JavaNullness::NonNull => Nullability::NotNull,
                JavaNullness::Nullable => Nullability::Nullable,
                JavaNullness::Unspecified => return None,
            };
            let mut definitely_non_null_type_param = nullability == Nullability::NotNull;
            if self.nullness.is_none()
                && default.is_some_and(|default| default.keeps_type_variables)
                && let TypeKind::TypeParam { owner, index } = base.kind(db)
            {
                // A warning-mode `@NullMarked` makes no claim about bare T.
                if qualifier.for_warning {
                    return None;
                }
                // Only source bounds carry enough information to prove
                // that the argument itself must be non-null.
                definitely_non_null_type_param =
                    bounds == VariableBounds::Annotated && has_non_null_bound(ctx, *owner, *index);
            }
            Some(NullabilityDecision {
                nullability,
                level: qualifier.level(),
                definitely_non_null_type_param,
            })
        });
        Enhanced {
            ty: apply_top_level_decisions(
                ctx,
                base,
                stated,
                self.read_only.map(|read_only| read_only.level()),
            ),
            flexibility: Flexibility {
                here: nullness.is_some_and(is_unspecified_strictly),
                ..inside
            },
        }
    }
}

fn is_unspecified_strictly(nullness: JavaQualifier<JavaNullness>) -> bool {
    nullness.value == JavaNullness::Unspecified && !nullness.for_warning
}

/// The positions inside a type in the scope of `defaults` that stay platform
/// types, where `inside` lists the ones that can have annotations.
fn flexibility_inside(defaults: &JavaScopeDefaults, inside: Vec<Flexibility>) -> Flexibility {
    Flexibility {
        here: false,
        inside,
        elsewhere: defaults
            .get(JavaTypePosition::Nested)
            .is_some_and(|default| is_unspecified_strictly(default.nullness)),
    }
}

/// A written bound in a null-marked scope excludes null unless annotated
/// nullable. An absent or unresolved bound gives no such evidence.
fn has_non_null_bound<'db>(ctx: NullabilityScope<'_, 'db>, owner: TypeId<'db>, index: u16) -> bool {
    vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(ctx.db, ctx.view, owner, index)
        .is_some_and(|bounds| {
            bounds.iter().any(|bound| {
                !bound.has_error(ctx.db) && bound.nullability(ctx.db) != Nullability::Nullable
            })
        })
}

// ── Bytecode enhancement ────────────────────────────────────────────────────

/// Shared context for enhancing the types of a Java class file's member.
struct BytecodeEnhanceEnv<'a, 'db> {
    ctx: NullabilityScope<'a, 'db>,
    settings: &'a JavaNullabilitySettings,
    scopes: &'a vlie_declaration_types::JavaNullabilityScopes,
    defaults: JavaScopeDefaults,
}

impl<'a, 'db> BytecodeEnhanceEnv<'a, 'db> {
    fn new(
        ctx: NullabilityScope<'a, 'db>,
        settings: &'a JavaNullabilitySettings,
        scopes: &'a vlie_declaration_types::JavaNullabilityScopes,
    ) -> Self {
        let mut defaults = JavaScopeDefaults::default();
        for scope in &scopes.annotations {
            defaults.enter(
                settings,
                scope
                    .iter()
                    .filter_map(|fqn| settings.scope_default_of(fqn)),
            );
        }
        Self {
            ctx,
            settings,
            scopes,
            defaults,
        }
    }

    fn enhance_type(
        &self,
        ty: Type<'db>,
        annotations: &[JavaTypeAnnotation],
        position: JavaTypePosition,
    ) -> Enhanced<'db> {
        let db = self.ctx.db;
        // The declared types carry the nullability of a reader without
        // options only where an annotation or a scope states one.
        let states_nothing = annotations.is_empty() && self.scopes.annotations.is_empty();
        if states_nothing
            || matches!(
                ty.kind(db),
                TypeKind::Primitive(_) | TypeKind::Unit | TypeKind::Error | TypeKind::Never
            )
        {
            return ty.into();
        }
        let nested = self
            .defaults
            .get(JavaTypePosition::Nested)
            .map(|default| default.nullness)
            .filter(|nullness| nullness.value == JavaNullness::NonNull);
        let ty = if nested.is_some() || self.scopes.null_marked {
            let level = nested.map_or(JavaAnnotationReportLevel::Ignore, |n| n.level());
            adapt_null_marked_children(db, self.ctx.view, ty, level)
        } else {
            ty
        };
        let qualifiers = Qualifiers {
            nullness: JavaQualifier::agreed(
                annotations
                    .iter()
                    .filter_map(|a| self.settings.nullness_of(&a.fqn, a.when.as_deref())),
            ),
            read_only: JavaQualifier::agreed(
                annotations
                    .iter()
                    .filter_map(|a| self.settings.read_only_of(&a.fqn)),
            ),
        };
        qualifiers.apply(
            self.ctx,
            ty.without_warning_enhancement(db)
                .with_top_nullability(db, Nullability::Unknown),
            self.defaults.get(position),
            VariableBounds::Bare,
            flexibility_inside(&self.defaults, Vec::new()),
        )
    }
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
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
    level: JavaAnnotationReportLevel,
) -> Type<'db> {
    let adapt_child = |child: Type<'db>| -> Type<'db> {
        let child = adapt_null_marked_children(db, view, child, level);
        if matches!(
            child.kind(db),
            TypeKind::Primitive(_) | TypeKind::Unit | TypeKind::Error | TypeKind::Never
        ) {
            return child;
        }
        let null = child.nullability(db);
        if matches!(child.kind(db), TypeKind::TypeParam { .. }) {
            // The variable itself, which only a strict default says is as
            // null as its argument.
            return if level == JavaAnnotationReportLevel::Strict || null != Nullability::NotNull {
                child
            } else {
                child.with_top_nullability(db, Nullability::Unknown)
            };
        }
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
        _ => {
            return match vlie_type_views::kotlin_view::array_element(db, view, ty) {
                Some(element) => {
                    vlie_type_views::kotlin_view::with_array_element(db, ty, adapt_child(element))
                }
                None => ty,
            };
        }
    };
    Type::new_with_warning(db, kind, ty.nullability(db), ty.warning_enhancement(db))
}

/// Apply resolved nullability and optional `mutability` mode decisions to a
/// flexible Java type `base`.
fn apply_top_level_decisions<'db>(
    ctx: NullabilityScope<'_, 'db>,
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
            read_only_collection_type(db, ctx.view, flex_base)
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
    view: vlie_declaration_index::ClassViewKey<'db>,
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
        return vlie_type_hierarchy::kotlin_nullability::definitely_non_null(db, view, ty);
    }
    with_java_top_nullability(db, view, ty.without_warning_enhancement(db), nullability)
}

/// A Java reference array has flexible Kotlin projections even when its
/// nullability is rigid. Enhance both ends of that interval, because Kotlin
/// subtyping and receiver checking read the bounds themselves. Unknown
/// restores the ordinary platform interval without changing its elements.
fn with_java_top_nullability<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
    nullability: Nullability,
) -> Type<'db> {
    if let TypeKind::Flexible { lower, upper } = ty.kind(db)
        && vlie_type_views::kotlin_view::array_element(db, view, *lower).is_some()
        && vlie_type_views::kotlin_view::array_element(db, view, *upper).is_some()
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

/// Fqn dotted.
pub fn fqn_dotted(db: &dyn Db, tid: TypeId<'_>) -> SmolStr {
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
