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

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{TypeRef, Visibility};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{DeclOrigin, TypeId};

use crate::semantic::common::{declared_class, is_interface, is_kotlin_local};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::modifiers::has_modifier;

/// Declarations whose header type references can leak a less-visible type.
const DECL_KINDS: &[SyntaxKind] = &[
    SyntaxKind::KT_FUN_DECL,
    SyntaxKind::KT_PROPERTY_DECL,
    SyntaxKind::KT_CLASS_DECL,
    SyntaxKind::KT_OBJECT_DECL,
    SyntaxKind::KT_TYPEALIAS_DECL,
    SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
];

/// The effective visibility of a declaration or a type: everything its own
/// declared visibility and those of the declarations around it require of
/// code that uses it.
#[derive(Clone, Default)]
struct Access<'db> {
    private: bool,
    internal: bool,
    /// The classes a user must be, or be a subclass of, one for each
    /// `protected` declaration on the way. `None` when the class around a
    /// `protected` declaration doesn't resolve.
    protected: Vec<Option<TypeId<'db>>>,
}

impl<'db> Access<'db> {
    fn restrict(
        &mut self,
        visibility: Visibility,
        container: impl FnOnce() -> Option<TypeId<'db>>,
    ) {
        match visibility {
            Visibility::Private => self.private = true,
            Visibility::Internal => self.internal = true,
            Visibility::Protected => self.protected.push(container()),
            Visibility::Public | Visibility::PackagePrivate => {}
        }
    }

    /// Whether some code that can use `self`, a declaration, can't use
    /// `referenced`, a type it names (kotlinc's `LESS` and `UNKNOWN`
    /// relations). An unresolved class counts as covering.
    fn exposes(&self, cx: &SemanticContext<'db>, referenced: &Access<'db>) -> bool {
        let covered = |required: TypeId<'db>| {
            self.protected
                .iter()
                .any(|own| own.is_none_or(|own| is_same_or_subclass(cx, own, required)))
        };
        !self.private
            && (referenced.private
                || (referenced.internal && !self.internal)
                || !referenced.protected.iter().flatten().all(|&of| covered(of)))
    }
}

fn is_same_or_subclass<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    of: TypeId<'db>,
) -> bool {
    let mut seen = FxHashSet::default();
    let mut stack = vec![class];
    while let Some(current) = stack.pop() {
        if current == of {
            return true;
        }
        if seen.insert(current) {
            stack.extend(vlie_infer::direct_supertypes(cx.db(), cx.view(), current));
        }
    }
    false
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
        if is_kotlin_local(node) {
            return;
        }
        let access = effective_access(node, cx);
        // A private declaration can never over-expose (nothing is less visible).
        if access.private {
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
            check_type(&type_node, position, &decl_name, &access, cx, out);
        }
        for parameter in constructor_params(node, &access, cx) {
            let reported = out.len();
            let type_node = &parameter.type_node;
            let constructor = &parameter.constructor;
            check_type(
                type_node,
                "constructor parameter",
                &decl_name,
                constructor,
                cx,
                out,
            );
            // As kotlinc does, check the property where the parameter passes.
            if let Some(property) = &parameter.property
                && out.len() == reported
            {
                check_type(type_node, "property", &decl_name, property, cx, out);
            }
        }
    }
}

/// The type nodes in a declaration's *own* header (never its body's member
/// declarations, which are visited independently), each tagged with the position
/// word used in the message. [`constructor_params`] gives a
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

/// One type of a constructor parameter.
struct ConstructorParam<'db> {
    type_node: SyntaxNode,
    /// What the type must be as visible as for the parameter.
    constructor: Access<'db>,
    /// The same for the property a `val` or `var` parameter declares.
    property: Option<Access<'db>>,
}

/// The parameter types of the constructor `node` declares, or is. A parameter
/// takes the constructor's own access, which is private in a sealed or an enum
/// class. `access` is that of `node`: the class, or the secondary constructor.
fn constructor_params<'db>(
    node: &SyntaxNode,
    access: &Access<'db>,
    cx: &SemanticContext<'db>,
) -> Vec<ConstructorParam<'db>> {
    let secondary = node.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR;
    let class = if secondary {
        node.ancestors()
            .find(|a| a.kind() == SyntaxKind::KT_CLASS_DECL)
    } else {
        Some(node.clone())
    };
    let Some(class) = class else {
        return Vec::new();
    };
    let private_constructors = has_modifier(&class, "sealed") || has_modifier(&class, "enum");
    let mut out = Vec::new();
    if secondary {
        let mut constructor = access.clone();
        constructor.private |= private_constructors;
        let mut types = Vec::new();
        param_types(node, "constructor parameter", &mut types);
        out.extend(types.into_iter().map(|(type_node, _)| ConstructorParam {
            type_node,
            constructor: constructor.clone(),
            property: None,
        }));
        return out;
    }
    let constructors = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR);
    for primary in constructors {
        let mut constructor = access.clone();
        constructor.restrict(
            declared_visibility(&primary).unwrap_or(Visibility::Public),
            || declared_class(cx, &class),
        );
        constructor.private |= private_constructors;
        let params = primary
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
            .flat_map(|list| list.children())
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM);
        for param in params {
            let declares_property = param
                .children_with_tokens()
                .any(|t| matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW));
            let property = declares_property.then(|| {
                let mut property = access.clone();
                property.restrict(member_visibility(&param, cx), || declared_class(cx, &class));
                property
            });
            for type_node in param.children().filter(|c| is_type_node(c.kind())) {
                out.push(ConstructorParam {
                    type_node,
                    constructor: constructor.clone(),
                    property: property.clone(),
                });
            }
        }
    }
    out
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
/// resolves to a declaration less visible than `access`.
fn check_type<'db>(
    node: &SyntaxNode,
    position: &'static str,
    decl_name: &SmolStr,
    access: &Access<'db>,
    cx: &SemanticContext<'db>,
    out: &mut Vec<Diagnostic>,
) {
    match node.kind() {
        SyntaxKind::KT_USER_TYPE => {
            check_named_head(node, position, decl_name, access, cx, out);
            for arg_list in node
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_TYPE_ARG_LIST)
            {
                descend(&arg_list, position, decl_name, access, cx, out);
            }
        }
        _ => descend(node, position, decl_name, access, cx, out),
    }
}

fn descend<'db>(
    node: &SyntaxNode,
    position: &'static str,
    decl_name: &SmolStr,
    access: &Access<'db>,
    cx: &SemanticContext<'db>,
    out: &mut Vec<Diagnostic>,
) {
    for child in node.children() {
        if is_type_node(child.kind()) {
            check_type(&child, position, decl_name, access, cx, out);
        } else {
            descend(&child, position, decl_name, access, cx, out);
        }
    }
}

fn check_named_head<'db>(
    user_type: &SyntaxNode,
    position: &'static str,
    decl_name: &SmolStr,
    access: &Access<'db>,
    cx: &SemanticContext<'db>,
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
    if !access.exposes(cx, &type_access(cx, tid)) {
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

/// The access `tid` and the classes around it require.
fn type_access<'db>(cx: &SemanticContext<'db>, tid: TypeId<'db>) -> Access<'db> {
    let mut access = Access::default();
    let classes = vlie_def::class_and_enclosing(cx.db(), tid);
    for (index, &class) in classes.iter().enumerate() {
        access.restrict(cx.type_decl(class).visibility(cx.db()), || {
            classes.get(index + 1).copied()
        });
    }
    access
}

/// The effective access of a declaration: its own declared visibility and
/// those of every enclosing declaration. Using the declaration's own — rather
/// than the enclosing — visibility for a nested declaration would falsely flag
/// a public member of a private class.
fn effective_access<'db>(node: &SyntaxNode, cx: &SemanticContext<'db>) -> Access<'db> {
    let mut access = Access::default();
    for declaration in node.ancestors().filter(|a| DECL_KINDS.contains(&a.kind())) {
        access.restrict(member_visibility(&declaration, cx), || {
            enclosing_class_tid(cx, &declaration)
        });
    }
    access
}

/// The visibility of a member or a top-level declaration. An override that
/// writes none has its overridden member's.
fn member_visibility(node: &SyntaxNode, cx: &SemanticContext<'_>) -> Visibility {
    if let Some(written) = declared_visibility(node) {
        return written;
    }
    if !has_modifier(node, "override") {
        return Visibility::Public;
    }
    match enclosing_class_tid(cx, node) {
        Some(owner) => vlie_def::overridden_visibility(cx.db(), owner, node),
        None => Visibility::Public,
    }
}

/// The visibility written in a declaration's modifier list.
fn declared_visibility(node: &SyntaxNode) -> Option<Visibility> {
    [
        ("private", Visibility::Private),
        ("protected", Visibility::Protected),
        ("internal", Visibility::Internal),
        ("public", Visibility::Public),
    ]
    .into_iter()
    .find_map(|(keyword, visibility)| has_modifier(node, keyword).then_some(visibility))
}

/// The `TypeId` of the class or object around `node`.
fn enclosing_class_tid<'db>(cx: &SemanticContext<'db>, node: &SyntaxNode) -> Option<TypeId<'db>> {
    let class = node.ancestors().skip(1).find(|a| is_class_like(a.kind()))?;
    declared_class(cx, &class)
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

/// The visibility of `class` when it hides the class from `at`, using
/// the same origin-aware access rule as expression resolution.
fn hidden_type_visibility(
    cx: &SemanticContext<'_>,
    at: &SyntaxNode,
    class: TypeId<'_>,
) -> Option<&'static str> {
    let db = cx.db();
    let from = cx.file().file_id(db);
    let visibility = cx.type_decl(class).visibility(db);
    let hidden = class.fqn(db);
    // A private nested source class is visible inside its declaring class.
    if visibility == Visibility::Private
        && matches!(class.origin(db), DeclOrigin::Source(_))
        && hidden.class_path.len() > 1
    {
        let (_, declaring) = hidden.class_path.split_last()?;
        for node in ancestor_class_nodes(at) {
            let around = declared_class(cx, &node)?.fqn(db);
            if around.package == hidden.package && around.class_path[..] == *declaring {
                return None;
            }
        }
        return Some("private");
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
    if vlie_resolve::visible_by_origin(db, class, visibility, from, &from_package) {
        return None;
    }
    match visibility {
        Visibility::Private => Some("private"),
        Visibility::Internal => Some("internal"),
        Visibility::PackagePrivate => Some("package-private"),
        _ => None,
    }
}

fn is_class_like(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL)
}

/// All enclosing class/object declaration nodes, innermost first.
fn ancestor_class_nodes(node: &SyntaxNode) -> Vec<SyntaxNode> {
    node.ancestors()
        .filter(|a| is_class_like(a.kind()))
        .collect()
}
