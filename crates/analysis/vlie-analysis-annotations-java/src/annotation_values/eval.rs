// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression-result typing and iterative constant-expression evaluation for
//! annotation values (JLS 15.29).

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::boxed_primitive_of;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::WellKnownType;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use vlie_analysis_semantic_context::semantic::SemanticContext;

use super::literals::{
    allowable, java_primitive, literal_assignable, literal_kind, parse_java_int_constant,
    value_compatible,
};
use super::ops::{binary_op, unary_op};
use super::scope::{FieldFacts, Lookup, ParamValueKind, ValueScope, field_facts};
use super::{ConstantTarget, ElementType, LocalKind, ValueKind};

/// Whether a value is constant, as far as the check can tell.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Constness {
    Constant,
    NotConstant,
    Unknown,
}

pub(super) fn combine(a: Constness, b: Constness) -> Constness {
    match (a, b) {
        (Constness::NotConstant, _) | (_, Constness::NotConstant) => Constness::NotConstant,
        (Constness::Unknown, _) | (_, Constness::Unknown) => Constness::Unknown,
        _ => Constness::Constant,
    }
}

/// Internal expression-result type retaining the attributed reference [`Type`]
/// so casts, reference equality, and wrapper unboxing validate JLS 5.5 / 15.21.3
/// conversions instead of reporting J15028 on type errors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum EvalType<'db> {
    Primitive(PrimitiveType),
    Str,
    Reference(Option<Type<'db>>),
    Null,
    Other,
}

impl<'db> EvalType<'db> {
    fn from_value_kind(kind: ValueKind, ty: Option<Type<'db>>) -> Self {
        match kind {
            ValueKind::Primitive(p) => Self::Primitive(p),
            ValueKind::Str => Self::Str,
            ValueKind::Reference => Self::Reference(ty),
            ValueKind::Null => Self::Null,
            ValueKind::Other => Self::Other,
        }
    }

    fn to_value_kind(self) -> ValueKind {
        match self {
            Self::Primitive(p) => ValueKind::Primitive(p),
            Self::Str => ValueKind::Str,
            Self::Reference(_) => ValueKind::Reference,
            Self::Null => ValueKind::Null,
            Self::Other => ValueKind::Other,
        }
    }
}

pub(super) type EvalOutcome<'db> = (Constness, Option<EvalType<'db>>);

/// Checks one element value against the element's type.
pub(super) struct ValueChecker<'a, 'db> {
    pub(super) cx: &'a SemanticContext<'db>,
    /// Where names in the value resolve.
    pub(super) scope: &'a ValueScope<'a, 'db>,
    /// The element's name, for messages.
    pub(super) element: &'a SmolStr,
    /// The type a single value of the element must have, as written.
    pub(super) type_text: SmolStr,
    /// How a local's value category is read, in the HIR tier.
    pub(super) local_kind: Option<&'a LocalKind<'a, 'db>>,
    /// Whether the value being checked reads a local.
    pub(super) read_local: std::cell::Cell<bool>,
}

impl<'db> ValueChecker<'_, 'db> {
    pub(super) fn check(
        &self,
        ty: &ElementType<'db>,
        value: &SyntaxNode,
        out: &mut Vec<Diagnostic>,
    ) {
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
                let typed_as_enum = facts.ty.is_some_and(|ty| {
                    matches!(ty.kind(self.cx.db()), TypeKind::Applied { base, .. } if base == enum_tid)
                });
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
        if let Some(compatible) =
            literal_assignable(elem, value).or_else(|| self.folded_literal_assignable(elem, value))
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
        self.read_local.set(false);
        let (constness, eval_ty) = self.eval_expr(value);
        if constness != Constness::NotConstant {
            return;
        }
        // Each tier reports the values it can type: the HIR tier those that
        // read a local, the semantic tier the others.
        if self.read_local.get() != self.local_kind.is_some() {
            return;
        }
        // A value whose type doesn't convert to the element's is a type
        // error first, which this code doesn't report.
        if eval_ty
            .is_some_and(|actual| value_compatible(self.cx, elem_kind, actual.to_value_kind()))
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NonConstantAnnotationValue,
                value.text_range(),
                [self.element.clone()],
            ));
        }
    }

    /// Look up the lowered HIR expression for `value` and evaluate its
    /// compile-time constant value. Returns `None` when no lowered expression
    /// maps `value`, `Some(None)` when the expression does not fold to a
    /// constant (such as integral division by zero), and `Some(Some(c))` when
    /// it folds.
    pub(super) fn eval_hir_constant(
        &self,
        value: &SyntaxNode,
    ) -> Option<Option<vlie_type_model::constant::Constant>> {
        let db = self.cx.db();
        let expression = std::iter::successors(Some(value.clone()), |node| {
            (node.kind() == SyntaxKind::PAREN_EXPR)
                .then(|| node.children().next())
                .flatten()
        })
        .last()?;
        let find_in = |func: vlie_hir_queries::FunctionLoc<'db>| {
            let body = vlie_hir_queries::function_body(db, func);
            let base = vlie_hir_queries::body_base_offset(db, func);
            body.source_map
                .expr_for_node(&expression, base)
                .map(|expr| (func, expr))
        };
        let (func, expr) = self
            .scope
            .body
            .map(|(func, _)| func)
            .and_then(find_in)
            .or_else(|| {
                self.cx
                    .annotation_body_at(&self.scope.annotation)
                    .and_then(find_in)
            })
            .or_else(|| {
                self.cx
                    .functions()
                    .into_iter()
                    .chain(vlie_hir_queries::file_field_initializers(
                        db,
                        self.cx.file(),
                    ))
                    .find_map(find_in)
            })?;
        Some(vlie_name_resolution::constant::constant_value(
            db, func, expr,
        ))
    }

    /// Constant expressions made from literals, including signed and
    /// parenthesized values, use the same assignment conversion as constant
    /// variables. Their lowered expressions already belong to an annotation
    /// value body or the enclosing function body.
    fn folded_literal_assignable(&self, elem: ConstantTarget, value: &SyntaxNode) -> Option<bool> {
        use vlie_constant_evaluation::java_conversions::{ConstType, assign};
        if self.local_kind.is_some()
            || value.descendants().any(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR
                )
            })
        {
            return None;
        }
        let constant = self.eval_hir_constant(value)??;
        let target = match elem {
            ConstantTarget::Primitive(primitive) => {
                ConstType::Primitive(java_primitive(primitive)?)
            }
            ConstantTarget::String => ConstType::String,
        };
        Some(assign(constant, target).is_some())
    }

    /// Whether `expr` is a compile-time constant `int` that fits in `narrow`
    /// (`byte`, `short`, or `char`) for JLS 15.25.2 conditional typing.
    pub(super) fn const_int_fits(&self, expr: &SyntaxNode, narrow: PrimitiveType) -> bool {
        if let Some(Some(constant)) = self.eval_hir_constant(expr) {
            return matches!(constant, vlie_type_model::constant::Constant::Int(_))
                && constant.fits(narrow);
        }
        let inner = std::iter::successors(Some(expr.clone()), |node| {
            (node.kind() == SyntaxKind::PAREN_EXPR)
                .then(|| node.children().next())
                .flatten()
        })
        .last();
        inner
            .and_then(|node| {
                (node.kind() == SyntaxKind::LITERAL_EXPR).then(|| {
                    node.children_with_tokens()
                        .filter_map(|e| e.into_token())
                        .find(|t| t.kind() == SyntaxKind::INT_LITERAL)
                        .and_then(|t| parse_java_int_constant(t.text()))
                })
            })
            .flatten()
            .is_some_and(|c| c.fits(narrow))
    }

    pub(super) fn eval_type_as_type(&self, et: EvalType<'db>) -> Option<Type<'db>> {
        let db = self.cx.db();
        match et {
            EvalType::Primitive(p) => Some(Type::new_primitive(db, p)),
            EvalType::Str => {
                let tid = vlie_declaration_index::resolve_type_id_in_view(
                    db,
                    self.cx.view(),
                    "java.lang",
                    "String",
                )?;
                Some(Type::new(
                    db,
                    TypeKind::Applied {
                        base: tid,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                ))
            }
            EvalType::Reference(ty) => ty,
            EvalType::Null | EvalType::Other => None,
        }
    }

    /// Extract a primitive type directly or by unboxing a boxed wrapper class.
    /// The boolean is `true` when unboxing occurred (making the expression
    /// non-constant under JLS 15.29).
    pub(super) fn unboxed_primitive(&self, et: EvalType<'db>) -> Option<(PrimitiveType, bool)> {
        match et {
            EvalType::Primitive(p) => Some((p, false)),
            EvalType::Reference(Some(ty)) => {
                let TypeKind::Applied { base, .. } = ty.kind(self.cx.db()) else {
                    return None;
                };
                boxed_primitive_of(self.cx.db(), *base).map(|p| (p, true))
            }
            _ => None,
        }
    }

    /// Iteratively evaluate whether `root` is a constant expression (JLS 15.29)
    /// together with its Java result [`EvalType`] on an explicit heap stack so
    /// arbitrarily deep expressions never overflow the call stack (`REQ-9889`).
    fn eval_expr(&self, root: &SyntaxNode) -> EvalOutcome<'db> {
        enum EvalFrame {
            Enter(SyntaxNode),
            Cast {
                types: Vec<SyntaxNode>,
            },
            Unary {
                op: SyntaxKind,
            },
            Binary {
                node: SyntaxNode,
                op: SyntaxKind,
            },
            Ternary {
                then_expr: SyntaxNode,
                else_expr: SyntaxNode,
            },
        }

        let mut frames = vec![EvalFrame::Enter(root.clone())];
        let mut results: Vec<EvalOutcome<'db>> = Vec::new();
        while let Some(frame) = frames.pop() {
            match frame {
                EvalFrame::Enter(mut node) => {
                    while node.kind() == SyntaxKind::PAREN_EXPR {
                        let Some(child) = node.children().next() else {
                            results.push((Constness::Unknown, None));
                            break;
                        };
                        node = child;
                    }
                    if node.kind() == SyntaxKind::PAREN_EXPR {
                        continue;
                    }
                    match node.kind() {
                        SyntaxKind::LITERAL_EXPR => results.push(match literal_kind(&node) {
                            Some(kind) => (
                                Constness::Constant,
                                Some(EvalType::from_value_kind(kind, None)),
                            ),
                            None => (Constness::NotConstant, Some(EvalType::Null)),
                        }),
                        SyntaxKind::CAST_EXPR => {
                            let is_type_node = |k: SyntaxKind| {
                                matches!(
                                    k,
                                    SyntaxKind::PRIMITIVE_TYPE
                                        | SyntaxKind::CLASS_TYPE
                                        | SyntaxKind::ARRAY_TYPE
                                        | SyntaxKind::WILDCARD_TYPE
                                        | SyntaxKind::VAR_TYPE
                                )
                            };
                            let types: Vec<SyntaxNode> =
                                node.children().filter(|c| is_type_node(c.kind())).collect();
                            let Some(operand) = node.children().find(|c| {
                                c.kind() != SyntaxKind::ANNOTATION && !is_type_node(c.kind())
                            }) else {
                                results.push((Constness::Unknown, None));
                                continue;
                            };
                            frames.push(EvalFrame::Cast { types });
                            frames.push(EvalFrame::Enter(operand));
                        }
                        SyntaxKind::UNARY_EXPR => {
                            let Some(op) = unary_op(&node) else {
                                results.push((Constness::Unknown, None));
                                continue;
                            };
                            let Some(child) = node.children().next() else {
                                results.push((Constness::Unknown, None));
                                continue;
                            };
                            frames.push(EvalFrame::Unary { op });
                            frames.push(EvalFrame::Enter(child));
                        }
                        SyntaxKind::BINARY_EXPR => {
                            let mut children = node.children();
                            let (Some(lhs), Some(rhs), Some(op)) =
                                (children.next(), children.next(), binary_op(&node))
                            else {
                                results.push((Constness::Unknown, None));
                                continue;
                            };
                            frames.push(EvalFrame::Binary { node, op });
                            frames.push(EvalFrame::Enter(rhs));
                            frames.push(EvalFrame::Enter(lhs));
                        }
                        SyntaxKind::TERNARY_EXPR => {
                            let mut children = node.children();
                            let (Some(cond), Some(then_expr), Some(else_expr)) =
                                (children.next(), children.next(), children.next())
                            else {
                                results.push((Constness::Unknown, None));
                                continue;
                            };
                            frames.push(EvalFrame::Ternary {
                                then_expr: then_expr.clone(),
                                else_expr: else_expr.clone(),
                            });
                            frames.push(EvalFrame::Enter(else_expr));
                            frames.push(EvalFrame::Enter(then_expr));
                            frames.push(EvalFrame::Enter(cond));
                        }
                        SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => {
                            results.push(self.eval_name(&node));
                        }
                        _ => results.push((Constness::Unknown, None)),
                    }
                }
                EvalFrame::Cast { types } => {
                    let operand = results.pop().unwrap_or((Constness::Unknown, None));
                    results.push(self.apply_cast(&types, operand));
                }
                EvalFrame::Unary { op } => {
                    let operand = results.pop().unwrap_or((Constness::Unknown, None));
                    results.push(self.apply_unary(op, operand));
                }
                EvalFrame::Binary { node, op } => {
                    let rhs = results.pop().unwrap_or((Constness::Unknown, None));
                    let lhs = results.pop().unwrap_or((Constness::Unknown, None));
                    results.push(self.apply_binary(&node, op, lhs, rhs));
                }
                EvalFrame::Ternary {
                    then_expr,
                    else_expr,
                } => {
                    let else_out = results.pop().unwrap_or((Constness::Unknown, None));
                    let then_out = results.pop().unwrap_or((Constness::Unknown, None));
                    let cond = results.pop().unwrap_or((Constness::Unknown, None));
                    results
                        .push(self.apply_ternary(&then_expr, &else_expr, cond, then_out, else_out));
                }
            }
        }
        results.pop().unwrap_or((Constness::Unknown, None))
    }

    fn eval_name(&self, value: &SyntaxNode) -> EvalOutcome<'db> {
        if let Some(param) = self.scope.parameter_value(value) {
            let kind = match param {
                ParamValueKind::Declared(kind) => kind,
                ParamValueKind::Inferred(func, binding) => {
                    self.read_local.set(true);
                    self.local_kind
                        .and_then(|local_kind| local_kind(func, binding))
                        .unwrap_or(ValueKind::Other)
                }
            };
            return (
                Constness::NotConstant,
                Some(EvalType::from_value_kind(kind, None)),
            );
        }
        match self.field(value) {
            Some(facts) => {
                let constness = if facts.constant {
                    Constness::Constant
                } else {
                    Constness::NotConstant
                };
                (
                    constness,
                    Some(EvalType::from_value_kind(facts.kind, facts.ty)),
                )
            }
            None => match self.local(value) {
                Some((kind, constness)) => (constness, Some(EvalType::from_value_kind(kind, None))),
                None => (Constness::Unknown, None),
            },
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
        let mut stack = vec![value.clone()];
        while let Some(node) = stack.pop() {
            match node.kind() {
                SyntaxKind::CLASS_LITERAL_EXPR => {}
                SyntaxKind::PAREN_EXPR => {
                    let Some(child) = node.children().next() else {
                        return false;
                    };
                    stack.push(child);
                }
                SyntaxKind::TERNARY_EXPR => {
                    let operands: Vec<SyntaxNode> = node.children().collect();
                    if operands.len() != 3 {
                        return false;
                    }
                    stack.push(operands[1].clone());
                    stack.push(operands[2].clone());
                }
                SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => {
                    let is_class = self.field(&node).is_some_and(|f| {
                        f.ty.is_some_and(|ty| {
                            matches!(ty.kind(self.cx.db()), TypeKind::Applied { base, .. }
                                if base.is(self.cx.db(), WellKnownType::JavaLangClass))
                        })
                    });
                    if !is_class {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// The field a simple or a qualified name in a value denotes, when the
    /// value scope resolves it to one.
    fn field(&self, value: &SyntaxNode) -> Option<FieldFacts<'db>> {
        match self.scope.resolve(value)? {
            Lookup::Found(vlie_name_resolution::ResolvedName::Member {
                owner,
                member_index,
            }) => field_facts(self.cx, owner, member_index)
                .filter(|facts| value.kind() == SyntaxKind::NAME_EXPR || facts.is_static),
            _ => None,
        }
    }
}
