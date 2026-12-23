// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin visibility & access checks (theme `EK04`).
//!
//! Type inference reports a member (`InvisibleReference`) or a setter
//! (`InvisibleSetter`) that is hidden from the code that uses it, since only
//! it knows a receiver's type. **ExposedVisibility** needs no inference: it
//! compares the visibility
//! of each type *referenced by a declaration* (return, parameter, property,
//! receiver, supertype, type-parameter bound, or a `typealias` expansion) against
//! the declaration's own effective visibility. Both the referenced type's
//! visibility (`type_decl(..).visibility()`) and the declaration's visibility (its
//! modifiers) are available without any expression inference, so this card is a
//! sound structural subset.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{Name, TypeRef, Visibility, type_decl};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{DeclOrigin, TypeId};

use crate::semantic::common::is_interface;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// Declarations whose header type references can leak a less-visible type.
const DECL_KINDS: &[SyntaxKind] = &[
    SyntaxKind::KT_FUN_DECL,
    SyntaxKind::KT_PROPERTY_DECL,
    SyntaxKind::KT_CLASS_DECL,
    SyntaxKind::KT_OBJECT_DECL,
    SyntaxKind::KT_TYPEALIAS_DECL,
    SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
];

/// Restrictiveness rank: a larger number is less visible. Only `Internal` and
/// `Private` (ranks the check acts on) matter for exposure; `Protected` exposure
/// is subtype-relationship dependent and left for the resolve-then-flag layer.
fn vis_rank(v: Visibility) -> u8 {
    match v {
        Visibility::Public => 0,
        Visibility::Internal => 1,
        Visibility::Protected => 2,
        Visibility::PackagePrivate => 2,
        Visibility::Private => 3,
    }
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
    )
}

/// K04001 — a declaration leaks a type less visible than the declaration itself
/// (the `EXPOSED_*` family).
pub struct KotlinExposedVisibilityCheck;

impl SemanticCheck for KotlinExposedVisibilityCheck {
    fn name(&self) -> &'static str {
        "KotlinExposedVisibilityCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KExposedVisibility]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinExposedVisibilityVisitor)
    }
}

struct KotlinExposedVisibilityVisitor;

impl SemanticVisitor for KotlinExposedVisibilityVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        DECL_KINDS
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // What a body declares is visible in that body alone.
        if node.ancestors().skip(1).any(|around| {
            matches!(
                around.kind(),
                SyntaxKind::KT_FUN_DECL
                    | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
                    | SyntaxKind::KT_LAMBDA_EXPR
                    | SyntaxKind::KT_OBJECT_LITERAL
                    | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
                    | SyntaxKind::KT_GETTER
                    | SyntaxKind::KT_SETTER
                    | SyntaxKind::KT_INIT_BLOCK
            )
        }) {
            return;
        }
        let decl_vis = effective_visibility(node);
        // A private declaration can never over-expose (nothing is less visible).
        if vis_rank(decl_vis) >= vis_rank(Visibility::Private) {
            return;
        }
        let named = if node.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR {
            node.ancestors()
                .find(|a| a.kind() == SyntaxKind::KT_CLASS_DECL)
        } else {
            Some(node.clone())
        };
        let decl_name = named
            .and_then(|named| decl_name(&named))
            .unwrap_or_else(|| SmolStr::new_static("<anonymous>"));

        for (type_node, position) in owned_type_positions(node, cx) {
            check_type(&type_node, position, &decl_name, decl_vis, cx, out);
        }
        for (type_node, position, visibility) in constructor_param_types(node, decl_vis) {
            if vis_rank(visibility) < vis_rank(Visibility::Private) {
                check_type(&type_node, position, &decl_name, visibility, cx, out);
            }
        }
    }
}

/// The type nodes in a declaration's *own* header (never its body's member
/// declarations, which are visited independently), each tagged with the position
/// word used in the message. [`constructor_param_types`] gives a
/// constructor's.
fn owned_type_positions(
    node: &SyntaxNode,
    cx: &SemanticContext<'_>,
) -> Vec<(SyntaxNode, &'static str)> {
    let mut out = Vec::new();
    match node.kind() {
        SyntaxKind::KT_FUN_DECL => {
            receiver_type(node, &mut out);
            // Return type: the direct type-node child of the function.
            for c in node.children().filter(|c| is_type_node(c.kind())) {
                out.push((c, "return"));
            }
            param_types(node, "parameter", &mut out);
            type_param_bounds(node, &mut out);
        }
        SyntaxKind::KT_PROPERTY_DECL => {
            receiver_type(node, &mut out);
            for c in node.children().filter(|c| is_type_node(c.kind())) {
                out.push((c, "property"));
            }
            type_param_bounds(node, &mut out);
        }
        SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL => {
            supertypes(node, cx, &mut out);
            type_param_bounds(node, &mut out);
        }
        SyntaxKind::KT_TYPEALIAS_DECL => {
            for c in node.children().filter(|c| is_type_node(c.kind())) {
                out.push((c, "expanded"));
            }
        }
        _ => {}
    }
    out
}

fn receiver_type(node: &SyntaxNode, out: &mut Vec<(SyntaxNode, &'static str)>) {
    if let Some(recv) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
    {
        for c in recv.children().filter(|c| is_type_node(c.kind())) {
            out.push((c, "receiver"));
        }
    }
}

fn param_types(
    node: &SyntaxNode,
    position: &'static str,
    out: &mut Vec<(SyntaxNode, &'static str)>,
) {
    for list in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
    {
        for param in list.children().filter(|c| c.kind() == SyntaxKind::KT_PARAM) {
            for c in param.children().filter(|c| is_type_node(c.kind())) {
                out.push((c, position));
            }
        }
    }
}

/// The parameter types of the constructor `node` declares, or is, each with
/// its position word and the visibility it must be at least as visible as. A
/// parameter takes the constructor's own visibility, which is private in a
/// sealed or an enum class, and one that declares a property must also be as
/// visible as that property.
fn constructor_param_types(
    node: &SyntaxNode,
    decl_vis: Visibility,
) -> Vec<(SyntaxNode, &'static str, Visibility)> {
    let least = |a: Visibility, b: Visibility| if vis_rank(b) > vis_rank(a) { b } else { a };
    let class = if node.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR {
        node.ancestors()
            .find(|a| a.kind() == SyntaxKind::KT_CLASS_DECL)
    } else {
        Some(node.clone())
    };
    let private_constructors =
        class.is_some_and(|class| has_modifier(&class, "sealed") || has_modifier(&class, "enum"));
    let visibility_of = |constructor: &SyntaxNode| {
        if private_constructors {
            Visibility::Private
        } else {
            least(decl_vis, declared_visibility(constructor))
        }
    };
    let mut out = Vec::new();
    if node.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR {
        let mut types = Vec::new();
        param_types(node, "constructor parameter", &mut types);
        let visibility = visibility_of(node);
        out.extend(types.into_iter().map(|(ty, at)| (ty, at, visibility)));
        return out;
    }
    let constructors = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR);
    for constructor in constructors {
        let visibility = visibility_of(&constructor);
        let params = constructor
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM);
        for param in params {
            let declares_property = param
                .children_with_tokens()
                .any(|t| matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW));
            let property = least(decl_vis, declared_visibility(&param));
            let (position, visibility) =
                if declares_property && vis_rank(property) < vis_rank(visibility) {
                    ("property", property)
                } else {
                    ("constructor parameter", visibility)
                };
            for ty in param.children().filter(|c| is_type_node(c.kind())) {
                out.push((ty, position, visibility));
            }
        }
    }
    out
}

/// Whether the modifier list of `node` has the modifier `name`.
fn has_modifier(node: &SyntaxNode, name: &str) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|list| list.children_with_tokens())
        .filter_map(|c| c.into_token())
        .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == name)
}

/// The supertypes a class exposes: the class a class extends, and the
/// interfaces an interface does. A class may implement an interface less
/// visible than itself.
fn supertypes(
    node: &SyntaxNode,
    cx: &SemanticContext<'_>,
    out: &mut Vec<(SyntaxNode, &'static str)>,
) {
    let interface = node
        .children_with_tokens()
        .any(|t| t.kind() == SyntaxKind::KT_INTERFACE_KW);
    let types = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        .flat_map(|specifier| specifier.children())
        .filter(|c| is_type_node(c.kind()));
    for ty in types {
        let same_kind = cx
            .resolve_type_ref_at(&ty, &vlie_def::kotlin_type_ref(&ty))
            .is_some_and(|tid| is_interface(cx, tid) == interface);
        if same_kind {
            out.push((ty, "supertype"));
        }
    }
}

fn type_param_bounds(node: &SyntaxNode, out: &mut Vec<(SyntaxNode, &'static str)>) {
    for list in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
    {
        for param in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM)
        {
            for c in param.children().filter(|c| is_type_node(c.kind())) {
                out.push((c, "type-parameter bound"));
            }
        }
    }
}

/// Recursively check a type node and its type arguments; flag any named head that
/// resolves to a declaration less visible than `decl_vis`.
fn check_type(
    node: &SyntaxNode,
    position: &'static str,
    decl_name: &SmolStr,
    decl_vis: Visibility,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    match node.kind() {
        SyntaxKind::KT_USER_TYPE => {
            check_named_head(node, position, decl_name, decl_vis, cx, out);
            for arg_list in node
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_TYPE_ARG_LIST)
            {
                descend(&arg_list, position, decl_name, decl_vis, cx, out);
            }
        }
        _ => descend(node, position, decl_name, decl_vis, cx, out),
    }
}

fn descend(
    node: &SyntaxNode,
    position: &'static str,
    decl_name: &SmolStr,
    decl_vis: Visibility,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    for child in node.children() {
        if is_type_node(child.kind()) {
            check_type(&child, position, decl_name, decl_vis, cx, out);
        } else {
            descend(&child, position, decl_name, decl_vis, cx, out);
        }
    }
}

fn check_named_head(
    user_type: &SyntaxNode,
    position: &'static str,
    decl_name: &SmolStr,
    decl_vis: Visibility,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let type_ref = vlie_def::kotlin_type_ref(user_type);
    let TypeRef::Named { name, .. } = &type_ref else {
        return;
    };
    if name.as_str().is_empty() {
        return;
    }
    let Some(tid) = cx.resolve_type_ref_at(user_type, &type_ref) else {
        return;
    };
    let referenced_vis = type_effective_visibility(cx, tid);
    // Flag only the clear, subtype-independent cases: an `internal` or `private`
    // type strictly less visible than the exposing declaration.
    if !matches!(referenced_vis, Visibility::Internal | Visibility::Private) {
        return;
    }
    if vis_rank(referenced_vis) <= vis_rank(decl_vis) {
        return;
    }
    let range = user_type_name_token(user_type)
        .map(|t| t.text_range())
        .unwrap_or_else(|| user_type.text_range());
    out.push(Diagnostic::with_args(
        DiagnosticKind::KExposedVisibility,
        range,
        [
            decl_name.clone(),
            SmolStr::new_static(position),
            SmolStr::new(name.as_str()),
        ],
    ));
}

/// The simple name of a declaration node (`KT_NAME`'s identifier).
fn decl_name(node: &SyntaxNode) -> Option<SmolStr> {
    let name = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
    name.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
}

/// The most restrictive visibility among `tid` and the classes around it.
fn type_effective_visibility<'db>(cx: &SemanticContext<'db>, tid: TypeId<'db>) -> Visibility {
    vlie_def::class_and_enclosing(cx.db(), tid)
        .into_iter()
        .map(|class| cx.type_decl(class).visibility(cx.db()))
        .max_by_key(|visibility| vis_rank(*visibility))
        .unwrap_or(Visibility::Public)
}

/// The effective visibility of a declaration: the most restrictive of its own
/// declared visibility and those of every enclosing declaration. Using the
/// declaration's own — rather than the enclosing — visibility for a nested
/// declaration would falsely flag a public member of a private class.
fn effective_visibility(node: &SyntaxNode) -> Visibility {
    let mut worst = declared_visibility(node);
    for ancestor in node.ancestors() {
        if DECL_KINDS.contains(&ancestor.kind()) {
            let v = declared_visibility(&ancestor);
            if vis_rank(v) > vis_rank(worst) {
                worst = v;
            }
        }
    }
    worst
}

/// A declaration's own declared visibility, read from its modifier list. Kotlin
/// declarations default to `public`.
fn declared_visibility(node: &SyntaxNode) -> Visibility {
    let Some(mods) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
    else {
        return Visibility::Public;
    };
    for tok in mods.children_with_tokens().filter_map(|c| c.into_token()) {
        if tok.kind() == SyntaxKind::IDENT {
            match tok.text() {
                "private" => return Visibility::Private,
                "protected" => return Visibility::Protected,
                "internal" => return Visibility::Internal,
                "public" => return Visibility::Public,
                _ => {}
            }
        }
    }
    Visibility::Public
}

/// The name identifier token of a `KT_USER_TYPE`'s head.
fn user_type_name_token(user_type: &SyntaxNode) -> Option<SyntaxToken> {
    if let Some(name_ref) = user_type
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .last()
    {
        return name_ref
            .children_with_tokens()
            .filter_map(|c| c.into_token())
            .find(|t| t.kind() == SyntaxKind::IDENT);
    }
    user_type
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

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
        let type_ref = vlie_def::kotlin_type_ref(node);
        let TypeRef::Named { name, .. } = &type_ref else {
            return;
        };
        let Some(class) = cx.resolve_type_ref_at(node, &type_ref) else {
            return;
        };
        let hidden = match cx.type_alias_loc_at(node, &type_ref) {
            Some(alias) => hidden_alias_visibility(cx, alias),
            None => hidden_type_visibility(cx, node, class),
        };
        let Some(hidden) = hidden else {
            return;
        };
        let Some(at) = node
            .descendants_with_tokens()
            .filter_map(|c| c.into_token())
            .find(|t| {
                t.kind() == SyntaxKind::IDENT
                    && vlie_parser::identifier_name(t.text()) == name.as_str()
            })
        else {
            return;
        };
        out.push(Diagnostic::with_args(
            DiagnosticKind::KInaccessibleType,
            at.text_range(),
            [SmolStr::new(name.as_str()), SmolStr::new_static(hidden)],
        ));
    }
}

/// The visibility of the source typealias `alias` when it hides the alias
/// from this file. Name lookup leaves out a private one of another file.
fn hidden_alias_visibility(
    cx: &SemanticContext<'_>,
    alias: vlie_def::TypeAliasLoc<'_>,
) -> Option<&'static str> {
    let db = cx.db();
    let from = cx.file().file_id(db);
    let declared = match alias {
        vlie_def::TypeAliasLoc::Source { file, .. } => file,
        vlie_def::TypeAliasLoc::Member { owner, .. } => match owner.origin(db) {
            DeclOrigin::Source(file) => file,
            _ => return None,
        },
        vlie_def::TypeAliasLoc::Library { .. } => return None,
    };
    let visibility = vlie_def::type_alias_decl(db, from, alias)?.visibility;
    (visibility == Visibility::Internal && !vlie_salsa::can_read_internal(db, from, declared))
        .then_some("internal")
}

/// The visibility of the source class `class` when it hides the class from
/// `at`: `private` to another file or another class, or `internal` to a
/// module this one is no friend of.
fn hidden_type_visibility(
    cx: &SemanticContext<'_>,
    at: &SyntaxNode,
    class: TypeId<'_>,
) -> Option<&'static str> {
    let db = cx.db();
    let DeclOrigin::Source(declared) = class.origin(db) else {
        return None;
    };
    let from = cx.file().file_id(db);
    match type_decl(db, class).visibility(db) {
        Visibility::Internal => {
            (!vlie_salsa::can_read_internal(db, from, declared)).then_some("internal")
        }
        Visibility::Private if class.fqn(db).class_path.len() == 1 => {
            (!vlie_salsa::same_declaring_file(db, from, declared)).then_some("private")
        }
        // A private nested class is visible inside the class that declares it.
        Visibility::Private => {
            let hidden = class.fqn(db);
            let (_, declaring) = hidden.class_path.split_last()?;
            for node in ancestor_class_nodes(at) {
                let around = class_node_tid(cx, &node)?.fqn(db);
                if around.package == hidden.package && around.class_path[..] == *declaring {
                    return None;
                }
            }
            Some("private")
        }
        _ => None,
    }
}

/// Resolve a `TypeRef` written at `at` to a source/classpath `TypeId`, in the
/// scope of the classes enclosing `at`.
fn resolve_named<'db>(
    cx: &SemanticContext<'db>,
    at: &SyntaxNode,
    type_ref: &TypeRef,
) -> Option<TypeId<'db>> {
    let TypeRef::Named { name, .. } = type_ref else {
        return None;
    };
    if name.as_str().is_empty() {
        return None;
    }
    cx.resolve_type_ref_at(at, type_ref)
}

fn is_class_like(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL)
}

/// The `TypeId` of a class/object declaration node, resolved by its simple name
/// through the file import map. Restricted to source types: `None` when the name
/// does not resolve to a source type (e.g. a nested type not reachable by simple
/// name), which makes callers under-report.
fn class_node_tid<'db>(cx: &SemanticContext<'db>, class: &SyntaxNode) -> Option<TypeId<'db>> {
    let name = decl_name(class)?;
    let type_ref = TypeRef::Named {
        qualifier: Box::new([]),
        name: Name::new(name.as_str()),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_types::Nullability::NotNull,
    };
    let tid = resolve_named(cx, class, &type_ref)?;
    matches!(tid.origin(cx.db()), DeclOrigin::Source(_)).then_some(tid)
}

/// All enclosing class/object declaration nodes, innermost first.
fn ancestor_class_nodes(node: &SyntaxNode) -> Vec<SyntaxNode> {
    node.ancestors()
        .filter(|a| is_class_like(a.kind()))
        .collect()
}
