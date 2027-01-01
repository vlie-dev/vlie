// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The completion items of members (SPC-0300).

use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::{MemberItem, TypeRef};
use vlie_hir_queries::{DefKind, MemberId};
use vlie_salsa::{Db, DeclOrigin};
use vlie_type_model::Type;

use super::members::members;
use super::{CompletionItem, CompletionKind, Site, expected};
use crate::navigation::{def_target, type_decl};
use crate::render::{
    TypeArguments, array_element, parameter_text, parameters, type_ref_text, vararg_parameter,
};
use crate::symbol::SymbolId;

pub(super) fn simple_item(label: String, kind: CompletionKind) -> CompletionItem {
    CompletionItem {
        label: label.into(),
        kind,
        detail: None,
        snippet: None,
        import: None,
        insert: None,
        deprecated: false,
        target: None,
        symbol: None,
        remove: None,
        stub: None,
        score: 0,
    }
}

/// The completion item of one member, with its signature as detail and a
/// snippet for a method.
pub(super) fn member_item<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
) -> Option<CompletionItem> {
    let decl = type_decl(db, view, member.owner);
    let found = decl.member(db, member.index)?;
    let (kind, detail, snippet) = match found.kind {
        MemberDeclKind::Method { .. } => {
            let params = parameters(db, view, member);
            let shown = parameter_texts(db, view, member, &params, kotlin).join(", ");
            let snippet = method_snippet(found.name.as_str(), &params, kotlin);
            let kind = if decl.is_kotlin_file_facade(db) {
                CompletionKind::Function
            } else {
                CompletionKind::Method
            };
            let returns = return_type(db, view, member).map(|t| type_ref_text(&t, kotlin));
            let detail = match returns {
                Some(r) if kotlin => format!("({shown}): {r}"),
                Some(r) => format!("{r} ({shown})"),
                None => format!("({shown})"),
            };
            (kind, Some(detail), Some(snippet))
        }
        MemberDeclKind::Field { .. } => (
            CompletionKind::Field,
            field_type(db, view, member).map(|t| type_ref_text(&t, kotlin)),
            None,
        ),
        MemberDeclKind::Property { .. } => (
            CompletionKind::Property,
            field_type(db, view, member).map(|t| type_ref_text(&t, kotlin)),
            None,
        ),
        MemberDeclKind::EnumConstant => (CompletionKind::EnumMember, None, None),
        MemberDeclKind::Constructor { .. } => return None,
    };
    // The item leads to the declaration the member stands for, a Kotlin
    // property for its Java getter (ADR-0679).
    let symbol = crate::symbol::declared_symbol(
        db,
        view,
        &crate::symbol::member_symbol(member.owner, &found),
    );
    let target = def_target(db, &symbol);
    let id = SymbolId::of_in(db, view.declared(), &symbol);
    Some(CompletionItem {
        label: found.name.as_str().into(),
        kind,
        detail,
        snippet,
        import: None,
        insert: None,
        deprecated: found
            .annotations
            .iter()
            .any(|a| a.simple_name_is("Deprecated")),
        target,
        symbol: id,
        remove: None,
        stub: None,
        score: 0,
    })
}

/// Each of `params`, those of `member`, as its language declares it.
pub(super) fn parameter_texts<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: MemberId<'db>,
    params: &[(Option<String>, TypeRef)],
    kotlin: bool,
) -> Vec<String> {
    let vararg = vararg_parameter(db, view, member, kotlin);
    params
        .iter()
        .enumerate()
        .map(|(index, (name, ty))| {
            let vararg = vararg == Some(index);
            let ty = if vararg { array_element(ty) } else { ty };
            let arguments = TypeArguments::default();
            parameter_text(name.as_deref(), ty, vararg, kotlin, &arguments)
        })
        .collect()
}

/// `name(${1:a}, ${2:b})$0`, or `name()` with no parameters. A parameter
/// no name is known for shows its type, which says more than a number.
pub(super) fn method_snippet(
    name: &str,
    params: &[(Option<String>, TypeRef)],
    kotlin: bool,
) -> String {
    if params.is_empty() {
        return format!("{name}()");
    }
    let stops: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(i, (param, ty))| {
            let placeholder = param
                .clone()
                .unwrap_or_else(|| crate::render::source_type_text(ty, kotlin));
            format!(
                "${{{}:{}}}",
                i + 1,
                placeholder.replace(['$', '}', '\\'], "")
            )
        })
        .collect();
    format!("{name}({})$0", stops.join(", "))
}

/// A source method's declared return type, or a library one's.
pub(super) fn return_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<TypeRef> {
    match source_member(db, view, member) {
        Some(MemberItem::Method(f)) => f.return_type,
        Some(_) => None,
        None => type_decl(db, view, member.owner).member_type_ref(db, member.index),
    }
}

/// A source field's or property's declared type, or a library one's.
pub(super) fn field_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<TypeRef> {
    match source_member(db, view, member) {
        Some(MemberItem::Field(f)) => Some(f.type_ref),
        Some(MemberItem::Property(p)) => p.type_ref,
        Some(_) => None,
        None => type_decl(db, view, member.owner).member_type_ref(db, member.index),
    }
}

/// A source member as `view`, whose members its index counts, declares it.
pub(super) fn source_member(
    db: &dyn Db,
    view: vlie_declaration_index::ClassViewKey<'_>,
    member: MemberId<'_>,
) -> Option<MemberItem> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_declaration_index::declarations_in(db, view, db.lookup_file(file)?);
    if let Some(class) = vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db)) {
        return class.members.get(member.index as usize).cloned();
    }
    // A Kotlin file facade's members are the file's top-level declarations.
    if !type_decl(db, view, member.owner).is_kotlin_file_facade(db) {
        return None;
    }
    match tree.items.get(member.index as usize)? {
        vlie_item_tree::Item::Function(f) => Some(MemberItem::Method(f.clone())),
        vlie_item_tree::Item::Property(p) => Some(MemberItem::Property(p.clone())),
        _ => None,
    }
}

/// The members of an array (JLS 10.7): `length`, `clone()`, and the
/// instance members of `Object`, whose own `clone()` the array's replaces.
pub(super) fn array_members(site: &Site<'_>) -> Vec<CompletionItem> {
    let db = site.access.db;
    let mut out = vec![
        CompletionItem {
            detail: Some("int".to_owned()),
            score: 40
                + expected::type_match(
                    &site.access,
                    Some(Type::new_primitive(db, vlie_type_model::PrimitiveType::Int)),
                    site.expected,
                ),
            ..simple_item("length".to_owned(), CompletionKind::Field)
        },
        CompletionItem {
            snippet: Some("clone()".to_owned()),
            score: 40,
            ..simple_item("clone".to_owned(), CompletionKind::Method)
        },
    ];
    if let Some(object) = vlie_declaration_index::resolve_type_id(db, "java.lang", "Object") {
        out.extend(
            members(site, object, Some(false))
                .into_iter()
                .filter(|item| item.label != "clone"),
        );
    }
    out
}

/// The compiler-generated column properties of a typed schema receiver.
pub(super) fn schema_items<'db>(site: &Site<'db>, receiver: Type<'db>) -> Vec<CompletionItem> {
    let db = site.access.db;
    if !vlie_inference_bodies::dataframe_enabled(db, site.access.file.file_id(db)) {
        return Vec::new();
    }
    vlie_inference_bodies::schema_properties(db, site.access.view, receiver)
        .into_iter()
        .map(|(member, name, ty)| {
            let mut item = simple_item(name.to_string(), CompletionKind::Property);
            item.detail = Some(
                vlie_inference_bodies::TypePrinter::new(db)
                    .with_kotlin_style(true)
                    .display_type(ty),
            );
            item.target = def_target(db, &DefKind::Property(member));
            item
        })
        .collect()
}
