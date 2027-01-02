// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J31001–J31015 serialization diagnostics: `serialVersionUID`,
//! `serialPersistentFields`, serialization hook methods, non-serializable
//! instance fields, `Externalizable` constructors, and non-serializable
//! superclass constructors.

mod hooks;

pub use hooks::constructor_owner;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::SubtypeChecker;
use vlie_item_tree::{MemberItem, Name, PrimitiveType, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::checked::{resolve_fqn, subtype};
use crate::semantic::common::{declared_class, resolved_java_class_type};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor, TypeNameAt, type_name_at};

/// J31001 `MissingSerialVersionUid` and J31002 `InvalidSerialVersionUid` for
/// serializable classes (`-Xlint:serial`).
pub struct SerialVersionUidCheck;

impl SemanticCheck for SerialVersionUidCheck {
    fn name(&self) -> &'static str {
        "SerialVersionUidCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::MissingSerialVersionUid,
            DiagnosticKind::InvalidSerialVersionUid,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SerialVersionUidVisitor)
    }
}

struct SerialVersionUidVisitor;

impl SemanticVisitor for SerialVersionUidVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let missing = cx.check_enabled(DiagnosticKind::MissingSerialVersionUid);
        let invalid = cx.check_enabled(DiagnosticKind::InvalidSerialVersionUid);
        if !missing && !invalid {
            return;
        }
        for (kind, on) in [
            (DiagnosticKind::MissingSerialVersionUid, missing),
            (DiagnosticKind::InvalidSerialVersionUid, invalid),
        ] {
            if on {
                vlie_runtime::counters::record_check(kind);
            }
        }
        let Some(this) = declared_class(cx, node) else {
            return;
        };
        let Some(serializable) = resolve_fqn(cx, &["java", "io"], "Serializable") else {
            return;
        };
        let mut checker = SubtypeChecker::new(cx.db(), cx.view());
        if !subtype(cx.db(), &mut checker, this, serializable) {
            return;
        }
        let name = class_name(node);
        let Some((field, declarator, at)) = serial_version_uid(node) else {
            if missing
                && let Some(keyword) = node
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::CLASS_KW)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::MissingSerialVersionUid,
                    keyword.text_range(),
                    [name],
                ));
            }
            return;
        };
        if !invalid {
            return;
        }
        let mods = modifiers(&field);
        let is_static = mods.contains(&SyntaxKind::STATIC_KW);
        let is_final = mods.contains(&SyntaxKind::FINAL_KW);
        let is_long = field
            .children()
            .find(|c| is_type_node(c.kind()))
            .is_some_and(|ty| {
                matches!(
                    complete_type(&ty, &declarator).unannotated(),
                    TypeRef::Primitive(PrimitiveType::Long)
                )
            });
        let uid = Name::new("serialVersionUID");
        let indices: Vec<u32> =
            if let Some(members) = vlie_hir_queries::local_or_anon_members(cx.db(), this) {
                members
                    .iter()
                    .enumerate()
                    .filter_map(|(index, member)| {
                        matches!(member, MemberItem::Field(field) if field.name == uid)
                            .then_some(index as u32)
                    })
                    .collect()
            } else {
                cx.type_decl(this)
                    .members_by_name(cx.db(), &uid)
                    .iter()
                    .map(|member| member.member_index)
                    .collect()
            };
        let is_constant = is_final
            && (indices.is_empty()
                || indices.iter().any(|&index| {
                    vlie_name_resolution::constant::field_constant(
                        cx.db(),
                        cx.file().file_id(cx.db()),
                        this,
                        index,
                    )
                    .is_some()
                }));
        let defects = usize::from(!(is_static && is_final))
            + usize::from(!is_constant)
            + usize::from(!is_long);
        for _ in 0..defects {
            out.push(Diagnostic::with_args(
                DiagnosticKind::InvalidSerialVersionUid,
                at,
                [name.clone()],
            ));
        }
    }
}

/// J31003–J31015 serialization member, field, and constructor checks
/// (`-Xlint:serial`).
pub struct SerialMemberCheck;

const SERIAL_MEMBER_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::SerialMethodNotPrivate,
    DiagnosticKind::SerialMethodNotInstance,
    DiagnosticKind::SerialMethodReturnType,
    DiagnosticKind::SerialMethodParameters,
    DiagnosticKind::IneffectiveSerialPersistentFields,
    DiagnosticKind::IneffectiveSerialMemberInEnum,
    DiagnosticKind::IneffectiveSerialMemberInRecord,
    DiagnosticKind::IneffectiveSerialMemberInExternalizable,
    DiagnosticKind::IneffectiveSerialMemberInInterface,
    DiagnosticKind::NonSerializableInstanceField,
    DiagnosticKind::SerialMethodUnexpectedException,
    DiagnosticKind::SerializableWithInaccessibleSuperConstructor,
    DiagnosticKind::ExternalizableWithoutPublicNoArgConstructor,
    DiagnosticKind::NonPrivateSerialMethodInInterface,
    DiagnosticKind::IneffectiveSerialDefaultMethod,
];

impl SemanticCheck for SerialMemberCheck {
    fn name(&self) -> &'static str {
        "SerialMemberCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        SERIAL_MEMBER_CODES
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SerialMemberVisitor)
    }
}

struct SerialMemberVisitor;

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum SerialForm {
    Ordinary,
    Enum,
    Record,
    Externalizable,
}

impl SemanticVisitor for SerialMemberVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::INTERFACE_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let enabled: Vec<DiagnosticKind> = SERIAL_MEMBER_CODES
            .iter()
            .copied()
            .filter(|k| cx.check_enabled(*k))
            .collect();
        if enabled.is_empty() {
            return;
        }
        for kind in &enabled {
            vlie_runtime::counters::record_check(*kind);
        }
        if node.kind() == SyntaxKind::INTERFACE_DECL {
            let mut found = Vec::new();
            hooks::check_interface(node, cx, &mut found);
            out.extend(found.into_iter().filter(|d| enabled.contains(&d.kind)));
            return;
        }
        let Some(form) = serial_form(node, cx) else {
            return;
        };
        let Some(body) = node
            .children()
            .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
        else {
            return;
        };
        let externalizable = declared_class(cx, node).is_some_and(|this| {
            resolve_fqn(cx, &["java", "io"], "Externalizable").is_some_and(|e| {
                subtype(
                    cx.db(),
                    &mut SubtypeChecker::new(cx.db(), cx.view()),
                    this,
                    e,
                )
            })
        });
        let mut found = Vec::new();
        if form == SerialForm::Externalizable {
            hooks::check_externalizable_constructor(node, &body, &mut found);
        }
        if form == SerialForm::Ordinary {
            hooks::check_super_constructor(node, cx, &mut found);
        }
        for member in body.children() {
            match member.kind() {
                SyntaxKind::METHOD_DECL => {
                    hooks::check_method(&member, form, externalizable, cx, &mut found);
                }
                SyntaxKind::FIELD_DECL => check_field(&member, form, cx, &mut found),
                _ => {}
            }
        }
        let writes_fields = matches!(form, SerialForm::Ordinary | SerialForm::Externalizable)
            && !declares_serial_persistent_fields(&body);
        if writes_fields && enabled.contains(&DiagnosticKind::NonSerializableInstanceField) {
            for field in body
                .children()
                .filter(|c| c.kind() == SyntaxKind::FIELD_DECL)
            {
                check_field_type(&field, cx, &mut found);
            }
        }
        out.extend(found.into_iter().filter(|d| enabled.contains(&d.kind)));
    }
}

fn serial_form(node: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<SerialForm> {
    if node.kind() == SyntaxKind::ENUM_DECL {
        return Some(SerialForm::Enum);
    }
    let this = declared_class(cx, node)?;
    let serializable = resolve_fqn(cx, &["java", "io"], "Serializable")?;
    let mut checker = SubtypeChecker::new(cx.db(), cx.view());
    if !subtype(cx.db(), &mut checker, this, serializable) {
        return None;
    }
    if node.kind() == SyntaxKind::RECORD_DECL {
        return Some(SerialForm::Record);
    }
    let externalizable = resolve_fqn(cx, &["java", "io"], "Externalizable")
        .is_some_and(|e| subtype(cx.db(), &mut checker, this, e));
    Some(if externalizable {
        SerialForm::Externalizable
    } else {
        SerialForm::Ordinary
    })
}

pub(super) fn modifiers(decl: &SyntaxNode) -> Vec<SyntaxKind> {
    decl.children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|m| {
            m.children_with_tokens()
                .map(|e| e.kind())
                .collect::<Vec<_>>()
        })
        .collect()
}

pub(super) fn ident_token(node: &SyntaxNode) -> Option<vlie_parse_queries::SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

pub(super) fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
    )
}

pub(super) fn complete_type(ty: &SyntaxNode, declaration: &SyntaxNode) -> TypeRef {
    let ty =
        vlie_item_tree::java_trailing_dimensions(vlie_item_tree::java_type_ref(ty), declaration);
    vlie_item_tree::java_variable_arity(&ty, declaration).unwrap_or(ty)
}

pub(super) fn names_class(
    cx: &SemanticContext<'_>,
    at: &SyntaxNode,
    ty: &TypeRef,
    package: &[&str],
    name: &str,
) -> Option<bool> {
    let TypeRef::Named {
        qualifier,
        name: written,
        ..
    } = ty.unannotated()
    else {
        return Some(false);
    };
    if qualifier.is_empty() && cx.names_type_variable(at, written.as_str()) {
        return Some(false);
    }
    let expected = resolve_fqn(cx, package, name)?;
    let (found, _) = resolved_java_class_type(cx, at, ty)?;
    Some(found == expected)
}

pub(super) fn ineffective_kind(form: SerialForm) -> Option<DiagnosticKind> {
    match form {
        SerialForm::Enum => Some(DiagnosticKind::IneffectiveSerialMemberInEnum),
        SerialForm::Record => Some(DiagnosticKind::IneffectiveSerialMemberInRecord),
        SerialForm::Externalizable => Some(DiagnosticKind::IneffectiveSerialMemberInExternalizable),
        SerialForm::Ordinary => None,
    }
}

fn check_field(
    field: &SyntaxNode,
    form: SerialForm,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    for declarator in field
        .children()
        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
    {
        let Some(name) = declarator
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| ident_token(&n))
        else {
            continue;
        };
        let text = name.text();
        let at = name.text_range();
        let ineffective = match text {
            "serialVersionUID" => form == SerialForm::Enum,
            "serialPersistentFields" => form != SerialForm::Ordinary,
            _ => continue,
        };
        if ineffective && let Some(kind) = ineffective_kind(form) {
            out.push(Diagnostic::with_args(kind, at, [SmolStr::new(text)]));
            continue;
        }
        if text != "serialPersistentFields" {
            continue;
        }
        let mods = modifiers(field);
        if ![
            SyntaxKind::PRIVATE_KW,
            SyntaxKind::STATIC_KW,
            SyntaxKind::FINAL_KW,
        ]
        .iter()
        .all(|m| mods.contains(m))
        {
            out.push(Diagnostic::new(
                DiagnosticKind::IneffectiveSerialPersistentFields,
                at,
            ));
        }
        let element_is_field_array =
            field
                .children()
                .find(|c| is_type_node(c.kind()))
                .and_then(|at| {
                    let ty = complete_type(&at, &declarator);
                    match ty.unannotated() {
                        TypeRef::Array { element, .. } => {
                            names_class(cx, &at, element, &["java", "io"], "ObjectStreamField")
                        }
                        _ => Some(false),
                    }
                });
        if element_is_field_array == Some(false) {
            out.push(Diagnostic::new(
                DiagnosticKind::IneffectiveSerialPersistentFields,
                at,
            ));
        }
        if let Some(null) = declarator
            .children()
            .filter(|c| c.kind() == SyntaxKind::LITERAL_EXPR)
            .flat_map(|l| {
                l.children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .collect::<Vec<_>>()
            })
            .find(|t| t.kind() == SyntaxKind::NULL_LITERAL)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::IneffectiveSerialPersistentFields,
                null.text_range(),
            ));
        }
    }
}

fn declares_serial_persistent_fields(body: &SyntaxNode) -> bool {
    body.children()
        .filter(|c| c.kind() == SyntaxKind::FIELD_DECL)
        .flat_map(|f| {
            f.children()
                .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                .collect::<Vec<_>>()
        })
        .filter_map(|d| d.children().find(|c| c.kind() == SyntaxKind::NAME))
        .filter_map(|n| ident_token(&n))
        .any(|t| t.text() == "serialPersistentFields")
}

fn check_field_type(field: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    let mods = modifiers(field);
    if mods.contains(&SyntaxKind::STATIC_KW) || mods.contains(&SyntaxKind::TRANSIENT_KW) {
        return;
    }
    let Some(mut ty) = field.children().find(|c| is_type_node(c.kind())) else {
        return;
    };
    while ty.kind() == SyntaxKind::ARRAY_TYPE {
        let Some(element) = ty.children().find(|c| is_type_node(c.kind())) else {
            return;
        };
        ty = element;
    }
    if ty.kind() != SyntaxKind::CLASS_TYPE || serializable_type(&ty, cx) != Some(false) {
        return;
    }
    let shown = SmolStr::new(vlie_parse_queries::positioning::type_text(&ty));
    for declarator in field
        .children()
        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
    {
        if let Some(name) = declarator
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| ident_token(&n))
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NonSerializableInstanceField,
                name.text_range(),
                [shown.clone()],
            ));
        }
    }
}

fn serializable_type(ty: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<bool> {
    let serializable = resolve_fqn(cx, &["java", "io"], "Serializable")?;
    let bounds = bound_classes(cx, ty)?;
    let mut checker = SubtypeChecker::new(cx.db(), cx.view());
    Some(
        bounds
            .iter()
            .any(|&bound| subtype(cx.db(), &mut checker, bound, serializable)),
    )
}

pub(super) fn bound_classes<'db>(
    cx: &SemanticContext<'db>,
    ty: &SyntaxNode,
) -> Option<Vec<vlie_salsa::TypeId<'db>>> {
    let mut pending = vec![ty.clone()];
    let mut seen = FxHashSet::default();
    let mut classes = Vec::new();
    let imports = cx.import_map();
    while let Some(node) = pending.pop() {
        let written = vlie_item_tree::java_type_ref(&node);
        if let TypeRef::Named {
            qualifier, name, ..
        } = written.unannotated()
            && qualifier.is_empty()
            && let TypeNameAt::TypeVar(var) = type_name_at(cx.db(), &imports, &node, name.as_str())
        {
            if !seen.insert(var.declaration.text_range()) {
                return None;
            }
            if var.bounds.is_empty() {
                classes.push(resolve_fqn(cx, &["java", "lang"], "Object")?);
            } else {
                let bounds: Vec<_> = var
                    .declaration
                    .children()
                    .filter(|child| child.kind() == SyntaxKind::TYPE_BOUND)
                    .flat_map(|bound| {
                        bound
                            .children()
                            .filter(|child| child.kind() == SyntaxKind::CLASS_TYPE)
                    })
                    .collect();
                if bounds.len() != var.bounds.len() {
                    return None;
                }
                pending.extend(bounds);
            }
        } else {
            classes.push(resolved_java_class_type(cx, &node, &written)?.0);
        }
    }
    Some(classes)
}

pub(super) fn class_name(node: &SyntaxNode) -> SmolStr {
    node.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
        })
        .map(|t| SmolStr::new(t.text()))
        .unwrap_or_default()
}

fn serial_version_uid(class: &SyntaxNode) -> Option<(SyntaxNode, SyntaxNode, rowan::TextRange)> {
    class
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)?
        .children()
        .filter(|c| c.kind() == SyntaxKind::FIELD_DECL)
        .find_map(|field| {
            field
                .children()
                .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                .find_map(|declarator| {
                    let name = declarator
                        .children()
                        .find(|c| c.kind() == SyntaxKind::NAME)
                        .and_then(|n| ident_token(&n))?;
                    (name.text() == "serialVersionUID")
                        .then(|| (field.clone(), declarator, name.text_range()))
                })
        })
}
