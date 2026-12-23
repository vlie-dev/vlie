// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-order evaluation of a Java HIR body's constant expressions.

use rustc_hash::FxHashMap;
use vlie_def::{MemberItem, TypeRef, queries::item_tree};
use vlie_hir::{BindingId, BodyWithSourceMap, Expr, ExprId, FunctionLoc, Pat, Stmt};
use vlie_salsa::Db;
use vlie_types::PrimitiveType;
use vlie_types::constant::{
    BinaryOperator, Constant, UnaryOperator, binary_promotion, fold_binary, fold_unary,
};

use crate::import_map::FileImportMap;
use crate::types::{Namespace, ResolvedName};

use super::{
    BodyConstants, ConstType, assign, binary_operator, body_constants, const_type, field_constant,
    literal, unary_operator,
};

enum Task<'db> {
    Visit(ExprId<'db>),
    Resume {
        expr: ExprId<'db>,
        operand: ExprId<'db>,
        fold: Fold<'db>,
    },
}

const _: () = assert!(size_of::<Task<'static>>() <= 24);

enum Evaluation<'db> {
    Value(Constant),
    Operand(ExprId<'db>, Fold<'db>),
}

#[derive(Copy, Clone)]
enum Fold<'db> {
    BinaryLeft(BinaryOperator, ExprId<'db>),
    BinaryRight(BinaryOperator, ExprId<'db>),
    Unary(UnaryOperator),
    Cast(ConstType),
    Condition(ExprId<'db>, ExprId<'db>),
    Then(bool, ExprId<'db>),
    Else(bool, ExprId<'db>),
    Local(BindingId<'db>),
}

fn cast(value: &Constant, target: ConstType) -> Option<Constant> {
    match target {
        ConstType::Primitive(p) => value.cast(p),
        ConstType::String if matches!(value, Constant::String(_)) => Some(value.clone()),
        ConstType::String => None,
    }
}

/// The type of a conditional expression whose operands are the constants `a`
/// and `b` (JLS 15.25), or `None` for a reference conditional other than
/// two strings.
fn conditional_type(a: &Constant, b: &Constant) -> Option<ConstType> {
    use PrimitiveType as P;
    let (Some(pa), Some(pb)) = (a.primitive(), b.primitive()) else {
        return (matches!(a, Constant::String(_)) && matches!(b, Constant::String(_)))
            .then_some(ConstType::String);
    };
    if pa == pb {
        return Some(ConstType::Primitive(pa));
    }
    let narrow = |p| matches!(p, P::Byte | P::Short | P::Char);
    let ty = if matches!((pa, pb), (P::Byte, P::Short) | (P::Short, P::Byte)) {
        P::Short
    } else if narrow(pa) && pb == P::Int && b.fits(pa) {
        pa
    } else if narrow(pb) && pa == P::Int && a.fits(pb) {
        pb
    } else {
        binary_promotion(pa, pb)?
    };
    Some(ConstType::Primitive(ty))
}

/// Shares constant results across evaluations in one Java HIR body.
pub(super) struct Evaluator<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    fim: &'a FileImportMap<'db>,
    /// Each `final` local with an initializer: its declared type, `None` for
    /// an inferred `var`, and the initializer.
    locals: FxHashMap<BindingId<'db>, (Option<TypeRef>, ExprId<'db>)>,
    /// Each visited expression. Both pending and non-constant expressions
    /// have `None` entries so cyclic dependencies evaluate as non-constant.
    memo: FxHashMap<ExprId<'db>, Option<Constant>>,
    worklist: Vec<Task<'db>>,
}

impl<'a, 'db> Evaluator<'a, 'db> {
    /// Creates an empty evaluation memo and indexes the body's final locals.
    pub(super) fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
    ) -> Self {
        let body = &bwsm.body;
        // `var` declares an inferred type from the release that restricts
        // it (JLS 14.4.1), and names a type below it (JLS 3.9).
        let var_is_inferred = || {
            vlie_salsa::resolve_target_versions(db, func.file(db))
                .java
                .restricts_type_name("var")
        };
        let locals = body
            .stmts
            .iter()
            .filter_map(|(_, stmt)| {
                let Stmt::Let {
                    pat,
                    type_ref,
                    initializer: Some(init),
                    ..
                } = stmt
                else {
                    return None;
                };
                let Pat::Bind { binding, .. } = &body.pats[*pat] else {
                    return None;
                };
                let declared = type_ref
                    .clone()
                    .filter(|t| !(t.is_var() && var_is_inferred()));
                (!body.bindings[*binding].is_mutable).then_some((*binding, (declared, *init)))
            })
            .collect();
        Self {
            db,
            func,
            bwsm,
            fim,
            locals,
            memo: FxHashMap::default(),
            worklist: Vec::new(),
        }
    }

    /// Collects the constant expression and local-variable values for the body.
    pub(super) fn all(mut self) -> BodyConstants<'db> {
        for (expr, _) in self.bwsm.body.exprs.iter() {
            self.eval(expr);
        }
        let locals = self
            .locals
            .iter()
            .filter_map(|(&binding, (_, init))| {
                Some((binding, self.assign_local(binding, self.value(*init)?)?))
            })
            .collect();
        BodyConstants {
            locals,
            values: self
                .memo
                .into_iter()
                .filter_map(|(expr, value)| Some((expr, value?)))
                .collect(),
        }
    }

    /// Folds one expression and memoizes the dependencies it visits.
    pub(super) fn eval(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        if let Some(known) = self.memo.get(&expr) {
            return known.clone();
        }
        self.worklist.push(Task::Visit(expr));
        while let Some(task) = self.worklist.pop() {
            let (expr, next) = match task {
                Task::Visit(expr) => {
                    if self.memo.contains_key(&expr) {
                        continue;
                    }
                    // An operand that reaches this expression before it finishes
                    // sees it as non-constant, including through a local initializer.
                    self.memo.insert(expr, None);
                    (expr, self.start(expr))
                }
                Task::Resume {
                    expr,
                    operand,
                    fold,
                } => (expr, self.resume(operand, fold)),
            };
            match next {
                Some(Evaluation::Operand(operand, fold)) => {
                    self.worklist.push(Task::Resume {
                        expr,
                        operand,
                        fold,
                    });
                    self.worklist.push(Task::Visit(operand));
                }
                Some(Evaluation::Value(value)) => {
                    self.memo.insert(expr, Some(value));
                }
                None => {}
            }
        }
        self.value(expr).cloned()
    }

    fn value(&self, expr: ExprId<'db>) -> Option<&Constant> {
        self.memo.get(&expr)?.as_ref()
    }

    fn start(&self, expr: ExprId<'db>) -> Option<Evaluation<'db>> {
        use Evaluation::{Operand, Value};

        Some(match &self.bwsm.body.exprs[expr] {
            Expr::Literal(l) => Value(literal(&l.kind)?),
            Expr::BinaryOp { lhs, rhs, op } => {
                Operand(*lhs, Fold::BinaryLeft(binary_operator(*op)?, *rhs))
            }
            Expr::UnaryOp { expr, op } => Operand(*expr, Fold::Unary(unary_operator(*op))),
            Expr::Cast {
                expr, target_type, ..
            } => Operand(
                *expr,
                Fold::Cast(const_type(self.db, self.fim, target_type)?),
            ),
            Expr::If {
                condition,
                then_branch,
                else_branch: Some(else_branch),
            } => Operand(*condition, Fold::Condition(*then_branch, *else_branch)),
            Expr::LocalRef(binding) => return self.local_operand(*binding),
            Expr::Path(path) => return self.path(expr, &path.segments),
            Expr::FieldAccess { receiver, name } => {
                // `A.B.C.F` lowers as field accesses over the path `A`; the
                // whole chain of names is the qualified name of `F`.
                let mut names = vec![name.clone()];
                let mut at = *receiver;
                let path = loop {
                    match &self.bwsm.body.exprs[at] {
                        Expr::Path(path) => break path,
                        Expr::FieldAccess { receiver, name } => {
                            names.push(name.clone());
                            at = *receiver;
                        }
                        _ => return None,
                    }
                };
                let mut segments = path.segments.to_vec();
                segments.extend(names.into_iter().rev());
                return self.path(at, &segments);
            }
            _ => return None,
        })
    }

    fn resume(&self, operand: ExprId<'db>, fold: Fold<'db>) -> Option<Evaluation<'db>> {
        use Evaluation::{Operand, Value};

        // Schedule later operands only after earlier operands pass the same
        // checks as the fold. This preserves name and field query dependencies.
        let value = self.value(operand)?;
        Some(match fold {
            Fold::BinaryLeft(op, rhs) => Operand(rhs, Fold::BinaryRight(op, operand)),
            Fold::BinaryRight(op, lhs) => Value(fold_binary(op, self.value(lhs)?, value)?),
            Fold::Unary(op) => Value(fold_unary(op, value)?),
            Fold::Cast(target) => Value(cast(value, target)?),
            Fold::Condition(then_branch, else_branch) => {
                let Constant::Boolean(condition) = value else {
                    return None;
                };
                Operand(then_branch, Fold::Then(*condition, else_branch))
            }
            Fold::Then(condition, else_branch) => {
                Operand(else_branch, Fold::Else(condition, operand))
            }
            Fold::Else(condition, then_branch) => {
                let then_value = self.value(then_branch)?;
                let target = conditional_type(then_value, value)?;
                Value(cast(if condition { then_value } else { value }, target)?)
            }
            Fold::Local(binding) => Value(self.assign_local(binding, value)?),
        })
    }

    /// The names of the classes enclosing the body, outermost first.
    fn class_path(&self) -> Vec<smol_str::SmolStr> {
        let Some(sf) = self.db.lookup_file(self.func.file(self.db)) else {
            return Vec::new();
        };
        let tree = item_tree(self.db, sf);
        let Some(loc) = self.func.item_loc(self.db) else {
            return Vec::new();
        };
        let Some(vlie_def::Item::Class(top)) = tree.items.get(loc.top_level as usize) else {
            return Vec::new();
        };
        let mut class = top;
        let mut path = Vec::new();
        path.extend(
            class
                .name
                .as_ref()
                .map(|n| smol_str::SmolStr::new(n.as_str())),
        );
        for &index in loc.nesting.iter() {
            let Some(MemberItem::Nested(nested)) = class.members.get(index as usize) else {
                break;
            };
            class = nested;
            path.extend(
                class
                    .name
                    .as_ref()
                    .map(|n| smol_str::SmolStr::new(n.as_str())),
            );
        }
        path
    }

    fn local_operand(&self, binding: BindingId<'db>) -> Option<Evaluation<'db>> {
        let (_, init) = self.locals.get(&binding)?;
        Some(Evaluation::Operand(*init, Fold::Local(binding)))
    }

    fn assign_local(&self, binding: BindingId<'db>, value: &Constant) -> Option<Constant> {
        let (declared, _) = self.locals.get(&binding)?;
        match declared {
            None => Some(value.clone()),
            Some(ty) => assign(value.clone(), const_type(self.db, self.fim, ty)?),
        }
    }

    /// A simple name of a constant variable, or `TypeName.Identifier` naming
    /// a constant field (JLS 15.29).
    fn path(&self, at: ExprId<'db>, segments: &[smol_str::SmolStr]) -> Option<Evaluation<'db>> {
        let scope = self
            .bwsm
            .scopes
            .expr_scopes
            .get(&at)
            .copied()
            .unwrap_or(self.bwsm.scopes.root);
        if let [name] = segments {
            // Constant folding runs below inference, so a qualified anonymous
            // class's inherited members are unseen here (`WrittenSupertypes`).
            let candidates = crate::resolve_name_in_body(
                self.db,
                self.fim,
                self.func,
                self.bwsm,
                scope,
                name.as_str(),
                Namespace::Value,
                &crate::WrittenSupertypes,
            );
            return match candidates.first()? {
                ResolvedName::Local(binding) => self.local_operand(*binding),
                // A constant variable of the body that declares this local or
                // anonymous class stays a constant inside it (JLS 4.12.4).
                ResolvedName::Captured { owner, binding } => body_constants(self.db, *owner)
                    .local(*binding)
                    .cloned()
                    .map(Evaluation::Value),
                ResolvedName::Member {
                    owner,
                    member_index,
                } => field_constant(self.db, self.fim.file, *owner, *member_index)
                    .map(Evaluation::Value),
                _ => None,
            };
        }
        // The qualifier names a type: JLS 15.29 makes `TypeName.Identifier`
        // a constant, never a field read through a variable. A member type
        // of an enclosing class is in scope, so the type resolves there.
        let (field, qualifier) = segments.split_last()?;
        let (type_name, outer) = qualifier.split_last()?;
        let type_ref = TypeRef::named(
            outer
                .iter()
                .map(|s| vlie_def::Name::new(s.as_str()))
                .collect::<Vec<_>>(),
            vlie_def::Name::new(type_name.as_str()),
        );
        let owner = crate::resolve_type_ref_to_id_in_class_scope(
            self.db,
            self.fim,
            &type_ref,
            &self.class_path(),
        )?;
        let members = crate::members_over_type_closure(
            self.db,
            owner,
            field.as_str(),
            self.func.file(self.db),
        );
        members.iter().find_map(|m| match m {
            ResolvedName::Member {
                owner,
                member_index,
            } => {
                field_constant(self.db, self.fim.file, *owner, *member_index).map(Evaluation::Value)
            }
            _ => None,
        })
    }
}
