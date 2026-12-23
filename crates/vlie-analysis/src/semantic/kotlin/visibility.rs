// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin visibility & access checks (theme `EK04`).
//!
//! The theme's *resolve-then-flag* member-access cards (`InvisibleReference`,
//! `InvisibleSetter`) need a member access to resolve against the receiver's
//! **inferred** type, which requires the Kotlin expression-inference walk and so
//! stay reserved. But **ExposedVisibility** does not: it compares the visibility
//! of each type *referenced by a declaration* (return, parameter, property,
//! receiver, supertype, type-parameter bound, or a `typealias` expansion) against
//! the declaration's own effective visibility. Both the referenced type's
//! visibility (`type_decl(..).visibility()`) and the declaration's visibility (its
//! modifiers) are available without any expression inference, so this card is a
//! sound structural subset.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{MemberDecl, MemberDeclKind, Name, TypeRef, Visibility, type_decl};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// Declarations whose header type references can leak a less-visible type.
const DECL_KINDS: &[SyntaxKind] = &[
    SyntaxKind::KT_FUN_DECL,
    SyntaxKind::KT_PROPERTY_DECL,
    SyntaxKind::KT_CLASS_DECL,
    SyntaxKind::KT_OBJECT_DECL,
    SyntaxKind::KT_TYPEALIAS_DECL,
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
        let decl_vis = effective_visibility(node);
        // A private declaration can never over-expose (nothing is less visible).
        if vis_rank(decl_vis) >= vis_rank(Visibility::Private) {
            return;
        }
        let decl_name = decl_name(node).unwrap_or_else(|| SmolStr::new("<anonymous>"));

        for (type_node, position) in owned_type_positions(node) {
            check_type(&type_node, position, &decl_name, decl_vis, cx, out);
        }
    }
}

/// The type nodes in a declaration's *own* header (never its body's member
/// declarations, which are visited independently), each tagged with the position
/// word used in the message.
fn owned_type_positions(node: &SyntaxNode) -> Vec<(SyntaxNode, &'static str)> {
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
            supertypes(node, &mut out);
            constructor_param_types(node, &mut out);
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

fn constructor_param_types(node: &SyntaxNode, out: &mut Vec<(SyntaxNode, &'static str)>) {
    for ctor in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
    {
        for list in ctor
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
        {
            for param in list
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
            {
                for c in param.children().filter(|c| is_type_node(c.kind())) {
                    out.push((c, "constructor parameter"));
                }
            }
        }
    }
}

fn supertypes(node: &SyntaxNode, out: &mut Vec<(SyntaxNode, &'static str)>) {
    for list in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
    {
        for spec in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        {
            for c in spec.children().filter(|c| is_type_node(c.kind())) {
                out.push((c, "supertype"));
            }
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
    let referenced_vis = cx.type_decl(tid).visibility(cx.db());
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
        .map(|t| SmolStr::new(t.text()))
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

// ─────────────────────────────────────────────────────────────────────────────
// K04002 `KInvisibleReference` and K04003 `KInvisibleSetter`
//
// The *resolve-then-flag* member-access cards, restricted to the sound subset in
// which a receiver's type is known WITHOUT expression inference: a value
// parameter of the enclosing function, a local `val`/`var` with an explicit type
// annotation, or `this`. Every other receiver form is skipped. The visibility
// decision only ever *flags* when the invisibility is certain; any ambiguity
// (overloads, unresolvable types, uncertain
// subtype relationships) is under-reported.
// ─────────────────────────────────────────────────────────────────────────────

/// K04002 — a `receiver.member` access resolves to a member whose visibility
/// forbids access at the use site.
pub struct KotlinInvisibleReferenceCheck;

impl SemanticCheck for KotlinInvisibleReferenceCheck {
    fn name(&self) -> &'static str {
        "KotlinInvisibleReferenceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInvisibleReference]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinInvisibleReferenceVisitor)
    }
}

struct KotlinInvisibleReferenceVisitor;

impl SemanticVisitor for KotlinInvisibleReferenceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_DOT_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(hit) = resolve_dot_member(cx, node) else {
            return;
        };
        if let ReadDecision::Flag(cause) = read_decision(cx, node, hit.owner, hit.member.visibility)
            && !call_reaches_another_class(cx, node, hit.owner)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KInvisibleReference,
                hit.name_token.text_range(),
                [
                    hit.member_name.clone(),
                    SmolStr::new_static(cause),
                    hit.owner_name,
                ],
            ));
        }
    }
}

/// Whether `dot` is the callee of a call that inference resolved to a function
/// of a class other than `owner`: an extension, which answers a call where the
/// receiver's own member of the name isn't accessible.
fn call_reaches_another_class<'db>(
    cx: &SemanticContext<'db>,
    dot: &SyntaxNode,
    owner: TypeId<'db>,
) -> bool {
    let Some(call) = dot
        .parent()
        .filter(|parent| parent.kind() == SyntaxKind::KT_CALL_EXPR)
    else {
        return false;
    };
    let ptr = vlie_hir::CstPtr::new(call.text_range(), call.kind());
    cx.functions().into_iter().any(|func| {
        let body = vlie_hir::function_body(cx.db(), func);
        let Some(&call) = body.source_map.expr_map.get(&ptr) else {
            return false;
        };
        vlie_infer::inference(cx.db(), func)
            .call_resolutions
            .get(call)
            .is_some_and(|def| {
                matches!(def.kind, vlie_hir::DefKind::Function(member) if member.owner != owner)
            })
    })
}

/// K04003 — an assignment `receiver.prop = ...` targets a property whose setter
/// visibility (a `private set`) forbids the write, while the property itself is
/// readable.
pub struct KotlinInvisibleSetterCheck;

impl SemanticCheck for KotlinInvisibleSetterCheck {
    fn name(&self) -> &'static str {
        "KotlinInvisibleSetterCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInvisibleSetter]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinInvisibleSetterVisitor)
    }
}

struct KotlinInvisibleSetterVisitor;

impl SemanticVisitor for KotlinInvisibleSetterVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        // A simple `receiver.prop = value` assignment parses as a `KT_BINARY_EXPR`
        // with an `EQ` operator token (statement-position assignments may also use
        // `KT_ASSIGNMENT_STMT`); handle both.
        &[SyntaxKind::KT_BINARY_EXPR, SyntaxKind::KT_ASSIGNMENT_STMT]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Only a plain `=` assignment writes purely through the setter. Compound
        // assignments (`+=`, …) also read, which needs the getter to be visible
        // too — out of the sound subset, so skip them.
        let is_plain_assign = node
            .children_with_tokens()
            .filter_map(|c| c.into_token())
            .any(|t| t.kind() == SyntaxKind::EQ);
        if !is_plain_assign {
            return;
        }
        // LHS must be `receiver.prop` (a dot-qualified access).
        let Some(lhs) = node.children().next() else {
            return;
        };
        if lhs.kind() != SyntaxKind::KT_DOT_EXPR {
            return;
        }
        let Some(hit) = resolve_dot_member(cx, &lhs) else {
            return;
        };
        // Only properties have a setter.
        if !matches!(hit.member.kind, MemberDeclKind::Property { .. }) {
            return;
        }
        // The property itself must be readable at the use site. If it is not,
        // that is an K04002 (reported by the reference check on this same dot
        // expression) — never a double-reported setter error.
        if !matches!(
            read_decision(cx, &lhs, hit.owner, hit.member.visibility),
            ReadDecision::Visible
        ) {
            return;
        }
        // The setter's effective visibility: an explicit `private set` overrides
        // the property's own visibility. Only a *private* setter is flagged;
        // internal/protected setters are under-reported to stay sound.
        let setter_vis = hit
            .member
            .setter_visibility
            .unwrap_or(hit.member.visibility);
        if setter_vis != Visibility::Private {
            return;
        }
        // Apply the private-to-declaring-class rule to the setter.
        if let ReadDecision::Flag(_) = read_decision(cx, &lhs, hit.owner, Visibility::Private) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KInvisibleSetter,
                hit.name_token.text_range(),
                [hit.member_name.clone(), hit.owner_name],
            ));
        }
    }
}

/// A resolved member access: the type that declares the member, the single
/// matching member, and the CST range to point the diagnostic at.
struct MemberHit<'db> {
    owner: TypeId<'db>,
    owner_name: SmolStr,
    member: MemberDecl,
    member_name: SmolStr,
    name_token: SyntaxToken,
}

/// Resolve a `KT_DOT_EXPR` to `(owner type, member)` within the sound receiver
/// subset. Returns `None` (skip) whenever anything is uncertain.
fn resolve_dot_member<'db>(cx: &SemanticContext<'db>, dot: &SyntaxNode) -> Option<MemberHit<'db>> {
    let receiver = dot.children().next()?;
    let name_token = dot_member_token(dot)?;
    let member_name = SmolStr::new(name_token.text());
    if member_name.is_empty() {
        return None;
    }

    let recv_tid = resolve_receiver_type(cx, &receiver)?;
    if !matches!(recv_tid.origin(cx.db()), DeclOrigin::Source(_)) {
        return None;
    }

    let (owner, member) = find_member(cx.db(), recv_tid, &member_name)?;
    // Restrict to source owners: classpath/platform members are out of the sound
    // subset.
    if !matches!(owner.origin(cx.db()), DeclOrigin::Source(_)) {
        return None;
    }
    let owner_name = owner_simple_name(cx.db(), owner)?;

    Some(MemberHit {
        owner,
        owner_name,
        member,
        member_name,
        name_token,
    })
}

/// The member-name identifier of a dot access: the `KT_NAME_REF` that is a direct
/// child of the dot expression (the receiver, a distinct node, wraps its own
/// name reference).
fn dot_member_token(dot: &SyntaxNode) -> Option<SyntaxToken> {
    let name_ref = dot
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)?;
    name_ref
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// Resolve the receiver expression's type to a `TypeId`, but only for the three
/// directly-typed receiver forms; every other form yields `None` (skip).
fn resolve_receiver_type<'db>(
    cx: &SemanticContext<'db>,
    receiver: &SyntaxNode,
) -> Option<TypeId<'db>> {
    match receiver.kind() {
        SyntaxKind::KT_NAME_EXPR => {
            let name = node_first_ident(receiver)?;
            let type_node = lookup_value_type(receiver, &name)?;
            let type_ref = vlie_def::kotlin_type_ref(&type_node);
            resolve_named(cx, &type_node, &type_ref)
        }
        SyntaxKind::KT_THIS_EXPR => {
            let class = enclosing_class_node(receiver)?;
            class_node_tid(cx, &class)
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

/// The first `IDENT` token under a name-bearing node (`KT_NAME` / `KT_NAME_REF`).
fn node_first_ident(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// Find the explicit type node for a bare simple-name receiver: a value
/// parameter of an enclosing function, or a local `val`/`var` with an explicit
/// type annotation in an enclosing block. Returns the first match scanning from
/// the innermost scope outward, or `None` when no explicitly-typed binding is
/// found.
fn lookup_value_type(from: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    for anc in from.ancestors() {
        match anc.kind() {
            SyntaxKind::KT_FUN_DECL => {
                for list in anc
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
                {
                    for param in list.children().filter(|c| c.kind() == SyntaxKind::KT_PARAM) {
                        if param_name_matches(&param, name)
                            && let Some(t) = param.children().find(|c| is_type_node(c.kind()))
                        {
                            return Some(t);
                        }
                    }
                }
            }
            SyntaxKind::KT_BLOCK => {
                for prop in anc
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_PROPERTY_DECL)
                {
                    if property_name_matches(&prop, name)
                        && let Some(t) = local_property_type(&prop)
                    {
                        return Some(t);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// The `KT_NAME` identifier of a parameter equals `name`.
fn param_name_matches(param: &SyntaxNode, name: &str) -> bool {
    param
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| node_first_ident(&n))
        .is_some_and(|n| n == name)
}

/// The `KT_NAME` identifier of a property declaration equals `name`.
fn property_name_matches(prop: &SyntaxNode, name: &str) -> bool {
    prop.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| node_first_ident(&n))
        .is_some_and(|n| n == name)
}

/// The explicitly-annotated type node of a local property, or `None` when the
/// type is inferred (there is no explicit type annotation).
fn local_property_type(prop: &SyntaxNode) -> Option<SyntaxNode> {
    let mut past_name = false;
    for child in prop.children() {
        match child.kind() {
            SyntaxKind::KT_NAME => past_name = true,
            SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER | SyntaxKind::KT_PROPERTY_DELEGATE => {
                break;
            }
            k if past_name && is_type_node(k) => return Some(child),
            _ => {}
        }
    }
    None
}

/// The nearest enclosing class/object declaration node.
fn enclosing_class_node(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.ancestors().find(|a| is_class_like(a.kind()))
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

/// The declaring type's simple name (last class-path segment of its FQN).
fn owner_simple_name(db: &dyn Db, owner: TypeId<'_>) -> Option<SmolStr> {
    type_decl(db, owner).fqn(db).class_path.last().cloned()
}

/// Locate the single member named `name` visible on `start`, searching the type
/// and then its supertypes level by level. Returns `(declaring type, member)`.
/// Skips (returns `None`) when nothing matches, or when a level has more than one
/// match (overloads / ambiguity).
fn find_member<'db>(
    db: &'db dyn Db,
    start: TypeId<'db>,
    name: &str,
) -> Option<(TypeId<'db>, MemberDecl)> {
    let key = Name::new(name);
    let mut frontier = vec![start];
    let mut visited: rustc_hash::FxHashSet<TypeId<'db>> = rustc_hash::FxHashSet::default();
    visited.insert(start);

    let mut depth = 0;
    while !frontier.is_empty() && depth < 16 {
        let mut matches: Vec<(TypeId<'db>, MemberDecl)> = Vec::new();
        for &t in &frontier {
            let decl = type_decl(db, t);
            for m in decl.members_by_name(db, &key).iter() {
                matches.push((t, m.clone()));
            }
        }
        if !matches.is_empty() {
            if matches.len() == 1 {
                return matches.pop();
            }
            return None;
        }
        // Expand to the next supertype level.
        let mut next = Vec::new();
        for &t in &frontier {
            let decl = type_decl(db, t);
            if let Some(sc) = decl.superclass(db)
                && visited.insert(sc)
            {
                next.push(sc);
            }
            for iface in decl.interfaces(db).iter() {
                if visited.insert(*iface) {
                    next.push(*iface);
                }
            }
        }
        frontier = next;
        depth += 1;
    }
    None
}

/// Outcome of a use-site visibility decision for reading a member.
#[derive(PartialEq, Eq)]
enum ReadDecision {
    /// Definitely visible — never flag.
    Visible,
    /// Definitely invisible — flag with this sub-cause (`private`/`protected`).
    Flag(&'static str),
    /// Cannot be determined with certainty — under-report.
    Skip,
}

/// Decide whether a member with visibility `vis` declared in `owner` is
/// accessible at `access_node`. Only ever returns [`ReadDecision::Flag`] when the
/// invisibility is certain.
fn read_decision(
    cx: &SemanticContext<'_>,
    access_node: &SyntaxNode,
    owner: TypeId<'_>,
    vis: Visibility,
) -> ReadDecision {
    match vis {
        Visibility::Public => ReadDecision::Visible,
        Visibility::Internal => {
            let db = cx.db();
            let DeclOrigin::Source(declared) = owner.origin(db) else {
                return ReadDecision::Skip;
            };
            let from = cx.file().file_id(db);
            if vlie_salsa::can_read_internal(db, from, declared) {
                ReadDecision::Visible
            } else {
                ReadDecision::Flag("internal")
            }
        }
        Visibility::Private => {
            let classes = ancestor_class_nodes(access_node);
            let mut tids = Vec::with_capacity(classes.len());
            for c in &classes {
                match class_node_tid(cx, c) {
                    Some(t) => tids.push(t),
                    None => return ReadDecision::Skip,
                }
            }
            // Private is visible only lexically inside the declaring class (and
            // its nested classes). No enclosing class at all → definitely not the
            // declaring class → flag.
            if tids.contains(&owner) {
                ReadDecision::Visible
            } else {
                ReadDecision::Flag("private")
            }
        }
        Visibility::Protected | Visibility::PackagePrivate => {
            let classes = ancestor_class_nodes(access_node);
            let mut tids = Vec::with_capacity(classes.len());
            for c in &classes {
                match class_node_tid(cx, c) {
                    Some(t) => tids.push(t),
                    None => return ReadDecision::Skip,
                }
            }
            if tids.contains(&owner) {
                return ReadDecision::Visible;
            }
            for &t in &tids {
                if supertype_closure_contains(cx.db(), t, owner) {
                    return ReadDecision::Visible;
                }
            }
            // Not the owner and not a resolved subtype. Only flag when we are
            // certain no enclosing class could be a subtype — every enclosing
            // class must declare no supertypes at all (so it cannot inherit from
            // `owner`). An enclosing class with a `null`-resolving supertype chain
            // stays uncertain → skip.
            if classes.iter().all(class_has_no_supertypes) {
                ReadDecision::Flag("protected")
            } else {
                ReadDecision::Skip
            }
        }
    }
}

/// All enclosing class/object declaration nodes, innermost first.
fn ancestor_class_nodes(node: &SyntaxNode) -> Vec<SyntaxNode> {
    node.ancestors()
        .filter(|a| is_class_like(a.kind()))
        .collect()
}

/// True when a class/object declaration lists no supertypes.
fn class_has_no_supertypes(class: &SyntaxNode) -> bool {
    !class
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
        .any(|list| {
            list.children()
                .any(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        })
}

/// True when `owner` appears in the transitive supertype closure of `start`
/// (excluding `start` itself). Bounded depth; resolved supertypes only.
fn supertype_closure_contains(db: &dyn Db, start: TypeId<'_>, owner: TypeId<'_>) -> bool {
    let mut frontier = vec![start];
    let mut visited: rustc_hash::FxHashSet<TypeId<'_>> = rustc_hash::FxHashSet::default();
    visited.insert(start);
    let mut depth = 0;
    while !frontier.is_empty() && depth < 16 {
        let mut next = Vec::new();
        for &t in &frontier {
            let decl = type_decl(db, t);
            if let Some(sc) = decl.superclass(db) {
                if sc == owner {
                    return true;
                }
                if visited.insert(sc) {
                    next.push(sc);
                }
            }
            for iface in decl.interfaces(db).iter() {
                if *iface == owner {
                    return true;
                }
                if visited.insert(*iface) {
                    next.push(*iface);
                }
            }
        }
        frontier = next;
        depth += 1;
    }
    false
}
