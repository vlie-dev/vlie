// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constant evaluator (JLS 15.29): which Java expressions are constant
//! expressions, and their values.
//!
//! It runs over HIR with name resolution and needs no type inference,
//! because a constant expression's type follows from its literals and the
//! declared types of the constant variables it reads (ADR-0389). Typing and
//! the flow graph both read it, so it lives here, below both.
//!
//! The `kotlin` module evaluates Kotlin's constant expressions, whose operators and
//! types differ. A constant field or `const val` of either language is a
//! constant in the other.

mod kotlin;

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_def::{MemberItem, TypeRef, queries::item_tree};
use vlie_hir::{
    BinaryOp, BindingId, BodyWithSourceMap, Expr, ExprId, FunctionLoc, LiteralKind, Pat, Stmt,
    UnaryOp, function_body,
};
use vlie_salsa::{Db, DeclOrigin, Language, TypeId, WellKnownType};
use vlie_types::PrimitiveType;
use vlie_types::constant::{
    BinaryOperator, Constant, UnaryOperator, binary_promotion, fold_binary, fold_unary,
};

use crate::import_map::{FileImportMap, file_import_map};
use crate::types::{Namespace, ResolvedName};

/// The constant value of each constant expression of one Java body.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BodyConstants<'db> {
    values: FxHashMap<ExprId<'db>, Constant>,
    /// The value of each constant variable the body declares, which a local
    /// or anonymous class declared in the body reads as a capture.
    locals: FxHashMap<BindingId<'db>, Constant>,
}

impl<'db> BodyConstants<'db> {
    /// The value of `expr`, or `None` when it isn't a constant expression.
    pub fn get(&self, expr: ExprId<'db>) -> Option<&Constant> {
        self.values.get(&expr)
    }

    /// The value of the local `binding` declares, or `None` when it isn't a
    /// constant variable (JLS 4.12.4).
    fn local(&self, binding: BindingId<'db>) -> Option<&Constant> {
        self.locals.get(&binding)
    }
}

/// The constant value of every constant expression in the Java body `func`;
/// empty for a body in another language.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is the HIR ids that key
// `BodyConstants`' maps (`ExprId`, `BindingId`, each a `la_arena::Idx<T>`), a
// foreign type Salsa does not implement the trait for, which the orphan rule
// keeps this crate from doing. An `Idx<T>` is a `u32` plus a
// `PhantomData<fn() -> T>` and holds no `T`, so it carries no
// database-lifetime borrow, and every value is an owned `Constant`.
#[salsa::tracked(returns(clone), lru = 128, unsafe(non_salsa_values))]
pub fn body_constants<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<BodyConstants<'db>> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return Arc::default();
    };
    if sf.language(db) != Language::Java {
        return Arc::default();
    }
    let bwsm = function_body(db, func);
    Arc::new(constants_of_body(db, func, &bwsm))
}

pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    body_constants::set_lru_capacity(db, cap);
}

/// The constant expressions of `bwsm`, a Java body lowered for `func`'s
/// scope but not `func`'s own body: the field initialization of a class,
/// which runs its field initializers and initializer blocks as one body.
pub fn constants_of_body<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> BodyConstants<'db> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return BodyConstants::default();
    };
    let fim = file_import_map(db, sf);
    let mut eval = Evaluator::new(db, func, bwsm, &fim);
    for (expr, _) in bwsm.body.exprs.iter() {
        eval.eval(expr);
    }
    let bindings: Vec<_> = eval.locals.keys().copied().collect();
    let locals = bindings
        .into_iter()
        .filter_map(|binding| Some((binding, eval.local(binding)?)))
        .collect();
    BodyConstants {
        locals,
        values: eval
            .memo
            .into_iter()
            .filter_map(|(expr, value)| Some((expr, value?)))
            .collect(),
    }
}

/// Evaluates the constant expressions of one Java body on demand, for a
/// caller that runs inside name resolution and so can't read
/// [`body_constants`]: that query resolves every name of the body, and a
/// name's scope can depend on whether a loop's condition is constant
/// (JLS 6.3.2, 14.22), so reading it from there would be a query cycle.
pub(crate) struct OnDemandConstants<'a, 'db>(Evaluator<'a, 'db>);

impl<'a, 'db> OnDemandConstants<'a, 'db> {
    pub(crate) fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
    ) -> Self {
        Self(Evaluator::new(db, func, bwsm, fim))
    }

    /// The value of `expr`, or `None` when it isn't a constant expression.
    pub(crate) fn eval(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        self.0.eval(expr)
    }
}

/// The value of `expr` in the Java body `func`, when it is a constant
/// expression.
pub fn constant_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
) -> Option<Constant> {
    body_constants(db, func).get(expr).cloned()
}

/// The value of `expr` in the Kotlin body `func`, when it is a constant
/// expression.
pub fn kotlin_constant_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
) -> Option<Constant> {
    kotlin::value(db, func, expr)
}

/// Whether a switch case's guard restricts the case: a case with a guard
/// that is not the constant expression `true` (JLS 14.11.1). A guard that is
/// a compile-time `true` leaves the case unguarded for coverage and
/// dominance, so every such check shares this classification.
pub fn is_restricting_guard<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    guard: Option<ExprId<'db>>,
) -> bool {
    guard.is_some_and(|g| constant_value(db, func, g) != Some(Constant::Boolean(true)))
}

fn field_constant_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&Option<Constant>>,
    _owner: TypeId<'db>,
    _member_index: u32,
) -> Option<Constant> {
    None
}

fn field_constant_cycle_recover<'db>(
    _db: &'db dyn Db,
    _cycle: &salsa::Cycle,
    _last: &Option<Constant>,
    _value: Option<Constant>,
    _owner: TypeId<'db>,
    _member_index: u32,
) -> Option<Constant> {
    None
}

/// The value of the field at `member_index` of `owner` when it is a constant
/// variable (JLS 4.12.4), as the analysis of file `from` lists `owner`'s
/// members: a classpath field reads the `ConstantValue` attribute of the
/// copy `from`'s compilation reads, whose members `member_index` counts
/// (ADR-0571), and a source field or `const val` when its initializer is a
/// constant expression, memoized per field.
pub fn field_constant<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Constant> {
    match owner.origin(db) {
        DeclOrigin::Bytecode => {
            vlie_def::type_decl_from(db, from, owner).member_constant(db, member_index)
        }
        DeclOrigin::Source(_) | DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. } => {
            source_field_constant(db, owner, member_index)
        }
        _ => None,
    }
}

/// The value of the source field at `member_index` of `owner` when it is a
/// constant variable (JLS 4.12.4): `final`, of primitive or `String` type,
/// and initialized by a constant expression, typed as the field is declared.
/// It reads the declarations every reader takes, so a field a processor
/// plugin adds is constant with the value the plugin gives it (ADR-0701).
/// Fields whose initializers read each other in a loop recover as not
/// constant. A Kotlin property is one when it is a `const val`.
#[salsa::tracked(
    returns(clone),
    cycle_fn = field_constant_cycle_recover,
    cycle_initial = field_constant_cycle_initial
)]
fn source_field_constant<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Constant> {
    match owner.origin(db) {
        DeclOrigin::Source(file) => {
            let sf = db.lookup_file(file)?;
            if sf.language(db) != Language::Java {
                return kotlin::property(db, file, owner, member_index);
            }
            let declarations = vlie_def::extensions::java_declarations(db, sf);
            let tree = &declarations.tree;
            let loc = vlie_def::locate_class_path(tree, &owner.fqn(db).class_path)?;
            let class = vlie_def::navigate_class_item(tree, &loc)?;
            let MemberItem::Field(field) = class.members.get(member_index as usize)? else {
                return None;
            };
            let added = declarations.synthetic(&loc, member_index);
            // An interface's fields are implicitly `final` (JLS 9.3).
            let is_final = field.modifiers.contains(vlie_def::Modifiers::FINAL)
                || matches!(
                    class.kind,
                    vlie_def::ClassKind::Interface | vlie_def::ClassKind::AnnotationDecl
                );
            if !is_final {
                return None;
            }
            let fim = file_import_map(db, sf);
            let declared = const_type(db, &fim, &field.type_ref)?;
            // A plugin's field has no initializer of its own: its declaration
            // stands at its cause's, whose initializer isn't its value.
            if let Some(added) = added {
                return assign(added.constant.clone()?, declared);
            }
            let func = FunctionLoc::of_member(db, file, loc, member_index);
            let init = function_body(db, func).body.body_expr?;
            assign(constant_value(db, func, init)?, declared)
        }
        DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. } => {
            let (declaring_func, class_index) = vlie_hir::declaring_body(db, owner)?;
            let sf = db.lookup_file(declaring_func.file(db))?;
            if sf.language(db) != Language::Java {
                return None;
            }
            let field = vlie_hir::local_or_anon_member_field(db, owner, member_index)?;
            let is_interface = matches!(owner.origin(db), DeclOrigin::Local { .. })
                && vlie_hir::local_class_item(db, owner).is_some_and(|c| {
                    matches!(
                        c.kind,
                        vlie_def::ClassKind::Interface | vlie_def::ClassKind::AnnotationDecl
                    )
                });
            let is_final = field.modifiers.contains(vlie_def::Modifiers::FINAL) || is_interface;
            if !is_final {
                return None;
            }
            let fim = file_import_map(db, sf);
            let declared = const_type(db, &fim, &field.type_ref)?;
            let parent = function_body(db, declaring_func);
            let (class, fields) = match owner.origin(db) {
                DeclOrigin::Anonymous { .. } => (
                    vlie_hir::InnerClass::Anonymous(class_index),
                    &parent
                        .body
                        .anonymous_classes
                        .get(class_index as usize)?
                        .bodies
                        .fields,
                ),
                DeclOrigin::Local { .. } => (
                    vlie_hir::InnerClass::Local(class_index),
                    &parent
                        .body
                        .local_classes
                        .get(class_index as usize)?
                        .bodies
                        .fields,
                ),
                _ => return None,
            };
            let field_idx = fields
                .iter()
                .position(|f| f.name.as_str() == field.name.as_str())?;
            let func = declaring_func.child(
                db,
                vlie_hir::InnerStep {
                    class,
                    member: vlie_hir::InnerMember::Field(field_idx as u32),
                },
            );
            let init = function_body(db, func).body.body_expr?;
            assign(constant_value(db, func, init)?, declared)
        }
        _ => None,
    }
}

/// The type of a constant variable: a primitive or `String`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ConstType {
    Primitive(PrimitiveType),
    String,
}

fn const_type<'db>(db: &'db dyn Db, fim: &FileImportMap<'db>, ty: &TypeRef) -> Option<ConstType> {
    use vlie_def::PrimitiveType as D;
    match ty.unannotated() {
        TypeRef::Primitive(p) => Some(ConstType::Primitive(match p {
            D::Boolean => PrimitiveType::Boolean,
            D::Byte => PrimitiveType::Byte,
            D::Short => PrimitiveType::Short,
            D::Char => PrimitiveType::Char,
            D::Int => PrimitiveType::Int,
            D::Long => PrimitiveType::Long,
            D::Float => PrimitiveType::Float,
            D::Double => PrimitiveType::Double,
            D::Void => return None,
        })),
        TypeRef::Named { .. } => {
            let tid = crate::resolve_type_ref_to_id(db, fim, ty)?;
            tid.is(db, WellKnownType::JavaLangString)
                .then_some(ConstType::String)
        }
        _ => None,
    }
}

/// Widening primitive conversion (JLS 5.1.2).
fn widens(from: PrimitiveType, to: PrimitiveType) -> bool {
    use PrimitiveType as P;
    matches!(
        (from, to),
        (P::Byte, P::Short | P::Int | P::Long | P::Float | P::Double)
            | (P::Short | P::Char, P::Int | P::Long | P::Float | P::Double)
            | (P::Int, P::Long | P::Float | P::Double)
            | (P::Long, P::Float | P::Double)
            | (P::Float, P::Double)
    )
}

/// The value a constant takes in a variable of type `target` by assignment
/// conversion (JLS 5.2): identity, widening, or narrowing of a `byte`,
/// `short`, `char` or `int` constant whose value fits.
fn assign(value: Constant, target: ConstType) -> Option<Constant> {
    let ConstType::Primitive(to) = target else {
        return matches!(value, Constant::String(_)).then_some(value);
    };
    let from = value.primitive()?;
    if from == to {
        return Some(value);
    }
    let narrows = matches!(
        to,
        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
    ) && value.fits(to);
    (widens(from, to) || narrows)
        .then(|| value.cast(to))
        .flatten()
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

fn binary_operator(op: BinaryOp) -> Option<BinaryOperator> {
    use BinaryOperator as B;
    Some(match op {
        BinaryOp::Add => B::Add,
        BinaryOp::Sub => B::Sub,
        BinaryOp::Mul => B::Mul,
        BinaryOp::Div => B::Div,
        BinaryOp::Mod => B::Rem,
        BinaryOp::And => B::CondAnd,
        BinaryOp::Or => B::CondOr,
        BinaryOp::BitAnd => B::BitAnd,
        BinaryOp::BitOr => B::BitOr,
        BinaryOp::Xor => B::BitXor,
        BinaryOp::Shl => B::Shl,
        BinaryOp::Shr => B::Shr,
        BinaryOp::UShr => B::UShr,
        BinaryOp::Eq => B::Eq,
        BinaryOp::Ne => B::Ne,
        BinaryOp::Lt => B::Lt,
        BinaryOp::Gt => B::Gt,
        BinaryOp::Le => B::Le,
        BinaryOp::Ge => B::Ge,
        _ => return None,
    })
}

fn unary_operator(op: UnaryOp) -> UnaryOperator {
    match op {
        UnaryOp::Plus => UnaryOperator::Plus,
        UnaryOp::Neg => UnaryOperator::Neg,
        UnaryOp::Not => UnaryOperator::Not,
        UnaryOp::BitNot => UnaryOperator::BitNot,
    }
}

fn literal(kind: &LiteralKind) -> Option<Constant> {
    Some(match kind {
        LiteralKind::Bool(b) => Constant::Boolean(*b),
        // An `int` literal holds its 32 bits; `2147483648` is legal only
        // under unary minus, which wraps back to `Integer.MIN_VALUE`.
        LiteralKind::Int(v) => Constant::Int(*v as i32),
        LiteralKind::Long(v) => Constant::Long(*v),
        LiteralKind::Float(v) => Constant::Float(*v),
        LiteralKind::Double(v) => Constant::Double(*v),
        LiteralKind::Char(c) => Constant::Char(*c),
        LiteralKind::String(s) => Constant::String(s.clone()),
        _ => return None,
    })
}

struct Evaluator<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    fim: &'a FileImportMap<'db>,
    /// Each `final` local with an initializer: its declared type, `None` for
    /// an inferred `var`, and the initializer.
    locals: FxHashMap<BindingId<'db>, (Option<TypeRef>, ExprId<'db>)>,
    /// Each expression evaluated so far; an entry is `None` while its value
    /// is being computed, so a local that reads itself is no constant.
    memo: FxHashMap<ExprId<'db>, Option<Constant>>,
}

impl<'a, 'db> Evaluator<'a, 'db> {
    fn new(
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
        }
    }

    fn eval(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        if let Some(known) = self.memo.get(&expr) {
            return known.clone();
        }
        self.memo.insert(expr, None);
        let value = self.compute(expr);
        self.memo.insert(expr, value.clone());
        value
    }

    fn compute(&mut self, expr: ExprId<'db>) -> Option<Constant> {
        match &self.bwsm.body.exprs[expr] {
            Expr::Literal(l) => literal(&l.kind),
            Expr::BinaryOp { lhs, rhs, op } => {
                let (lhs, rhs, op) = (*lhs, *rhs, binary_operator(*op)?);
                let l = self.eval(lhs)?;
                let r = self.eval(rhs)?;
                fold_binary(op, &l, &r)
            }
            Expr::UnaryOp { expr, op } => {
                let op = unary_operator(*op);
                fold_unary(op, &self.eval(*expr)?)
            }
            Expr::Cast {
                expr, target_type, ..
            } => {
                let target = const_type(self.db, self.fim, target_type)?;
                let value = self.eval(*expr)?;
                match target {
                    ConstType::Primitive(p) => value.cast(p),
                    ConstType::String => matches!(value, Constant::String(_)).then_some(value),
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch: Some(else_branch),
            } => {
                let (condition, then_branch, else_branch) =
                    (*condition, *then_branch, *else_branch);
                let Constant::Boolean(cond) = self.eval(condition)? else {
                    return None;
                };
                let a = self.eval(then_branch)?;
                let b = self.eval(else_branch)?;
                let ty = conditional_type(&a, &b)?;
                let chosen = if cond { a } else { b };
                match ty {
                    ConstType::Primitive(p) => chosen.cast(p),
                    ConstType::String => Some(chosen),
                }
            }
            Expr::LocalRef(binding) => self.local(*binding),
            Expr::Path(path) => {
                let segments = path.segments.clone();
                self.path(expr, &segments)
            }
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
                self.path(at, &segments)
            }
            _ => None,
        }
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

    fn local(&mut self, binding: BindingId<'db>) -> Option<Constant> {
        let (declared, init) = self.locals.get(&binding)?.clone();
        let value = self.eval(init)?;
        match declared {
            None => Some(value),
            Some(ty) => assign(value, const_type(self.db, self.fim, &ty)?),
        }
    }

    /// A simple name of a constant variable, or `TypeName.Identifier` naming
    /// a constant field (JLS 15.29).
    fn path(&mut self, at: ExprId<'db>, segments: &[smol_str::SmolStr]) -> Option<Constant> {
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
                ResolvedName::Local(binding) => self.local(*binding),
                // A constant variable of the body that declares this local or
                // anonymous class stays a constant inside it (JLS 4.12.4).
                ResolvedName::Captured { owner, binding } => {
                    body_constants(self.db, *owner).local(*binding).cloned()
                }
                ResolvedName::Member {
                    owner,
                    member_index,
                } => field_constant(self.db, self.fim.file, *owner, *member_index),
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
            } => field_constant(self.db, self.fim.file, *owner, *member_index),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    const SOURCE: &str = r#"
class C {
    static final int A = 1 + 2;
    static final byte B = 10;
    static final String S = "x" + A + 'c' + 1.5f + true;
    static final int NOT = Integer.parseInt("1");
    int notFinal = 3;
    static final long L = A * 2L;
    static final int T = true ? B : 1000;
    static final short SH = (short) 70000;
    static final int FROM_I = I.K + C.A;
    static final int VIA_NESTED = I.K;
    static final int VIA_OWN = C.A;
    static final char CH = (char) (B + 'a');
    static final boolean LESS = 1 < 2;
    static final int ONE = 1;
    static final int ONE_PLUS = ONE + 1;
    static boolean flag;
    static final boolean SHORT_CIRCUIT = false && flag;
    interface I { int K = 5; }
    void m() {
        final int x = A + 1;
        int y = 2;
        final var z = x * 2;
        long r = x + y;
        int div = 1 / 0;
        boolean cmp = 1.0 / 0 > 1e308;
    }
}
"#;

    /// The values javac 25 folds for these constant variables, and none for
    /// a field or local that isn't one (JLS 4.12.4, 15.29).
    #[test]
    fn constant_variables_fold_as_javac_folds_them() {
        // A `String` constant needs `java.lang.String` to resolve; the test
        // database has no JDK, so a source declaration stands in for it.
        let mut db = TestDb::new();
        let (sf, _) = db.add_java(SOURCE);
        db.add_java("package java.lang; public final class String {}");
        db.seal_workspace();
        let db = db.db();
        let class = vlie_def::resolve_type_id(db, "", "C").unwrap();
        let field = |name: &str| {
            let decl = vlie_def::type_decl(db, class);
            let index = decl
                .members(db)
                .iter()
                .find(|m| m.name.as_str() == name)
                .unwrap()
                .member_index;
            source_field_constant(db, class, index)
        };
        assert_eq!(field("A"), Some(Constant::Int(3)));
        assert_eq!(field("B"), Some(Constant::Byte(10)));
        assert_eq!(field("S"), Some(Constant::String("x3c1.5true".into())));
        assert_eq!(field("NOT"), None);
        assert_eq!(field("notFinal"), None);
        assert_eq!(field("L"), Some(Constant::Long(6)));
        assert_eq!(field("T"), Some(Constant::Int(10)));
        assert_eq!(field("SH"), Some(Constant::Short(4464)));
        assert_eq!(field("VIA_OWN"), Some(Constant::Int(3)));
        assert_eq!(field("VIA_NESTED"), Some(Constant::Int(5)));
        assert_eq!(field("FROM_I"), Some(Constant::Int(8)));
        assert_eq!(field("CH"), Some(Constant::Char(u16::from(b'k'))));
        // `1 < 2` and `K + 1` are constant expressions; `false && flag` isn't,
        // because a non-constant operand makes the whole one non-constant.
        assert_eq!(field("LESS"), Some(Constant::Boolean(true)));
        assert_eq!(field("ONE_PLUS"), Some(Constant::Int(2)));
        assert_eq!(field("SHORT_CIRCUIT"), None);

        // The locals of `m`, the class's member after its fields and `I`.
        let method_index = vlie_def::type_decl(db, class)
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == "m")
            .unwrap()
            .member_index;
        let func = FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_def::ItemLoc::top_level(0),
            method_index,
        );
        let bwsm = function_body(db, func);
        let consts = body_constants(db, func);
        let init_of = |name: &str| {
            bwsm.body.stmts.iter().find_map(|(_, stmt)| match stmt {
                Stmt::Let {
                    pat,
                    initializer: Some(init),
                    ..
                } => match &bwsm.body.pats[*pat] {
                    Pat::Bind { binding, .. }
                        if bwsm.body.bindings[*binding].name.as_str() == name =>
                    {
                        Some(consts.get(*init).cloned())
                    }
                    _ => None,
                },
                _ => None,
            })
        };
        assert_eq!(init_of("x"), Some(Some(Constant::Int(4))));
        assert_eq!(init_of("y"), Some(Some(Constant::Int(2))));
        assert_eq!(init_of("z"), Some(Some(Constant::Int(8))));
        // `y` isn't `final`, so `x + y` reads no constant variable.
        assert_eq!(init_of("r"), Some(None));
        // An integer division by zero is no constant expression.
        assert_eq!(init_of("div"), Some(None));
        assert_eq!(init_of("cmp"), Some(Some(Constant::Boolean(true))));
    }

    /// Fields whose initializers read each other recover as not constant.
    #[test]
    fn a_loop_of_field_initializers_is_not_constant() {
        let (mut db, _) = TestDb::single_java(
            "class D { static final int P = Q + 1; static final int Q = P + 1; }",
        );
        db.seal_workspace();
        let db = db.db();
        let class = vlie_def::resolve_type_id(db, "", "D").unwrap();
        assert_eq!(source_field_constant(db, class, 0), None);
        assert_eq!(source_field_constant(db, class, 1), None);
    }
}
