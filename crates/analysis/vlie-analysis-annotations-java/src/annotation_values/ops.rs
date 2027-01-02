// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cast, unary, binary, and conditional typing rules for Java annotation
//! constant expressions (JLS 5.5, 15.21.3, 15.25.2, 15.29).

use vlie_inference_bodies::{Castability, castability};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::WellKnownType;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use vlie_analysis_semantic_context::semantic::common::resolve_class_including_local;

use super::ValueKind;
use super::eval::{Constness, EvalOutcome, EvalType, ValueChecker, combine};
use super::literals::{
    binary_numeric_promotion, is_integral, is_numeric, primitive_kind, unary_numeric_promotion,
};

impl<'db> ValueChecker<'_, 'db> {
    pub(super) fn apply_cast(
        &self,
        types: &[SyntaxNode],
        operand: EvalOutcome<'db>,
    ) -> EvalOutcome<'db> {
        let (oc, Some(operand_ty)) = operand else {
            return (Constness::Unknown, None);
        };
        if types.len() != 1 {
            return match operand_ty {
                EvalType::Null | EvalType::Str | EvalType::Reference(_) => {
                    (Constness::NotConstant, Some(EvalType::Reference(None)))
                }
                _ => (Constness::Unknown, None),
            };
        }
        let db = self.cx.db();
        let view = self.cx.view();
        let target_ref = vlie_item_tree::java_type_ref(&types[0]);
        match target_ref.unannotated() {
            TypeRef::Primitive(p) => {
                let ValueKind::Primitive(tp) = primitive_kind(*p) else {
                    return (Constness::Unknown, None);
                };
                match operand_ty {
                    EvalType::Primitive(op) if tp == PrimitiveType::Boolean => {
                        if op == PrimitiveType::Boolean {
                            (oc, Some(EvalType::Primitive(tp)))
                        } else {
                            (Constness::Unknown, None)
                        }
                    }
                    EvalType::Primitive(op) if is_numeric(tp) && is_numeric(op) => {
                        (oc, Some(EvalType::Primitive(tp)))
                    }
                    EvalType::Reference(Some(from_ty)) => {
                        // JLS 5.5: reference-to-primitive cast requires a
                        // checked narrowing/unboxing conversion (unchecked
                        // reference casts cannot be combined with unboxing).
                        if matches!(
                            castability(db, view, from_ty, Type::new_primitive(db, tp)),
                            Castability::Checked
                        ) {
                            (Constness::NotConstant, Some(EvalType::Primitive(tp)))
                        } else {
                            (Constness::Unknown, None)
                        }
                    }
                    _ => (Constness::Unknown, None),
                }
            }
            TypeRef::Named { .. } => {
                let Some(tid) =
                    resolve_class_including_local(self.cx, &self.scope.annotation, &target_ref)
                else {
                    return (Constness::Unknown, None);
                };
                let to_ty = Type::new(
                    db,
                    TypeKind::Applied {
                        base: tid,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                );
                if tid.is(db, WellKnownType::JavaLangString) {
                    match operand_ty {
                        EvalType::Str | EvalType::Null => (oc, Some(EvalType::Str)),
                        EvalType::Reference(Some(from_ty)) => {
                            if matches!(
                                castability(db, view, from_ty, to_ty),
                                Castability::Checked | Castability::Unchecked
                            ) {
                                (Constness::NotConstant, Some(EvalType::Str))
                            } else {
                                (Constness::Unknown, None)
                            }
                        }
                        _ => (Constness::Unknown, None),
                    }
                } else {
                    match operand_ty {
                        EvalType::Null => (
                            Constness::NotConstant,
                            Some(EvalType::Reference(Some(to_ty))),
                        ),
                        other => {
                            let Some(from_ty) = self.eval_type_as_type(other) else {
                                return (Constness::Unknown, None);
                            };
                            if matches!(
                                castability(db, view, from_ty, to_ty),
                                Castability::Checked | Castability::Unchecked
                            ) {
                                (
                                    Constness::NotConstant,
                                    Some(EvalType::Reference(Some(to_ty))),
                                )
                            } else {
                                (Constness::Unknown, None)
                            }
                        }
                    }
                }
            }
            TypeRef::Array { .. } => match operand_ty {
                EvalType::Null | EvalType::Reference(_) => {
                    (Constness::NotConstant, Some(EvalType::Reference(None)))
                }
                _ => (Constness::Unknown, None),
            },
            _ => (Constness::Unknown, None),
        }
    }

    pub(super) fn apply_unary(
        &self,
        op: SyntaxKind,
        operand: EvalOutcome<'db>,
    ) -> EvalOutcome<'db> {
        let (oc, ot) = operand;
        let Some((p, unboxed)) = ot.and_then(|t| self.unboxed_primitive(t)) else {
            return (Constness::Unknown, None);
        };
        let constness = if unboxed { Constness::NotConstant } else { oc };
        match op {
            SyntaxKind::PLUS | SyntaxKind::MINUS if is_numeric(p) => (
                constness,
                Some(EvalType::Primitive(unary_numeric_promotion(p))),
            ),
            SyntaxKind::TILDE if is_integral(p) => (
                constness,
                Some(EvalType::Primitive(unary_numeric_promotion(p))),
            ),
            SyntaxKind::BANG if p == PrimitiveType::Boolean => {
                (constness, Some(EvalType::Primitive(PrimitiveType::Boolean)))
            }
            _ => (Constness::Unknown, None),
        }
    }

    pub(super) fn apply_binary(
        &self,
        value: &SyntaxNode,
        op: SyntaxKind,
        lhs: EvalOutcome<'db>,
        rhs: EvalOutcome<'db>,
    ) -> EvalOutcome<'db> {
        let (lc, lt) = lhs;
        let (rc, rt) = rhs;
        let mut constness = combine(lc, rc);
        let (Some(lt), Some(rt)) = (lt, rt) else {
            return (Constness::Unknown, None);
        };
        match op {
            SyntaxKind::PLUS => {
                if (lt == EvalType::Str && rt != EvalType::Other)
                    || (rt == EvalType::Str && lt != EvalType::Other)
                {
                    if matches!(lt, EvalType::Reference(_) | EvalType::Null)
                        || matches!(rt, EvalType::Reference(_) | EvalType::Null)
                    {
                        constness = Constness::NotConstant;
                    }
                    return (constness, Some(EvalType::Str));
                }
                if let (Some((lp, lu)), Some((rp, ru))) =
                    (self.unboxed_primitive(lt), self.unboxed_primitive(rt))
                    && is_numeric(lp)
                    && is_numeric(rp)
                {
                    if lu || ru {
                        constness = Constness::NotConstant;
                    }
                    return (
                        constness,
                        Some(EvalType::Primitive(binary_numeric_promotion(lp, rp))),
                    );
                }
                (Constness::Unknown, None)
            }
            SyntaxKind::MINUS | SyntaxKind::STAR | SyntaxKind::SLASH | SyntaxKind::PERCENT => {
                let (Some((lp, lu)), Some((rp, ru))) =
                    (self.unboxed_primitive(lt), self.unboxed_primitive(rt))
                else {
                    return (Constness::Unknown, None);
                };
                if !is_numeric(lp) || !is_numeric(rp) {
                    return (Constness::Unknown, None);
                }
                if lu || ru {
                    constness = Constness::NotConstant;
                }
                let promoted = binary_numeric_promotion(lp, rp);
                if matches!(op, SyntaxKind::SLASH | SyntaxKind::PERCENT)
                    && matches!(promoted, PrimitiveType::Int | PrimitiveType::Long)
                    && constness == Constness::Constant
                    && matches!(self.eval_hir_constant(value), Some(None))
                {
                    constness = Constness::NotConstant;
                }
                (constness, Some(EvalType::Primitive(promoted)))
            }
            SyntaxKind::LT_LT | SyntaxKind::GT_GT | SyntaxKind::GT_GT_GT => {
                let (Some((lp, lu)), Some((rp, ru))) =
                    (self.unboxed_primitive(lt), self.unboxed_primitive(rt))
                else {
                    return (Constness::Unknown, None);
                };
                if !is_integral(lp) || !is_integral(rp) {
                    return (Constness::Unknown, None);
                }
                if lu || ru {
                    constness = Constness::NotConstant;
                }
                (
                    constness,
                    Some(EvalType::Primitive(unary_numeric_promotion(lp))),
                )
            }
            SyntaxKind::AMP | SyntaxKind::CARET | SyntaxKind::PIPE => {
                let (Some((lp, lu)), Some((rp, ru))) =
                    (self.unboxed_primitive(lt), self.unboxed_primitive(rt))
                else {
                    return (Constness::Unknown, None);
                };
                if lu || ru {
                    constness = Constness::NotConstant;
                }
                if lp == PrimitiveType::Boolean && rp == PrimitiveType::Boolean {
                    (constness, Some(EvalType::Primitive(PrimitiveType::Boolean)))
                } else if is_integral(lp) && is_integral(rp) {
                    (
                        constness,
                        Some(EvalType::Primitive(binary_numeric_promotion(lp, rp))),
                    )
                } else {
                    (Constness::Unknown, None)
                }
            }
            SyntaxKind::LT | SyntaxKind::LT_EQ | SyntaxKind::GT | SyntaxKind::GT_EQ => {
                let (Some((lp, lu)), Some((rp, ru))) =
                    (self.unboxed_primitive(lt), self.unboxed_primitive(rt))
                else {
                    return (Constness::Unknown, None);
                };
                if !is_numeric(lp) || !is_numeric(rp) {
                    return (Constness::Unknown, None);
                }
                if lu || ru {
                    constness = Constness::NotConstant;
                }
                (constness, Some(EvalType::Primitive(PrimitiveType::Boolean)))
            }
            SyntaxKind::EQ_EQ | SyntaxKind::BANG_EQ => {
                if matches!(lt, EvalType::Primitive(_)) || matches!(rt, EvalType::Primitive(_)) {
                    let (Some((lp, lu)), Some((rp, ru))) =
                        (self.unboxed_primitive(lt), self.unboxed_primitive(rt))
                    else {
                        return (Constness::Unknown, None);
                    };
                    if lu || ru {
                        constness = Constness::NotConstant;
                    }
                    if (is_numeric(lp) && is_numeric(rp))
                        || (lp == PrimitiveType::Boolean && rp == PrimitiveType::Boolean)
                    {
                        return (constness, Some(EvalType::Primitive(PrimitiveType::Boolean)));
                    }
                    return (Constness::Unknown, None);
                }
                if matches!(lt, EvalType::Null) && !matches!(rt, EvalType::Other)
                    || matches!(rt, EvalType::Null) && !matches!(lt, EvalType::Other)
                {
                    return (
                        Constness::NotConstant,
                        Some(EvalType::Primitive(PrimitiveType::Boolean)),
                    );
                }
                // JLS 15.21.3: two reference types are comparable only if one
                // converts to the other by casting conversion.
                let (Some(lt_ty), Some(rt_ty)) =
                    (self.eval_type_as_type(lt), self.eval_type_as_type(rt))
                else {
                    return (Constness::Unknown, None);
                };
                let db = self.cx.db();
                let view = self.cx.view();
                let comparable = matches!(
                    castability(db, view, lt_ty, rt_ty),
                    Castability::Checked | Castability::Unchecked
                ) || matches!(
                    castability(db, view, rt_ty, lt_ty),
                    Castability::Checked | Castability::Unchecked
                );
                if comparable {
                    (constness, Some(EvalType::Primitive(PrimitiveType::Boolean)))
                } else {
                    (Constness::Unknown, None)
                }
            }
            SyntaxKind::AMP_AMP | SyntaxKind::PIPE_PIPE => {
                let (Some((PrimitiveType::Boolean, lu)), Some((PrimitiveType::Boolean, ru))) =
                    (self.unboxed_primitive(lt), self.unboxed_primitive(rt))
                else {
                    return (Constness::Unknown, None);
                };
                if lu || ru {
                    constness = Constness::NotConstant;
                }
                (constness, Some(EvalType::Primitive(PrimitiveType::Boolean)))
            }
            _ => (Constness::Unknown, None),
        }
    }

    pub(super) fn apply_ternary(
        &self,
        then_expr: &SyntaxNode,
        else_expr: &SyntaxNode,
        cond: EvalOutcome<'db>,
        then_out: EvalOutcome<'db>,
        else_out: EvalOutcome<'db>,
    ) -> EvalOutcome<'db> {
        let (cc, ct) = cond;
        let (tc, tt) = then_out;
        let (ec, et) = else_out;
        let Some((PrimitiveType::Boolean, cond_unboxed)) =
            ct.and_then(|t| self.unboxed_primitive(t))
        else {
            return (Constness::Unknown, None);
        };
        let mut constness = combine(cc, combine(tc, ec));
        if cond_unboxed {
            constness = Constness::NotConstant;
        }
        let (Some(tk), Some(ek)) = (tt, et) else {
            return (Constness::Unknown, None);
        };
        if matches!(tk, EvalType::Primitive(_)) || matches!(ek, EvalType::Primitive(_)) {
            let (Some((tp, tu)), Some((ep, eu))) =
                (self.unboxed_primitive(tk), self.unboxed_primitive(ek))
            else {
                return (Constness::Unknown, None);
            };
            if tu || eu {
                constness = Constness::NotConstant;
            }
            if tp == PrimitiveType::Boolean && ep == PrimitiveType::Boolean {
                return (constness, Some(EvalType::Primitive(PrimitiveType::Boolean)));
            }
            if is_numeric(tp) && is_numeric(ep) {
                let result = match (tp, ep) {
                    (PrimitiveType::Byte, PrimitiveType::Short)
                    | (PrimitiveType::Short, PrimitiveType::Byte) => PrimitiveType::Short,
                    (
                        narrow @ (PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char),
                        PrimitiveType::Int,
                    ) if !eu
                        && ec == Constness::Constant
                        && self.const_int_fits(else_expr, narrow) =>
                    {
                        narrow
                    }
                    (
                        PrimitiveType::Int,
                        narrow @ (PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char),
                    ) if !tu
                        && tc == Constness::Constant
                        && self.const_int_fits(then_expr, narrow) =>
                    {
                        narrow
                    }
                    _ => binary_numeric_promotion(tp, ep),
                };
                return (constness, Some(EvalType::Primitive(result)));
            }
            return (Constness::Unknown, None);
        }
        let kind = match (tk, ek) {
            (k1, k2) if k1 == k2 && k1 != EvalType::Other => Some(k1),
            (EvalType::Str, EvalType::Null) | (EvalType::Null, EvalType::Str) => {
                Some(EvalType::Str)
            }
            _ => None,
        };
        (constness, kind)
    }
}

pub(super) fn unary_op(node: &SyntaxNode) -> Option<SyntaxKind> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| {
            matches!(
                t.kind(),
                SyntaxKind::PLUS | SyntaxKind::MINUS | SyntaxKind::TILDE | SyntaxKind::BANG
            )
        })
        .map(|t| t.kind())
}

pub(super) fn binary_op(node: &SyntaxNode) -> Option<SyntaxKind> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| {
            matches!(
                t.kind(),
                SyntaxKind::PLUS
                    | SyntaxKind::MINUS
                    | SyntaxKind::STAR
                    | SyntaxKind::SLASH
                    | SyntaxKind::PERCENT
                    | SyntaxKind::LT_LT
                    | SyntaxKind::GT_GT
                    | SyntaxKind::GT_GT_GT
                    | SyntaxKind::AMP
                    | SyntaxKind::CARET
                    | SyntaxKind::PIPE
                    | SyntaxKind::LT
                    | SyntaxKind::LT_EQ
                    | SyntaxKind::GT
                    | SyntaxKind::GT_EQ
                    | SyntaxKind::EQ_EQ
                    | SyntaxKind::BANG_EQ
                    | SyntaxKind::AMP_AMP
                    | SyntaxKind::PIPE_PIPE
            )
        })
        .map(|t| t.kind())
}
