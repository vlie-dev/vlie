// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope-level nullability defaults (`module-info.java`, `package-info.java`,
//! enclosing classes, members and parameters) and Java source annotation
//! resolution for Kotlin callers.

use smol_str::SmolStr;
use vlie_common::{
    JavaAnnotationKind, JavaAnnotationReportLevel, is_known_jsr305_qualifier_fqn,
    is_mutability_annotation_fqn,
};
use vlie_def::{Annotation, ClassViewKey, TypeRef};
use vlie_resolve::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{Nullability, TypeKind};

use super::source::{ResolvedQualifier, ScopeDefaults};
use super::{JavaTypeTarget, fqn_dotted};

/// Whether an unannotated type in a signature of the Java class `owner` is
/// non-null, as the innermost JSpecify annotation of the class, the classes
/// enclosing it, its package and its module decides: `@NullMarked`, and not
/// `@NullUnmarked`.
pub fn java_null_marked<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, owner: TypeId<'db>) -> bool {
    match owner.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file).is_some_and(|file| {
            let imports = vlie_resolve::file_import_map(db, file);
            let defaults = collect_scope_defaults(db, view, owner, &imports, &[]);
            matches!(defaults.null_marked, Some((true, _)))
        }),
        // A class file states the default of its scope with each member.
        DeclOrigin::Bytecode => {
            let class = vlie_def::type_decl_in(db, view, owner);
            class
                .members(db)
                .iter()
                .find_map(|member| class.java_member_nullability_info(db, member.member_index))
                .is_some_and(|info| info.class_default_fqn.is_some())
        }
        _ => false,
    }
}

/// Collect `@NullMarked` / `@NullUnmarked` and JSR-305 `@TypeQualifierDefault`
/// defaults from `owner`'s module (`module-info.java`), package
/// (`package-info.java`), lexically enclosing classes, owner and member
/// (outermost -> innermost, so inner annotations override outer ones).
pub(super) fn collect_scope_defaults<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    owner_fim: &FileImportMap<'db>,
    member_anns: &[Annotation],
) -> ScopeDefaults {
    let mut defaults = ScopeDefaults::default();
    if let DeclOrigin::Source(owner_file) = owner.origin(db) {
        if let Some(mod_file) = vlie_def::owning_module_info_file(db, owner_file)
            && let Some(mod_sf) = db.lookup_file(mod_file)
        {
            let mod_tree = vlie_def::declarations_in(db, view, mod_sf);
            if !mod_tree.file_annotations.is_empty() {
                let mod_fim = vlie_resolve::file_import_map(db, mod_sf);
                apply_scope_annotations(
                    db,
                    view,
                    &mod_fim,
                    &mod_tree.file_annotations,
                    &mut defaults,
                );
            }
        }
        let pkg = owner.fqn(db).package;
        if let Some(pkg_file) = vlie_def::package_info_file(db, owner_file, pkg.as_str())
            && let Some(pkg_sf) = db.lookup_file(pkg_file)
        {
            let pkg_tree = vlie_def::declarations_in(db, view, pkg_sf);
            if !pkg_tree.file_annotations.is_empty() {
                let pkg_fim = vlie_resolve::file_import_map(db, pkg_sf);
                apply_scope_annotations(
                    db,
                    view,
                    &pkg_fim,
                    &pkg_tree.file_annotations,
                    &mut defaults,
                );
            }
        }
    }

    let mut chain: Vec<TypeId<'db>> = Vec::new();
    let mut cur = Some(owner);
    while let Some(c) = cur {
        chain.push(c);
        cur = crate::supertypes::lexically_enclosing_class(db, c);
    }
    // Walk outermost -> innermost so inner annotations override outer ones.
    for tid in chain.into_iter().rev() {
        let DeclOrigin::Source(file_id) = tid.origin(db) else {
            continue;
        };
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        let tree = vlie_def::declarations_in(db, view, sf);
        let Some(cls) = vlie_def::class_item_for_fqn(tree, &tid.fqn(db)) else {
            continue;
        };
        apply_scope_annotations(db, view, owner_fim, &cls.annotations, &mut defaults);
    }
    apply_scope_annotations(db, view, owner_fim, member_anns, &mut defaults);
    defaults
}

pub(super) fn apply_scope_annotations<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner_fim: &FileImportMap<'db>,
    annotations: &[Annotation],
    defaults: &mut ScopeDefaults,
) {
    for ann in annotations {
        let Some((tid, fqn)) = resolve_annotation_target(db, view, owner_fim, ann) else {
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
            });
            continue;
        }
        if fqn == "javax.annotation.ParametersAreNullableByDefault" {
            defaults.param_default = Some(ResolvedQualifier {
                nullability: Some(Nullability::Nullable),
                fqn,
                kind: JavaAnnotationKind::Jsr305Qualifier,
                under_migration: None,
            });
            continue;
        }
        if fqn == "org.springframework.lang.NonNullApi" {
            let q = ResolvedQualifier {
                nullability: Some(Nullability::NotNull),
                fqn,
                kind: JavaAnnotationKind::Jsr305Qualifier,
                under_migration: None,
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
            });
            continue;
        }
        // Check custom JSR-305 `@TypeQualifierDefault` meta-annotations in workspace source.
        if let Some(ann_tid) = tid
            && let Some((q, targets)) =
                resolve_custom_type_qualifier_default(db, view, ann_tid, &fqn)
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
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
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
    let resolved = crate::context::resolve_type_ref_impl(db, owner_fim, &tr);
    if let TypeKind::Applied { base, .. } = resolved.kind(db)
        && !matches!(base.origin(db), DeclOrigin::Error)
    {
        return Some((Some(*base), fqn_dotted(db, *base)));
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
                return Some((Some(*tid), fqn_dotted(db, *tid)));
            }
        }
    }
    // Check unresolved explicit imports in the file's ItemTree directly.
    if let Some(sf) = db.lookup_file(owner_fim.file) {
        let tree = vlie_def::declarations_in(db, view, sf);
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
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner_fim: &FileImportMap<'db>,
    ann: &Annotation,
) -> bool {
    let Some((Some(tid), _)) = resolve_annotation_target(db, view, owner_fim, ann) else {
        return false;
    };
    if let Some((fim, annotations)) = source_annotation_annotations(db, view, tid) {
        return annotations.iter().any(|meta| {
            resolve_annotation_target(db, view, &fim, meta)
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
    vlie_def::type_decl_in(db, view, tid)
        .class_file_targets(db)
        .is_some_and(|targets| targets.iter().any(|target| target == "TYPE_USE"))
}

/// Resolve a Java source annotation usage into a nullability/mutability fact.
pub(super) fn resolve_java_annotation<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner_fim: &FileImportMap<'db>,
    ann: &Annotation,
) -> Option<ResolvedQualifier> {
    let (tid, fqn) = resolve_annotation_target(db, view, owner_fim, ann)?;

    if is_mutability_annotation_fqn(&fqn) {
        return Some(ResolvedQualifier {
            nullability: None,
            fqn,
            kind: JavaAnnotationKind::Mutability,
            under_migration: None,
        });
    }

    if let Some(n) = direct_nullability(&fqn, ann) {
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
        });
    }

    // Check custom JSR-305 `@TypeQualifierNickname` in workspace source.
    if let Some(ann_tid) = tid {
        return resolve_custom_type_qualifier_nickname(db, view, ann_tid, &fqn);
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

/// A direct qualifier has the same meaning on a use, a nickname or a
/// default. Unknown forces a flexible type, while absence leaves the
/// enclosing scope in effect.
fn direct_nullability(fqn: &str, ann: &Annotation) -> Option<Nullability> {
    match fqn {
        "javax.annotation.Nonnull" => Some(match jsr305_when_arg(ann) {
            Some("MAYBE" | "NEVER") => Nullability::Nullable,
            Some("UNKNOWN") => Nullability::Unknown,
            _ => Nullability::NotNull,
        }),
        "org.jspecify.annotations.NullnessUnspecified"
        | "org.jspecify.nullness.NullnessUnspecified" => Some(Nullability::Unknown),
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
        "jakarta.annotation.Nonnull"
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

fn source_annotation_annotations<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<(std::sync::Arc<FileImportMap<'db>>, &'db [Annotation])> {
    let DeclOrigin::Source(file_id) = tid.origin(db) else {
        return None;
    };
    let sf = db.lookup_file(file_id)?;
    let tree = vlie_def::declarations_in(db, view, sf);
    let annotations = &vlie_def::class_item_for_fqn(tree, &tid.fqn(db))?.annotations;
    let fim = vlie_resolve::file_import_map(db, sf);
    Some((fim, annotations))
}

fn extract_under_migration<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    fim: &FileImportMap<'db>,
    anns: &[Annotation],
) -> Option<JavaAnnotationReportLevel> {
    for ann in anns {
        let Some((_, fqn)) = resolve_annotation_target(db, view, fim, ann) else {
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
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
    fqn: &SmolStr,
) -> Option<ResolvedQualifier> {
    let (fim, annotations) = source_annotation_annotations(db, view, tid)?;
    let mut has_nickname = false;
    let mut nullability = None;
    for meta in annotations {
        let Some((_, meta_fqn)) = resolve_annotation_target(db, view, &fim, meta) else {
            continue;
        };
        if meta_fqn == "javax.annotation.meta.TypeQualifierNickname" {
            has_nickname = true;
        } else if let Some(n) = direct_nullability(&meta_fqn, meta) {
            nullability = Some(n);
        }
    }
    if !has_nickname {
        return None;
    }
    let nullability = nullability?;
    let under_migration = extract_under_migration(db, view, &fim, annotations);
    Some(ResolvedQualifier {
        nullability: Some(nullability),
        fqn: fqn.clone(),
        kind: JavaAnnotationKind::Jsr305Qualifier,
        under_migration,
    })
}

fn resolve_custom_type_qualifier_default<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
    fqn: &SmolStr,
) -> Option<(ResolvedQualifier, Vec<JavaTypeTarget>)> {
    let (fim, annotations) = source_annotation_annotations(db, view, tid)?;
    let mut targets = Vec::new();
    let mut nullability = None;
    for meta in annotations {
        let Some((meta_tid, meta_fqn)) = resolve_annotation_target(db, view, &fim, meta) else {
            continue;
        };
        if meta_fqn == "javax.annotation.meta.TypeQualifierDefault" {
            for arg in &meta.arguments {
                collect_element_type_targets(arg, &mut targets);
            }
        } else if let Some(n) = direct_nullability(&meta_fqn, meta) {
            nullability = Some(n);
        } else if let Some(m_tid) = meta_tid
            && let Some(nick) = resolve_custom_type_qualifier_nickname(db, view, m_tid, &meta_fqn)
        {
            nullability = nick.nullability;
        }
    }
    if targets.is_empty() {
        return None;
    }
    let nullability = nullability?;
    let under_migration = extract_under_migration(db, view, &fim, annotations);
    Some((
        ResolvedQualifier {
            nullability: Some(nullability),
            fqn: fqn.clone(),
            kind: JavaAnnotationKind::Jsr305Qualifier,
            under_migration,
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
