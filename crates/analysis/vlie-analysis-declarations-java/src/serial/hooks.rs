// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Serialization hook-method, unexpected-exception, and serializable-interface
//! checks (Java Object Serialization Specification 2.3, 3.4, 3.6, 3.7).

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::SubtypeChecker;
use vlie_item_tree::{PrimitiveType, TypeRef};
use vlie_parse_queries::{
    AstNode, SyntaxNode,
    ast::java::{MethodDecl, Param},
};
use vlie_syntax_kind::SyntaxKind;

use crate::checked::{is_checked_exception, resolve_fqn, subtype};
use crate::semantic::SemanticContext;
use crate::semantic::common::{declared_class, java_inner_member_outer};

use super::{
    SerialForm, bound_classes, class_name, complete_type, ident_token, ineffective_kind,
    is_type_node, modifiers, names_class,
};

const STREAM_METHODS: &[&str] = &["writeObject", "readObject", "readObjectNoData"];
const REPLACE_METHODS: &[&str] = &["writeReplace", "readResolve"];

pub(super) fn check_method(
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
    let returns_expected = return_type
        .as_ref()
        .and_then(|at| {
            let ty = complete_type(at, method);
            if stream {
                Some(matches!(
                    ty.unannotated(),
                    TypeRef::Primitive(PrimitiveType::Void)
                ))
            } else {
                names_class(cx, at, &ty, &["java", "lang"], "Object")
            }
        })
        .or_else(|| {
            MethodDecl::cast(method.clone())
                .and_then(|decl| decl.void_token())
                .map(|_| stream)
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
                .filter(|c| {
                    Param::cast(c.clone()).is_some_and(|param| param.this_token().is_none())
                })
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
            if ty.and_then(|t| {
                names_class(cx, &t, &complete_type(&t, param), &["java", "io"], expected)
            }) == Some(false)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::SerialMethodParameters,
                    at,
                    [SmolStr::new(text)],
                ));
            }
        }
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
        let Some(bounds) = bound_classes(cx, &ty) else {
            continue;
        };
        let unexpected = bounds.iter().any(|&tid| {
            is_checked_exception(cx, &mut checker, tid) == Some(true)
                && !allowed_tids
                    .iter()
                    .any(|&a| subtype(cx.db(), &mut checker, tid, a))
        });
        if !unexpected {
            continue;
        }
        let expected: Vec<&str> = allowed.iter().map(|(_, class)| *class).collect();
        let found = crate::semantic::common::last_ident(&ty).unwrap_or_default();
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

pub(super) fn check_interface(
    interface: &SyntaxNode,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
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

pub(super) fn check_externalizable_constructor(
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
                .is_none_or(|l| {
                    !l.children()
                        .any(|p| Param::cast(p).is_some_and(|param| param.this_token().is_none()))
                })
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
pub fn constructor_owner<T: Copy + Eq + std::hash::Hash>(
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
    None
}

fn source_constructors(
    members: &[vlie_item_tree::MemberItem],
) -> Vec<(vlie_item_tree::Visibility, bool)> {
    members
        .iter()
        .filter_map(|member| match member {
            vlie_item_tree::MemberItem::Constructor(constructor) => {
                Some((constructor.visibility, constructor.params.is_empty()))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn check_super_constructor(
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
    let (constructors, inner_member) = match s.origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => {
            let Some(sf) = db
                .lookup_file(file)
                .filter(|sf| sf.language(db) == vlie_salsa::Language::Java)
            else {
                return;
            };
            let tree = vlie_item_tree::queries::item_tree(db, sf);
            let Some(cls) = vlie_declaration_index::locate_class_path(tree, &s.fqn(db).class_path)
                .and_then(|loc| vlie_declaration_index::navigate_class_item(tree, &loc))
            else {
                return;
            };
            (
                source_constructors(&cls.members),
                java_inner_member_outer(cx, s).is_some(),
            )
        }
        vlie_salsa::DeclOrigin::Local { .. } => {
            let Some((function, _)) = vlie_hir_queries::declaring_body(db, s) else {
                return;
            };
            if !db
                .lookup_file(function.file(db))
                .is_some_and(|sf| sf.language(db) == vlie_salsa::Language::Java)
            {
                return;
            }
            let Some(cls) = vlie_hir_queries::local_class_item(db, s) else {
                return;
            };
            (
                source_constructors(&cls.members),
                java_inner_member_outer(cx, s).is_some(),
            )
        }
        vlie_salsa::DeclOrigin::Bytecode => {
            let decl = cx.type_decl(s);
            if decl.kind(db) == vlie_declaration_types::DeclKind::Error {
                return;
            }
            let constructors = decl
                .members(db)
                .iter()
                .filter_map(|member| match &member.kind {
                    vlie_declaration_types::MemberDeclKind::Constructor { params, .. } => {
                        Some((member.visibility, params.is_empty()))
                    }
                    _ => None,
                })
                .collect();
            (constructors, false)
        }
        _ => return,
    };
    let no_arg: Vec<vlie_item_tree::Visibility> = constructors
        .iter()
        .filter(|(_, no_params)| *no_params)
        .map(|(visibility, _)| *visibility)
        .collect();
    let has_no_arg = !no_arg.is_empty() || constructors.is_empty();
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
