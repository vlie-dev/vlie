// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Annotation element value checks (theme `J15`, JLS 9.7.1).
//!
//! An element value is checked against the type of the element it gives a
//! value to, read from the annotation interface's source declaration. The
//! value must be an expression an annotation can hold at all, and then the
//! shape that type asks for: a nested annotation for an annotation type, a
//! class literal for `Class`, an enum constant for an enum, a constant
//! expression for a primitive or `String`, and braces, never `new`, for an
//! array. A name in a value is resolved only as far as the check needs, and
//! a value whose meaning can't be settled is never reported.

mod eval;
mod literals;
mod ops;
mod scope;

use smol_str::SmolStr;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{MemberItem, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{PrimitiveType, Type, TypeKind};

use vlie_analysis_semantic_context::semantic::common::{class_item_of, resolve_in_owner};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};
use vlie_analysis_symbols::annotation_syntax::{annotation_type_ref, element_values};

use self::eval::ValueChecker;
use self::literals::{component_text, primitive_kind, value_names};
use self::scope::{Lookup, ValueScope};

pub(super) use self::scope::{qualifier_type_ref, value_members};

/// The type of an annotation interface element, as far as its value rules
/// tell types apart (JLS 9.6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
enum ElementType<'db> {
    /// A primitive type, kept exact for JLS 5.2 constant narrowing.
    Primitive(vlie_item_tree::PrimitiveType),
    String,
    Class,
    Enum(TypeId<'db>),
    Annotation(TypeId<'db>),
    Array(Box<ElementType<'db>>),
    /// A type that doesn't resolve, or that no element may have.
    Unknown,
}

/// The target type of a constant annotation element value (primitive or `String`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ConstantTarget {
    Primitive(vlie_item_tree::PrimitiveType),
    String,
}

impl ConstantTarget {
    fn value_kind(self) -> ValueKind {
        match self {
            ConstantTarget::Primitive(p) => primitive_kind(p),
            ConstantTarget::String => ValueKind::Str,
        }
    }
}

/// A value category retaining the exact primitive type, enough to tell an element value
/// whose type can't convert to its element's from one that can.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Primitive(PrimitiveType),
    Str,
    /// A known non-string reference, which can be a string-concatenation operand.
    Reference,
    Null,
    Other,
}

impl ValueKind {
    /// The value category of a resolved semantic type, shared by field
    /// attribution and the HIR port for inferred local variables.
    pub fn of_type<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Self {
        match ty.kind(db) {
            TypeKind::Primitive(p) => Self::Primitive(*p),
            TypeKind::Applied { base, args, .. }
                if args.is_empty() && base.is(db, WellKnownType::JavaLangString) =>
            {
                Self::Str
            }
            TypeKind::Applied { .. } | TypeKind::Array(_) => Self::Reference,
            _ => Self::Other,
        }
    }
}

/// The element type `type_ref`, written in the annotation interface `owner`.
fn element_type<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    type_ref: &TypeRef,
) -> ElementType<'db> {
    match type_ref.unannotated() {
        TypeRef::Primitive(p) => ElementType::Primitive(*p),
        TypeRef::Array { element, .. } => {
            ElementType::Array(Box::new(element_type(cx, owner, element)))
        }
        TypeRef::Named { .. } => {
            let Some(tid) = resolve_in_owner(cx, owner, type_ref) else {
                return ElementType::Unknown;
            };
            match WellKnownType::of(&tid.fqn(cx.db())) {
                Some(WellKnownType::JavaLangString) => return ElementType::String,
                Some(WellKnownType::JavaLangClass) => return ElementType::Class,
                _ => {}
            }
            match cx.type_decl(tid).kind(cx.db()) {
                DeclKind::Enum => ElementType::Enum(tid),
                DeclKind::AnnotationDecl => ElementType::Annotation(tid),
                _ => ElementType::Unknown,
            }
        }
        _ => ElementType::Unknown,
    }
}

/// The checks on every element value of an annotation whose interface is
/// declared in source (JLS 9.7.1): J15028, J15029, J15030, J15031, J15032,
/// J15033, J15034, J15035, and J15004 for a literal or a nested annotation of
/// the wrong type.
pub struct AnnotationElementValueCheck;

impl SemanticCheck for AnnotationElementValueCheck {
    fn name(&self) -> &'static str {
        "AnnotationElementValueCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::AnnotationValueWrongType,
            DiagnosticKind::NonConstantAnnotationValue,
            DiagnosticKind::AnnotationValueNotAllowed,
            DiagnosticKind::AnnotationValueNotClassLiteral,
            DiagnosticKind::AnnotationValueNotEnumConstant,
            DiagnosticKind::AnnotationValueNotAnnotation,
            DiagnosticKind::ArrayCreationInAnnotation,
            DiagnosticKind::AnnotationArrayForNonArrayElement,
            DiagnosticKind::UnknownAnnotationElement,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnnotationElementValueVisitor)
    }
}

struct AnnotationElementValueVisitor;

impl SemanticVisitor for AnnotationElementValueVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        check_annotation(cx, node, None, out);
    }
}

/// How the HIR tier reads the value category of the local variable or
/// parameter `binding` of the body `func`: the category of the type
/// inference gave it.
pub type LocalKind<'a, 'db> = dyn Fn(vlie_hir_queries::FunctionLoc<'db>, vlie_hir_queries::BindingId<'db>) -> Option<ValueKind>
    + 'a;

/// The checks on the element values of the annotation `node`. A value that
/// reads a local variable or parameter has the category of that local's
/// inferred type, which only `local_kind` gives: with none, the semantic
/// tier leaves J15028 for such a value to the HIR tier, and with one, the
/// HIR tier reports only J15028 for a value that reads a local.
pub fn check_annotation<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
    local_kind: Option<&LocalKind<'_, 'db>>,
    out: &mut Vec<Diagnostic>,
) {
    let Some(tid) = annotation_type_ref(node).and_then(|r| cx.resolve_type_ref_at(node, &r)) else {
        return;
    };
    if !matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::AnnotationDecl) {
        return;
    }
    let Some(class) = class_item_of(cx, tid) else {
        return;
    };
    let interface_name = class.name.as_ref().map(|n| SmolStr::new(n.as_str()));
    let values = element_values(node);
    if values.is_empty() {
        return;
    }
    let scope = ValueScope::of(cx, node);
    let mut declared = rustc_hash::FxHashMap::default();
    for member in &class.members {
        if let MemberItem::Method(f) = member {
            declared.entry(f.name.as_str()).or_insert(f);
        }
    }
    for pair in values {
        let Some(&element) = declared.get(pair.name.as_str()) else {
            // A processor that takes the element out before javac reads
            // the annotation, Lombok's `onMethod_`, leaves nothing to
            // report (ADR-0688).
            let stripped = || {
                let fqn = tid.fqn(cx.db());
                let qualified = std::iter::once(fqn.package.as_str())
                    .filter(|p| !p.is_empty())
                    .chain(fqn.class_path.iter().map(|s| s.as_str()))
                    .collect::<Vec<_>>()
                    .join(".");
                vlie_extension_declarations::extensions::extension_stripped_elements(
                    cx.db(),
                    cx.file(),
                )
                .iter()
                .any(|(a, e)| *a == qualified && *e == pair.name)
            };
            if let (Some(at), Some(interface)) = (&pair.name_node, &interface_name)
                && !stripped()
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::UnknownAnnotationElement,
                    at.text_range(),
                    [pair.name.clone(), interface.clone()],
                ));
            }
            continue;
        };
        let Some(return_type) = &element.return_type else {
            continue;
        };
        let ty = element_type(cx, tid, return_type);
        let checker = ValueChecker {
            cx,
            scope: &scope,
            element: &pair.name,
            type_text: component_text(return_type),
            local_kind,
            read_local: std::cell::Cell::new(false),
        };
        match (&ty, pair.braces) {
            (ElementType::Array(inner), Some(_)) => {
                for value in &pair.values {
                    checker.check(inner, value, out);
                }
            }
            (ElementType::Array(inner), None) => {
                for value in &pair.values {
                    if value.kind() == SyntaxKind::NEW_ARRAY_EXPR {
                        out.push(Diagnostic::new(
                            DiagnosticKind::ArrayCreationInAnnotation,
                            created_type_range(value),
                        ));
                    } else {
                        checker.check(inner, value, out);
                    }
                }
            }
            (ElementType::Unknown, _) => {}
            // The whole initializer is the value an element that is no
            // array cannot take, and javac reports it at its `{`.
            (_, Some(braces)) => {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::AnnotationArrayForNonArrayElement,
                    braces,
                    [pair.name.clone()],
                ));
            }
            (_, None) => {
                for value in &pair.values {
                    if value.kind() == SyntaxKind::NEW_ARRAY_EXPR {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::AnnotationArrayForNonArrayElement,
                            value.text_range(),
                            [pair.name.clone()],
                        ));
                        out.push(Diagnostic::new(
                            DiagnosticKind::ArrayCreationInAnnotation,
                            created_type_range(value),
                        ));
                    } else {
                        checker.check(&ty, value, out);
                    }
                }
            }
        }
    }
}

/// The range of the element type an array creation names, where javac
/// reports the creation, or the whole creation when it names none.
fn created_type_range(creation: &SyntaxNode) -> rowan::TextRange {
    creation
        .children()
        .find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
            )
        })
        .map_or_else(|| creation.text_range(), |t| t.text_range())
}

/// J06004 and J06006 for a name in an annotation's element value that its
/// scope doesn't resolve (`ValueScope`), as javac's `Annotate` reports
/// `cant.resolve` and `cant.resolve.location` while it attributes the value.
pub struct AnnotationValueNameCheck;

impl SemanticCheck for AnnotationValueNameCheck {
    fn name(&self) -> &'static str {
        "AnnotationValueNameCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::UnresolvedName,
            DiagnosticKind::UnresolvedField,
            DiagnosticKind::UnresolvedQualifierSegment,
            DiagnosticKind::UnresolvedTypeRef,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnnotationValueNameVisitor)
    }
}

struct AnnotationValueNameVisitor;

impl SemanticVisitor for AnnotationValueNameVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ANNOTATION]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // javac's `Annotate.attributeAnnotationValues` attributes the values
        // of every annotation it attributes, against an erroneous type when
        // the annotation's own type doesn't resolve.
        if !super::annotations::attributed_by_javac(node) {
            return;
        }
        let scope = ValueScope::of(cx, node);
        if !scope.readable() {
            return;
        }
        for pair in element_values(node) {
            for value in &pair.values {
                for name in value_names(value) {
                    match scope.resolve(&name) {
                        Some(Lookup::NoFirst { at, name }) => out.push(Diagnostic::with_args(
                            DiagnosticKind::UnresolvedName,
                            at,
                            [name],
                        )),
                        Some(Lookup::NoMember {
                            at,
                            dot,
                            name,
                            owner,
                        }) => {
                            let owner = owner
                                .fqn(cx.db())
                                .class_path
                                .last()
                                .map(|n| SmolStr::new(n.as_str()))
                                .unwrap_or_default();
                            out.push(
                                Diagnostic::with_args(
                                    DiagnosticKind::UnresolvedField,
                                    at,
                                    [name, owner],
                                )
                                .with_reported_at(dot),
                            );
                        }
                        Some(Lookup::NoPackage { at, dot, package }) => {
                            out.push(
                                Diagnostic::with_args(
                                    DiagnosticKind::UnresolvedQualifierSegment,
                                    at,
                                    [package],
                                )
                                .with_reported_at(dot),
                            );
                        }
                        Some(Lookup::NoType { at, dot, name }) => {
                            out.push(
                                Diagnostic::with_args(
                                    DiagnosticKind::UnresolvedTypeRef,
                                    at,
                                    [name],
                                )
                                .with_reported_at(dot),
                            );
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
