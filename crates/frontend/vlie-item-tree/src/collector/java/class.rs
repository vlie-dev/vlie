// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java class, interface, enum, record, and annotation-type collection.

use std::sync::Arc;

use rowan::NodeOrToken;
use rustc_hash::FxHashSet;
use vlie_core::Language;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::java::{
    AnnotationDecl, ClassDecl, ConstructorDecl, EnumConstant, EnumDecl, HasBody, HasClassBody,
    HasType, HasTypeParamList, InterfaceDecl, MethodDecl, RecordDecl,
};
use vlie_syntax_kind::SyntaxKind;

use super::attr::{java_annotations, java_modifiers};
use super::{java_name, java_name_at, java_name_or_error};
use crate::collector::{
    ClassItem, ClassKind, ConstructorItem, EnumConstantItem, FieldItem, FileAstId, FunctionItem,
    InitializerItem, ItemTreeCollector, MemberItem, Modifiers, Name, ParamItem, TypeRef,
    Visibility, child_node, types,
};
use crate::decl_syntax::{default_value_node, parameter_nodes};

pub(crate) fn collect_class(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
    kind: ClassKind,
) -> Option<ClassItem> {
    let (mut item, body) = class_header(col, node, kind)?;
    let members = body
        .map(|body| collect_class_body(col, &body, kind).into_vec())
        .unwrap_or_default();
    finish_class_members(&mut item, members);
    Some(item)
}

/// Read a class declaration before visiting any of its members.
fn class_header(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
    kind: ClassKind,
) -> Option<(ClassItem, Option<SyntaxNode>)> {
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = java_modifiers(node);
    let annotations = java_annotations(node);
    let name = if kind == ClassKind::Record {
        java_name_at(node, 1).or_else(|| java_name(node))
    } else {
        java_name(node)
    };
    // The type-param list, optional superclass, and body node differ per declaration
    // kind, so cast to the concrete typed node per arm. Enums and annotation types
    // have no type-param list, and only a plain class can declare a superclass.
    let (type_param_list, superclass, body) = match kind {
        ClassKind::Class => {
            let c = ClassDecl::cast(node.clone())?;
            let superclass = c
                .super_class()
                .and_then(|sc| sc.syntax().children().find(|n| is_java_type(n.kind())))
                .map(|n| types::java_type_ref(&n));
            let body = c.class_body().map(|b| b.syntax().clone());
            (c.type_param_list(), superclass, body)
        }
        ClassKind::Interface => {
            let i = InterfaceDecl::cast(node.clone())?;
            let body = i.class_body().map(|b| b.syntax().clone());
            (i.type_param_list(), None, body)
        }
        ClassKind::Record => {
            let r = RecordDecl::cast(node.clone())?;
            let body = r.class_body().map(|b| b.syntax().clone());
            (r.type_param_list(), None, body)
        }
        ClassKind::Enum => {
            let e = EnumDecl::cast(node.clone())?;
            (None, None, e.enum_body().map(|b| b.syntax().clone()))
        }
        ClassKind::AnnotationDecl => {
            let a = AnnotationDecl::cast(node.clone())?;
            (None, None, a.class_body().map(|b| b.syntax().clone()))
        }
        // `Object` / `CompanionObject` are Kotlin-only kinds — never reached here.
        ClassKind::Object | ClassKind::CompanionObject => return None,
    };
    let type_params = type_param_list
        .map(|n| types::java_type_params(n.syntax()))
        .unwrap_or_default();

    // A class lists its superinterfaces in `implements`; an interface lists its
    // superinterfaces in `extends` (its `EXTENDS_LIST`, distinct from a class's
    // singular `SUPER_CLASS`). Collect both so `interfaces` holds every
    // superinterface regardless of declaration kind.
    let mut interface_refs: Vec<TypeRef> =
        collect_type_list(node, SyntaxKind::IMPLEMENTS_LIST).into_vec();
    if kind == ClassKind::Interface {
        interface_refs.extend(collect_type_list(node, SyntaxKind::EXTENDS_LIST));
    }
    let interfaces = interface_refs.into_boxed_slice();
    let permits = collect_type_list(node, SyntaxKind::PERMITS_LIST);

    let record_components = if kind == ClassKind::Record {
        collect_record_components(col, node)
    } else {
        Box::new([])
    };

    let item = ClassItem {
        ast_id,
        name,
        kind,
        visibility,
        modifiers,
        type_params,
        superclass,
        interfaces,
        delegates: Box::default(),
        permits,
        record_components,
        members: Box::new([]),
        annotations,
    };
    Some((item, body))
}

/// Append compiler-synthesized members after the written ones.
fn finish_class_members(item: &mut ClassItem, mut members: Vec<MemberItem>) {
    if item.kind == ClassKind::Record {
        synthesize_record_members(
            item.ast_id,
            &item.record_components,
            item.visibility,
            &mut members,
        );
    }
    if item.kind == ClassKind::Enum {
        synthesize_enum_members(item.ast_id, item.name.as_ref(), &mut members);
    }
    item.members = members.into_boxed_slice();
}

pub(super) fn collect_type_list(node: &SyntaxNode, list_kind: SyntaxKind) -> Box<[TypeRef]> {
    child_node(node, list_kind)
        .map(|n| {
            n.children()
                .filter(|c| is_java_type(c.kind()))
                .map(|c| types::java_type_ref(&c))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
        .unwrap_or_default()
}

pub(crate) fn is_java_type(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_TYPE
            | SyntaxKind::PRIMITIVE_TYPE
            | SyntaxKind::ARRAY_TYPE
            | SyntaxKind::WILDCARD_TYPE
            | SyntaxKind::VAR_TYPE
    )
}

/// The components of the record `node`, read from the nodes
/// [`parameter_nodes`] finds.
pub(super) fn collect_record_components(
    _col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Box<[ParamItem]> {
    if RecordDecl::cast(node.clone()).is_none() {
        return Box::new([]);
    }
    parameter_nodes(node, Language::Java)
        .iter()
        .map(java_record_component)
        .collect()
}

pub(super) fn java_record_component(node: &SyntaxNode) -> ParamItem {
    let mut type_ref = node
        .children()
        .find(|c| is_java_type(c.kind()))
        .map(|n| types::java_type_ref(&n))
        .unwrap_or(TypeRef::Error);
    // A varargs component (`String... xs`) declares a `String[]` field and
    // accessor, and the canonical constructor's varargs parameter (JLS
    // 8.10.1), modeled as a method's varargs parameter is: `VARARG` on the
    // array type.
    let mut modifiers = Modifiers::EMPTY;
    if let Some(array) = types::java_variable_arity(&type_ref, node) {
        modifiers |= Modifiers::VARARG;
        type_ref = array;
    }
    let name = java_name_or_error(node);
    // A record component holds its annotations as its own children, with no
    // modifier list around them, so `@Delegate List<String> names` is
    // annotated as the field and accessor it declares are (JLS 8.10.3).
    let annotations = java_annotations(node);
    ParamItem {
        name,
        type_ref,
        has_default: false,
        annotations,
        modifiers,
    }
}

/// Structural comparison of a constructor parameter's written type against a
/// record component's written type. A qualifier one side leaves out is
/// ignored, so `java.lang.String` matches `String`, while two qualifiers that
/// both sides write must agree, so `a.Foo` doesn't match `b.Foo`. The item
/// tree holds written names only, so `Foo` against an imported `b.Foo` is
/// still taken as the same type.
fn same_canonical_param_type(a: &TypeRef, b: &TypeRef) -> bool {
    match (a.unannotated(), b.unannotated()) {
        (TypeRef::Primitive(pa), TypeRef::Primitive(pb)) => pa == pb,
        (TypeRef::Array { element: ea, .. }, TypeRef::Array { element: eb, .. }) => {
            same_canonical_param_type(ea, eb)
        }
        (
            TypeRef::Named {
                qualifier: qa,
                name: na,
                type_args: ta,
                ..
            },
            TypeRef::Named {
                qualifier: qb,
                name: nb,
                type_args: tb,
                ..
            },
        ) => {
            na == nb
                // `Map.Entry` names `java.util.Map.Entry` where an import
                // supplies the rest, so one qualifier ending the other is
                // the same type; `a.Foo` and `b.Foo` are not.
                && (qa.ends_with(qb) || qb.ends_with(qa))
                && ta.len() == tb.len()
                && ta
                    .iter()
                    .zip(tb.iter())
                    .all(|(x, y)| same_canonical_param_type(x, y))
        }
        (TypeRef::Wildcard { bound: ba }, TypeRef::Wildcard { bound: bb }) => match (ba, bb) {
            (None, None) => true,
            (Some((ka, ta)), Some((kb, tb))) => ka == kb && same_canonical_param_type(ta, tb),
            _ => false,
        },
        _ => a == b,
    }
}

/// Synthesizes the canonical constructor and per-component accessor methods for a
/// Java record (JLS §8.10.4, §8.10.3), appending them to `members`. Skips the
/// constructor if the body already declares one with the canonical signature (an
/// explicit canonical or compact constructor), and skips an accessor if the body
/// already declares a matching zero-arg method (an explicit accessor override).
///
/// Synthesized members reuse the record's own `ast_id` rather than allocating a
/// fresh one: `FileAstId`s are not stored anywhere — `vlie-hir-queries`'s body lowering
/// re-derives them by re-walking the real CST in the same pre-order the collector
/// used (see `find_cst_node_by_ast_id`), so allocating extra ids here for nodes
/// that don't exist in the CST would desync that counter and misattribute some
/// unrelated method's body to these members.
pub(super) fn synthesize_record_members(
    ast_id: FileAstId,
    record_components: &[ParamItem],
    visibility: Visibility,
    members: &mut Vec<MemberItem>,
) {
    let has_canonical_ctor = members.iter().any(|m| {
        matches!(
            m,
            MemberItem::Constructor(c)
                if c.params.len() == record_components.len()
                    && c.params
                        .iter()
                        .zip(record_components)
                        .all(|(p, r)| same_canonical_param_type(&p.type_ref, &r.type_ref))
        )
    });
    if !has_canonical_ctor {
        members.push(MemberItem::Constructor(ConstructorItem {
            ast_id,
            visibility,
            modifiers: Modifiers::EMPTY,
            type_params: Box::new([]),
            params: record_components.to_vec().into_boxed_slice(),
            annotations: Box::new([]),
            throws: Box::new([]),
        }));
    }

    // JLS 8.10.3: every record component also declares a `private final`
    // field of the same name and type. It is not written in the source, so
    // without synthesizing it here `r.fieldName` (legal from anywhere private
    // access is legal — a nest-mate, most often the enclosing test class)
    // resolves to nothing and reports J06006, while `r.fieldName()` works.
    let mut fields = FxHashSet::default();
    let mut accessors = FxHashSet::default();
    for member in members.iter() {
        match member {
            MemberItem::Field(field) => {
                fields.insert(field.name.clone());
            }
            MemberItem::Method(method) if method.params.is_empty() => {
                accessors.insert(method.name.clone());
            }
            _ => {}
        }
    }
    for component in record_components {
        if !fields.insert(component.name.clone()) {
            continue;
        }
        members.push(MemberItem::Field(FieldItem {
            ast_id,
            name: component.name.clone(),
            visibility: Visibility::Private,
            modifiers: Modifiers::FINAL,
            type_ref: component.type_ref.clone(),
            annotations: Box::new([]),
            has_initializer: false,
        }));
    }

    for component in record_components {
        if !accessors.insert(component.name.clone()) {
            continue;
        }
        // JLS 8.10.3: the implicit accessor is `public`, whatever the
        // record's own access.
        members.push(MemberItem::Method(FunctionItem {
            ast_id,
            name: component.name.clone(),
            visibility: Visibility::Public,
            modifiers: Modifiers::EMPTY,
            type_params: Box::new([]),
            params: Box::new([]),
            return_type: Some(component.type_ref.clone()),
            receiver_type: None,
            context_params: Box::new([]),
            annotations: Box::new([]),
            has_body: false,
            has_expression_body: false,
            has_default_value: false,
            throws: Box::new([]),
        }));
    }
}

/// Synthesize JLS 8.9.3's implicit `values()` and `valueOf(String)` static
/// methods for a Java enum, appending them to `members`. Every enum declares
/// these two methods with no source to scan for them, so without this they
/// are invisible to every consumer of `members` — call resolution,
/// completion, hover, and so on alike — not just one of them.
///
/// Mirrors `synthesize_record_members`: synthesized members reuse the
/// enum's own `ast_id` rather than allocating a fresh one, for the same
/// `FileAstId`-desync reason documented there. Skips either method if the
/// body already declares one of the same signature, which javac rejects as
/// already defined (J05007), so the call resolves to one candidate.
pub fn synthesize_enum_members(
    ast_id: FileAstId,
    name: Option<&Name>,
    members: &mut Vec<MemberItem>,
) {
    let Some(name) = name else { return };
    let self_type = TypeRef::Named {
        qualifier: Box::new([]),
        name: name.clone(),
        type_args: Box::new([]),
        qualifier_args: Box::default(),
        nullable: vlie_type_model::Nullability::NotNull,
    };

    let has_values = members
        .iter()
        .any(|m| matches!(m, MemberItem::Method(f) if f.name.as_str() == "values" && f.params.is_empty()));
    if !has_values {
        members.push(MemberItem::Method(FunctionItem {
            ast_id,
            name: Name::new("values"),
            visibility: Visibility::Public,
            modifiers: Modifiers::STATIC,
            type_params: Box::new([]),
            params: Box::new([]),
            return_type: Some(TypeRef::Array {
                nullable: vlie_type_model::Nullability::Unknown,
                element: Box::new(self_type.clone()),
            }),
            receiver_type: None,
            context_params: Box::new([]),
            annotations: Box::new([]),
            has_body: false,
            has_expression_body: false,
            has_default_value: false,
            throws: Box::new([]),
        }));
    }

    // Only a `valueOf` of the implicit method's signature replaces it: a
    // `valueOf(double)` beside it overloads it (JLS 8.9.3, 8.4.9).
    let has_value_of = members.iter().any(|m| {
        matches!(m, MemberItem::Method(f) if f.name.as_str() == "valueOf"
            && matches!(&*f.params, [p] if names_string(&p.type_ref)))
    });
    if !has_value_of {
        members.push(MemberItem::Method(FunctionItem {
            ast_id,
            name: Name::new("valueOf"),
            visibility: Visibility::Public,
            modifiers: Modifiers::STATIC,
            type_params: Box::new([]),
            params: Box::new([ParamItem {
                name: Name::new("name"),
                type_ref: TypeRef::Named {
                    qualifier: Box::new([]),
                    name: Name::new("String"),
                    type_args: Box::new([]),
                    qualifier_args: Box::default(),
                    nullable: vlie_type_model::Nullability::NotNull,
                },
                has_default: false,
                annotations: Box::new([]),
                modifiers: Modifiers::EMPTY,
            }]),
            return_type: Some(self_type),
            receiver_type: None,
            context_params: Box::new([]),
            annotations: Box::new([]),
            has_body: false,
            has_expression_body: false,
            has_default_value: false,
            throws: Box::new([]),
        }));
    }
}

/// Whether `type_ref` is written as `String` or `java.lang.String`, the
/// parameter type of an enum's implicit `valueOf`.
fn names_string(type_ref: &TypeRef) -> bool {
    match type_ref {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } => {
            name.as_str() == "String"
                && type_args.is_empty()
                && (qualifier.is_empty() || qualifier.iter().map(Name::as_str).eq(["java", "lang"]))
        }
        _ => false,
    }
}

/// The declared checked-exception types of a method/constructor (`throws A, B`).
fn collect_throws(node: &SyntaxNode) -> Box<[crate::collector::TypeRef]> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::THROWS_LIST)
        .map(|tl| {
            tl.children()
                .filter(|c| is_java_type(c.kind()))
                .map(|c| types::java_type_ref(&c))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
        .unwrap_or_default()
}

// ── Class body members ────────────────────────────────────────────────────────

pub(crate) fn collect_class_body(
    col: &mut ItemTreeCollector,
    body: &SyntaxNode,
    owner_kind: ClassKind,
) -> Box<[MemberItem]> {
    enum Work {
        Member(SyntaxNode, ClassKind),
        FinishType {
            item: Box<ClassItem>,
            member_start: usize,
            owner_kind: ClassKind,
        },
        FinishEnumConstant {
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
            Work::Member(child, owner_kind) => (child, owner_kind),
            Work::FinishType {
                mut item,
                member_start,
                owner_kind,
            } => {
                finish_class_members(&mut item, members.split_off(member_start));
                members.push(MemberItem::Nested(Arc::new(fixup_nested_modifiers(
                    *item, owner_kind,
                ))));
                continue;
            }
            Work::FinishEnumConstant {
                mut item,
                member_start,
            } => {
                item.body_members = members.split_off(member_start).into_boxed_slice();
                members.push(MemberItem::EnumConstant(item));
                continue;
            }
        };
        let nested_kind = match child.kind() {
            SyntaxKind::CLASS_DECL => Some(ClassKind::Class),
            SyntaxKind::INTERFACE_DECL => Some(ClassKind::Interface),
            SyntaxKind::ENUM_DECL => Some(ClassKind::Enum),
            SyntaxKind::RECORD_DECL => Some(ClassKind::Record),
            SyntaxKind::ANNOTATION_DECL => Some(ClassKind::AnnotationDecl),
            _ => None,
        };
        if let Some(kind) = nested_kind {
            if let Some((item, body)) = class_header(col, &child, kind) {
                work.push(Work::FinishType {
                    item: Box::new(item),
                    member_start: members.len(),
                    owner_kind,
                });
                if let Some(body) = body {
                    push_body(&mut work, &body, kind);
                }
            }
            continue;
        }
        match child.kind() {
            SyntaxKind::METHOD_DECL => {
                if let Some(mut m) = collect_method(col, &child) {
                    if owner_kind.members_are_implicitly_public() {
                        if !m.has_body
                            && !m.modifiers.contains(Modifiers::STATIC)
                            && !m.modifiers.contains(Modifiers::DEFAULT)
                        {
                            m.modifiers |= Modifiers::ABSTRACT;
                        }
                        // JLS 9.4: an interface method with no explicit access
                        // modifier is implicitly `public` (only `private`,
                        // Java 9+, can be written explicitly instead).
                        if m.visibility == Visibility::PackagePrivate {
                            m.visibility = Visibility::Public;
                        }
                    }
                    members.push(MemberItem::Method(m));
                }
            }
            SyntaxKind::FIELD_DECL => {
                members.extend(
                    collect_fields(col, &child, owner_kind)
                        .into_iter()
                        .map(MemberItem::Field),
                );
            }
            SyntaxKind::CONSTRUCTOR_DECL => {
                if let Some(c) = collect_constructor(col, &child) {
                    members.push(MemberItem::Constructor(c));
                }
            }
            SyntaxKind::ENUM_CONSTANT => {
                if let Some(constant) = EnumConstant::cast(child.clone()) {
                    let body = constant.class_body();
                    let item = EnumConstantItem {
                        ast_id: col.alloc_id(),
                        name: java_name_or_error(&child),
                        annotations: java_annotations(&child),
                        body_members: Box::new([]),
                        has_body: body.is_some(),
                        deprecated_by_doc:
                            vlie_parse_queries::doc_comment::deprecated_by_doc_comment(&child),
                    };
                    work.push(Work::FinishEnumConstant {
                        item,
                        member_start: members.len(),
                    });
                    if let Some(body) = body {
                        push_body(&mut work, body.syntax(), ClassKind::Enum);
                    }
                }
            }
            SyntaxKind::INITIALIZER_BLOCK => {
                let is_static = child
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::STATIC_KW);
                members.push(MemberItem::Initializer(InitializerItem {
                    ast_id: col.alloc_id(),
                    is_static,
                }));
            }
            SyntaxKind::ANNOTATION_ELEM => {
                if let Some(m) = collect_annotation_elem(col, &child) {
                    members.push(MemberItem::Method(m));
                }
            }
            _ => {}
        }
    }

    members.into_boxed_slice()
}

/// Stamp a member type's implicit modifiers onto the item, so every consumer
/// reads the rule off the tree instead of re-deriving it from the kinds.
///
/// JLS §9.5: a member type of an interface with no explicit access modifier is
/// implicitly `public` (unlike a member type of a class, which defaults to
/// package-private) and implicitly `static`. §8.5.1, §8.9 and §8.10.1 make a
/// member interface, enum or record of a *class* static as well; only a plain
/// member `class` of a class can be an inner class.
fn fixup_nested_modifiers(mut item: ClassItem, owner_kind: ClassKind) -> ClassItem {
    if owner_kind.members_are_implicitly_public() && item.visibility == Visibility::PackagePrivate {
        item.visibility = Visibility::Public;
        // A record's implicit canonical constructor, which carries the
        // record's own node, has the record's access (JLS 8.10.4), and javac's
        // `Enter` makes a member of an interface public before `TypeEnter`
        // copies that access to the constructor.
        if item.kind == ClassKind::Record {
            let record = item.ast_id;
            for member in item.members.iter_mut() {
                if let MemberItem::Constructor(c) = member
                    && c.ast_id == record
                {
                    c.visibility = Visibility::Public;
                }
            }
        }
    }
    if owner_kind.member_types_are_implicitly_static() || item.kind.is_implicitly_static_as_member()
    {
        item.modifiers |= Modifiers::STATIC;
    }
    item
}

pub(crate) fn collect_method(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<FunctionItem> {
    let m = MethodDecl::cast(node.clone())?;
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = java_modifiers(node);
    let annotations = java_annotations(node);
    let name = java_name_or_error(node);
    let type_params = m
        .type_param_list()
        .map(|n| types::java_type_params(n.syntax()))
        .unwrap_or_default();
    let params = collect_param_list(node);
    let return_type = m
        .type_()
        .filter(|_| !m.returns_void())
        .map(|t| types::java_type_ref(t.syntax()))
        .map(|t| types::java_trailing_dimensions(t, node));
    // The method body is a BLOCK; a diet parse's skipped body is a BLOCK_STUB.
    let has_body =
        m.body().is_some() || node.children().any(|c| c.kind() == SyntaxKind::BLOCK_STUB);

    // An annotation interface's element, which the parser reads as a
    // method, can give a default after `default`.
    let has_default_value = default_value_node(node, Language::Java).is_some();

    Some(FunctionItem {
        ast_id,
        name,
        visibility,
        modifiers,
        type_params,
        params,
        return_type,
        receiver_type: None,
        context_params: Box::new([]),
        annotations,
        has_body,
        has_expression_body: false,
        has_default_value,
        throws: collect_throws(node),
    })
}

pub(super) fn collect_annotation_elem(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<FunctionItem> {
    let ast_id = col.alloc_id();
    let (mut visibility, mut modifiers) = java_modifiers(node);
    // JLS §9.6.1: an annotation type element is implicitly `public abstract`
    // — no access modifier may be written on one at all. Keeping the written
    // (empty) modifiers left it package-private, so reading such an element
    // from another package reported J04001.
    if visibility == Visibility::PackagePrivate {
        visibility = Visibility::Public;
    }
    modifiers |= Modifiers::ABSTRACT;
    let annotations = java_annotations(node);
    let name = java_name_or_error(node);
    let return_type = node
        .children()
        .find(|c| is_java_type(c.kind()))
        .map(|n| types::java_type_ref(&n));

    let has_default_value = default_value_node(node, Language::Java).is_some();

    Some(FunctionItem {
        ast_id,
        name,
        visibility,
        modifiers,
        type_params: Box::new([]),
        params: Box::new([]),
        return_type,
        receiver_type: None,
        context_params: Box::new([]),
        annotations,
        has_body: false,
        has_expression_body: false,
        has_default_value,
        throws: Box::new([]),
    })
}

pub(crate) fn collect_fields(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
    owner_kind: ClassKind,
) -> Vec<FieldItem> {
    let (mut visibility, mut modifiers) = java_modifiers(node);
    // JLS §9.3: an interface field is implicitly `public static final` even
    // with no modifiers written at all.
    if owner_kind.members_are_implicitly_public() {
        if visibility == Visibility::PackagePrivate {
            visibility = Visibility::Public;
        }
        modifiers |= Modifiers::STATIC | Modifiers::FINAL;
    }
    let annotations = java_annotations(node);
    let type_node = node.children().find(|c| is_java_type(c.kind()));
    let type_ref = type_node
        .as_ref()
        .map(types::java_type_ref)
        .unwrap_or(TypeRef::Error);

    field_declarators(node)
        .map(|(name, declarator, has_initializer)| FieldItem {
            ast_id: col.alloc_id(),
            name,
            visibility,
            modifiers,
            type_ref: match declarator {
                Some(node) => types::java_trailing_dimensions(type_ref.clone(), &node),
                None => type_ref.clone(),
            },
            annotations: annotations.clone(),
            has_initializer,
        })
        .collect()
}

/// Each named variable in a Java field declaration, with its declarator and
/// initializer flag. The declaration-node walk counts this same sequence,
/// including on recovery nodes with missing types or names.
pub(crate) fn field_declarators(
    node: &SyntaxNode,
) -> impl Iterator<Item = (Name, Option<SyntaxNode>, bool)> {
    let type_end = node
        .children()
        .find(|c| is_java_type(c.kind()))
        .map(|n| n.text_range().end());

    node.children_with_tokens().filter_map(move |child| {
        let type_end = type_end?;
        match child {
            // First declarator: its name is a bare IDENT token after the type.
            NodeOrToken::Token(t)
                if t.kind() == SyntaxKind::IDENT && t.text_range().start() >= type_end =>
            {
                Some((Name::new(t.text()), None, false))
            }
            // Each declarator wraps its name in a NAME node. It can write
            // trailing array dimensions and an initializer of its own.
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::DECLARATOR => {
                let name_scope = n
                    .children()
                    .find(|c| c.kind() == SyntaxKind::NAME)
                    .unwrap_or_else(|| n.clone());
                let name = name_scope.children_with_tokens().find_map(|it| match it {
                    NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => Some(t),
                    _ => None,
                })?;
                let has_initializer = n.children_with_tokens().any(|e| e.kind() == SyntaxKind::EQ);
                Some((Name::new(name.text()), Some(n), has_initializer))
            }
            _ => None,
        }
    })
}

pub(crate) fn collect_constructor(
    col: &mut ItemTreeCollector,
    node: &SyntaxNode,
) -> Option<ConstructorItem> {
    let ast_id = col.alloc_id();
    let (visibility, modifiers) = java_modifiers(node);
    let annotations = java_annotations(node);
    // A compact constructor inherits the record header's formal parameters
    // (JLS 8.10.4.2). An explicit empty list still declares a no-arg overload.
    let params = if child_node(node, SyntaxKind::PARAM_LIST).is_none()
        && let Some(record) = node.parent().and_then(|body| body.parent())
        && record.kind() == SyntaxKind::RECORD_DECL
    {
        collect_record_components(col, &record)
    } else {
        collect_param_list(node)
    };
    let type_params = ConstructorDecl::cast(node.clone())
        .and_then(|c| c.type_param_list())
        .map(|n| types::java_type_params(n.syntax()))
        .unwrap_or_default();
    Some(ConstructorItem {
        ast_id,
        visibility,
        modifiers,
        type_params,
        params,
        annotations,
        throws: collect_throws(node),
    })
}

// ── Parameters ────────────────────────────────────────────────────────────────

/// The parameters of a method or constructor, read from the nodes
/// [`parameter_nodes`] finds.
pub(super) fn collect_param_list(node: &SyntaxNode) -> Box<[ParamItem]> {
    parameter_nodes(node, Language::Java)
        .iter()
        .map(java_param)
        .collect()
}

pub(super) fn java_param(node: &SyntaxNode) -> ParamItem {
    let annotations = java_annotations(node);
    let (_, mut modifiers) = java_modifiers(node);
    let mut type_ref = node
        .children()
        .find(|c| is_java_type(c.kind()))
        .map(|n| types::java_type_ref(&n))
        .unwrap_or(TypeRef::Error);
    // A C-style array parameter (`T name[]`) puts its dims *after* the name as
    // a trailing `DIMENSIONS` sibling on this `PARAM` node, rather than on the
    // preceding type node — the type lookup above never sees it, unlike
    // `types::java_array_type`'s `T[] name` case, which reads `DIMENSIONS` off
    // the `ARRAY_TYPE` node directly. Wrap `type_ref` in one `TypeRef::Array`
    // layer per `[]` pair found here too.
    type_ref = types::java_trailing_dimensions(type_ref, node);
    // A varargs parameter (`T... xs`) carries an `ELLIPSIS` token. Model it as a
    // `VARARG`-flagged array parameter — the declared type `T...` is `T[]` — so
    // overload resolution can both expand the tail (`T` per element) and accept a
    // direct `T[]` argument. Distinguishing this from a plain `T[]` parameter
    // requires the flag, which the array type alone cannot express.
    if let Some(array) = types::java_variable_arity(&type_ref, node) {
        modifiers |= Modifiers::VARARG;
        type_ref = array;
    }
    let name = java_name_or_error(node);
    ParamItem {
        name,
        type_ref,
        has_default: false,
        annotations,
        modifiers,
    }
}
