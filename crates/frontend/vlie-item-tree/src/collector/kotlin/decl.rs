// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin declaration collection: classes, objects, functions, properties, type aliases.

use std::sync::Arc;

use rowan::NodeOrToken;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::kotlin::{
    HasClassBody, HasContextReceiverList, HasPrimaryConstructor, KtClassDecl, KtEnumEntry,
    KtFunDecl, KtObjectDecl, KtPropertyDecl, KtTypealiasDecl,
};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

use super::annot::{kt_annotation_entries, kt_annotations};
use super::modifiers::kt_modifiers;
use crate::collector::{
    ClassItem, ClassKind, ConstructorItem, EnumConstantItem, FunctionItem, ItemTreeCollector,
    MemberItem, Modifiers, Name, ParamItem, PropertyItem, TypeAliasItem, TypeParam, TypeRef,
    Visibility, child_node, types,
};
use crate::decl_syntax::{KotlinBody, default_value_node, kotlin_body, parameter_nodes};
use crate::{ClassParameterRole, WildcardBound};

// ── Class declarations ────────────────────────────────────────────────────────

pub(crate) fn collect_class(col: &mut ItemTreeCollector, node: &SyntaxNode) -> Option<ClassItem> {
    let class = KtClassDecl::cast(node.clone())?;
    let ast_id = col.alloc_id();
    let (visibility, mut modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);

    let kind = if modifiers.contains(Modifiers::ANNOTATION) {
        ClassKind::AnnotationDecl
    } else if modifiers.contains(Modifiers::ENUM) {
        ClassKind::Enum
    } else if has_direct_token(node, SyntaxKind::KT_INTERFACE_KW) {
        modifiers = Modifiers(modifiers.0 & !Modifiers::ABSTRACT.0);
        ClassKind::Interface
    } else {
        ClassKind::Class
    };

    let name = kt_name(node);
    let type_params = collect_type_params(node);

    let primary_ctor = class
        .primary_constructor()
        .map(|n| collect_primary_constructor(col, n.syntax()));

    let ctor_props = collect_primary_constructor_properties(col, node);
    let property_count = ctor_props.len();
    let (superclass, interfaces) = collect_supertypes(node);

    let mut members = class
        .class_body()
        .map(|body| collect_class_body(col, body.syntax(), kind))
        .unwrap_or_default();

    if let Some(ctor) = primary_ctor {
        // A `val`/`var` primary-constructor parameter is also a property member;
        // synthesize those so they resolve and type like body-declared properties.
        let mut new_members = Vec::with_capacity(members.len() + 1 + ctor_props.len());
        new_members.push(MemberItem::Constructor(ctor));
        new_members.extend(ctor_props);
        new_members.extend(members.into_vec());
        members = new_members.into_boxed_slice();
    }

    let mut result = ClassItem {
        ast_id,
        name,
        kind,
        visibility,
        modifiers,
        type_params,
        superclass,
        interfaces,
        delegates: delegated_types(node),
        permits: Box::new([]),
        record_components: Box::new([]),
        members,
        annotations,
    };
    super::synthetic::append(&mut result, property_count);
    Some(result)
}

/// The supertypes that the class of `node` implements by an expression.
fn delegated_types(node: &SyntaxNode) -> Box<[TypeRef]> {
    super_type_specifiers(node)
        .filter(|specifier| types::has_ident_token(specifier, "by"))
        .filter_map(|specifier| written_type(&specifier))
        .collect()
}

/// The entries of the supertype list that the class of `node` writes.
fn super_type_specifiers(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> + use<> {
    child_node(node, SyntaxKind::KT_SUPER_TYPE_LIST)
        .into_iter()
        .flat_map(|list| list.children())
        .filter(|entry| entry.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
}

pub(crate) fn collect_object(col: &mut ItemTreeCollector, node: &SyntaxNode) -> Option<ClassItem> {
    let obj = KtObjectDecl::cast(node.clone())?;
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let name = kt_name(node);

    let (superclass, interfaces) = collect_supertypes(node);
    let members = obj
        .class_body()
        .map(|body| collect_class_body(col, body.syntax(), ClassKind::Object))
        .unwrap_or_default();

    let is_companion = modifiers.contains(Modifiers::COMPANION);
    let kind = if is_companion {
        ClassKind::CompanionObject
    } else {
        ClassKind::Object
    };
    // A companion object declared without a name *is* named `Companion` —
    // that is the implicit name Kotlin gives it, the name `Outer.Companion`
    // refers to in source, and the JVM nested class (`Outer$Companion`) it
    // compiles to. Recording `None` here left the declaration unreachable by
    // name, so nothing downstream — nested-type resolution, `TypeId` minting,
    // companion member lookup — could name it.
    let name = match name {
        None if is_companion => Some(Name::new("Companion")),
        other => other,
    };

    Some(ClassItem {
        ast_id,
        name,
        kind,
        visibility,
        modifiers,
        type_params: Box::new([]),
        superclass,
        interfaces,
        delegates: delegated_types(node),
        permits: Box::new([]),
        record_components: Box::new([]),
        members,
        annotations,
    })
}

/// The supertypes the class of `node` writes: the first, which alone can be a
/// class, and the rest.
fn collect_supertypes(node: &SyntaxNode) -> (Option<TypeRef>, Box<[TypeRef]>) {
    let mut written = super_type_specifiers(node).filter_map(|specifier| written_type(&specifier));
    (written.next(), written.collect())
}

// ── Primary constructor ───────────────────────────────────────────────────────

fn collect_primary_constructor(col: &mut ItemTreeCollector, node: &SyntaxNode) -> ConstructorItem {
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let params = parameter_nodes(node, Language::Kotlin)
        .iter()
        .map(kt_class_param)
        .collect();
    ConstructorItem {
        ast_id,
        visibility,
        modifiers: modifiers | Modifiers::PRIMARY,
        type_params: Box::new([]),
        params,
        annotations,
        throws: Box::new([]),
    }
}

/// The `KT_CLASS_PARAM` nodes of the primary constructor of the class of `node`
/// that `val` or `var` makes properties of the class too.
fn property_parameters(node: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut params = child_node(node, SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        .map(|ctor| parameter_nodes(&ctor, Language::Kotlin))
        .unwrap_or_default();
    params.retain(|param| {
        has_direct_token(param, SyntaxKind::KT_VAL_KW)
            || has_direct_token(param, SyntaxKind::KT_VAR_KW)
    });
    params
}

/// The names of the properties that the primary constructor of a Kotlin
/// `KT_CLASS_DECL` node declares, in source order, as the collector names them.
pub(in crate::collector) fn primary_constructor_property_names(node: &SyntaxNode) -> Vec<Name> {
    property_parameters(node)
        .iter()
        .map(kt_name_or_error)
        .collect()
}

/// Property members synthesized from a class's primary-constructor `val`/`var`
/// parameters. In Kotlin such a parameter declares both a constructor parameter
/// and a **property member** of the class; the parameter stays in the
/// [`ConstructorItem`] signature while the property is added to the member list
/// so it resolves as an unqualified name and via an instance, and is typed like
/// any other property. A plain parameter is only a constructor parameter and
/// yields no member.
///
/// The property id names its KT_CLASS_PARAM in the declaration walk.
fn collect_primary_constructor_properties(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Vec<MemberItem> {
    let mut out = Vec::new();
    for p in &property_parameters(node) {
        let is_var = has_direct_token(p, SyntaxKind::KT_VAR_KW);
        let (visibility, modifiers) = kt_modifiers(p);
        out.push(MemberItem::Property(PropertyItem {
            ast_id: col.alloc_id(),
            accessors: Box::default(),
            type_params: Box::default(),
            name: kt_name_or_error(p),
            visibility,
            modifiers,
            type_ref: if modifiers.contains(Modifiers::VARARG) {
                written_type(p).map(vararg_array_ref)
            } else {
                written_type(p)
            },
            is_var,
            // Constructor properties have default accessors. The getter
            // flag describes a written accessor, and a var has a setter.
            has_getter: false,
            has_setter: is_var,
            setter_visibility: None,
            has_delegate: false,
            has_initializer: true,
            explicit_field: None,
            annotations: kt_annotations(p)
                .into_vec()
                .into_iter()
                .filter(|a| ClassParameterRole::Property.has(a.use_site.as_ref().map(Name::as_str)))
                .collect(),
            receiver_type: None,
            context_params: Box::new([]),
        }));
    }
    out
}

fn kt_class_param(node: &SyntaxNode) -> ParamItem {
    let (_, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node)
        .into_vec()
        .into_iter()
        .filter(|a| ClassParameterRole::Parameter.has(a.use_site.as_ref().map(Name::as_str)))
        .collect();
    let name = kt_name_or_error(node);
    let type_ref = written_type(node).unwrap_or(TypeRef::Error);
    let has_default = default_value_node(node, Language::Kotlin).is_some();
    ParamItem {
        name,
        type_ref,
        has_default,
        annotations,
        modifiers,
    }
}

// ── Class body ────────────────────────────────────────────────────────────────

pub(crate) fn collect_class_body(
    col: &mut ItemTreeCollector,
    body: &SyntaxNode,
    owner_kind: ClassKind,
) -> Box<[MemberItem]> {
    let mut members: Vec<MemberItem> = Vec::new();

    for child in body.children() {
        match child.kind() {
            SyntaxKind::KT_FUN_DECL => {
                if let Some(mut f) = collect_function(col, &child) {
                    if owner_kind == ClassKind::Interface && !f.has_body {
                        f.modifiers |= Modifiers::ABSTRACT;
                    }
                    members.push(MemberItem::Method(f));
                }
            }
            SyntaxKind::KT_INIT_BLOCK => {
                members.push(MemberItem::Initializer(crate::item_tree::InitializerItem {
                    ast_id: col.alloc_id(),
                    is_static: false,
                }));
            }
            SyntaxKind::KT_PROPERTY_DECL => {
                if let Some(p) = collect_property(col, &child) {
                    members.push(MemberItem::Property(p));
                }
            }
            SyntaxKind::KT_CLASS_DECL => {
                if let Some(c) = collect_class(col, &child) {
                    members.push(MemberItem::Nested(Arc::new(c)));
                }
            }
            // Companion objects are KT_OBJECT_DECL nodes; collect_object upgrades the
            // ClassKind to CompanionObject when the `companion` modifier is present.
            SyntaxKind::KT_OBJECT_DECL => {
                if let Some(o) = collect_object(col, &child) {
                    members.push(MemberItem::Nested(Arc::new(o)));
                }
            }
            SyntaxKind::KT_SECONDARY_CONSTRUCTOR => {
                if let Some(c) = collect_secondary_constructor(col, &child) {
                    members.push(MemberItem::Constructor(c));
                }
            }
            SyntaxKind::KT_ENUM_ENTRY => {
                if let Some(ec) = collect_enum_entry(col, &child) {
                    members.push(MemberItem::EnumConstant(ec));
                }
            }
            SyntaxKind::KT_TYPEALIAS_DECL => {
                if let Some(ta) = collect_typealias(col, &child) {
                    members.push(MemberItem::TypeAlias(ta));
                }
            }
            _ => {}
        }
    }

    members.into_boxed_slice()
}

// ── Function declarations ─────────────────────────────────────────────────────

pub(crate) fn collect_function(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<FunctionItem> {
    let func = KtFunDecl::cast(node.clone())?;
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);

    let name = kt_name_or_error(node);
    // `fun foo<T>()` is a deprecated spelling of `fun <T> foo()`.
    let type_params = collect_type_params(node);
    let receiver_type = receiver_type(node);

    let params = collect_kt_param_list(node);
    let return_type = written_type(node);
    let body = kotlin_body(node);
    let has_expression_body = matches!(body, Some(KotlinBody::Expression(_)));
    let context_params = collect_kt_context_params(&func);

    Some(FunctionItem {
        ast_id,
        name,
        visibility,
        modifiers,
        type_params,
        params,
        return_type,
        receiver_type,
        context_params,
        annotations,
        has_body: body.is_some(),
        has_expression_body,
        has_default_value: false,
        throws: Box::new([]),
    })
}

/// Collects a function/property's `context(...)` parameters (Kotlin 2.4+),
/// following the same construction pattern as `collect_kt_param_list`: the
/// parser lowers each `context(name: Type, ...)` entry to a `KT_PARAM` node
/// (name + type, exactly like an ordinary parameter), so it is lowered here
/// with the same [`kt_param`] helper.
///
/// `KT_CONTEXT_RECEIVER_LIST` covers two version-unrelated syntaxes under the
/// same CST shape (see `vlie-parse-queries/src/analysis/kotlin/version_gates.rs`):
/// the new, stable `context(name: Type)` **context parameters** (Kotlin 2.4+),
/// and the legacy, never-stabilized `context(Type)` **context receivers**
/// (no parameter name). The parser completes a `KT_PARAM` node for both —
/// it bumps a leading `IDENT` unconditionally, whether or not a `:` follows
/// (`parse_context_receiver_list` in
/// `vlie-parse-queries/src/parser/kotlin/declarations/02_declaration_dispatch.rs`) —
/// so for the legacy form the sole `IDENT` is the *type* name, not a
/// parameter name, and calling [`kt_param`] on it would fabricate a bogus
/// named parameter with `TypeRef::Error`.
///
/// `ParamItem` has no precedent for an anonymous parameter (an extension
/// function's own receiver is a separate `Option<TypeRef>` field, not a
/// `ParamItem`), so rather than inventing one, legacy unnamed context
/// receivers are skipped entirely here: they are sound-by-omission for
/// `K06017`'s call-site ambiguity resolution (an omitted requirement is
/// safer than a wrong-but-plausible one), and since this legacy syntax never
/// stabilized, not modeling it is a reasonable scope boundary.
fn collect_kt_context_params(node: &impl HasContextReceiverList) -> Box<[ParamItem]> {
    node.context_receiver_list()
        .map(|list| {
            list.syntax()
                .children()
                .filter(|c| {
                    // A `:` tells `name: Type` from a receiver's bare type.
                    c.kind() == SyntaxKind::KT_PARAM && has_direct_token(c, SyntaxKind::COLON)
                })
                .map(|n| kt_param(&n))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
        .unwrap_or_default()
}

/// The parameters of a function or secondary constructor, read from the
/// nodes [`parameter_nodes`] finds.
fn collect_kt_param_list(node: &SyntaxNode) -> Box<[ParamItem]> {
    parameter_nodes(node, Language::Kotlin)
        .iter()
        .map(kt_param)
        .collect()
}

/// The type of the property a `vararg` constructor parameter declares, whose
/// written type `element` is that of one argument: `IntArray` for `Int` and
/// `Array<out String>` for `String`.
fn vararg_array_ref(element: TypeRef) -> TypeRef {
    let specialized = match element.unannotated() {
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } if *nullable != Nullability::Nullable
            && (qualifier.is_empty()
                || matches!(&qualifier[..], [q] if q.as_str() == "kotlin")) =>
        {
            matches!(
                name.as_str(),
                "Boolean"
                    | "Byte"
                    | "Short"
                    | "Int"
                    | "Long"
                    | "Float"
                    | "Double"
                    | "Char"
                    | "UByte"
                    | "UShort"
                    | "UInt"
                    | "ULong"
            )
            .then(|| format_smolstr!("{name}Array"))
        }
        _ => None,
    };
    let (name, type_args): (_, Box<[TypeRef]>) = match specialized {
        Some(name) => (name, Box::new([])),
        None => (
            SmolStr::new_static("Array"),
            Box::new([TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, Box::new(element))),
            }]),
        ),
    };
    TypeRef::Named {
        qualifier: Box::new([Name::new("kotlin")]),
        name: Name::new(name),
        type_args,
        qualifier_args: Box::new([]),
        nullable: Nullability::NotNull,
    }
}

fn kt_param(node: &SyntaxNode) -> ParamItem {
    let (_, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let name = kt_name_or_error(node);
    let type_ref = written_type(node).unwrap_or(TypeRef::Error);
    ParamItem {
        name,
        type_ref,
        has_default: default_value_node(node, Language::Kotlin).is_some(),
        annotations,
        modifiers,
    }
}

// ── Property declarations ─────────────────────────────────────────────────────

pub(crate) fn collect_property(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<PropertyItem> {
    let prop = KtPropertyDecl::cast(node.clone())?;
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);

    let is_var = prop.var_token().is_some();
    let name = kt_name_or_error(node);

    let receiver_type = receiver_type(node);
    let context_params = collect_kt_context_params(&prop);

    let type_ref = written_type(node);

    let has_getter = prop.getters().next().is_some();
    let setter = prop.setters().next();
    let has_setter = is_var;
    let type_params = collect_type_params(node);
    let accessors: Box<[_]> = node
        .children()
        .filter(|n| matches!(n.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER))
        .map(|n| crate::item_tree::PropertyAccessor {
            ast_id: col.alloc_id(),
            setter: n.kind() == SyntaxKind::KT_SETTER,
            return_type: (n.kind() == SyntaxKind::KT_GETTER)
                .then(|| written_type(&n))
                .flatten(),
            visibility: kt_setter_visibility(&n).unwrap_or(visibility),
            modifiers: kt_modifiers(&n).1,
            has_body: n.children_with_tokens().any(|e| {
                matches!(
                    e.kind(),
                    SyntaxKind::KT_BLOCK
                        | SyntaxKind::BLOCK_STUB
                        | SyntaxKind::EXPRESSION_BODY_STUB
                        | SyntaxKind::EQ
                )
            }),
            annotations: kt_annotations(&n),
        })
        .collect();
    // An explicit `private set` / `protected set` / `internal set` modifier lives
    // in the setter's own KT_MODIFIER_LIST. `None` when the setter carries no
    // visibility modifier (it then inherits the property's visibility).
    let setter_visibility = setter
        .as_ref()
        .and_then(|s| kt_setter_visibility(s.syntax()));
    let has_delegate = prop.property_delegate().is_some();

    let has_initializer = has_direct_token(node, SyntaxKind::EQ)
        || child_node(node, SyntaxKind::EXPRESSION_BODY_STUB).is_some();
    let explicit_field = child_node(node, SyntaxKind::KT_BACKING_FIELD).map(|field| {
        crate::item_tree::ExplicitBackingField {
            type_ref: written_type(&field),
            has_initializer: has_direct_token(&field, SyntaxKind::EQ),
        }
    });
    let type_ref = type_ref.or_else(|| {
        if has_initializer
            || has_delegate
            || explicit_field
                .as_ref()
                .is_some_and(|field| field.has_initializer)
        {
            return None;
        }
        // Retain the getter's spelling and expose the same signature to property readers.
        accessors
            .iter()
            .find_map(|accessor| accessor.return_type.clone())
    });

    Some(PropertyItem {
        ast_id,
        name,
        visibility,
        modifiers,
        type_ref,
        is_var,
        has_getter,
        has_setter,
        accessors,
        type_params,
        setter_visibility,
        has_delegate,
        has_initializer,
        explicit_field,
        annotations,
        receiver_type,
        context_params,
    })
}

/// Reads an explicit visibility modifier from a `KT_SETTER` node's modifier
/// list. Returns `None` when the setter declares no visibility modifier.
fn kt_setter_visibility(setter: &SyntaxNode) -> Option<Visibility> {
    let ml = child_node(setter, SyntaxKind::KT_MODIFIER_LIST)?;
    for child in ml.children_with_tokens() {
        if let NodeOrToken::Token(t) = child
            && t.kind() == SyntaxKind::IDENT
        {
            match t.text() {
                "private" => return Some(Visibility::Private),
                "protected" => return Some(Visibility::Protected),
                "internal" => return Some(Visibility::Internal),
                "public" => return Some(Visibility::Public),
                _ => {}
            }
        }
    }
    None
}

// ── Secondary constructor ─────────────────────────────────────────────────────

pub(crate) fn collect_secondary_constructor(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<ConstructorItem> {
    if node.kind() != SyntaxKind::KT_SECONDARY_CONSTRUCTOR {
        return None;
    }
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let params = collect_kt_param_list(node);
    Some(ConstructorItem {
        ast_id,
        visibility,
        modifiers,
        type_params: Box::new([]),
        params,
        annotations,
        throws: Box::new([]),
    })
}

// ── Enum entry ────────────────────────────────────────────────────────────────

fn collect_enum_entry(col: &mut ItemTreeCollector, node: &SyntaxNode) -> Option<EnumConstantItem> {
    let entry = KtEnumEntry::cast(node.clone())?;
    let ast_id = col.alloc_id();
    let name = kt_name_or_error(node);
    let annotations = kt_annotations(node);
    let body = entry.class_body();
    let has_body = body.is_some();
    let body_members = body
        .map(|b| collect_class_body(col, b.syntax(), ClassKind::Class))
        .unwrap_or_default();
    Some(EnumConstantItem {
        ast_id,
        name,
        annotations,
        body_members,
        has_body,
        deprecated_by_doc: false,
    })
}

// ── Type alias ────────────────────────────────────────────────────────────────

pub(super) fn collect_typealias(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<TypeAliasItem> {
    KtTypealiasDecl::cast(node.clone())?;
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let name = kt_name_or_error(node);
    let type_params = collect_type_params(node);
    let aliased_type = written_type(node).unwrap_or(TypeRef::Error);

    Some(TypeAliasItem {
        modifiers,
        ast_id,
        name,
        visibility,
        type_params,
        aliased_type,
        annotations,
    })
}

// ── Name helpers ──────────────────────────────────────────────────────────────

/// The name the declaration of `node` writes. A context parameter's stands
/// directly in its node, and every other one in a `KT_NAME`.
fn kt_name(node: &SyntaxNode) -> Option<Name> {
    let name = match child_node(node, SyntaxKind::KT_NAME) {
        Some(name) => types::ident_text(&name),
        None if node.kind() == SyntaxKind::KT_PARAM => types::ident_text(node),
        None => None,
    };
    name.map(Name::new)
}

fn kt_name_or_error(node: &SyntaxNode) -> Name {
    kt_name(node).unwrap_or_else(|| Name::new(""))
}

// ── Type helpers ──────────────────────────────────────────────────────────────

/// The type `node` writes as its own: a declaration's after its `:`, a type
/// alias's after its `=`, and the one a receiver or a supertype entry holds.
/// An extension's receiver stands in a node of its own, so it isn't among them.
fn written_type(node: &SyntaxNode) -> Option<TypeRef> {
    node.children()
        .find(|c| types::is_kotlin_type(c.kind()))
        .map(|n| types::kotlin_type_ref(&n))
}

/// The receiver type the extension `node` writes. The annotations before it
/// stand beside the receiver's node. They are the type's, apart from those with
/// the target `receiver`, which are the receiver parameter's.
fn receiver_type(node: &SyntaxNode) -> Option<TypeRef> {
    let receiver = child_node(node, SyntaxKind::KT_RECEIVER_TYPE)?;
    let annotations = node
        .children()
        .take_while(|child| *child != receiver)
        .filter(|child| child.kind() == SyntaxKind::KT_ANNOTATION)
        .flat_map(|annotation| kt_annotation_entries(&annotation))
        .filter(|annotation| annotation.use_site.is_none())
        .collect();
    Some(types::annotated(written_type(&receiver)?, annotations, 0))
}

/// The type parameters the declaration of `node` writes, with the bounds its
/// `where` clause adds to them.
fn collect_type_params(node: &SyntaxNode) -> Box<[TypeParam]> {
    let params = child_node(node, SyntaxKind::KT_TYPE_PARAM_LIST)
        .map(|list| types::kotlin_type_params(&list))
        .unwrap_or_default();
    match child_node(node, SyntaxKind::KT_TYPE_CONSTRAINT_LIST) {
        Some(constraints) => types::kotlin_merge_where_constraints(params.into_vec(), &constraints)
            .into_boxed_slice(),
        None => params,
    }
}

fn has_direct_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens().any(|c| match c {
        NodeOrToken::Token(t) => t.kind() == kind,
        _ => false,
    })
}
