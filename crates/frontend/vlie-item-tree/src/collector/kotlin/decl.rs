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
    HasClassBody, HasContextReceiverList, HasPrimaryConstructor, HasReceiverType,
    HasTypeConstraintList, HasTypeParamList, KtClassDecl, KtEnumEntry, KtFunDecl, KtObjectDecl,
    KtPrimaryConstructor, KtPropertyDecl, KtTypealiasDecl,
};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

use super::annot::kt_annotations;
use super::modifiers::kt_modifiers;
use crate::collector::{
    ClassItem, ClassKind, ConstructorItem, EnumConstantItem, FunctionItem, ItemTreeCollector,
    MemberItem, Modifiers, Name, ParamItem, PropertyItem, TypeAliasItem, TypeRef, Visibility,
    child_node, types,
};
use crate::decl_syntax::{KotlinBody, default_value_node, kotlin_body, parameter_nodes};
use crate::{ClassParameterRole, WildcardBound};

// ── Class declarations ────────────────────────────────────────────────────────

pub(crate) fn collect_class(col: &mut ItemTreeCollector, node: &SyntaxNode) -> Option<ClassItem> {
    let class = KtClassDecl::cast(node.clone())?;
    let (mut result, mut members) = class_with_constructor_members(col, &class);
    if let Some(body) = class.class_body() {
        members.extend(collect_class_body(col, body.syntax(), result.kind));
    }
    result.members = members.into_boxed_slice();
    super::synthetic::append(&mut result);
    Some(result)
}

/// Allocate the class and its constructor members before visiting body members.
fn class_with_constructor_members(
    col: &mut ItemTreeCollector,
    class: &KtClassDecl,
) -> (ClassItem, Vec<MemberItem>) {
    let result = class_header(col, class);
    let primary_ctor = class
        .primary_constructor()
        .map(|n| collect_primary_constructor(col, n.syntax()));
    let ctor_props = collect_primary_constructor_properties(col, class.syntax());
    let mut members = Vec::new();
    if let Some(ctor) = primary_ctor {
        // A primary-constructor val/var is also a property member.
        members.push(MemberItem::Constructor(ctor));
        members.extend(ctor_props);
    }
    (result, members)
}

/// The declaration metadata needed before the members of a class are visited.
fn class_header(col: &mut ItemTreeCollector, class: &KtClassDecl) -> ClassItem {
    let node = class.syntax();
    let ast_id = col.alloc_id();
    let (visibility, mut modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);

    let kind = if modifiers.contains(Modifiers::ANNOTATION) {
        ClassKind::AnnotationDecl
    } else if modifiers.contains(Modifiers::ENUM) {
        ClassKind::Enum
    } else {
        if has_interface_keyword(node) {
            modifiers = Modifiers(modifiers.0 & !Modifiers::ABSTRACT.0);
            ClassKind::Interface
        } else {
            ClassKind::Class
        }
    };

    let name = kt_name(node);
    let type_params = {
        let params = class
            .type_param_list()
            .map(|n| types::kotlin_type_params(n.syntax()).into_vec())
            .unwrap_or_default();
        // Fold `where T : Bound` constraints into the inline `<T>` parameters.
        let params = match class.type_constraint_list() {
            Some(cl) => types::kotlin_merge_where_constraints(params, cl.syntax()),
            None => params,
        };
        params.into_boxed_slice()
    };

    let (superclass, interfaces) = collect_supertypes(node);
    ClassItem {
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
        members: Box::new([]),
        annotations,
    }
}

/// The header metadata of a class or object, without collecting its members.
pub(crate) fn collect_class_header(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<ClassItem> {
    match node.kind() {
        SyntaxKind::KT_CLASS_DECL => {
            KtClassDecl::cast(node.clone()).map(|class| class_header(col, &class))
        }
        SyntaxKind::KT_OBJECT_DECL => {
            KtObjectDecl::cast(node.clone()).map(|obj| object_header(col, &obj, ClassKind::Object))
        }
        _ => None,
    }
}

fn delegated_types(node: &SyntaxNode) -> Box<[TypeRef]> {
    child_node(node, SyntaxKind::KT_SUPER_TYPE_LIST).into_iter()
        .flat_map(|list| list.children())
        .filter(|spec| spec.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER &&
            spec.children_with_tokens().any(|child| matches!(child, NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "by")))
        .filter_map(|spec| kt_delegation_type(&spec)).collect()
}

pub(crate) fn collect_object(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
    kind: ClassKind,
) -> Option<ClassItem> {
    let obj = KtObjectDecl::cast(node.clone())?;
    let mut result = object_header(col, &obj, kind);
    result.members = obj
        .class_body()
        .map(|body| collect_class_body(col, body.syntax(), kind))
        .unwrap_or_default();
    Some(result)
}

fn object_header(col: &mut ItemTreeCollector, obj: &KtObjectDecl, kind: ClassKind) -> ClassItem {
    let node = obj.syntax();
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let name = kt_name(node);

    let (superclass, interfaces) = collect_supertypes(node);
    let is_companion = kind == ClassKind::Object && modifiers.contains(Modifiers::COMPANION);
    let kind = if is_companion {
        ClassKind::CompanionObject
    } else {
        kind
    };
    // A companion object declared without a name *is* named `Companion` —
    // that is the implicit name Kotlin gives it, the name `Outer.Companion`
    // refers to in source, and the JVM nested class (`Outer$Companion`) it
    // compiles to. Recording `None` here left the declaration unreachable by
    // name, so nothing downstream — nested-type resolution, `TypeId` minting,
    // companion member lookup — could name it.
    let name = match name {
        None if is_companion => Some(crate::item_tree::Name::new("Companion")),
        other => other,
    };

    ClassItem {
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
        members: Box::new([]),
        annotations,
    }
}

pub(super) fn collect_supertypes(node: &SyntaxNode) -> (Option<TypeRef>, Box<[TypeRef]>) {
    let list = child_node(node, SyntaxKind::KT_SUPER_TYPE_LIST);

    let Some(list) = list else {
        return (None, Box::new([]));
    };

    let specs: Vec<TypeRef> = list
        .children()
        .filter_map(|c| match c.kind() {
            SyntaxKind::KT_DELEGATION_SPECIFIER => kt_delegation_type(&c),
            SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE => Some(types::kotlin_type_ref(&c)),
            _ => None,
        })
        .collect();

    if specs.is_empty() {
        return (None, Box::new([]));
    }

    let mut iter = specs.into_iter();
    let superclass = iter.next();
    let interfaces: Vec<TypeRef> = iter.collect();

    (superclass, interfaces.into_boxed_slice())
}

pub(super) fn kt_delegation_type(spec: &SyntaxNode) -> Option<TypeRef> {
    spec.children()
        .find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_USER_TYPE
                    | SyntaxKind::KT_NULLABLE_TYPE
                    | SyntaxKind::KT_FUNCTION_TYPE
                    | SyntaxKind::KT_PAREN_TYPE
                    | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
            )
        })
        .map(|n| types::kotlin_type_ref(&n))
}

// ── Primary constructor ───────────────────────────────────────────────────────

pub(super) fn collect_primary_constructor(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> ConstructorItem {
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let params = collect_class_param_list(node);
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

/// The parameters of the primary constructor `node`, read from the nodes
/// [`parameter_nodes`] finds.
pub(super) fn collect_class_param_list(node: &SyntaxNode) -> Box<[ParamItem]> {
    if KtPrimaryConstructor::cast(node.clone()).is_none() {
        return Box::new([]);
    }
    parameter_nodes(node, Language::Kotlin)
        .iter()
        .map(kt_class_param)
        .collect()
}

/// Property members synthesized from a class's primary-constructor `val`/`var`
/// parameters. In Kotlin a `val`/`var` primary-constructor parameter declares both
/// a constructor parameter and a **property member** of the class; the parameter
/// stays in the [`ConstructorItem`] signature while the property is added to the
/// member list so it resolves as an unqualified name and via an instance, and is
/// typed like any other property. A plain (non-`val`/`var`) parameter is only a
/// Names of `val`/`var` properties declared in the primary constructor of a
/// Kotlin `KT_CLASS_DECL` node, in source order, using the same typed-AST and
/// normalized-name extraction as `collect_primary_constructor_properties`.
pub(in crate::collector) fn primary_constructor_property_names(node: &SyntaxNode) -> Vec<Name> {
    let Some(class) = KtClassDecl::cast(node.clone()) else {
        return Vec::new();
    };
    let Some(ctor) = class.primary_constructor() else {
        return Vec::new();
    };
    let Some(param_list) = ctor.class_param_list() else {
        return Vec::new();
    };
    param_list
        .class_params()
        .filter(|param| param.val_token().is_some() || param.var_token().is_some())
        .map(|param| kt_name_or_error(param.syntax()))
        .collect()
}

/// constructor parameter and yields no member.
///
/// The property id names its KT_CLASS_PARAM in the declaration walk.
fn collect_primary_constructor_properties(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Vec<MemberItem> {
    let Some(class) = KtClassDecl::cast(node.clone()) else {
        return Vec::new();
    };
    let Some(ctor) = class.primary_constructor() else {
        return Vec::new();
    };
    let Some(param_list) = ctor.class_param_list() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for param in param_list.class_params() {
        let is_val = param.val_token().is_some();
        let is_var = param.var_token().is_some();
        if !is_val && !is_var {
            continue;
        }
        let p = param.syntax();
        let (visibility, modifiers) = kt_modifiers(p);
        out.push(MemberItem::Property(PropertyItem {
            ast_id: col.alloc_id(),
            accessors: Box::default(),
            type_params: Box::default(),
            name: kt_name_or_error(p),
            visibility,
            modifiers,
            type_ref: if modifiers.contains(Modifiers::VARARG) {
                kt_type_after_colon(p).map(vararg_array_ref)
            } else {
                kt_type_after_colon(p)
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

pub(super) fn kt_class_param(node: &SyntaxNode) -> ParamItem {
    let (_, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node)
        .into_vec()
        .into_iter()
        .filter(|a| ClassParameterRole::Parameter.has(a.use_site.as_ref().map(Name::as_str)))
        .collect();
    let name = kt_name_or_error(node);
    let type_ref = kt_type_after_colon(node).unwrap_or(TypeRef::Error);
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
    // Visit each declaration in source order, recording its ID before
    // entering its members. Finish tasks collect only that declaration's
    // members, so nested class and enum entry bodies use a heap stack.
    enum Work {
        Member(SyntaxNode, ClassKind),
        FinishType {
            item: Box<ClassItem>,
            member_start: usize,
            synthesize: bool,
        },
        FinishEnumEntry {
            item: EnumConstantItem,
            member_start: usize,
        },
    }
    let push_body = |work: &mut Vec<Work>, body: &SyntaxNode, kind: ClassKind| {
        let start = work.len();
        work.extend(body.children().map(|child| Work::Member(child, kind)));
        work[start..].reverse();
    };
    let mut work = Vec::new();
    let mut members = Vec::new();
    push_body(&mut work, body, owner_kind);

    while let Some(task) = work.pop() {
        let (child, owner_kind) = match task {
            Work::Member(child, kind) => (child, kind),
            Work::FinishType {
                mut item,
                member_start,
                synthesize,
            } => {
                item.members = members.split_off(member_start).into_boxed_slice();
                if synthesize {
                    super::synthetic::append(&mut item);
                }
                members.push(MemberItem::Nested(Arc::from(item)));
                continue;
            }
            Work::FinishEnumEntry {
                mut item,
                member_start,
            } => {
                item.body_members = members.split_off(member_start).into_boxed_slice();
                members.push(MemberItem::EnumConstant(item));
                continue;
            }
        };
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
                if let Some(class) = KtClassDecl::cast(child) {
                    let (item, constructor_members) = class_with_constructor_members(col, &class);
                    let kind = item.kind;
                    let member_start = members.len();
                    members.extend(constructor_members);
                    work.push(Work::FinishType {
                        item: Box::new(item),
                        member_start,
                        synthesize: true,
                    });
                    if let Some(body) = class.class_body() {
                        push_body(&mut work, body.syntax(), kind);
                    }
                }
            }
            SyntaxKind::KT_OBJECT_DECL => {
                if let Some(object) = KtObjectDecl::cast(child) {
                    let item = object_header(col, &object, ClassKind::Object);
                    work.push(Work::FinishType {
                        item: Box::new(item),
                        member_start: members.len(),
                        synthesize: false,
                    });
                    if let Some(body) = object.class_body() {
                        push_body(&mut work, body.syntax(), ClassKind::Object);
                    }
                }
            }
            SyntaxKind::KT_SECONDARY_CONSTRUCTOR => {
                if let Some(c) = collect_secondary_constructor(col, &child) {
                    members.push(MemberItem::Constructor(c));
                }
            }
            SyntaxKind::KT_ENUM_ENTRY => {
                if let Some(entry) = KtEnumEntry::cast(child) {
                    let body = entry.class_body();
                    let item = EnumConstantItem {
                        ast_id: col.alloc_id(),
                        name: kt_name_or_error(entry.syntax()),
                        annotations: kt_annotations(entry.syntax()),
                        has_body: body.is_some(),
                        body_members: Box::new([]),
                        deprecated_by_doc: false,
                    };
                    work.push(Work::FinishEnumEntry {
                        item,
                        member_start: members.len(),
                    });
                    if let Some(body) = body {
                        push_body(&mut work, body.syntax(), ClassKind::Class);
                    }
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
    let type_params = func
        .type_param_list()
        .or_else(|| func.late_type_params())
        .map(|n| types::kotlin_type_params(n.syntax()).into_vec())
        .unwrap_or_default();
    // A function's `where T : Bound` constraints bound its parameters as a
    // class's do.
    let type_params = match func.type_constraint_list() {
        Some(cl) => types::kotlin_merge_where_constraints(type_params, cl.syntax()),
        None => type_params,
    }
    .into_boxed_slice();

    // The receiver type wraps the actual type node; scan its children for the
    // first type node (KtReceiverType has no single typed accessor for it).
    let receiver_type = func
        .receiver_type()
        .and_then(|r| r.syntax().children().find(|c| is_kt_type(c.kind())))
        .map(|n| types::kotlin_type_ref(&n));

    let params = collect_kt_param_list(node);
    let return_type = kt_return_type_of_fun(node);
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
pub(super) fn collect_kt_context_params(node: &impl HasContextReceiverList) -> Box<[ParamItem]> {
    node.context_receiver_list()
        .map(|list| {
            list.syntax()
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_PARAM && kt_param_has_colon(c))
                .map(|n| kt_param(&n))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
        .unwrap_or_default()
}

/// Returns true if `node` (a `KT_PARAM`) has a direct `:` token, i.e. it is
/// the stable `name: Type` context-parameter shape rather than the legacy
/// unnamed `Type`-only context-receiver shape.
fn kt_param_has_colon(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .any(|c| matches!(c, NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON))
}

/// The parameters of a function or secondary constructor, read from the
/// nodes [`parameter_nodes`] finds.
pub(super) fn collect_kt_param_list(node: &SyntaxNode) -> Box<[ParamItem]> {
    parameter_nodes(node, Language::Kotlin)
        .iter()
        .map(kt_param)
        .collect()
}

/// The type of the property a `vararg` constructor parameter declares, whose
/// written type `element` is that of one argument: `IntArray` for `Int` and
/// `Array<out String>` for `String`.
fn vararg_array_ref(element: TypeRef) -> TypeRef {
    let specialized = match &element {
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

pub(super) fn kt_param(node: &SyntaxNode) -> ParamItem {
    let (_, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let name = kt_name_or_error(node);
    let type_ref = kt_type_after_colon(node).unwrap_or(TypeRef::Error);
    ParamItem {
        name,
        type_ref,
        has_default: default_value_node(node, Language::Kotlin).is_some(),
        annotations,
        modifiers,
    }
}

pub(super) fn kt_return_type_of_fun(node: &SyntaxNode) -> Option<TypeRef> {
    let mut past_params = false;
    for child in node.children() {
        match child.kind() {
            SyntaxKind::KT_PARAM_LIST => past_params = true,
            SyntaxKind::KT_RECEIVER_TYPE => {}
            k if past_params && is_kt_type(k) => return Some(types::kotlin_type_ref(&child)),
            _ => {}
        }
    }
    None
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

    // The receiver type wraps the actual type node; scan its children for the
    // first type node (KtReceiverType has no single typed accessor for it).
    let receiver_type = prop
        .receiver_type()
        .and_then(|r| r.syntax().children().find(|c| is_kt_type(c.kind())))
        .map(|n| types::kotlin_type_ref(&n));
    let context_params = collect_kt_context_params(&prop);

    let type_ref = kt_property_type(node);

    let has_getter = prop.getters().next().is_some();
    let setter = prop.setters().next();
    let has_setter = is_var;
    let type_params = child_node(node, SyntaxKind::KT_TYPE_PARAM_LIST)
        .map(|n| types::kotlin_type_params(&n))
        .unwrap_or_default();
    let accessors: Box<[_]> = node
        .children()
        .filter(|n| matches!(n.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER))
        .map(|n| crate::item_tree::PropertyAccessor {
            ast_id: col.alloc_id(),
            setter: n.kind() == SyntaxKind::KT_SETTER,
            return_type: (n.kind() == SyntaxKind::KT_GETTER)
                .then(|| kt_type_after_colon(&n))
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
            type_ref: kt_type_after_colon(&field),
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

pub(super) fn kt_property_type(node: &SyntaxNode) -> Option<TypeRef> {
    let mut past_name = false;
    for child in node.children() {
        match child.kind() {
            SyntaxKind::KT_NAME => past_name = true,
            SyntaxKind::KT_RECEIVER_TYPE => {}
            SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER | SyntaxKind::KT_PROPERTY_DELEGATE => {
                break;
            }
            k if past_name && is_kt_type(k) => {
                return Some(types::kotlin_type_ref(&child));
            }
            _ => {}
        }
    }
    None
}

// ── Secondary constructor ─────────────────────────────────────────────────────

pub(crate) fn collect_secondary_constructor(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<ConstructorItem> {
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

// ── Type alias ────────────────────────────────────────────────────────────────

pub(super) fn collect_typealias(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<TypeAliasItem> {
    let typealias = KtTypealiasDecl::cast(node.clone())?;
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = kt_modifiers(node);
    let annotations = kt_annotations(node);
    let name = kt_name_or_error(node);
    let type_params = typealias
        .type_param_list()
        .map(|n| types::kotlin_type_params(n.syntax()))
        .unwrap_or_default();

    let aliased_type = kt_typealias_rhs(node).unwrap_or(TypeRef::Error);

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

pub(super) fn kt_typealias_rhs(node: &SyntaxNode) -> Option<TypeRef> {
    let mut past_eq = false;
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::EQ => {
                past_eq = true;
            }
            NodeOrToken::Node(n) if past_eq && is_kt_type(n.kind()) => {
                return Some(types::kotlin_type_ref(&n));
            }
            _ => {}
        }
    }
    None
}

// ── Name helpers ──────────────────────────────────────────────────────────────

pub(super) fn kt_name(node: &SyntaxNode) -> Option<Name> {
    // A binding name is wrapped in a KT_NAME node; fall back to a bare IDENT token.
    if let Some(name) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| {
            n.children_with_tokens().find_map(|c| match c {
                NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                    Some(Name::new(vlie_parse_queries::identifier_name(t.text())))
                }
                _ => None,
            })
        })
    {
        return Some(name);
    }
    node.children_with_tokens()
        .filter_map(|c| match c {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                Some(Name::new(vlie_parse_queries::identifier_name(t.text())))
            }
            _ => None,
        })
        .next()
}

pub(super) fn kt_name_or_error(node: &SyntaxNode) -> Name {
    kt_name(node).unwrap_or_else(|| Name::new(""))
}

// ── Type helpers ──────────────────────────────────────────────────────────────

pub(super) fn is_kt_type(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
    )
}

pub(super) fn kt_type_after_colon(node: &SyntaxNode) -> Option<TypeRef> {
    let mut past_colon = false;
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => {
                past_colon = true;
            }
            NodeOrToken::Node(n) if past_colon && is_kt_type(n.kind()) => {
                return Some(types::kotlin_type_ref(&n));
            }
            _ => {}
        }
    }
    None
}

pub(super) fn has_direct_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens().any(|c| match c {
        NodeOrToken::Token(t) => t.kind() == kind,
        _ => false,
    })
}

pub(super) fn has_interface_keyword(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .any(|c| matches!(c, NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_INTERFACE_KW))
}
