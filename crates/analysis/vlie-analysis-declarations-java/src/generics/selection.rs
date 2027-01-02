// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generic `Throwable` subclass, nested-type selection, and type-argument
//! bound semantic checks (JLS 4.5, 8.1.2).

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::{SubtypeChecker, parameterized_supertypes};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::{AstNode, SyntaxNode, ast::java::ClassType};
use vlie_salsa::{TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::semantic::common::{resolve_class_including_local, resolved_java_class_type};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::count_type_args;

/// J09007 — a generic class whose supertype chain reaches `java.lang.Throwable`
/// (JLS 8.1.2).
pub struct GenericThrowableCheck;

impl SemanticCheck for GenericThrowableCheck {
    fn name(&self) -> &'static str {
        "GenericThrowableCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::GenericThrowable]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(GenericThrowableVisitor)
    }
}

struct GenericThrowableVisitor;

impl SemanticVisitor for GenericThrowableVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let is_generic = node
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
            .is_some_and(|l| l.children().any(|c| c.kind() == SyntaxKind::TYPE_PARAM));
        if !is_generic {
            return;
        }
        let Some(class_type) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
            .and_then(|sc| sc.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE))
        else {
            return;
        };
        let type_ref = vlie_item_tree::java_type_ref(&class_type);
        let Some(tid) = resolve_class_including_local(cx, &class_type, &type_ref) else {
            return;
        };
        if extends_throwable(cx.db(), cx.view(), tid) {
            out.push(Diagnostic::new(
                DiagnosticKind::GenericThrowable,
                class_type.text_range(),
            ));
        }
    }
}

fn extends_throwable<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> bool {
    if tid.is(db, WellKnownType::JavaLangThrowable) {
        return true;
    }
    let ty = applied(db, tid);
    parameterized_supertypes(db, view, ty).iter().any(|sup| {
        matches!(sup.kind(db), TypeKind::Applied { base, .. } if base.is(db, WellKnownType::JavaLangThrowable))
    })
}

/// J09002 / J09008 — a nested-type reference whose outer/inner parameterization
/// is malformed (`StaticClassFromParameterizedType` / `ImproperlyFormedType`).
pub struct NestedTypeSelectionCheck;

impl SemanticCheck for NestedTypeSelectionCheck {
    fn name(&self) -> &'static str {
        "NestedTypeSelectionCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::StaticClassFromParameterizedType,
            DiagnosticKind::ImproperlyFormedType,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(NestedTypeSelectionVisitor)
    }
}

struct NestedTypeSelectionVisitor;

impl SemanticVisitor for NestedTypeSelectionVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        nested_type_selection_errors(node, cx, vlie_item_tree::java_type_ref(node), out);
    }
}

pub(super) fn nested_type_selection_errors(
    node: &SyntaxNode,
    cx: &SemanticContext<'_>,
    reference: TypeRef,
    out: &mut Vec<Diagnostic>,
) {
    let mut reference = reference;
    if reference.qualifier_type_ref().is_none() {
        return;
    }
    let mut ends = Vec::new();
    for child in node.children() {
        match child.kind() {
            SyntaxKind::NAME_REF => ends.push(child.text_range().end()),
            SyntaxKind::TYPE_ARG_LIST => {
                if let Some(end) = ends.last_mut() {
                    *end = child.text_range().end();
                }
            }
            _ => {}
        }
    }
    let Some(last) = ends.last_mut() else {
        return;
    };
    *last = node.text_range().end();
    let db = cx.db();
    let view = cx.view();
    let receiver = node.parent().is_some_and(|parent| {
        parent.kind() == SyntaxKind::PARAM
            && parent
                .children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::THIS_KW)
    });
    let resolve = |reference: &TypeRef| resolved_java_class_type(cx, node, reference);
    for end in ends.into_iter().rev() {
        let Some(qualifier) = reference.qualifier_type_ref() else {
            break;
        };
        if let (Some((member, ty)), Some((qualifier_class, qualifier_ty))) =
            (resolve(&reference), resolve(&qualifier))
            && let TypeKind::Applied { args, outer, .. } = ty.kind(db)
            && let TypeRef::Named { name, .. } = reference.unannotated()
            && vlie_inference_bodies::nested_type_in(db, view, qualifier_class, name.as_str())
                == Some(member)
        {
            let range = rowan::TextRange::new(node.text_range().start(), end);
            let qualifier_form = class_parameterization(cx, qualifier_ty);
            let modifiers = vlie_hir_queries::local_class_item(db, member)
                .map_or_else(|| cx.type_decl(member).modifiers(db), |item| item.modifiers);
            if modifiers.contains(vlie_item_tree::Modifiers::STATIC) {
                if qualifier_form == Parameterization::Parameterized {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::StaticClassFromParameterizedType,
                        range,
                        [SmolStr::new(name.as_str())],
                    ));
                }
            } else if !receiver && let Some(enclosing) = *outer {
                let enclosing_form = if qualifier_form == Parameterization::Parameterized
                    && vlie_inference_bodies::is_raw_class_type(db, view, qualifier_ty)
                {
                    qualifier_form
                } else {
                    class_parameterization(cx, enclosing)
                };
                if (enclosing_form == Parameterization::Raw && !args.is_empty())
                    || (qualifier_form == Parameterization::Parameterized
                        && args.is_empty()
                        && !vlie_hir_queries::class_type_params(db, view, member).is_empty())
                {
                    out.push(Diagnostic::new(DiagnosticKind::ImproperlyFormedType, range));
                }
            }
        }
        reference = qualifier;
    }
}

/// J09003 — an explicit type argument that violates its type parameter's
/// declared bound (`Box<String>` for `class Box<T extends Number>`).
pub struct TypeArgBoundsCheck;

impl SemanticCheck for TypeArgBoundsCheck {
    fn name(&self) -> &'static str {
        "TypeArgBoundsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::TypeArgumentNotWithinBounds]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(TypeArgBoundsVisitor)
    }
}

struct TypeArgBoundsVisitor;

impl SemanticVisitor for TypeArgBoundsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let supplied = count_type_args(node);
        if supplied == 0 {
            return;
        }
        let type_ref = vlie_item_tree::java_type_ref(node);
        if !matches!(type_ref.unannotated(), TypeRef::Named { .. }) {
            return;
        }
        let Some(tid) = resolve_class_including_local(cx, node, &type_ref) else {
            return;
        };
        let params = vlie_hir_queries::class_type_params(cx.db(), cx.view(), tid);
        if params.len() != supplied {
            return;
        }
        let arg_nodes = type_arg_type_nodes(node);
        if arg_nodes.len() != supplied {
            return;
        }

        let mut checker = SubtypeChecker::new(cx.db(), cx.view());
        for (i, tp) in params.iter().enumerate() {
            if tp.bounds.is_empty() {
                continue;
            }
            let arg_ref = vlie_item_tree::java_type_ref(&arg_nodes[i]);
            let TypeRef::Named { name: arg_name, .. } = arg_ref.unannotated() else {
                continue;
            };
            let Some(arg_tid) = resolve_class_including_local(cx, &arg_nodes[i], &arg_ref) else {
                continue;
            };
            let arg_ty = applied(cx.db(), arg_tid);
            let Ok(index) = u16::try_from(i) else {
                continue;
            };
            let Some(bounds) =
                vlie_inference_bodies::declared_bounds_as_written(cx.db(), cx.view(), tid, index)
            else {
                continue;
            };
            if vlie_inference_bodies::bound_is_erroneous(cx.db(), cx.view(), tid, &bounds) {
                continue;
            }
            let bounds = bounds.iter().flat_map(|bound| match bound.kind(cx.db()) {
                TypeKind::Intersection(parts) => parts.to_vec(),
                _ => vec![*bound],
            });
            for bound in bounds {
                let TypeKind::Applied {
                    base: bound_tid, ..
                } = bound.kind(cx.db())
                else {
                    continue;
                };
                if !checker.is_subtype(arg_ty, applied(cx.db(), *bound_tid)) {
                    let bound_name = bound_tid
                        .fqn(cx.db())
                        .class_path
                        .last()
                        .map(|s| s.as_str().to_owned())
                        .unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::TypeArgumentNotWithinBounds,
                        arg_nodes[i].text_range(),
                        [
                            SmolStr::new(arg_name.as_str()),
                            SmolStr::new(tp.name.as_str()),
                            SmolStr::new(&bound_name),
                        ],
                    ));
                    break;
                }
            }
        }
    }
}

fn applied<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Parameterization {
    Plain,
    Raw,
    Parameterized,
}

fn class_parameterization<'db>(cx: &SemanticContext<'db>, mut ty: Type<'db>) -> Parameterization {
    let mut seen = rustc_hash::FxHashSet::default();
    while seen.insert(ty) {
        let TypeKind::Applied { base, args, outer } = ty.kind(cx.db()) else {
            break;
        };
        if !args.is_empty() {
            return Parameterization::Parameterized;
        }
        if !vlie_hir_queries::class_type_params(cx.db(), cx.view(), *base).is_empty() {
            return Parameterization::Raw;
        }
        let Some(enclosing) = *outer else {
            break;
        };
        ty = enclosing;
    }
    Parameterization::Plain
}

fn type_arg_type_nodes(class_type: &SyntaxNode) -> Vec<SyntaxNode> {
    let Some(list) =
        ClassType::cast(class_type.clone()).and_then(|ty| ty.referenced_type_arguments())
    else {
        return Vec::new();
    };
    fn is_type_node(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::CLASS_TYPE
                | SyntaxKind::PRIMITIVE_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::WILDCARD_TYPE
                | SyntaxKind::VAR_TYPE
        )
    }
    list.syntax()
        .children()
        .filter_map(|c| match c.kind() {
            SyntaxKind::TYPE_ARG => c.children().find(|g| is_type_node(g.kind())),
            k if is_type_node(k) => Some(c),
            _ => None,
        })
        .collect()
}
