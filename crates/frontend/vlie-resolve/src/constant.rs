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

mod java;
mod kotlin;

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_def::{MemberItem, TypeRef};
use vlie_hir::{
    BinaryOp, BindingId, BodyWithSourceMap, ExprId, FunctionLoc, LiteralKind, UnaryOp,
    function_body,
};
use vlie_salsa::{Db, DeclOrigin, Language, TypeId, WellKnownType};
use vlie_types::PrimitiveType;
use vlie_types::constant::{BinaryOperator, Constant, UnaryOperator};

use crate::import_map::{FileImportMap, file_import_map};
use crate::resolve::ResolutionFacts;

use self::java::{ConstantFacts, Evaluator};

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

/// Whether `bwsm` has any conditional Java pattern introduction whose
/// resolution can depend on inferred switch selector types.
fn has_conditional_patterns(bwsm: &BodyWithSourceMap<'_>) -> bool {
    bwsm.scopes
        .iter()
        .any(|(_, scope)| scope.introduced_by.is_some())
}

/// The constant expressions of a Java body, with positions relative to
/// the declaration that `func` names.
fn constants_of_body<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> BodyConstants<'db> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return BodyConstants::default();
    };
    let fim = file_import_map(db, sf);
    Evaluator::new(db, func, bwsm, &fim).all()
}

/// The constant expressions of a Java body, resolving names under `facts` so
/// pattern variables introduced after selector-enhanced switches shadow
/// constant fields of the same name (JLS 6.3.2, 14.11.2, 15.29).
pub fn constants_of_body_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> BodyConstants<'db> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return BodyConstants::default();
    };
    let fim = file_import_map(db, sf);
    Evaluator::with_facts(db, func, bwsm, &fim, ConstantFacts::Facts(facts)).all()
}

/// The constants in a synthesized Java field-initialization body. The
/// synthesized source map uses file offsets, while name resolution reads
/// the declaration scope of `func` in its own coordinates.
pub fn constants_of_file_positioned_body_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    scope_base: rowan::TextSize,
    facts: &dyn ResolutionFacts<'db>,
) -> BodyConstants<'db> {
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return BodyConstants::default();
    };
    let fim = file_import_map(db, sf);
    Evaluator::with_facts(db, func, bwsm, &fim, ConstantFacts::Facts(facts))
        .with_scope_base(scope_base)
        .all()
}

/// The constant values of `func`'s body `bwsm` under `facts`.
///
/// Reuses the Salsa-memoized [`body_constants`] query whenever `bwsm` has no
/// conditional pattern introductions (and `func` is outside any local or
/// anonymous class), avoiding recomputation while keeping `body_constants`
/// cycle-free below inference.
pub fn body_constants_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> Arc<BodyConstants<'db>> {
    if !has_conditional_patterns(bwsm) && func.inner_class(db).is_none() {
        return body_constants(db, func);
    }
    Arc::new(constants_of_body_with(db, func, bwsm, facts))
}

/// Evaluates the constant expressions of one Java body on demand, for a
/// caller that runs inside name resolution and so can't read
/// [`body_constants`]: that query resolves every name of the body, and a
/// name's scope can depend on whether a loop's condition is constant
/// (JLS 6.3.2, 14.22), so reading it from there would be a query cycle.
pub(crate) struct OnDemandConstants<'a, 'db>(Evaluator<'a, 'db>);

impl<'a, 'db> OnDemandConstants<'a, 'db> {
    pub(crate) fn with_switches(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
        is_enhanced: &'a dyn Fn(ExprId<'db>) -> bool,
    ) -> Self {
        Self(Evaluator::with_facts(
            db,
            func,
            bwsm,
            fim,
            ConstantFacts::Switches { func, is_enhanced },
        ))
    }

    pub(crate) fn with_facts(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        fim: &'a FileImportMap<'db>,
        facts: &'a dyn ResolutionFacts<'db>,
    ) -> Self {
        Self(Evaluator::with_facts(
            db,
            func,
            bwsm,
            fim,
            ConstantFacts::Facts(facts),
        ))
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

/// The value of `expr` in the Java body `func` under `facts`, using the
/// memoized [`body_constants`] query whenever `bwsm` has no conditional
/// pattern introductions and `func` is outside any local or anonymous class.
pub fn constant_value_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    fim: &FileImportMap<'db>,
    expr: ExprId<'db>,
    facts: &dyn ResolutionFacts<'db>,
) -> Option<Constant> {
    if !has_conditional_patterns(bwsm) && func.inner_class(db).is_none() {
        return constant_value(db, func, expr);
    }
    OnDemandConstants::with_facts(db, func, bwsm, fim, facts).eval(expr)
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

/// [`kotlin_constant_value`] in a body the caller holds, such as the one
/// inference walks.
pub fn kotlin_constant_value_in<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    fim: &FileImportMap<'db>,
    expr: ExprId<'db>,
) -> Option<Constant> {
    kotlin::value_in(db, func, bwsm, fim, expr)
}

/// Evaluate the root of a detached Kotlin default lowered in `func`'s
/// declaration scope, using its parameter's expected type.
pub fn kotlin_default_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    expected: &vlie_def::TypeRef,
) -> Option<Constant> {
    kotlin::default_value(db, func, body, expected)
}

/// Whether a switch case's guard restricts the case under `facts`: a case
/// with a guard that is not the constant expression `true` (JLS 14.11.1). A
/// guard that is a compile-time `true` leaves the case unguarded for coverage
/// and dominance, so every such check shares this classification.
pub fn is_restricting_guard_with<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    fim: &FileImportMap<'db>,
    guard: Option<ExprId<'db>>,
    facts: &dyn ResolutionFacts<'db>,
) -> bool {
    guard.is_some_and(|g| {
        constant_value_with(db, func, bwsm, fim, g, facts) != Some(Constant::Boolean(true))
    })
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
/// constant expression, memoized per declared field. Java readers of Kotlin
/// unsigned properties get the signed JVM field value.
pub fn field_constant<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Constant> {
    match owner.origin(db) {
        DeclOrigin::Bytecode => {
            let decl = vlie_def::type_decl_from(db, from, owner);
            if db
                .lookup_file(from)
                .is_some_and(|file| file.language(db) != Language::Java)
            {
                decl.kotlin_member_constant(db, from, owner, member_index)
            } else {
                decl.member_constant(db, member_index)
            }
        }
        DeclOrigin::Source(file)
            if db
                .lookup_file(file)
                .is_some_and(|file| file.language(db) != Language::Java)
                && let Some(reader) = db.lookup_file(from)
                && reader.language(db) == Language::Java =>
        {
            // Fields moved to an outer class or facade keep their initializer
            // in the Kotlin declaration. Use that declaration as the memo key.
            let view = vlie_def::ClassViewKey::of_file(db, from);
            let vlie_def::DeclaredMember::Member { owner, index } =
                vlie_def::declared_member(db, view, owner, member_index)
            else {
                return None;
            };
            let value = source_field_constant(db, owner, index)?;
            Some(match value {
                Constant::Unsigned(unsigned) => unsigned.jvm_value(),
                other => other,
            })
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
            let members = vlie_hir::local_or_anon_members(db, owner)?;
            let MemberItem::Field(field) = members.get(member_index as usize)? else {
                return None;
            };
            let ordinal = members[..member_index as usize]
                .iter()
                .filter(|member| matches!(member, MemberItem::Field(f) if f.name == field.name))
                .count();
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
                .enumerate()
                .filter(|(_, f)| {
                    f.cst_ptr.kind() != vlie_syntax_kind::SyntaxKind::ENUM_CONSTANT
                        && f.name.as_str() == field.name.as_str()
                })
                .nth(ordinal)?
                .0;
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
        LiteralKind::String(s) => Constant::String(s.clone().into()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use vlie_hir::{Binding, Body, Expr, Pat, Stmt};
    use vlie_salsa::TestDb;

    use super::*;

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
                    vlie_hir::Pat::Bind { binding, .. }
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

    #[test]
    fn folds_ten_thousand_left_nested_string_operands() {
        let (mut db, sf) = TestDb::single_java("class C { String s = \"a\"; }");
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
        let mut bwsm = (*function_body(db, func)).clone();
        let literal = bwsm.body.body_expr.unwrap();
        // Allocate directly in HIR to exercise evaluation independently of lowering.
        let mut root = literal;
        for _ in 1..10_000 {
            let rhs = bwsm.body.exprs.alloc(bwsm.body.exprs[literal].clone());
            root = bwsm.body.exprs.alloc(Expr::BinaryOp {
                lhs: root,
                rhs,
                op: BinaryOp::Add,
            });
        }
        let fim = file_import_map(db, sf);
        let mut evaluator =
            OnDemandConstants::with_facts(db, func, &bwsm, &fim, &crate::WrittenFacts);
        assert_eq!(
            evaluator.eval(root),
            Some(Constant::String("a".repeat(10_000).into()))
        );
    }

    /// Adds a final local and returns a reference to it for synthetic HIR tests.
    fn final_int_local<'db>(
        body: &mut Body<'db>,
        name: smol_str::SmolStr,
        initializer: ExprId<'db>,
    ) -> ExprId<'db> {
        let binding = body.bindings.alloc(Binding {
            name,
            is_mutable: false,
            annotations: Box::default(),
        });
        let pat = body.pats.alloc(Pat::Bind {
            binding,
            subpat: None,
        });
        let declaration = body.stmts.alloc(Stmt::Let {
            pat,
            type_ref: Some(TypeRef::Primitive(vlie_def::PrimitiveType::Int)),
            initializer: Some(initializer),
            delegate: None,
            is_mutable: false,
        });
        body.local_declarations.insert(binding, declaration);
        body.exprs.alloc(Expr::LocalRef(binding))
    }

    #[test]
    fn a_local_that_reads_itself_is_not_constant() {
        let (mut db, sf) = TestDb::single_java("class C { int seed = 1; }");
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
        let mut bwsm = (*function_body(db, func)).clone();
        let initializer = bwsm.body.body_expr.unwrap();
        let one = bwsm.body.exprs.alloc(bwsm.body.exprs[initializer].clone());
        let local = final_int_local(&mut bwsm.body, "x".into(), initializer);
        // Model `final int x = x + 1` with a resolved local reference so the
        // evaluator necessarily reaches its own in-progress memo entry.
        bwsm.body.exprs[initializer] = Expr::BinaryOp {
            lhs: local,
            rhs: one,
            op: BinaryOp::Add,
        };

        let fim = file_import_map(db, sf);
        let mut evaluator =
            OnDemandConstants::with_facts(db, func, &bwsm, &fim, &crate::WrittenFacts);
        assert_eq!(evaluator.eval(initializer), None);
        assert_eq!(evaluator.eval(local), None);
        assert_eq!(evaluator.eval(one), Some(Constant::Int(1)));
    }

    #[test]
    fn folds_a_chain_of_ten_thousand_final_locals() {
        let (mut db, sf) = TestDb::single_java("class C { int seed = 1; }");
        db.seal_workspace();
        let db = db.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), vlie_def::ItemLoc::top_level(0), 0);
        let mut bwsm = (*function_body(db, func)).clone();
        let mut value = bwsm.body.body_expr.unwrap();
        for index in 0..10_000 {
            value = final_int_local(&mut bwsm.body, smol_str::format_smolstr!("x{index}"), value);
        }

        let fim = file_import_map(db, sf);
        let mut evaluator =
            OnDemandConstants::with_facts(db, func, &bwsm, &fim, &crate::WrittenFacts);
        assert_eq!(evaluator.eval(value), Some(Constant::Int(1)));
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

    #[test]
    fn java_type_name_constant_respects_local_shadowing_and_static_modifier() {
        const JAVA_SRC: &str = r#"
class Holder {
    static final int STAT = 7;
    final int INST = 9;
    interface Iface {
        int IFACE_CONST = 11;
    }
    static final int OK_STATIC = Holder.STAT;
    static final int OK_IFACE = Iface.IFACE_CONST;
    static final int BAD_INSTANCE = Holder.INST;
    void m() {
        int unshadowed = Holder.STAT;
        Holder Holder = new Holder();
        int shadowed = Holder.STAT;
        int instAccess = Holder.INST;
    }
}
"#;
        let (mut db, sf) = TestDb::single_java(JAVA_SRC);
        db.seal_workspace();
        let db = db.db();
        let class = vlie_def::resolve_type_id(db, "", "Holder").unwrap();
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
        assert_eq!(field("OK_STATIC"), Some(Constant::Int(7)));
        assert_eq!(field("OK_IFACE"), Some(Constant::Int(11)));
        assert_eq!(
            field("BAD_INSTANCE"),
            None,
            "TypeName.Identifier must not fold a non-static field"
        );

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
        assert_eq!(init_of("unshadowed"), Some(Some(Constant::Int(7))));
        assert_eq!(
            init_of("shadowed"),
            Some(None),
            "a local variable named `Holder` shadows `TypeName` in `Holder.STAT` (JLS 6.5.2)"
        );
        assert_eq!(init_of("instAccess"), Some(None));
    }

    #[test]
    fn local_and_anonymous_duplicate_fields_resolve_each_member_index_to_own_initializer() {
        const SRC: &str = r#"
class Outer {
    void localDup() {
        class Local {
            static final int X = 1;
            static final int X = 2;
        }
    }
    void localEnumDup() {
        enum LocalEnum {
            A;
            static final int A = 7;
        }
    }
    void anonDup() {
        Object o = new Object() {
            static final int X = 10;
            static final int X = 20;
        };
    }
}
"#;
        let (mut db, sf) = TestDb::single_java(SRC);
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        let outer = vlie_def::resolve_type_id(db, "", "Outer").unwrap();
        let method_loc = |name: &str| {
            let idx = vlie_def::type_decl(db, outer)
                .members(db)
                .iter()
                .find(|m| m.name.as_str() == name)
                .unwrap()
                .member_index;
            FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(0), idx)
        };

        // 1. DeclOrigin::Local with duplicate FIELD_DECLs sharing a name.
        let local_func = method_loc("localDup");
        let local_body = function_body(db, local_func);
        let local_tid = vlie_hir::local_class_type_id(db, &local_body.body, local_func, 0).unwrap();
        let local_members = vlie_hir::local_or_anon_members(db, local_tid).unwrap();
        let local_x_indices: Vec<u32> = local_members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| match m {
                MemberItem::Field(f) if f.name.as_str() == "X" => Some(i as u32),
                _ => None,
            })
            .collect();
        assert_eq!(local_x_indices.len(), 2);
        assert_eq!(
            field_constant(db, file, local_tid, local_x_indices[0]),
            Some(Constant::Int(1))
        );
        assert_eq!(
            field_constant(db, file, local_tid, local_x_indices[1]),
            Some(Constant::Int(2))
        );

        // 2. DeclOrigin::Local enum with ENUM_CONSTANT + field sharing a name.
        let enum_func = method_loc("localEnumDup");
        let enum_body = function_body(db, enum_func);
        let enum_tid = vlie_hir::local_class_type_id(db, &enum_body.body, enum_func, 0).unwrap();
        let enum_members = vlie_hir::local_or_anon_members(db, enum_tid).unwrap();
        let enum_field_idx = enum_members
            .iter()
            .enumerate()
            .find_map(|(i, m)| match m {
                MemberItem::Field(f) if f.name.as_str() == "A" => Some(i as u32),
                _ => None,
            })
            .expect("field A in LocalEnum");
        assert_eq!(
            field_constant(db, file, enum_tid, enum_field_idx),
            Some(Constant::Int(7))
        );

        // 3. DeclOrigin::Anonymous with duplicate FIELD_DECLs sharing a name.
        let anon_func = method_loc("anonDup");
        let anon_tid = vlie_hir::anonymous_class_type_id(db, anon_func, 0);
        let anon_members = vlie_hir::local_or_anon_members(db, anon_tid).unwrap();
        let anon_x_indices: Vec<u32> = anon_members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| match m {
                MemberItem::Field(f) if f.name.as_str() == "X" => Some(i as u32),
                _ => None,
            })
            .collect();
        assert_eq!(anon_x_indices.len(), 2);
        assert_eq!(
            field_constant(db, file, anon_tid, anon_x_indices[0]),
            Some(Constant::Int(10))
        );
        assert_eq!(
            field_constant(db, file, anon_tid, anon_x_indices[1]),
            Some(Constant::Int(20))
        );
    }
}
