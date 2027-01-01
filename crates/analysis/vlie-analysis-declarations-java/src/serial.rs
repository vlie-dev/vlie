// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J31001 `MissingSerialVersionUid` and J31002 `InvalidSerialVersionUid`:
//! the `serialVersionUID` a serializable class should declare, which javac
//! checks in its `serial` lint category, off by default.
//!
//! A class serializes when it is a subtype of `java.io.Serializable`; an
//! interface, an enum, a record and an anonymous class are exempt, as javac
//! exempts them. When `Serializable` doesn't resolve, nothing is reported.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::SubtypeChecker;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::checked::{resolve_fqn, subtype};
use crate::semantic::common::declared_class;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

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
        let Some(field) = serial_version_uid(node) else {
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
        let modifiers: Vec<SyntaxKind> = field
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .flat_map(|m| {
                m.children_with_tokens()
                    .map(|e| e.kind())
                    .collect::<Vec<_>>()
            })
            .collect();
        let is_static = modifiers.contains(&SyntaxKind::STATIC_KW);
        let is_final = modifiers.contains(&SyntaxKind::FINAL_KW);
        let is_long = field.children().any(|c| {
            c.kind() == SyntaxKind::PRIMITIVE_TYPE
                && c.children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::LONG_KW)
        });
        // javac reports each defect it finds: not `static final`, not a
        // constant, its initializer a constant expression as the field's
        // declaration records it (JLS 15.29), and not `long`.
        // A field the declaration doesn't list is taken as constant, so the
        // defect is reported only where the evaluator says so.
        let decl = cx.type_decl(this);
        let members = decl.members_by_name(cx.db(), &vlie_item_tree::Name::new("serialVersionUID"));
        let is_constant = is_final
            && (members.is_empty()
                || members.iter().any(|m| {
                    vlie_name_resolution::constant::field_constant(
                        cx.db(),
                        cx.file().file_id(cx.db()),
                        this,
                        m.member_index,
                    )
                    .is_some()
                }));
        let defects = usize::from(!(is_static && is_final))
            + usize::from(!is_constant)
            + usize::from(!is_long);
        let Some(at) = field_name(&field) else {
            return;
        };
        for _ in 0..defects {
            out.push(Diagnostic::with_args(
                DiagnosticKind::InvalidSerialVersionUid,
                at,
                [name.clone()],
            ));
        }
    }
}

/// J31003 to J31008: the members serialization looks up by name (Java
/// Object Serialization Specification 2.3, 3.4, 3.6 and 3.7), which javac
/// checks in its `serial` lint category, off by default. A serializable
/// class's `writeObject`, `readObject` and `readObjectNoData` must be
/// private instance methods returning `void`, the first two taking one
/// stream; `writeReplace` and `readResolve` must be concrete instance
/// methods returning `Object` with no parameters; `serialPersistentFields`
/// must be a `private static final ObjectStreamField[]` that isn't `null`.
/// An enum ignores every one of them and `serialVersionUID`, and a record
/// or an `Externalizable` class ignores the stream methods and
/// `serialPersistentFields`, which J31008 reports instead. A member whose
/// type doesn't resolve is left alone.
///
/// J31009 reports an instance field serialization writes whose type isn't
/// serializable: a field that is neither `static` nor `transient`, in a
/// class that serializes by its fields, an ordinary or `Externalizable`
/// class declaring no `serialPersistentFields`. An array is judged by its
/// element type, and a type variable by its first bound, `Object` when it
/// has none.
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

/// How serialization treats a class's serialization-related members.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SerialForm {
    Ordinary,
    Enum,
    Record,
    Externalizable,
}

const STREAM_METHODS: &[&str] = &["writeObject", "readObject", "readObjectNoData"];
const REPLACE_METHODS: &[&str] = &["writeReplace", "readResolve"];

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
            check_interface(node, cx, &mut found);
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
            check_externalizable_constructor(node, &body, &mut found);
        }
        if form == SerialForm::Ordinary {
            check_super_constructor(node, cx, &mut found);
        }
        for member in body.children() {
            match member.kind() {
                SyntaxKind::METHOD_DECL => {
                    check_method(&member, form, externalizable, cx, &mut found);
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

/// How the class serializes, or `None` when it doesn't.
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

fn modifiers(decl: &SyntaxNode) -> Vec<SyntaxKind> {
    decl.children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|m| {
            m.children_with_tokens()
                .map(|e| e.kind())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn ident_token(node: &SyntaxNode) -> Option<vlie_parse_queries::SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
    )
}

/// Whether a type node resolves to the class `java.io.<name>`, or `None`
/// when it doesn't resolve.
fn names_class(
    cx: &SemanticContext<'_>,
    ty: &SyntaxNode,
    package: &[&str],
    name: &str,
) -> Option<bool> {
    if ty.kind() != SyntaxKind::CLASS_TYPE {
        return Some(false);
    }
    let expected = resolve_fqn(cx, package, name)?;
    let found = cx.resolve_type_ref_at(ty, &vlie_item_tree::java_type_ref(ty))?;
    Some(found == expected)
}

fn check_method(
    method: &SyntaxNode,
    form: SerialForm,
    externalizable: bool,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let Some(name) = method
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| ident_token(&n))
    else {
        return;
    };
    let text = name.text();
    let at = name.text_range();
    // An enum or record serializes by its constant's name or its
    // components, so `Externalizable`'s methods are never called.
    if matches!(text, "writeExternal" | "readExternal") {
        if externalizable
            && matches!(form, SerialForm::Enum | SerialForm::Record)
            && let Some(kind) = ineffective_kind(form)
        {
            out.push(Diagnostic::with_args(kind, at, [SmolStr::new(text)]));
        }
        return;
    }
    let stream = STREAM_METHODS.contains(&text);
    let replace = REPLACE_METHODS.contains(&text);
    if !stream && !replace {
        return;
    }
    if let Some(kind) = ineffective_kind(form).filter(|_| form == SerialForm::Enum || stream) {
        out.push(Diagnostic::with_args(kind, at, [SmolStr::new(text)]));
        return;
    }
    let mods = modifiers(method);
    let is_static = mods.contains(&SyntaxKind::STATIC_KW);
    if stream && !mods.contains(&SyntaxKind::PRIVATE_KW) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::SerialMethodNotPrivate,
            at,
            [SmolStr::new(text)],
        ));
    }
    if is_static || (replace && mods.contains(&SyntaxKind::ABSTRACT_KW)) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::SerialMethodNotInstance,
            at,
            [SmolStr::new(text)],
        ));
    }
    let return_type = method.children().find(|c| is_type_node(c.kind()));
    let returns_expected = return_type.as_ref().and_then(|ty| {
        if stream {
            Some(
                ty.kind() == SyntaxKind::PRIMITIVE_TYPE
                    && ty
                        .children_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::VOID_KW),
            )
        } else {
            names_class(cx, ty, &["java", "lang"], "Object")
        }
    });
    if returns_expected == Some(false) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::SerialMethodReturnType,
            at,
            [SmolStr::new(text)],
        ));
    }
    let params: Vec<SyntaxNode> = method
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
        .into_iter()
        .flat_map(|l| {
            l.children()
                .filter(|c| c.kind() == SyntaxKind::PARAM)
                .collect::<Vec<_>>()
        })
        .collect();
    let stream_type = match text {
        "writeObject" => Some("ObjectOutputStream"),
        "readObject" => Some("ObjectInputStream"),
        _ => None,
    };
    match (stream_type, params.as_slice()) {
        (Some(_), [_, _, ..] | []) => out.push(Diagnostic::with_args(
            DiagnosticKind::SerialMethodParameters,
            at,
            [SmolStr::new(text)],
        )),
        (Some(expected), [param]) => {
            let ty = param.children().find(|c| is_type_node(c.kind()));
            if ty.and_then(|t| names_class(cx, &t, &["java", "io"], expected)) == Some(false) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::SerialMethodParameters,
                    at,
                    [SmolStr::new(text)],
                ));
            }
        }
        // javac reports a method that should take nothing at its first
        // parameter's name.
        (None, [first, ..]) => {
            if let Some(param_name) = first
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| ident_token(&n))
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::SerialMethodParameters,
                    param_name.text_range(),
                    [SmolStr::new(text)],
                ));
            }
        }
        (None, []) => {}
    }
    check_unexpected_exceptions(method, text, at, cx, out);
}

/// J31010: a checked exception a serialization method declares that
/// serialization doesn't expect of it, reported once per method, naming the
/// first such exception: `writeObject` may throw `IOException`, `readObject`
/// also `ClassNotFoundException`, and the others `ObjectStreamException`.
fn check_unexpected_exceptions(
    method: &SyntaxNode,
    name: &str,
    at: rowan::TextRange,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let allowed: &[(&[&str], &str)] = match name {
        "writeObject" => &[(&["java", "io"], "IOException")],
        "readObject" => &[
            (&["java", "io"], "IOException"),
            (&["java", "lang"], "ClassNotFoundException"),
        ],
        _ => &[(&["java", "io"], "ObjectStreamException")],
    };
    let Some(allowed_tids) = allowed
        .iter()
        .map(|(package, class)| resolve_fqn(cx, package, class))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let Some(throws) = method
        .children()
        .find(|c| c.kind() == SyntaxKind::THROWS_LIST)
    else {
        return;
    };
    let mut checker = SubtypeChecker::new(cx.db(), cx.view());
    for ty in throws
        .children()
        .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
    {
        let Some(tid) = cx.resolve_type_ref_at(&ty, &vlie_item_tree::java_type_ref(&ty)) else {
            continue;
        };
        if super::checked::is_checked_exception(cx, &mut checker, tid) != Some(true)
            || allowed_tids
                .iter()
                .any(|&a| subtype(cx.db(), &mut checker, tid, a))
        {
            continue;
        }
        let expected: Vec<&str> = allowed.iter().map(|(_, class)| *class).collect();
        let found = tid
            .fqn(cx.db())
            .class_path
            .last()
            .cloned()
            .unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::SerialMethodUnexpectedException,
            at,
            [
                SmolStr::new(name),
                SmolStr::from(expected.join("' or '")),
                found,
            ],
        ));
        return;
    }
}

/// The code for a serialization member that a class of `form` never has
/// called, `None` for an ordinary class, which calls them all.
fn ineffective_kind(form: SerialForm) -> Option<DiagnosticKind> {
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
                .and_then(|ty| match ty.kind() {
                    SyntaxKind::ARRAY_TYPE => {
                        let element = ty.children().find(|c| is_type_node(c.kind()))?;
                        names_class(cx, &element, &["java", "io"], "ObjectStreamField")
                    }
                    _ => Some(false),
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

/// J31009 on each name a non-`static`, non-`transient` field declaration
/// declares, when its type, or an array type's element, isn't serializable.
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

/// Whether a class type is a subtype of `java.io.Serializable`, reading a
/// type variable of an enclosing class as its first bound, or `None` when
/// the type doesn't resolve.
fn serializable_type(ty: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<bool> {
    let serializable = resolve_fqn(cx, &["java", "io"], "Serializable")?;
    let names: Vec<SyntaxNode> = ty
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .collect();
    let variable = match names.as_slice() {
        [only] => ident_token(only).and_then(|t| type_parameter(ty, t.text())),
        _ => None,
    };
    let resolved = match variable {
        // An unbounded type variable erases to `Object`, which isn't
        // serializable.
        Some(None) => return Some(false),
        Some(Some(bound)) => {
            cx.resolve_type_ref_at(&bound, &vlie_item_tree::java_type_ref(&bound))?
        }
        None => cx.resolve_type_ref_at(ty, &vlie_item_tree::java_type_ref(ty))?,
    };
    let mut checker = SubtypeChecker::new(cx.db(), cx.view());
    Some(subtype(cx.db(), &mut checker, resolved, serializable))
}

/// The type parameter named `name` of a class enclosing `at`, innermost
/// first: `Some(Some(bound))` with its first bound, `Some(None)` when it has
/// none, `None` when no enclosing class declares one by that name.
fn type_parameter(at: &SyntaxNode, name: &str) -> Option<Option<SyntaxNode>> {
    at.ancestors()
        .filter(|a| {
            matches!(
                a.kind(),
                SyntaxKind::CLASS_DECL | SyntaxKind::INTERFACE_DECL | SyntaxKind::RECORD_DECL
            )
        })
        .flat_map(|class| {
            class
                .children()
                .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
                .flat_map(|l| {
                    l.children()
                        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .find(|p| {
            p.children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| ident_token(&n))
                .is_some_and(|t| t.text() == name)
        })
        .map(|p| p.descendants().find(|c| c.kind() == SyntaxKind::CLASS_TYPE))
}

/// The class's simple name.
/// The serialization members of a serializable interface, none of which
/// serialization reads from an interface: `serialPersistentFields` is J31008,
/// a stream method that isn't private is J31011, because a class
/// implementing the interface can then declare it only as public, and a
/// default `writeReplace` or `readResolve` is J31012.
fn check_interface(interface: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    let Some(this) = declared_class(cx, interface) else {
        return;
    };
    let Some(serializable) = resolve_fqn(cx, &["java", "io"], "Serializable") else {
        return;
    };
    if !subtype(
        cx.db(),
        &mut SubtypeChecker::new(cx.db(), cx.view()),
        this,
        serializable,
    ) {
        return;
    }
    let Some(body) = interface
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
    else {
        return;
    };
    for member in body.children() {
        match member.kind() {
            SyntaxKind::FIELD_DECL => {
                for name in member
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                    .filter_map(|d| d.children().find(|c| c.kind() == SyntaxKind::NAME))
                    .filter_map(|n| ident_token(&n))
                    .filter(|t| t.text() == "serialPersistentFields")
                {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::IneffectiveSerialMemberInInterface,
                        name.text_range(),
                        [SmolStr::new(name.text())],
                    ));
                }
            }
            SyntaxKind::METHOD_DECL => {
                let Some(name) = member
                    .children()
                    .find(|c| c.kind() == SyntaxKind::NAME)
                    .and_then(|n| ident_token(&n))
                else {
                    continue;
                };
                let text = name.text();
                let mods = modifiers(&member);
                let kind = if mods.contains(&SyntaxKind::DEFAULT_KW)
                    && REPLACE_METHODS.contains(&text)
                {
                    DiagnosticKind::IneffectiveSerialDefaultMethod
                } else if STREAM_METHODS.contains(&text) && !mods.contains(&SyntaxKind::PRIVATE_KW)
                {
                    DiagnosticKind::NonPrivateSerialMethodInInterface
                } else {
                    continue;
                };
                out.push(Diagnostic::with_args(
                    kind,
                    name.text_range(),
                    [SmolStr::new(text)],
                ));
            }
            _ => {}
        }
    }
}

/// J31014: an `Externalizable` class whose constructors, declared in its
/// body, include no public one without parameters, which deserialization
/// calls. A class declaring no constructor is left alone.
fn check_externalizable_constructor(
    class: &SyntaxNode,
    body: &SyntaxNode,
    out: &mut Vec<Diagnostic>,
) {
    let constructors: Vec<SyntaxNode> = body
        .children()
        .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        .collect();
    if constructors.is_empty() {
        return;
    }
    let public_no_arg = constructors.iter().any(|c| {
        modifiers(c).contains(&SyntaxKind::PUBLIC_KW)
            && c.children()
                .find(|p| p.kind() == SyntaxKind::PARAM_LIST)
                .is_none_or(|l| !l.children().any(|p| p.kind() == SyntaxKind::PARAM))
    });
    if !public_no_arg {
        out.push(Diagnostic::with_args(
            DiagnosticKind::ExternalizableWithoutPublicNoArgConstructor,
            vlie_parse_queries::positioning::declaration_header(class),
            [class_name(class)],
        ));
    }
}

/// The first superclass outside the serializable part of the hierarchy.
fn constructor_owner<T: Copy + Eq + std::hash::Hash>(
    class: T,
    mut superclass: impl FnMut(T) -> Option<T>,
    mut serializable: impl FnMut(T) -> bool,
) -> Option<T> {
    let mut seen = rustc_hash::FxHashSet::default();
    let mut owner = class;
    while seen.insert(owner) {
        owner = superclass(owner)?;
        if !serializable(owner) {
            return Some(owner);
        }
    }
    // Cyclic hierarchies have no constructor to check.
    None
}

/// J31013: check the constructor of the first nonserializable superclass.
fn check_super_constructor(
    class: &SyntaxNode,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let db = cx.db();
    let Some(this) = declared_class(cx, class) else {
        return;
    };
    let (Some(serializable), Some(object)) = (
        resolve_fqn(cx, &["java", "io"], "Serializable"),
        resolve_fqn(cx, &["java", "lang"], "Object"),
    ) else {
        return;
    };
    let mut checker = SubtypeChecker::new(db, cx.view());
    let sup = constructor_owner(
        this,
        |owner| vlie_name_resolution::resolved_superclass_in(db, cx.view(), owner),
        |owner| subtype(db, &mut checker, owner, serializable),
    );
    let Some(s) = sup.filter(|&s| s != object) else {
        return;
    };
    // A Kotlin class's constructors with default arguments compile to more
    // constructors than its declaration lists.
    let java = match s.origin(db) {
        vlie_salsa::DeclOrigin::Bytecode => true,
        vlie_salsa::DeclOrigin::Source(file) => db
            .lookup_file(file)
            .is_some_and(|sf| sf.language(db) == vlie_salsa::Language::Java),
        _ => false,
    };
    let decl = cx.type_decl(s);
    if !java || decl.kind(db) == vlie_declaration_types::DeclKind::Error {
        return;
    }
    // Each constructor's visibility and whether it takes no parameter: a
    // source class's from its declaration, a class file's from its members.
    let constructors: Vec<(vlie_item_tree::Visibility, bool)> = match s.origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => {
            let Some(sf) = db.lookup_file(file) else {
                return;
            };
            let tree = vlie_item_tree::queries::item_tree(db, sf);
            let Some(cls) = vlie_declaration_index::locate_class_path(tree, &s.fqn(db).class_path)
                .and_then(|loc| vlie_declaration_index::navigate_class_item(tree, &loc))
            else {
                return;
            };
            cls.members
                .iter()
                .filter_map(|m| match m {
                    vlie_item_tree::MemberItem::Constructor(c) => {
                        Some((c.visibility, c.params.is_empty()))
                    }
                    _ => None,
                })
                .collect()
        }
        _ => decl
            .members(db)
            .iter()
            .filter_map(|m| match &m.kind {
                vlie_declaration_types::MemberDeclKind::Constructor { params, .. } => {
                    Some((m.visibility, params.is_empty()))
                }
                _ => None,
            })
            .collect(),
    };
    // javac's `checkCtorAccess` approximates access by the no-argument
    // constructors alone: one that is private, or any one of an inner member
    // class, whose constructor takes its enclosing instance, warns. A
    // superclass with no no-argument constructor, or a package-private one
    // in another package, passes. A source class that declares no
    // constructor has the default one, which takes no parameter.
    let no_arg: Vec<vlie_item_tree::Visibility> = constructors
        .iter()
        .filter(|(_, no_params)| *no_params)
        .map(|(visibility, _)| *visibility)
        .collect();
    let has_no_arg = !no_arg.is_empty() || constructors.is_empty();
    let inner_member = matches!(s.origin(db), vlie_salsa::DeclOrigin::Source(_))
        && decl.kind(db).is_class_like()
        && vlie_declaration_index::enclosing_class_type_id_in(db, cx.view(), s).is_some()
        && !decl
            .modifiers(db)
            .contains(vlie_item_tree::Modifiers::STATIC);
    let inaccessible =
        no_arg.contains(&vlie_item_tree::Visibility::Private) || (inner_member && has_no_arg);
    if inaccessible {
        let super_name = s.fqn(db).class_path.last().cloned().unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::SerializableWithInaccessibleSuperConstructor,
            vlie_parse_queries::positioning::declaration_header(class),
            [class_name(class), super_name],
        ));
    }
}

fn class_name(node: &SyntaxNode) -> SmolStr {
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

/// The field declaration in the class's own body that declares
/// `serialVersionUID`.
fn serial_version_uid(class: &SyntaxNode) -> Option<SyntaxNode> {
    class
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)?
        .children()
        .filter(|c| c.kind() == SyntaxKind::FIELD_DECL)
        .find(|f| field_name(f).is_some())
}

/// The `serialVersionUID` name a field declaration declares.
fn field_name(field: &SyntaxNode) -> Option<rowan::TextRange> {
    field
        .children()
        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
        .filter_map(|d| d.children().find(|c| c.kind() == SyntaxKind::NAME))
        .flat_map(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .collect::<Vec<_>>()
        })
        .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "serialVersionUID")
        .map(|t| t.text_range())
}

#[cfg(test)]
mod tests {
    use super::constructor_owner;

    #[test]
    fn serial_superclass_cycles_stop_before_revisiting_an_owner() {
        let mut reads = [0; 3];
        let found = constructor_owner(
            0_usize,
            |owner| {
                reads[owner] += 1;
                assert_eq!(reads[owner], 1, "read the same superclass edge twice");
                Some([1, 2, 1][owner])
            },
            |_| true,
        );
        assert_eq!(found, None);
        assert_eq!(reads, [1, 1, 1]);
        assert_eq!(
            constructor_owner(0, |owner| Some(owner + 1), |owner| owner < 4),
            Some(4)
        );
    }
}
