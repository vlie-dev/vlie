// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What new types change in a body besides those types: whether it compiles,
//! which methods it calls and what its operators do.

use rowan::TextRange;
use vlie_declaration_index::ClassViewKey;
use vlie_diagnostics::{Diagnostic, Severity};
use vlie_hir_queries::{
    BinaryOp, DefId, DefKind, Expr, ExprId, FunctionLoc, InferenceResult, MemberId,
};
use vlie_inference_bodies::BodyWithChanges;
use vlie_salsa::{Db, DeclOrigin, SourceFile};
use vlie_type_model::{PrimitiveType, Type, TypeKind};

use super::family::member_imports;
use crate::navigation::{symbol_view, type_decl};

/// One body of a file, inferred with the old types and with the new ones.
struct Compared<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    view: ClassViewKey<'db>,
    before: &'a InferenceResult<'db>,
    after: &'a InferenceResult<'db>,
}

/// The first place of the body `func` of `file` whose meaning isn't the same
/// `after` the change as `before` it, with what is different there.
pub(super) fn first_difference<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    func: FunctionLoc<'db>,
    before: &BodyWithChanges<'db>,
    after: &BodyWithChanges<'db>,
) -> Option<(TextRange, &'static str)> {
    let base = vlie_hir_queries::body_base_offset(db, func);
    let errors = |body: &BodyWithChanges<'db>| {
        body.result
            .diagnostics_at(base)
            .filter(|found| {
                vlie_salsa::diagnostic_level(db, file.file_id(db), found.kind) == Severity::Error
            })
            .collect::<Vec<_>>()
    };
    let known = errors(before);
    let is_known = |new: &Diagnostic| {
        known
            .iter()
            .any(|old| old.kind == new.kind && old.range == new.range)
    };
    if let Some(new) = errors(after).into_iter().find(|new| !is_known(new)) {
        return Some((new.range, "the code would not compile"));
    }
    let compared = Compared {
        db,
        file,
        view: symbol_view(db, file),
        before: &before.result,
        after: &after.result,
    };
    let body = vlie_hir_queries::function_body(db, func);
    let place = |expr: ExprId<'db>| {
        let source = body.source_map.expr_source(expr)?.as_ref()?;
        Some(source.file_range(base))
    };
    let whole = body.body.body_expr.and_then(place);
    let found = body.body.exprs.iter().find_map(|(id, expr)| {
        let is_undecided = after.undecided.contains(&id) && !before.undecided.contains(&id);
        let what = compared
            .difference(id, expr)
            .or(is_undecided.then_some("a call could mean another method"))?;
        let at = place(id).or(whole)?;
        Some((at, what))
    });
    found.or_else(|| {
        (before.declares != after.declares)
            .then_some(whole?)
            .map(|at| {
                (
                    at,
                    "a declaration without a written type would have another one",
                )
            })
    })
}

impl<'db> Compared<'_, 'db> {
    fn difference(&self, id: ExprId<'db>, expr: &Expr<'db>) -> Option<&'static str> {
        let targets = |body: &InferenceResult<'db>| -> Vec<Option<DefKind<'db>>> {
            [
                body.call_resolutions.get(id),
                body.field_resolutions.get(id),
                body.constructor_resolution(id),
                body.delegated_constructor(id),
                body.method_ref_resolution(id),
            ]
            .into_iter()
            .chain(body.operator_resolutions_of(id).map(Some))
            .map(|def: Option<&DefId<'db>>| def.map(|def| def.kind))
            .collect()
        };
        let (old, new) = (targets(self.before), targets(self.after));
        if old.len() != new.len()
            || old.iter().zip(&new).any(|pair| match pair {
                (Some(old), Some(new)) => !self.same_target(*old, *new),
                (None, None) => false,
                _ => true,
            })
        {
            return Some("a call would mean another method");
        }
        let known = |body: &InferenceResult<'db>| {
            body.expr_types
                .get(id)
                .is_some_and(|ty| !ty.has_error(self.db))
        };
        if known(self.before) && !known(self.after) {
            return Some("the type of an expression would not be known");
        }
        self.other_operation(expr)
            .then_some("an operator would give another result")
    }

    /// Whether a call of `new` in place of `old` does the same.
    fn same_target(&self, old: DefKind<'db>, new: DefKind<'db>) -> bool {
        if old == new {
            return true;
        }
        let (DefKind::Function(a), DefKind::Function(b)) = (old, new) else {
            return false;
        };
        let overrides = |below, above: DefKind<'db>| {
            crate::implementation::overridden(self.db, self.view, below).contains(&above)
        };
        overrides(new, old) || overrides(old, new) || self.widens(a, b)
    }

    /// Whether `new` is the version for a wider integer of the library method
    /// `old`, as `println(long)` is of `println(int)`: a library that
    /// declares one operation for each primitive type gives equal integers
    /// equal results.
    fn widens(&self, old: MemberId<'db>, new: MemberId<'db>) -> bool {
        let db = self.db;
        let library = |member: MemberId<'db>| {
            !matches!(
                member.owner.origin(db),
                DeclOrigin::Source(_) | DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            )
        };
        let name = |member: MemberId<'db>| {
            type_decl(db, self.view, member.owner)
                .member(db, member.index)
                .map(|member| member.name)
        };
        if !library(old) || !library(new) || name(old) != name(new) || name(old).is_none() {
            return false;
        }
        let class = |member: MemberId<'db>| {
            let kind = TypeKind::Applied {
                base: member.owner,
                args: Box::default(),
                outer: None,
            };
            Type::new(db, kind, vlie_type_model::Nullability::NotNull)
        };
        // Kotlin's `Int` and `Long` declare their operators themselves.
        let same_owner = old.owner == new.owner
            || is_wider_integer(self.primitive(class(old)), self.primitive(class(new)));
        let parameters = |member: MemberId<'db>| -> Vec<Option<Type<'db>>> {
            let imports = member_imports(db, member, self.file);
            crate::moniker::param_type_refs(db, self.view, member.owner, member.index)
                .iter()
                .map(|ty| {
                    vlie_inference_bodies::resolve_member_type_ref(
                        db,
                        &imports,
                        member.owner,
                        member.index,
                        ty,
                    )
                })
                .collect()
        };
        let (old, new) = (parameters(old), parameters(new));
        same_owner
            && old.len() == new.len()
            && old.iter().zip(&new).all(|pair| match pair {
                (Some(old), Some(new)) => {
                    old == new || is_wider_integer(self.primitive(*old), self.primitive(*new))
                }
                _ => false,
            })
    }

    fn primitive(&self, ty: Type<'db>) -> Option<PrimitiveType> {
        vlie_inference_bodies::primitive_of(self.db, ty)
    }

    /// The primitive that `ty` is or boxes.
    fn number(&self, ty: Type<'db>) -> Option<PrimitiveType> {
        self.primitive(ty).or_else(|| match ty.kind(self.db) {
            TypeKind::Applied { base, .. } => {
                vlie_inference_bodies::boxed_primitive_of(self.db, *base)
            }
            _ => None,
        })
    }

    /// Whether the operator of `expr` does another operation on the new types
    /// of its operands: another text for a number, another division, or the
    /// identity of boxes where it compared numbers.
    fn other_operation(&self, expr: &Expr<'db>) -> bool {
        let types = |operand: ExprId<'db>| {
            let before = self.before.expr_types.get(operand)?;
            Some((before, self.after.expr_types.get(operand)?))
        };
        let other_text = |operand: ExprId<'db>| {
            types(operand).is_some_and(|(before, after)| {
                match (self.number(before), self.number(after)) {
                    (Some(before), Some(after)) => {
                        before != after && !(is_integer(before) && is_integer(after))
                    }
                    _ => false,
                }
            })
        };
        let (left, right, op) = match expr {
            Expr::StringConcat(parts) => return parts.iter().copied().any(other_text),
            Expr::BinaryOp { lhs, rhs, op } => (*lhs, *rhs, *op),
            Expr::CompoundAssign { target, value, op } => (*target, *value, *op),
            _ => return false,
        };
        let (Some((left_before, left_after)), Some((right_before, right_after))) =
            (types(left), types(right))
        else {
            return false;
        };
        let numbers = |left, right| self.number(left).zip(self.number(right));
        let whole = |left, right| {
            numbers(left, right).map(|(left, right)| is_integer(left) && is_integer(right))
        };
        match op {
            BinaryOp::Add => {
                numbers(left_before, right_before).is_none()
                    && (other_text(left) || other_text(right))
            }
            BinaryOp::Div => whole(left_before, right_before) != whole(left_after, right_after),
            BinaryOp::Eq | BinaryOp::Ne if !self.file.language(self.db).is_kotlin() => {
                let by_value =
                    |left, right| self.primitive(left).or(self.primitive(right)).is_some();
                by_value(left_before, right_before) != by_value(left_after, right_after)
            }
            _ => false,
        }
    }
}

/// Whether `kind` holds integers that print as numbers.
fn is_integer(kind: PrimitiveType) -> bool {
    use PrimitiveType::{Byte, Int, Long, Short};
    matches!(kind, Byte | Short | Int | Long)
}

/// Whether every value of the integer type `old` is one of `new`.
fn is_wider_integer(old: Option<PrimitiveType>, new: Option<PrimitiveType>) -> bool {
    use PrimitiveType::{Byte, Int, Long, Short};
    let order = [Byte, Short, Int, Long];
    let rank = |kind: Option<PrimitiveType>| order.iter().position(|&k| Some(k) == kind);
    rank(old)
        .zip(rank(new))
        .is_some_and(|(old, new)| old <= new)
}
