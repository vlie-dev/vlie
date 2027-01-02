// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope-level nullability defaults (`module-info.java`, `package-info.java`,
//! enclosing classes, members and parameters) and Java source annotation
//! resolution for Kotlin callers.

use smol_str::SmolStr;
use vlie_core::{
    JavaAnnotationKind, JavaAnnotationReportLevel, JavaNullabilitySettings, JavaNullness,
    JavaQualifier, JavaScopeDefault, JavaScopeDefaults, JavaTypePositions,
    java_nullness_annotation,
};
use vlie_declaration_index::ClassViewKey;
use vlie_item_tree::{Annotation, TypeRef};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Nullability, TypeKind};

use super::{Qualifiers, fqn_dotted};

/// Whether an unannotated type in a signature of the Java class `owner` is
/// non-null, as the innermost JSpecify annotation of the class, the classes
/// enclosing it, its package and its module decides: `@NullMarked`, and not
/// `@NullUnmarked`.
pub fn java_null_marked<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, owner: TypeId<'db>) -> bool {
    match owner.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file).is_some_and(|file| {
            let imports = vlie_name_resolution::file_import_map(db, file);
            // Override generation needs the declaration's marking even when
            // the caller ignores annotations. A single scope carrying both
            // `@NullMarked` and `@NullUnmarked` is conflicting and leaves the
            // scope unmarked per JSpecify.
            let mut marked = false;
            visit_class_scopes(db, view, owner, &imports, |imports, annotations| {
                let mut saw_marked = false;
                let mut saw_unmarked = false;
                for ann in annotations {
                    let Some((_, fqn)) = resolve_annotation_target(db, view, imports, ann) else {
                        continue;
                    };
                    match fqn.as_str() {
                        "org.jspecify.annotations.NullMarked"
                        | "org.jspecify.nullness.NullMarked" => saw_marked = true,
                        "org.jspecify.annotations.NullUnmarked" => saw_unmarked = true,
                        _ => {}
                    }
                }
                if saw_marked && saw_unmarked {
                    marked = false;
                } else if saw_marked {
                    marked = true;
                } else if saw_unmarked {
                    marked = false;
                }
            });
            marked
        }),
        DeclOrigin::Bytecode => {
            vlie_declaration_index::type_decl_in(db, view, owner).java_class_null_marked(db)
        }
        _ => false,
    }
}

/// Visit the scopes of the class from outermost to innermost.
fn visit_class_scopes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    owner_fim: &FileImportMap<'db>,
    mut visit: impl FnMut(&FileImportMap<'db>, &[Annotation]),
) {
    if let DeclOrigin::Source(owner_file) = owner.origin(db) {
        if let Some(mod_file) = vlie_declaration_index::owning_module_info_file(db, owner_file)
            && let Some(mod_sf) = db.lookup_file(mod_file)
        {
            let mod_tree = vlie_declaration_index::declarations_in(db, view, mod_sf);
            if !mod_tree.file_annotations.is_empty() {
                let mod_fim = vlie_name_resolution::file_import_map(db, mod_sf);
                visit(&mod_fim, &mod_tree.file_annotations);
            }
        }
        let pkg = owner.fqn(db).package;
        if let Some(pkg_file) =
            vlie_declaration_index::package_info_file(db, owner_file, pkg.as_str())
            && let Some(pkg_sf) = db.lookup_file(pkg_file)
        {
            let pkg_tree = vlie_declaration_index::declarations_in(db, view, pkg_sf);
            if !pkg_tree.file_annotations.is_empty() {
                let pkg_fim = vlie_name_resolution::file_import_map(db, pkg_sf);
                visit(&pkg_fim, &pkg_tree.file_annotations);
            }
        }
    }

    let mut chain: Vec<TypeId<'db>> = Vec::new();
    let mut cur = Some(owner);
    while let Some(c) = cur {
        chain.push(c);
        cur = vlie_type_hierarchy::supertypes::lexically_enclosing_class(db, c);
    }
    // Walk outermost -> innermost so inner annotations override outer ones.
    for tid in chain.into_iter().rev() {
        let DeclOrigin::Source(file_id) = tid.origin(db) else {
            continue;
        };
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        let tree = vlie_declaration_index::declarations_in(db, view, sf);
        let Some(cls) = vlie_declaration_index::class_item_for_fqn(tree, &tid.fqn(db)) else {
            continue;
        };
        visit(owner_fim, &cls.annotations);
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
    settings: &JavaNullabilitySettings,
    member_anns: &[Annotation],
) -> JavaScopeDefaults {
    let mut defaults = JavaScopeDefaults::default();
    visit_class_scopes(db, view, owner, owner_fim, |imports, annotations| {
        apply_scope_annotations(db, view, imports, settings, annotations, &mut defaults);
    });
    apply_scope_annotations(db, view, owner_fim, settings, member_anns, &mut defaults);
    defaults
}

pub(super) fn apply_scope_annotations<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner_fim: &FileImportMap<'db>,
    settings: &JavaNullabilitySettings,
    annotations: &[Annotation],
    defaults: &mut JavaScopeDefaults,
) {
    let declared = annotations.iter().filter_map(|ann| {
        let (tid, fqn) = resolve_annotation_target(db, view, owner_fim, ann)?;
        settings
            .scope_default_of(&fqn)
            .or_else(|| resolve_custom_type_qualifier_default(db, view, settings, tid?, &fqn))
    });
    defaults.enter(settings, declared);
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
    let resolved = vlie_type_hierarchy::type_resolve::resolve_type_ref_impl(db, owner_fim, &tr);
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
            .map(vlie_item_tree::Name::as_str)
            .chain([ann.name.as_str()])
            .collect::<Vec<_>>()
            .join(".");
        return Some((None, SmolStr::new(&dotted)));
    }
    if let Some(targets) = owner_fim.explicit.get(ann.name.as_str()) {
        for target in targets {
            if let vlie_name_resolution::ImportTarget::Type(tid) = target {
                return Some((Some(*tid), fqn_dotted(db, *tid)));
            }
        }
    }
    // Check unresolved explicit imports in the file's ItemTree directly.
    if let Some(sf) = db.lookup_file(owner_fim.file) {
        let tree = vlie_declaration_index::declarations_in(db, view, sf);
        for imp in &tree.imports {
            if let vlie_item_tree::ImportItem::Named { path, .. } = imp
                && path
                    .last()
                    .is_some_and(|last| last.as_str() == ann.name.as_str())
            {
                let dotted = path
                    .iter()
                    .map(vlie_item_tree::Name::as_str)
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
                    let is_type_use = |arg: &vlie_item_tree::AnnotationArgument| {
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
    vlie_declaration_index::type_decl_in(db, view, tid)
        .class_file_targets(db)
        .is_some_and(|targets| targets.iter().any(|target| target == "TYPE_USE"))
}

/// Resolve both qualifiers of a source annotation in the caller's compilation.
pub(super) fn resolve_java_annotation<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner_fim: &FileImportMap<'db>,
    ann: &Annotation,
    settings: &JavaNullabilitySettings,
) -> Option<Qualifiers> {
    let (tid, fqn) = resolve_annotation_target(db, view, owner_fim, ann)?;
    let nullness = if java_nullness_annotation(&fqn, None).is_some() {
        settings.nullness_of(&fqn, jsr305_when_arg(ann))
    } else if let Some(ann_tid) = tid
        && let Some((nullness, under_migration)) =
            resolve_custom_type_qualifier_nickname(db, view, ann_tid)
    {
        let level =
            settings.report_level_for(&fqn, JavaAnnotationKind::Jsr305Qualifier, under_migration);
        JavaQualifier::at_level(nullness, level)
    } else {
        None
    };
    Some(Qualifiers {
        nullness,
        read_only: settings.read_only_of(&fqn),
    })
}

fn jsr305_when_arg(ann: &Annotation) -> Option<&str> {
    ann.arguments.iter().find_map(|arg| {
        let matches_when = arg.name.as_ref().is_none_or(|n| n.as_str() == "when");
        matches_when
            .then(|| arg.enum_constant.as_ref().map(vlie_item_tree::Name::as_str))
            .flatten()
    })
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
    let tree = vlie_declaration_index::declarations_in(db, view, sf);
    let annotations = &vlie_declaration_index::class_item_for_fqn(tree, &tid.fqn(db))?.annotations;
    let fim = vlie_name_resolution::file_import_map(db, sf);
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

/// What a `@TypeQualifierNickname` annotation declared in source stands for,
/// with the level its `@UnderMigration` states.
fn resolve_custom_type_qualifier_nickname<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<(JavaNullness, Option<JavaAnnotationReportLevel>)> {
    let (fim, annotations) = source_annotation_annotations(db, view, tid)?;
    let mut has_nickname = false;
    let mut nullness = None;
    for meta in annotations {
        let Some((_, meta_fqn)) = resolve_annotation_target(db, view, &fim, meta) else {
            continue;
        };
        if meta_fqn == "javax.annotation.meta.TypeQualifierNickname" {
            has_nickname = true;
        } else if let Some(n) = java_nullness_annotation(&meta_fqn, jsr305_when_arg(meta)) {
            nullness = Some(n);
        }
    }
    if !has_nickname {
        return None;
    }
    let under_migration = extract_under_migration(db, view, &fim, annotations);
    Some((nullness?, under_migration))
}

/// The default that a `@TypeQualifierDefault` annotation declared in source
/// gives its scope in a compilation with `settings`.
fn resolve_custom_type_qualifier_default<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    settings: &JavaNullabilitySettings,
    tid: TypeId<'db>,
    fqn: &SmolStr,
) -> Option<JavaScopeDefault> {
    let (fim, annotations) = source_annotation_annotations(db, view, tid)?;
    let mut positions = JavaTypePositions::default();
    let mut nullness = None;
    for meta in annotations {
        let Some((meta_tid, meta_fqn)) = resolve_annotation_target(db, view, &fim, meta) else {
            continue;
        };
        if meta_fqn == "javax.annotation.meta.TypeQualifierDefault" {
            for arg in &meta.arguments {
                collect_element_types(arg, &mut positions);
            }
        } else if let Some(n) = java_nullness_annotation(&meta_fqn, jsr305_when_arg(meta)) {
            nullness = Some(n);
        } else if let Some(m_tid) = meta_tid
            && let Some((n, _)) = resolve_custom_type_qualifier_nickname(db, view, m_tid)
        {
            nullness = Some(n);
        }
    }
    if positions.is_empty() {
        return None;
    }
    let under_migration = extract_under_migration(db, view, &fim, annotations);
    let level =
        settings.report_level_for(fqn, JavaAnnotationKind::Jsr305Qualifier, under_migration);
    Some(JavaScopeDefault {
        nullness: JavaQualifier::at_level(nullness?, level)?,
        positions,
        keeps_type_variables: false,
    })
}

fn collect_element_types(
    arg: &vlie_item_tree::AnnotationArgument,
    positions: &mut JavaTypePositions,
) {
    if let Some(name) = &arg.enum_constant {
        positions.insert_element_type(name.as_str());
    }
    for element in arg.elements.iter().flatten() {
        collect_element_types(element, positions);
    }
}
