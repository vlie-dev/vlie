// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-order evaluation of a Java HIR body's constant expressions.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_hir_queries::{BindingId, BodyWithSourceMap, Expr, ExprId, FunctionLoc, Stmt};
use vlie_item_tree::TypeRef;
use vlie_salsa::{Db, TypeId};
use vlie_type_model::PrimitiveType;
use vlie_type_model::constant::{
    BinaryOperator, Constant, UnaryOperator, binary_promotion, fold_binary, fold_unary,
};

use crate::import_map::FileImportMap;
use crate::resolve::ResolutionFacts;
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

/// Resolution facts carried by [`Evaluator`], allowing both full
/// [`ResolutionFacts`] and a single-body switch predicate without allocation.
#[derive(Copy, Clone)]
pub(super) enum ConstantFacts<'a, 'db> {
    Written,
    Facts(&'a dyn ResolutionFacts<'db>),
    Switches {
        func: FunctionLoc<'db>,
        is_enhanced: &'a dyn Fn(ExprId<'db>) -> bool,
    },
}

impl<'db> ResolutionFacts<'db> for ConstantFacts<'_, 'db> {
    fn switch_is_enhanced(
        &self,
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        switch: ExprId<'db>,
    ) -> bool {
        match *self {
            Self::Written => false,
            Self::Facts(facts) => facts.switch_is_enhanced(db, func, switch),
            Self::Switches {
                func: own,
                is_enhanced,
            } => func == own && is_enhanced(switch),
        }
    }
}

/// Shares constant results across evaluations in one Java HIR body.
pub(super) struct Evaluator<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    fim: &'a FileImportMap<'db>,
    facts: ConstantFacts<'a, 'db>,
    scope_base: rowan::TextSize,
    /// Each visited expression. Both pending and non-constant expressions
    /// have `None` entries so cyclic dependencies evaluate as non-constant.
    memo: FxHashMap<ExprId<'db>, Option<Constant>>,
    /// Memoized constants of enclosing bodies read through captured locals, so
    /// each enclosing body is evaluated at most once per evaluator.
    captured_owners: FxHashMap<FunctionLoc<'db>, Arc<BodyConstants<'db>>>,
    worklist: Vec<Task<'db>>,
}

impl<'a, 'db> Evaluator<'a, 'db> {
    /// Creates an empty evaluation memo using [`crate::WrittenFacts`].
    pub(super) fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
    ) -> Self {
        Self::with_facts(db, func, bwsm, fim, ConstantFacts::Written)
    }

    /// Creates an empty evaluation memo that resolves names under `facts`.
    pub(super) fn with_facts(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
        facts: ConstantFacts<'a, 'db>,
    ) -> Self {
        Self {
            db,
            func,
            bwsm,
            fim,
            facts,
            scope_base: rowan::TextSize::default(),
            memo: FxHashMap::default(),
            captured_owners: FxHashMap::default(),
            worklist: Vec::new(),
        }
    }

    /// Rebase file-positioned synthetic HIR into the declaration scope.
    pub(super) fn with_scope_base(mut self, scope_base: rowan::TextSize) -> Self {
        self.scope_base = scope_base;
        self
    }

    /// Collects the constant expression and local-variable values for the body.
    pub(super) fn all(mut self) -> BodyConstants<'db> {
        for (expr, _) in self.bwsm.body.exprs.iter() {
            self.eval(expr);
        }
        let locals = self
            .bwsm
            .body
            .local_declarations
            .iter()
            .filter_map(|(binding, _)| {
                let (_, init) = self.final_local(binding)?;
                Some((binding, self.assign_local(binding, self.value(init)?)?))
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

    fn start(&mut self, expr: ExprId<'db>) -> Option<Evaluation<'db>> {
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
                Fold::Cast(const_type(self.db, target_type, |ty| {
                    self.class_named(*expr, ty)
                })?),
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

    /// The declared type and the initializer of `binding` when it is a
    /// `final` local with one, the type `None` for an inferred `var`. Read
    /// from [`vlie_hir_queries::Body::local_declarations`], so evaluating one loop
    /// condition never scans the body for its locals.
    fn final_local(&self, binding: BindingId<'db>) -> Option<(Option<&'a TypeRef>, ExprId<'db>)> {
        let body = &self.bwsm.body;
        let &stmt = body.local_declarations.get(binding)?;
        let Stmt::Let {
            type_ref,
            initializer: Some(init),
            ..
        } = &body.stmts[stmt]
        else {
            return None;
        };
        if body.bindings[binding].is_mutable {
            return None;
        }
        // `var` declares an inferred type from the release that restricts
        // it (JLS 14.4.1), and names a type below it (JLS 3.9).
        let declared = type_ref.as_ref().filter(|t| {
            !(t.is_var()
                && vlie_salsa::resolve_target_versions(self.db, self.func.file(self.db))
                    .java
                    .restricts_type_name("var"))
        });
        Some((declared, *init))
    }

    fn local_operand(&self, binding: BindingId<'db>) -> Option<Evaluation<'db>> {
        let (_, init) = self.final_local(binding)?;
        Some(Evaluation::Operand(init, Fold::Local(binding)))
    }

    fn assign_local(&self, binding: BindingId<'db>, value: &Constant) -> Option<Constant> {
        let (declared, init) = self.final_local(binding)?;
        match declared {
            None => Some(value.clone()),
            Some(ty) => assign(
                value.clone(),
                const_type(self.db, ty, |ty| self.class_named(init, ty))?,
            ),
        }
    }

    /// A simple name of a constant variable, or `TypeName.Identifier` naming
    /// a constant field (JLS 15.29).
    fn path(&mut self, at: ExprId<'db>, segments: &[smol_str::SmolStr]) -> Option<Evaluation<'db>> {
        let scope = self
            .bwsm
            .scopes
            .expr_scopes
            .get(&at)
            .copied()
            .unwrap_or(self.bwsm.scopes.root);
        if let [name] = segments {
            let candidates = crate::resolve_name_in_body(
                self.db,
                self.fim,
                self.func,
                self.bwsm,
                scope,
                name.as_str(),
                Namespace::Value,
                &self.facts,
            );
            return match candidates.first()? {
                ResolvedName::Local(binding) => self.local_operand(*binding),
                // A constant variable of the body that declares this local or
                // anonymous class stays a constant inside it (JLS 4.12.4).
                ResolvedName::Captured { owner, binding } => {
                    let db = self.db;
                    let facts = self.facts;
                    let constants =
                        self.captured_owners
                            .entry(*owner)
                            .or_insert_with(|| match facts {
                                ConstantFacts::Facts(facts) => {
                                    let owner_body = vlie_hir_queries::function_body(db, *owner);
                                    super::body_constants_with(db, *owner, &owner_body, facts)
                                }
                                ConstantFacts::Written | ConstantFacts::Switches { .. } => {
                                    body_constants(db, *owner)
                                }
                            });
                    constants.local(*binding).cloned().map(Evaluation::Value)
                }
                ResolvedName::Member {
                    owner,
                    member_index,
                } => field_constant(self.db, self.fim.file, *owner, *member_index)
                    .map(Evaluation::Value),
                _ => None,
            };
        }
        // JLS 6.5.2: if the leading identifier names a variable (local,
        // parameter, or field) in scope, the qualified name is an
        // `ExpressionName`, never `TypeName.Identifier`, and so not a
        // constant expression (JLS 15.29).
        let first = segments.first()?;
        let shadowed = crate::resolve_name_in_body(
            self.db,
            self.fim,
            self.func,
            self.bwsm,
            scope,
            first.as_str(),
            Namespace::Value,
            &self.facts,
        )
        .iter()
        .any(|candidate| match candidate {
            ResolvedName::Local(_) | ResolvedName::Captured { .. } => true,
            ResolvedName::Member {
                owner,
                member_index,
            } => self.is_variable_member(*owner, *member_index),
            _ => false,
        });
        if shadowed {
            return None;
        }
        // The qualifier names a type: JLS 15.29 makes `TypeName.Identifier`
        // a constant, never a field read through a variable. A member type
        // of an enclosing class is in scope, so the type resolves there.
        let (field, qualifier) = segments.split_last()?;
        let (type_name, outer) = qualifier.split_last()?;
        let type_ref = TypeRef::named(
            outer
                .iter()
                .map(|s| vlie_item_tree::Name::new(s.as_str()))
                .collect::<Vec<_>>(),
            vlie_item_tree::Name::new(type_name.as_str()),
        );
        let owner = self.class_named(at, &type_ref)?;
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
            } if self.is_static_field(*owner, *member_index) => {
                field_constant(self.db, self.fim.file, *owner, *member_index).map(Evaluation::Value)
            }
            _ => None,
        })
    }

    /// The class `ty` names where the expression `at` stands.
    fn class_named(&self, at: ExprId<'db>, ty: &TypeRef) -> Option<TypeId<'db>> {
        let position = self
            .bwsm
            .source_map
            .expr_source(at)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| {
                ptr.start_in_body()
                    .checked_sub(self.scope_base)
                    .unwrap_or_default()
            });
        crate::hierarchy::class_in_expression(self.db, self.fim, self.func, position, ty)
    }

    fn is_variable_member(&self, owner: TypeId<'db>, member_index: u32) -> bool {
        if vlie_hir_queries::is_local_or_anonymous(self.db, owner) {
            return vlie_hir_queries::local_or_anon_members(self.db, owner).is_some_and(
                |members| {
                    matches!(
                        members.get(member_index as usize),
                        Some(
                            vlie_item_tree::MemberItem::Field(_)
                                | vlie_item_tree::MemberItem::EnumConstant(_)
                        )
                    )
                },
            );
        }
        vlie_declaration_index::type_decl_from(self.db, self.fim.file, owner)
            .member(self.db, member_index)
            .is_some_and(|member| {
                matches!(
                    member.kind,
                    vlie_declaration_types::MemberDeclKind::Field { .. }
                        | vlie_declaration_types::MemberDeclKind::EnumConstant
                )
            })
    }

    fn is_static_field(&self, owner: TypeId<'db>, member_index: u32) -> bool {
        if vlie_hir_queries::is_local_or_anonymous(self.db, owner) {
            let Some(field) =
                vlie_hir_queries::local_or_anon_member_field(self.db, owner, member_index)
            else {
                return false;
            };
            let is_interface =
                matches!(owner.origin(self.db), vlie_salsa::DeclOrigin::Local { .. })
                    && vlie_hir_queries::local_class_item(self.db, owner).is_some_and(|c| {
                        matches!(
                            c.kind,
                            vlie_item_tree::ClassKind::Interface
                                | vlie_item_tree::ClassKind::AnnotationDecl
                        )
                    });
            return field.modifiers.contains(vlie_item_tree::Modifiers::STATIC) || is_interface;
        }
        let decl = vlie_declaration_index::type_decl_from(self.db, self.fim.file, owner);
        let Some(member) = decl.member(self.db, member_index) else {
            return false;
        };
        matches!(
            member.kind,
            vlie_declaration_types::MemberDeclKind::Field { .. }
        ) && (member.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
            || decl.kind(self.db).is_interface_like())
    }
}
