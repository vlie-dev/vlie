// SPDX-FileCopyrightText: 2026 Vlie Development Team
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

use smol_str::SmolStr;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{MemberItem, Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::constant::Constant;

use super::annotations::{annotation_type_ref, nameref_ident};
use vlie_analysis_semantic_context::semantic::common::{
    class_item_of, declared_class, resolve_in_owner,
};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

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

/// A coarse category of a constant's type, enough to tell an element value
/// whose type can't convert to its element's from one that can.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ValueKind {
    Integral,
    Floating,
    Boolean,
    Char,
    Str,
    Other,
}

fn primitive_kind(p: vlie_item_tree::PrimitiveType) -> ValueKind {
    use vlie_item_tree::PrimitiveType as P;
    match p {
        P::Boolean => ValueKind::Boolean,
        P::Char => ValueKind::Char,
        P::Float | P::Double => ValueKind::Floating,
        P::Byte | P::Short | P::Int | P::Long => ValueKind::Integral,
        _ => ValueKind::Other,
    }
}

/// Whether a value of kind `value` converts to an element of kind `elem` in
/// an assignment context: a numeric value widens to a wider numeric element.
/// An unknown kind on either side is taken as compatible.
fn value_compatible(elem: ValueKind, value: ValueKind) -> bool {
    use ValueKind::*;
    match (elem, value) {
        (Other, _) | (_, Other) => true,
        (Str, v) => v == Str,
        (Boolean, v) => v == Boolean,
        (Char, v) => v == Char,
        (Integral, v) => matches!(v, Integral | Char),
        (Floating, v) => matches!(v, Integral | Floating | Char),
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

/// The value category of a field's declared type.
fn type_value_kind(type_ref: &TypeRef) -> ValueKind {
    match type_ref.unannotated() {
        TypeRef::Primitive(p) => primitive_kind(*p),
        TypeRef::Named {
            qualifier, name, ..
        } if name.as_str() == "String"
            && (qualifier.is_empty()
                || qualifier.iter().map(Name::as_str).eq(["java", "lang"])) =>
        {
            ValueKind::Str
        }
        _ => ValueKind::Other,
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

/// One `name = value` pair of an annotation, or its lone value.
pub struct ElementValue {
    /// The element's name: the one written, or `value` for a lone value.
    name: SmolStr,
    /// The written name, when the pair names one.
    name_node: Option<SyntaxNode>,
    /// The array initializer the value is written as, from its `{` to its
    /// `}`, when it is written in braces.
    braces: Option<rowan::TextRange>,
    /// The value: one node, or each element of a braced initializer.
    pub(crate) values: Vec<SyntaxNode>,
}

/// The element-value pairs `annotation` writes, in source order.
pub fn element_values(annotation: &SyntaxNode) -> Vec<ElementValue> {
    annotation
        .children()
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION_ELEM)
        .map(|elem| {
            let named = elem
                .children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::EQ);
            let name_node = named
                .then(|| elem.children().find(|c| c.kind() == SyntaxKind::NAME_REF))
                .flatten();
            let name = name_node
                .as_ref()
                .and_then(nameref_ident)
                .unwrap_or_else(|| SmolStr::new_inline("value"));
            let braces = elem
                .children_with_tokens()
                .find(|e| e.kind() == SyntaxKind::L_BRACE)
                .map(|open| {
                    rowan::TextRange::new(open.text_range().start(), elem.text_range().end())
                });
            let values = elem
                .children()
                .filter(|c| Some(c) != name_node.as_ref())
                .collect();
            ElementValue {
                name,
                name_node,
                braces,
                values,
            }
        })
        .collect()
}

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
            type_text: SmolStr::new(component_text(return_type)),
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

/// Whether a value is constant, as far as the check can tell.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Constness {
    Constant,
    NotConstant,
    Unknown,
}

/// A field a name in an element value denotes: its declared value category,
/// whether it is a constant variable, and whether it is an enum constant of
/// the type it is found in, with its owner.
struct FieldFacts<'db> {
    owner: TypeId<'db>,
    kind: ValueKind,
    declared: Option<TypeRef>,
    constant: bool,
    enum_constant: bool,
}

/// Checks one element value against the element's type.
struct ValueChecker<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    /// Where names in the value resolve.
    scope: &'a ValueScope<'a, 'db>,
    /// The element's name, for messages.
    element: &'a SmolStr,
    /// The type a single value of the element must have, as written.
    type_text: SmolStr,
    /// How a local's value category is read, in the HIR tier.
    local_kind: Option<&'a LocalKind<'a, 'db>>,
    /// Whether the value being checked reads a local.
    read_local: std::cell::Cell<bool>,
}

impl<'db> ValueChecker<'_, 'db> {
    fn check(&self, ty: &ElementType<'db>, value: &SyntaxNode, out: &mut Vec<Diagnostic>) {
        let range = value.text_range();
        let name = self.element.clone();
        if let ElementType::Annotation(tid) = ty {
            if value.kind() != SyntaxKind::ANNOTATION {
                let ann = tid
                    .fqn(self.cx.db())
                    .class_path
                    .last()
                    .map(|n| SmolStr::new(n.as_str()))
                    .unwrap_or_default();
                out.push(Diagnostic::with_args(
                    DiagnosticKind::AnnotationValueNotAnnotation,
                    range,
                    [name, ann],
                ));
            }
            return;
        }
        if value.kind() == SyntaxKind::ANNOTATION {
            if !matches!(ty, ElementType::Array(_) | ElementType::Unknown) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::AnnotationValueWrongType,
                    range,
                    [name, self.type_text.clone()],
                ));
            }
            return;
        }
        if !allowable(value) {
            out.push(Diagnostic::new(
                DiagnosticKind::AnnotationValueNotAllowed,
                range,
            ));
            return;
        }
        match ty {
            ElementType::Primitive(prim) => {
                self.check_constant(ConstantTarget::Primitive(*prim), value, out);
            }
            ElementType::String => self.check_constant(ConstantTarget::String, value, out),
            ElementType::Class => {
                if value.kind() != SyntaxKind::CLASS_LITERAL_EXPR && self.class_typed(value) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::AnnotationValueNotClassLiteral,
                        range,
                        [name],
                    ));
                }
            }
            ElementType::Enum(enum_tid) => {
                let Some(facts) = self.field(value) else {
                    return;
                };
                if facts.enum_constant {
                    return;
                }
                let typed_as_enum = facts
                    .declared
                    .as_ref()
                    .is_some_and(|t| resolve_in_owner(self.cx, facts.owner, t) == Some(*enum_tid));
                if typed_as_enum {
                    let enum_name = enum_tid
                        .fqn(self.cx.db())
                        .class_path
                        .last()
                        .map(|n| SmolStr::new(n.as_str()))
                        .unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::AnnotationValueNotEnumConstant,
                        range,
                        [name, enum_name],
                    ));
                }
            }
            ElementType::Array(_) | ElementType::Annotation(_) | ElementType::Unknown => {}
        }
    }

    /// J15004 for a literal of the wrong type, and J15028 for a value of a
    /// fitting type that isn't constant.
    fn check_constant(&self, elem: ConstantTarget, value: &SyntaxNode, out: &mut Vec<Diagnostic>) {
        if let Some(compatible) = literal_assignable(elem, value)
            && !compatible
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::AnnotationValueWrongType,
                value.text_range(),
                [self.element.clone(), self.type_text.clone()],
            ));
            return;
        }
        let elem_kind = elem.value_kind();
        let mut leaves = Vec::new();
        self.read_local.set(false);
        if self.constness(value, &mut leaves) != Constness::NotConstant {
            return;
        }
        // Each tier reports the values it can type: the HIR tier those that
        // read a local, the semantic tier the others.
        if self.read_local.get() != self.local_kind.is_some() {
            return;
        }
        // A value whose type doesn't convert to the element's is a type
        // error first, which this code doesn't report. A `String` operand
        // makes the whole a concatenation, a `String` (JLS 15.18.1).
        let typed = if elem_kind == ValueKind::Str {
            leaves.contains(&ValueKind::Str) && !leaves.contains(&ValueKind::Other)
        } else {
            leaves
                .iter()
                .all(|k| *k != ValueKind::Other && value_compatible(elem_kind, *k))
        };
        if typed {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NonConstantAnnotationValue,
                value.text_range(),
                [self.element.clone()],
            ));
        }
    }

    /// Whether `value` is a constant expression (JLS 15.29), collecting the
    /// value category of each literal and field it reads into `leaves`.
    fn constness(&self, value: &SyntaxNode, leaves: &mut Vec<ValueKind>) -> Constness {
        match value.kind() {
            SyntaxKind::LITERAL_EXPR => match literal_kind(value) {
                Some(kind) => {
                    leaves.push(kind);
                    Constness::Constant
                }
                None => {
                    // `null` is no constant, and its type converts to `String`.
                    leaves.push(ValueKind::Str);
                    Constness::NotConstant
                }
            },
            SyntaxKind::PAREN_EXPR | SyntaxKind::UNARY_EXPR => {
                let mut result = Constness::Constant;
                for child in value.children() {
                    result = combine(result, self.constness(&child, leaves));
                }
                result
            }
            SyntaxKind::BINARY_EXPR | SyntaxKind::TERNARY_EXPR => {
                if value
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .any(|t| {
                        matches!(
                            t.kind(),
                            SyntaxKind::EQ_EQ
                                | SyntaxKind::BANG_EQ
                                | SyntaxKind::LT
                                | SyntaxKind::GT
                                | SyntaxKind::LT_EQ
                                | SyntaxKind::GT_EQ
                                | SyntaxKind::AMP_AMP
                                | SyntaxKind::PIPE_PIPE
                                | SyntaxKind::QUESTION
                        )
                    })
                {
                    // A comparison or a condition changes the value's type,
                    // which the leaves no longer tell.
                    return Constness::Unknown;
                }
                let mut result = Constness::Constant;
                for child in value.children() {
                    result = combine(result, self.constness(&child, leaves));
                }
                result
            }
            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => match self.field(value) {
                Some(facts) => {
                    leaves.push(facts.kind);
                    if facts.constant {
                        Constness::Constant
                    } else {
                        Constness::NotConstant
                    }
                }
                None => match self.local(value) {
                    Some((kind, constness)) => {
                        leaves.push(kind);
                        constness
                    }
                    None => Constness::Unknown,
                },
            },
            _ => Constness::Unknown,
        }
    }

    /// The value kind of the local variable or parameter a simple name in a
    /// body's value denotes, and whether it is constant. Only a `final`
    /// local with a constant initializer is a constant variable (JLS
    /// 4.12.4), so a local that isn't `final` and a parameter are no
    /// constant, as javac's `Attr` reads them, and a `final` one is left
    /// unknown.
    fn local(&self, value: &SyntaxNode) -> Option<(ValueKind, Constness)> {
        if value.kind() != SyntaxKind::NAME_EXPR {
            return None;
        }
        let Lookup::Found(vlie_name_resolution::ResolvedName::Local(binding)) =
            self.scope.resolve(value)?
        else {
            return None;
        };
        let (func, _) = self.scope.body?;
        let db = self.cx.db();
        let body = vlie_hir_queries::function_body(db, func);
        let is_parameter = body.body.params.iter().any(|&p| {
            matches!(body.body.pats[p], vlie_hir_queries::Pat::Bind { binding: b, .. } if b == binding)
        });
        self.read_local.set(true);
        let kind = match self.local_kind {
            Some(local_kind) => local_kind(func, binding)?,
            None => ValueKind::Other,
        };
        let constness = if body.body.bindings[binding].is_mutable || is_parameter {
            Constness::NotConstant
        } else {
            Constness::Unknown
        };
        Some((kind, constness))
    }

    /// Whether `value` has a `Class` type the check can name: a field typed
    /// `Class`, a parenthesized class literal, or a conditional of two.
    fn class_typed(&self, value: &SyntaxNode) -> bool {
        match value.kind() {
            SyntaxKind::CLASS_LITERAL_EXPR => true,
            SyntaxKind::PAREN_EXPR => value
                .children()
                .next()
                .is_some_and(|c| self.class_typed(&c)),
            SyntaxKind::TERNARY_EXPR => {
                let operands: Vec<SyntaxNode> = value.children().collect();
                operands.len() == 3 && operands[1..].iter().all(|o| self.class_typed(o))
            }
            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => {
                self.field(value).is_some_and(|f| {
                    f.declared.as_ref().is_some_and(|t| {
                        resolve_in_owner(self.cx, f.owner, t)
                            .is_some_and(|tid| tid.is(self.cx.db(), WellKnownType::JavaLangClass))
                    })
                })
            }
            _ => false,
        }
    }

    /// The field a simple or a qualified name in a value denotes, when the
    /// value scope resolves it to one.
    fn field(&self, value: &SyntaxNode) -> Option<FieldFacts<'db>> {
        match self.scope.resolve(value)? {
            Lookup::Found(vlie_name_resolution::ResolvedName::Member {
                owner,
                member_index,
            }) => field_facts(self.cx, owner, member_index),
            _ => None,
        }
    }
}

/// What a field `owner` declares at `member_index` holds, when the member is
/// a field or an enum constant.
fn field_facts<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<FieldFacts<'db>> {
    let db = cx.db();
    let (enum_constant, declared) =
        if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
            match members.get(member_index as usize)? {
                MemberItem::Field(field) => (false, Some(field.type_ref.clone())),
                MemberItem::EnumConstant(_) => (true, None),
                _ => return None,
            }
        } else {
            let decl = cx.type_decl(owner);
            let member = decl.member(db, member_index)?;
            match member.kind {
                MemberDeclKind::Field { .. } => {
                    let ty = match class_item_of(cx, owner) {
                        Some(class) => match class.members.get(member_index as usize) {
                            Some(MemberItem::Field(field)) => Some(field.type_ref.clone()),
                            _ => None,
                        },
                        None => decl.member_type_ref(db, member_index),
                    };
                    (false, ty)
                }
                MemberDeclKind::EnumConstant => (true, None),
                _ => return None,
            }
        };
    let kind = if enum_constant {
        ValueKind::Other
    } else {
        declared.as_ref().map_or(ValueKind::Other, type_value_kind)
    };
    let from = cx.file().file_id(db);
    let constant = !enum_constant
        && vlie_name_resolution::constant::field_constant(db, from, owner, member_index).is_some();
    Some(FieldFacts {
        owner,
        kind,
        declared,
        constant,
        enum_constant,
    })
}

/// What a name in an element value denotes.
enum Lookup<'db> {
    /// The scope resolves the whole name to this.
    Found(vlie_name_resolution::ResolvedName<'db>),
    /// No variable or type in scope has the name's first segment, which
    /// javac reports as `cant.resolve` with `kindname.variable`.
    NoFirst { at: rowan::TextRange, name: SmolStr },
    /// The name's qualifier is a type that has no member named like its last
    /// segment.
    NoMember {
        at: rowan::TextRange,
        dot: Option<rowan::TextSize>,
        name: SmolStr,
        owner: TypeId<'db>,
    },
    /// A name of three or more segments that no prefix of resolves, whose
    /// qualifier's qualifier names a package no type of has been read, which
    /// javac reports as `doesnt.exist`.
    NoPackage {
        at: rowan::TextRange,
        dot: Option<rowan::TextSize>,
        package: SmolStr,
    },
    /// The same name where the package exists and has no type named like
    /// the qualifier's last segment, which javac reports as
    /// `cant.resolve.location` with `kindname.class`.
    NoType {
        at: rowan::TextRange,
        dot: Option<rowan::TextSize>,
        name: SmolStr,
    },
}

/// The scope an annotation's element values resolve their names in, as
/// javac's `Annotate` attributes them (JLS 6.3, 9.7.1): an annotation on a
/// class in the scope around the class, one on a member in its class's
/// scope, with a method's parameters visible to the annotations on the
/// method and its parameters. Names resolve through the one class-scope
/// resolver (`vlie_name_resolution::resolve_name_in_class`): the enclosing classes'
/// members, own and inherited, then the imports, single-type and static
/// ones first, the package and `java.lang`.
pub(super) struct ValueScope<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    /// The annotation, which type names in its values resolve at.
    annotation: SyntaxNode,
    /// The enclosing classes, innermost first, up to the statement
    /// whose body scope already accounts for the remaining classes.
    enclosing: Vec<TypeId<'db>>,
    /// The parameters of the method the annotation is on, or on whose
    /// parameter it is.
    parameters: Vec<SmolStr>,
    /// Whether the annotation sits in a body, where its names resolve
    /// through the body's own scopes, its locals included.
    in_body: bool,
    /// For an annotation in a body, the body and the scope of the statement
    /// the annotation modifies, as javac's `Attr` attributes a local
    /// variable's or a local class's annotations in the environment of the
    /// statement. `None` in a body when no statement of a body maps the
    /// annotation, so no name is read.
    body: Option<vlie_analysis_semantic_context::semantic::StatementScope<'db>>,
    /// Whether an enclosing class couldn't be resolved, so a member it
    /// declares could be missed and no name is read.
    incomplete: bool,
}

impl<'a, 'db> ValueScope<'a, 'db> {
    pub(super) fn of(cx: &'a SemanticContext<'db>, annotation: &SyntaxNode) -> Self {
        let in_body = annotation.ancestors().any(|a| {
            matches!(
                a.kind(),
                SyntaxKind::BLOCK | SyntaxKind::LAMBDA_EXPR | SyntaxKind::NEW_EXPR
            )
        });
        let statement = in_body.then(|| statement_scope(cx, annotation)).flatten();
        let mut enclosing = Vec::new();
        let mut incomplete = false;
        for class in vlie_analysis_semantic_context::semantic::classes_in_scope(annotation) {
            if let Some((range, _)) = statement
                && !range.contains_range(class.text_range())
            {
                break;
            }
            match declared_class(cx, &class) {
                Some(tid) => enclosing.push(tid),
                None => incomplete = true,
            }
        }
        let annotated = annotation
            .parent()
            .filter(|p| p.kind() == SyntaxKind::MODIFIER_LIST)
            .and_then(|m| m.parent());
        let method = annotated.as_ref().and_then(|a| match a.kind() {
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL => Some(a.clone()),
            SyntaxKind::PARAM => a.ancestors().find(|m| {
                matches!(
                    m.kind(),
                    SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
                )
            }),
            _ => None,
        });
        let parameters = method
            .into_iter()
            .flat_map(|m| m.children().filter(|c| c.kind() == SyntaxKind::PARAM_LIST))
            .flat_map(|list| list.children().filter(|p| p.kind() == SyntaxKind::PARAM))
            .filter_map(|p| p.children().find(|c| c.kind() == SyntaxKind::NAME))
            .filter_map(|n| ident_of(&n))
            .collect();
        ValueScope {
            cx,
            annotation: annotation.clone(),
            enclosing,
            parameters,
            in_body,
            body: statement.map(|(_, scope)| scope),
            incomplete,
        }
    }

    /// Whether the scope can read the names of its values.
    fn readable(&self) -> bool {
        !self.incomplete && (!self.in_body || self.body.is_some())
    }

    /// What the simple name `name` denotes as a variable in the scope.
    fn variable(&self, name: &str) -> Option<vlie_name_resolution::ResolvedName<'db>> {
        let db = self.cx.db();
        let fim = self.cx.import_map();
        match self.body {
            Some((func, scope)) => {
                // A local class's declaration statement is in the outer
                // body. Fields of the intervening classes shadow variables
                // in that body. Imports come only after body lookup.
                let file = self.cx.file().file_id(db);
                for &owner in &self.enclosing {
                    let members =
                        vlie_name_resolution::members_over_type_closure(db, owner, name, file);
                    if let Some(field) = vlie_name_resolution::without_functions(db, file, members)
                        .into_iter()
                        .next()
                    {
                        return Some(field);
                    }
                }
                let body = vlie_hir_queries::function_body(db, func);
                vlie_inference_bodies::resolve_name_in_body(
                    db,
                    &fim,
                    func,
                    &body,
                    scope,
                    name,
                    vlie_name_resolution::Namespace::Value,
                    &vlie_inference_bodies::InferredFacts,
                )
                .first()
                .cloned()
            }
            None => vlie_name_resolution::resolve_name_in_class(
                db,
                &fim,
                self.cx.file().file_id(db),
                &self.enclosing,
                name,
                vlie_name_resolution::Namespace::Value,
            )
            .first()
            .cloned(),
        }
    }

    /// Whether `name` names a class a body declares, which the type resolver
    /// of declarations doesn't see.
    fn local_type(&self, name: &str) -> bool {
        let Some((func, scope)) = self.body else {
            return false;
        };
        let db = self.cx.db();
        let fim = self.cx.import_map();
        let body = vlie_hir_queries::function_body(db, func);
        vlie_inference_bodies::resolve_name_in_body(
            db,
            &fim,
            func,
            &body,
            scope,
            name,
            vlie_name_resolution::Namespace::Type,
            &vlie_inference_bodies::InferredFacts,
        )
        .iter()
        .any(|found| match found {
            vlie_name_resolution::ResolvedName::Type(tid) => matches!(
                tid.origin(db),
                vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. }
            ),
            _ => false,
        })
    }

    /// What the name `value`, a name or a qualified name, denotes, or `None`
    /// when the scope can't tell: a name in a body, a parameter, a name
    /// whose qualifier is a variable, or a longer name that may start with
    /// a package.
    fn resolve(&self, value: &SyntaxNode) -> Option<Lookup<'db>> {
        if !self.readable() {
            return None;
        }
        let segments = name_segments(value)?;
        let (first, first_at, _) = segments.first()?;
        if self.parameters.contains(first) {
            return None;
        }
        let db = self.cx.db();
        let file = self.cx.file().file_id(db);
        // A variable first: a local of the body, a field of an enclosing
        // class or a static import.
        if let Some(found) = self.variable(first) {
            // A qualified name whose qualifier is a variable selects from
            // the variable's type, which only inference reads.
            return (segments.len() == 1).then_some(Lookup::Found(found));
        }
        if self.local_type(first) {
            return None;
        }
        // Then the longest prefix that names a type, through the type
        // resolver every other type reference goes through.
        let (last, last_at, dot) = segments.last()?;
        for end in (1..segments.len()).rev() {
            let (qualifier, name) = segments[..end].split_at(end - 1);
            let type_ref = TypeRef::named(
                qualifier
                    .iter()
                    .map(|(s, _, _)| Name::new(s.as_str()))
                    .collect::<Vec<_>>(),
                Name::new(name[0].0.as_str()),
            );
            let Some(owner) = self.cx.resolve_type_ref_at(&self.annotation, &type_ref) else {
                continue;
            };
            // A member of a member of the type is past what this reads.
            if end != segments.len() - 1 {
                return None;
            }
            let members = vlie_name_resolution::members_over_type_closure(db, owner, last, file);
            return Some(match members.first() {
                Some(found) => Lookup::Found(found.clone()),
                // A nested type of that name is a type, not a variable,
                // which javac reports otherwise.
                None if !matches!(
                    vlie_name_resolution::resolve_nested_type_in(
                        db,
                        vlie_declaration_index::ClassViewKey::of_file(db, file),
                        owner,
                        last,
                    ),
                    vlie_declaration_index::NestedLookup::Absent
                ) =>
                {
                    return None;
                }
                None => Lookup::NoMember {
                    at: *last_at,
                    dot: *dot,
                    name: last.clone(),
                    owner,
                },
            });
        }
        // No prefix names a variable or a type. The qualifier of a value's
        // last segment is a variable or a type, never a package, so a name
        // of one or two segments is unresolved at its first.
        if segments.len() <= 2 {
            return (segments.len() == 1
                || !vlie_declaration_index::package_exists(db, vlie_core::Language::Java, first))
            .then(|| Lookup::NoFirst {
                at: *first_at,
                name: first.clone(),
            });
        }
        // A longer one is a type of a package (JLS 6.5.5.2), the segment
        // before the last named in the package the segments before it name,
        // as javac's `Attr.visitSelect` reads the qualifier with a package
        // allowed. javac finds a package to exist once it has read a type of
        // it, and never reports one named `java` missing.
        let (type_name, type_at, type_dot) = &segments[segments.len() - 2];
        let package_segments = &segments[..segments.len() - 2];
        let package = package_segments
            .iter()
            .map(|(s, _, _)| s.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let exists = package_segments
            .last()
            .is_some_and(|(s, _, _)| s.as_str() == "java")
            || vlie_declaration_index::package_declares_types(db, &package);
        Some(if exists {
            Lookup::NoType {
                at: *type_at,
                dot: *type_dot,
                name: type_name.clone(),
            }
        } else {
            Lookup::NoPackage {
                at: package_segments
                    .iter()
                    .map(|(_, at, _)| *at)
                    .reduce(|a, b| a.cover(b))
                    .unwrap_or(*type_at),
                dot: *type_dot,
                package: SmolStr::new(package),
            }
        })
    }
}

/// The body that holds `annotation` and the scope of the statement it
/// modifies: the innermost statement around it that a body of the file maps,
/// a local variable's declaration or a local class's.
fn statement_scope<'db>(
    cx: &SemanticContext<'db>,
    annotation: &SyntaxNode,
) -> Option<(
    rowan::TextRange,
    vlie_analysis_semantic_context::semantic::StatementScope<'db>,
)> {
    let sites = cx.body_sites();
    annotation.ancestors().find_map(|node| {
        // A local variable's declaration maps each of its declarators, which
        // its annotations stand outside of.
        let statement = if node.kind() == SyntaxKind::LOCAL_VAR_DECL {
            node.children()
                .find(|c| c.kind() == SyntaxKind::DECLARATOR)
                .unwrap_or(node)
        } else {
            node
        };
        let range = statement.text_range();
        sites
            .statements
            .get(&(range, statement.kind()))
            .map(|&scope| (range, scope))
    })
}

/// Each segment of a name or a qualified name, with the range of its
/// identifier and the `.` before it.
fn name_segments(
    value: &SyntaxNode,
) -> Option<Vec<(SmolStr, rowan::TextRange, Option<rowan::TextSize>)>> {
    let mut segments = Vec::new();
    let mut node = value.clone();
    loop {
        match node.kind() {
            SyntaxKind::NAME_EXPR => {
                let name_ref = node.children().find(|c| c.kind() == SyntaxKind::NAME_REF)?;
                let ident = ident_token(&name_ref)?;
                segments.push((SmolStr::new(ident.text()), ident.text_range(), None));
                break;
            }
            SyntaxKind::FIELD_ACCESS_EXPR => {
                let mut children = node.children();
                let inner = children.next()?;
                let name_ref = children.find(|c| c.kind() == SyntaxKind::NAME_REF)?;
                let ident = ident_token(&name_ref)?;
                let dot = node
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::DOT)
                    .map(|t| t.text_range().start());
                segments.push((SmolStr::new(ident.text()), ident.text_range(), dot));
                node = inner;
            }
            _ => return None,
        }
    }
    segments.reverse();
    Some(segments)
}

fn ident_token(node: &SyntaxNode) -> Option<vlie_parse_queries::SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

fn ident_of(node: &SyntaxNode) -> Option<SmolStr> {
    ident_token(node).map(|t| SmolStr::new(t.text()))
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
                            let diagnostic = Diagnostic::with_args(
                                DiagnosticKind::UnresolvedField,
                                at,
                                [name, owner],
                            );
                            out.push(match dot {
                                Some(dot) => diagnostic.with_reported_at(dot),
                                None => diagnostic,
                            });
                        }
                        Some(Lookup::NoPackage { at, dot, package }) => {
                            let diagnostic = Diagnostic::with_args(
                                DiagnosticKind::UnresolvedQualifierSegment,
                                at,
                                [package],
                            );
                            out.push(match dot {
                                Some(dot) => diagnostic.with_reported_at(dot),
                                None => diagnostic,
                            });
                        }
                        Some(Lookup::NoType { at, dot, name }) => {
                            let diagnostic = Diagnostic::with_args(
                                DiagnosticKind::UnresolvedTypeRef,
                                at,
                                [name],
                            );
                            out.push(match dot {
                                Some(dot) => diagnostic.with_reported_at(dot),
                                None => diagnostic,
                            });
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

/// The outermost names and qualified names in an element value, through the
/// operators, parentheses, casts and braces it may hold; a nested annotation
/// is checked on its own. A value no annotation can hold, such as a call, is
/// J15029 alone, as javac attributes nothing in it.
/// Each field or enum constant a name in `annotation`'s element values
/// denotes, with its name and where javac reports a use of it: from the `.`
/// that selects it, or the simple name. Empty where javac doesn't attribute
/// the values or the value scope can't be read whole.
pub(super) fn value_members<'db>(
    cx: &SemanticContext<'db>,
    annotation: &SyntaxNode,
) -> Vec<(TypeId<'db>, u32, SmolStr, rowan::TextRange)> {
    if !super::annotations::attributed_by_javac(annotation) {
        return Vec::new();
    }
    let scope = ValueScope::of(cx, annotation);
    if !scope.readable() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for pair in element_values(annotation) {
        for value in &pair.values {
            for name in value_names(value) {
                let Some(Lookup::Found(vlie_name_resolution::ResolvedName::Member {
                    owner,
                    member_index,
                })) = scope.resolve(&name)
                else {
                    continue;
                };
                let Some((last, range, dot)) = name_segments(&name).and_then(|s| s.last().cloned())
                else {
                    continue;
                };
                let at = rowan::TextRange::new(dot.unwrap_or(range.start()), range.end());
                out.push((owner, member_index, last, at));
            }
        }
    }
    out
}

fn value_names(value: &SyntaxNode) -> Vec<SyntaxNode> {
    let mut out = Vec::new();
    if !allowable(value) {
        return out;
    }
    let mut stack = vec![value.clone()];
    while let Some(node) = stack.pop() {
        match node.kind() {
            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => {
                if name_segments(&node).is_some() {
                    out.push(node);
                }
            }
            SyntaxKind::ANNOTATION | SyntaxKind::CLASS_LITERAL_EXPR => {}
            _ => stack.extend(node.children()),
        }
    }
    out.reverse();
    out
}

fn combine(a: Constness, b: Constness) -> Constness {
    match (a, b) {
        (Constness::NotConstant, _) | (_, Constness::NotConstant) => Constness::NotConstant,
        (Constness::Unknown, _) | (_, Constness::Unknown) => Constness::Unknown,
        _ => Constness::Constant,
    }
}

/// A dotted name expression read as a type name, such as the qualifier of
/// `Q.f` or the type of `Q.class`.
pub(super) fn qualifier_type_ref(qualifier: &SyntaxNode) -> Option<TypeRef> {
    let mut segments = Vec::new();
    let mut node = qualifier.clone();
    loop {
        match node.kind() {
            SyntaxKind::NAME_EXPR => {
                segments.push(
                    node.children()
                        .find(|c| c.kind() == SyntaxKind::NAME_REF)
                        .and_then(|n| nameref_ident(&n))?,
                );
                break;
            }
            SyntaxKind::FIELD_ACCESS_EXPR => {
                let mut children = node.children();
                let inner = children.next()?;
                segments.push(
                    children
                        .find(|c| c.kind() == SyntaxKind::NAME_REF)
                        .and_then(|n| nameref_ident(&n))?,
                );
                node = inner;
            }
            _ => return None,
        }
    }
    segments.reverse();
    let name = segments.pop()?;
    Some(TypeRef::named(
        segments
            .iter()
            .map(|s| Name::new(s.as_str()))
            .collect::<Vec<_>>(),
        Name::new(name.as_str()),
    ))
}

/// Whether an element value is an expression an annotation can hold: built
/// of literals, names, class literals, casts and operators, with no call,
/// object or array creation, lambda, method reference, assignment, increment,
/// `instanceof`, `switch` or array access anywhere in it.
fn allowable(value: &SyntaxNode) -> bool {
    !value.descendants().any(|d| match d.kind() {
        SyntaxKind::CALL_EXPR
        | SyntaxKind::NEW_EXPR
        | SyntaxKind::NEW_ARRAY_EXPR
        | SyntaxKind::LAMBDA_EXPR
        | SyntaxKind::METHOD_REF_EXPR
        | SyntaxKind::ASSIGN_EXPR
        | SyntaxKind::POSTFIX_EXPR
        | SyntaxKind::INSTANCEOF_EXPR
        | SyntaxKind::SWITCH_EXPR
        | SyntaxKind::ARRAY_ACCESS_EXPR => true,
        SyntaxKind::UNARY_EXPR => d
            .children_with_tokens()
            .any(|e| matches!(e.kind(), SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS)),
        _ => false,
    })
}

/// Whether a literal expression is assignable to `elem` under Java assignment
/// conversion (JLS 5.1.2 widening plus JLS 5.2 constant narrowing to `byte`,
/// `short`, or `char`), or `None` for `null` and non-literal expressions.
fn literal_assignable(elem: ConstantTarget, value: &SyntaxNode) -> Option<bool> {
    if value.kind() != SyntaxKind::LITERAL_EXPR {
        return None;
    }
    let token = value
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| {
            matches!(
                t.kind(),
                SyntaxKind::INT_LITERAL
                    | SyntaxKind::LONG_LITERAL
                    | SyntaxKind::FLOAT_LITERAL
                    | SyntaxKind::DOUBLE_LITERAL
                    | SyntaxKind::BOOL_LITERAL
                    | SyntaxKind::CHAR_LITERAL
                    | SyntaxKind::STRING_LITERAL
                    | SyntaxKind::TEXT_BLOCK
            )
        })?;

    let to = match elem {
        ConstantTarget::String => {
            return Some(matches!(
                token.kind(),
                SyntaxKind::STRING_LITERAL | SyntaxKind::TEXT_BLOCK
            ));
        }
        ConstantTarget::Primitive(p) => java_primitive(p)?,
    };

    use vlie_type_model::PrimitiveType as P;
    Some(match token.kind() {
        SyntaxKind::BOOL_LITERAL => to == P::Boolean,
        SyntaxKind::STRING_LITERAL | SyntaxKind::TEXT_BLOCK => false,
        SyntaxKind::INT_LITERAL => match to {
            P::Int | P::Long | P::Float | P::Double => true,
            P::Byte | P::Short | P::Char => {
                parse_java_int_constant(token.text()).is_none_or(|c| c.fits(to))
            }
            _ => false,
        },
        SyntaxKind::LONG_LITERAL => matches!(to, P::Long | P::Float | P::Double),
        SyntaxKind::CHAR_LITERAL => match to {
            P::Char | P::Int | P::Long | P::Float | P::Double => true,
            P::Byte | P::Short => Constant::Char(
                vlie_parse_queries::lexer::java_literal::java_char_value(token.text()),
            )
            .fits(to),
            _ => false,
        },
        SyntaxKind::FLOAT_LITERAL => matches!(to, P::Float | P::Double),
        SyntaxKind::DOUBLE_LITERAL => to == P::Double,
        _ => true,
    })
}

fn java_primitive(p: vlie_item_tree::PrimitiveType) -> Option<vlie_type_model::PrimitiveType> {
    use vlie_item_tree::PrimitiveType as D;
    use vlie_type_model::PrimitiveType as T;
    Some(match p {
        D::Boolean => T::Boolean,
        D::Byte => T::Byte,
        D::Short => T::Short,
        D::Char => T::Char,
        D::Int => T::Int,
        D::Long => T::Long,
        D::Float => T::Float,
        D::Double => T::Double,
        _ => return None,
    })
}

/// Parse a Java `int` literal (decimal, `0x`, `0b`, or octal) into
/// `Constant::Int`, or `None` if it is out of `int` range (left to lexer/type
/// checks).
fn parse_java_int_constant(text: &str) -> Option<Constant> {
    let cleaned = text.trim_end_matches(['l', 'L']).replace('_', "");
    let (digits, radix, decimal) = if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        (hex, 16, false)
    } else if let Some(bin) = cleaned
        .strip_prefix("0b")
        .or_else(|| cleaned.strip_prefix("0B"))
    {
        (bin, 2, false)
    } else if cleaned.len() > 1 && cleaned.starts_with('0') {
        (&cleaned[1..], 8, false)
    } else {
        (cleaned.as_str(), 10, true)
    };
    let raw = u64::from_str_radix(digits, radix).ok()?;
    let val = if decimal {
        i32::try_from(raw).ok()?
    } else if raw <= u64::from(u32::MAX) {
        raw as u32 as i32
    } else {
        return None;
    };
    Some(Constant::Int(val))
}

/// The value category of a literal, or `None` for `null` and for anything
/// that is no literal.
fn literal_kind(value: &SyntaxNode) -> Option<ValueKind> {
    if value.kind() != SyntaxKind::LITERAL_EXPR {
        return None;
    }
    value
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find_map(|t| match t.kind() {
            SyntaxKind::INT_LITERAL | SyntaxKind::LONG_LITERAL => Some(ValueKind::Integral),
            SyntaxKind::FLOAT_LITERAL | SyntaxKind::DOUBLE_LITERAL => Some(ValueKind::Floating),
            SyntaxKind::BOOL_LITERAL => Some(ValueKind::Boolean),
            SyntaxKind::CHAR_LITERAL => Some(ValueKind::Char),
            // A text block is a string literal (JLS 3.10.6).
            SyntaxKind::STRING_LITERAL | SyntaxKind::TEXT_BLOCK => Some(ValueKind::Str),
            _ => None,
        })
}

/// An element type as its declaration writes it, for messages.
fn type_text(type_ref: &TypeRef) -> String {
    match type_ref.unannotated() {
        TypeRef::Primitive(p) => format!("{p:?}").to_lowercase(),
        TypeRef::Named { name, .. } => name.as_str().to_string(),
        TypeRef::Array { element, .. } => format!("{}[]", type_text(element)),
        _ => "its element type".to_string(),
    }
}

/// The component type of an array element type, as written.
fn component_text(type_ref: &TypeRef) -> String {
    match type_ref.unannotated() {
        TypeRef::Array { element, .. } => type_text(element),
        other => type_text(other),
    }
}
