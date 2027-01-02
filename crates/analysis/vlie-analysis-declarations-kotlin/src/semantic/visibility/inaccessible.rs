// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A written type that names a class or a typealias its visibility hides from
//! the place that writes it (`K04004`).

use smol_str::SmolStr;
use vlie_declaration_index::{TypeAliasLoc, TypeParameterScope};
use vlie_declarations_kotlin::{ClassifierLookup, ClassifierScope};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{Name, TypeRef, Visibility};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::{is_class_like, is_same_or_subclass};
use crate::semantic::receivers::{self, direct_supertype_nodes};
use crate::semantic::resolution::{user_type_name_token, user_type_segments};
use vlie_analysis_semantic_context::semantic::common::{declared_class, is_kotlin_local};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// K04004 — a type written in a type position resolves to a class its
/// visibility hides from there. Inference reports the ones a value names.
pub struct KotlinInaccessibleTypeCheck;

impl SemanticCheck for KotlinInaccessibleTypeCheck {
    fn name(&self) -> &'static str {
        "KotlinInaccessibleTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInaccessibleType]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinInaccessibleTypeVisitor)
    }
}

struct KotlinInaccessibleTypeVisitor;

impl SemanticVisitor for KotlinInaccessibleTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_USER_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let type_ref = vlie_item_tree::kotlin_type_ref(node);
        let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        else {
            return;
        };
        // A hidden class hides what it declares, and the outermost one is the
        // segment to report.
        let hidden = (0..qualifier.len()).find_map(|index| {
            let prefix = TypeRef::named(qualifier[..index].to_vec(), qualifier[index].clone());
            let class = cx.resolve_type_ref_at(node, &prefix)?;
            let visibility = hidden_type_visibility(cx, node, class)?;
            let at = user_type_segments(node).nth(index)?;
            Some((at, &qualifier[index], visibility))
        });
        let hidden = hidden.or_else(|| {
            let class = cx.resolve_type_ref_at(node, &type_ref)?;
            let visibility = match cx.type_alias_loc_at(node, &type_ref) {
                Some(alias) => hidden_alias_visibility(cx, alias),
                None => hidden_member_alias_visibility(cx, node, qualifier, name)
                    .or_else(|| hidden_type_visibility(cx, node, class)),
            }?;
            Some((user_type_name_token(node)?, name, visibility))
        });
        if let Some((at, name, visibility)) = hidden {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KInaccessibleType,
                at.text_range(),
                [SmolStr::new(name.as_str()), SmolStr::new_static(visibility)],
            ));
        }
    }
}

/// The visibility of the top-level source typealias `alias` when it hides the
/// alias from this file. Name lookup leaves out a private one of another file,
/// and a class member that isn't accessible.
fn hidden_alias_visibility(
    cx: &SemanticContext<'_>,
    alias: TypeAliasLoc<'_>,
) -> Option<&'static str> {
    let db = cx.db();
    let from = cx.file().file_id(db);
    let TypeAliasLoc::Source { file, .. } = alias else {
        return None;
    };
    let visibility = vlie_declarations_kotlin::type_alias_decl(db, from, alias)?.visibility;
    (visibility == Visibility::Internal && !vlie_salsa::can_read_internal(db, from, file))
        .then_some("internal")
}

/// The visibility of the member typealias that a name written at `at` denotes
/// when nothing accessible has the name.
fn hidden_member_alias_visibility(
    cx: &SemanticContext<'_>,
    at: &SyntaxNode,
    qualifier: &[Name],
    name: &Name,
) -> Option<&'static str> {
    let db = cx.db();
    let file = cx.file().file_id(db);
    let enclosing = cx
        .class_at(&cx.import_map(), at)
        .map(|class| vlie_declarations_kotlin::class_and_enclosing(db, class))
        .unwrap_or_default();
    let scope = ClassifierScope {
        file,
        enclosing: &enclosing,
        type_params: &[],
        header: None,
        type_parameters: TypeParameterScope::for_file(db, file),
    };
    let accessible = vlie_declarations_kotlin::lookup_kotlin_classifier(db, scope, qualifier, name);
    if accessible != ClassifierLookup::Unresolved {
        return None;
    }
    let found = vlie_declarations_kotlin::lookup_kotlin_classifier_including_inaccessible(
        db, scope, qualifier, name,
    );
    let ClassifierLookup::Alias(alias @ TypeAliasLoc::Member { owner, .. }) = found else {
        return None;
    };
    match vlie_declarations_kotlin::type_alias_decl(db, file, alias)?.visibility {
        Visibility::Private => Some("private"),
        Visibility::Internal => Some("internal"),
        Visibility::Protected => hidden_protected(cx, at, owner).then_some("protected"),
        Visibility::Public | Visibility::PackagePrivate => None,
    }
}

/// The visibility of `class` when it hides the class from `at`, using
/// the same origin-aware access rule as expression resolution.
fn hidden_type_visibility<'db>(
    cx: &SemanticContext<'db>,
    at: &SyntaxNode,
    class: TypeId<'db>,
) -> Option<&'static str> {
    let db = cx.db();
    let from = cx.file().file_id(db);
    let visibility = cx.type_decl(class).visibility(db);
    let hidden = class.fqn(db);
    // A private nested source class is visible inside its declaring class, and
    // a companion object's one inside the class around the companion too.
    if visibility == Visibility::Private
        && matches!(class.origin(db), DeclOrigin::Source(_))
        && hidden.class_path.len() > 1
    {
        let (_, declaring) = hidden.class_path.split_last()?;
        for node in at
            .ancestors()
            .filter(|node| is_class_like(node.kind()) && !is_kotlin_local(node))
        {
            let Some(around) = declared_class(cx, &node) else {
                continue;
            };
            let companion = vlie_declaration_index::companion_type_id_in(db, cx.view(), around);
            if [Some(around), companion].into_iter().flatten().any(|id| {
                let id = id.fqn(db);
                id.package == hidden.package && id.class_path[..] == *declaring
            }) {
                return None;
            }
        }
        return Some("private");
    }
    if visibility == Visibility::Protected {
        return hidden_protected_type(cx, at, class).then_some("protected");
    }
    let from_package = cx
        .import_map()
        .package
        .as_ref()
        .map(|package| {
            package
                .segments()
                .iter()
                .map(|segment| segment.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    if vlie_name_resolution::visible_by_origin(db, class, visibility, from, &from_package) {
        return None;
    }
    match visibility {
        Visibility::Private => Some("private"),
        Visibility::Internal => Some("internal"),
        Visibility::PackagePrivate => Some("package-private"),
        _ => None,
    }
}

/// Whether the nested class `class`, declared `protected` in Kotlin source, is
/// hidden from `at`.
fn hidden_protected_type<'db>(
    cx: &SemanticContext<'db>,
    at: &SyntaxNode,
    class: TypeId<'db>,
) -> bool {
    let db = cx.db();
    let in_kotlin = matches!(
        class.origin(db),
        DeclOrigin::Source(file)
            if db.lookup_file(file).is_some_and(|file| file.language(db).is_kotlin())
    );
    in_kotlin
        && vlie_declarations_kotlin::class_and_enclosing(db, class)
            .get(1)
            .is_some_and(|&declaring| hidden_protected(cx, at, declaring))
}

/// Whether a protected member of `declaring` is hidden from `at`: no class
/// around `at` is the one that declares it, the class that has the declaring
/// one as its companion object, or a subclass of the declaring one. The
/// supertypes of a class stand around it, and an unresolved one could be a
/// subclass.
fn hidden_protected<'db>(
    cx: &SemanticContext<'db>,
    at: &SyntaxNode,
    declaring: TypeId<'db>,
) -> bool {
    !at.ancestors()
        .zip(at.ancestors().skip(1))
        .filter(|(from, node)| {
            receivers::is_class_like(node.kind()) && from.kind() != SyntaxKind::KT_SUPER_TYPE_LIST
        })
        .any(|(_, node)| {
            declared_class(cx, &node).is_some_and(|class| {
                class == declaring
                    || vlie_declaration_index::companion_type_id_in(cx.db(), cx.view(), class)
                        == Some(declaring)
            }) || direct_supertype_nodes(&node).iter().any(|written| {
                cx.resolve_type_ref_at(written, &vlie_item_tree::kotlin_type_ref(written))
                    .is_none_or(|supertype| is_same_or_subclass(cx, supertype, declaring))
            })
        })
}
