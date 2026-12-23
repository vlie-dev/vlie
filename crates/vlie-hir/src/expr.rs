// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR expression enum and related types.

use smol_str::SmolStr;

use crate::source_map::CstPtr;
use crate::{BindingId, CatchClause, ExprId, LabelId, MatchArm, PatId, StmtId};
use vlie_def::TypeRef;

/// The name of a member access whose source selects no name, which no Java
/// or Kotlin identifier spells, so it names no member and every lookup of it
/// fails. The parser has reported the missing name, so nothing reports the
/// failed lookup again, as javac's parser gives such a selection its
/// reserved error name.
pub const MISSING_NAME: &str = "<missing>";

#[derive(Clone, PartialEq)]
pub enum Expr<'db> {
    Missing,
    Literal(Literal),
    LocalRef(BindingId<'db>),
    Path(Path),
    This {
        qualifier: Option<SmolStr>,
    },
    Super {
        qualifier: Option<SmolStr>,
    },
    ClassLiteral(TypeRef),
    Call {
        receiver: Option<ExprId<'db>>,
        method_name: SmolStr,
        args: Box<[ExprId<'db>]>,
        /// The `name` label of each named argument (`f(name = expr)`), aligned
        /// index-wise with `args`. `None` at an index means that argument is
        /// positional. Empty (all-`None`) for every non-Kotlin-call-syntax
        /// construction (Java calls, desugared operators, synthesized calls).
        arg_names: Box<[Option<SmolStr>]>,
        type_args: Box<[TypeRef]>,
        /// The outer instance a Java qualified superclass constructor
        /// invocation, `outer.super(...)` or `outer.<T>super(...)`, passes to
        /// the superclass constructor (JLS 8.8.7.1). It is evaluated before
        /// the arguments, so flow and inference visit it, and it is no
        /// receiver: no method of its type is called. `None` for every other
        /// call.
        outer: Option<ExprId<'db>>,
    },
    FieldAccess {
        receiver: ExprId<'db>,
        /// The selected name, or [`MISSING_NAME`] where the source selects
        /// none: a `.` with no identifier after it, or a keyword the parser
        /// reported in the identifier's place.
        name: SmolStr,
    },
    Index {
        base: ExprId<'db>,
        index: ExprId<'db>,
    },
    MethodRef {
        receiver: Option<ExprId<'db>>,
        type_ref: Option<TypeRef>,
        method_name: SmolStr,
        /// The type arguments written after the `::`, `Type::<T>method` (JLS
        /// 15.13); empty when the reference elides them.
        type_args: Box<[TypeRef]>,
    },
    BinaryOp {
        lhs: ExprId<'db>,
        rhs: ExprId<'db>,
        op: BinaryOp,
    },
    UnaryOp {
        expr: ExprId<'db>,
        op: UnaryOp,
    },
    Assign {
        target: ExprId<'db>,
        value: ExprId<'db>,
    },
    CompoundAssign {
        target: ExprId<'db>,
        value: ExprId<'db>,
        op: BinaryOp,
    },
    /// Prefix `++target` — evaluates to the *new* value of `target`.
    PreIncrement {
        target: ExprId<'db>,
    },
    /// Prefix `--target` — evaluates to the *new* value of `target`.
    PreDecrement {
        target: ExprId<'db>,
    },
    /// Postfix `target++` — evaluates to the *old* value of `target`, then increments.
    PostIncrement {
        target: ExprId<'db>,
    },
    /// Postfix `target--` — evaluates to the *old* value of `target`, then decrements.
    PostDecrement {
        target: ExprId<'db>,
    },
    If {
        condition: ExprId<'db>,
        then_branch: ExprId<'db>,
        else_branch: Option<ExprId<'db>>,
    },
    Loop {
        body: ExprId<'db>,
        label: Option<LabelId>,
    },
    Break {
        label: Option<LabelId>,
        value: Option<ExprId<'db>>,
    },
    Continue {
        label: Option<LabelId>,
    },
    Return {
        value: Option<ExprId<'db>>,
        target: Option<LabelId>,
    },
    Yield {
        value: ExprId<'db>,
    },
    Throw(ExprId<'db>),
    Block {
        stmts: Box<[StmtId<'db>]>,
        tail: Option<ExprId<'db>>,
        label: Option<LabelId>,
    },
    Match {
        scrutinee: ExprId<'db>,
        arms: Box<[MatchArm<'db>]>,
        /// `true` for a switch/`when` used in *expression* position (every arm
        /// must produce a value); `false` for a statement switch. Drives
        /// switch-expression flow diagnostics.
        is_expression: bool,
    },
    /// The condition `in container` of a Kotlin `when` branch, or
    /// `!in container` when `negated`: the test `subject in container` of
    /// the `when`'s subject. The subject is evaluated once, before the
    /// branches, so it is no child of the condition.
    WhenIn {
        subject: ExprId<'db>,
        container: ExprId<'db>,
        negated: bool,
    },
    Cast {
        expr: ExprId<'db>,
        target_type: TypeRef,
        safe: bool,
    },
    TypeCheck {
        expr: ExprId<'db>,
        target_type: TypeRef,
        negated: bool,
        binding: Option<BindingId<'db>>,
        /// The record pattern a Java `instanceof` tests against, as
        /// `o instanceof Point(var x, var y)` writes it, whose bindings are in
        /// scope where the test is true (JLS 6.3.1). `None` for a type
        /// pattern, which names its one binding in `binding`, and for Kotlin.
        pattern: Option<PatId<'db>>,
    },
    New {
        type_ref: TypeRef,
        args: Box<[ExprId<'db>]>,
        type_args: Box<[TypeRef]>,
        /// The outer instance of a *qualified* class instance creation
        /// expression (`outer.new Inner()`, JLS §15.9). `None` for the ordinary
        /// unqualified form.
        ///
        /// It is part of the expression, not decoration: `type_ref` names a
        /// member type of the outer's compile-time type, resolvable only
        /// through it, and the outer expression itself is evaluated (and so
        /// must be visible to flow analysis).
        outer: Option<ExprId<'db>>,
        /// Whether the class's type arguments are a diamond, `new Foo<>()`
        /// (JLS §15.9). `type_ref` carries no type arguments either way, and
        /// only this tells a diamond, whose arguments are inferred (§15.9.3),
        /// from a raw creation, `new Foo()`, which has none.
        diamond: bool,
    },
    NewAnonymous {
        base_type: TypeRef,
        args: Box<[ExprId<'db>]>,
        /// The constructor type arguments, `new <String>C(..) { }`, which
        /// select among the superclass's constructors as a plain creation's
        /// do (JLS 15.9.3); empty when none are written.
        type_args: Box<[TypeRef]>,
        anonymous_type_id: vlie_salsa::TypeId<'db>,
        /// The outer instance of a qualified creation, `outer.new Inner() {}`,
        /// whose type `Inner` is a member type of (JLS 15.9.1).
        outer: Option<ExprId<'db>>,
    },
    /// `new T[n][m][]` or `new T[]{…}` (JLS 15.10.1): `dimensions` holds
    /// the size expressions only, and `element_type` already carries one
    /// array layer per unsized `[]`. Java allows sizes or an initializer, not
    /// both; a creation with both keeps each, so inference types it by its
    /// brackets and still walks the initializer.
    ArrayNew {
        element_type: TypeRef,
        dimensions: Box<[ExprId<'db>]>,
        initializer: Option<ExprId<'db>>,
    },
    ArrayInit {
        element_type: Option<TypeRef>,
        elements: Box<[ExprId<'db>]>,
    },
    Lambda {
        params: Box<[PatId<'db>]>,
        param_types: Box<[Option<TypeRef>]>,
        return_type: Option<TypeRef>,
        body: ExprId<'db>,
        /// The default value each parameter of a Kotlin local `fun` writes,
        /// by parameter; empty when none writes one. It runs at a call that
        /// omits the argument, not where the function is declared.
        param_defaults: Box<[Option<ExprId<'db>>]>,
    },
    SafeCall {
        receiver: ExprId<'db>,
        call: ExprId<'db>,
    },
    Elvis {
        expr: ExprId<'db>,
        fallback: ExprId<'db>,
    },
    NotNullAssert(ExprId<'db>),
    Try {
        body: ExprId<'db>,
        catches: Box<[CatchClause<'db>]>,
        finally: Option<ExprId<'db>>,
    },
    Synchronized {
        lock: ExprId<'db>,
        body: ExprId<'db>,
    },
    SuspendPoint(ExprId<'db>),
    Dynamic(ExprId<'db>),
    Opaque {
        expr: ExprId<'db>,
        repr: SmolStr,
    },
    Foreign(CstPtr),
    StringConcat(Box<[ExprId<'db>]>),
    Spread(ExprId<'db>),
    Annotated {
        expr: ExprId<'db>,
        annotations: Box<[crate::AnnotationRef<'db>]>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    /// Short-circuit `&&` — always `boolean` (JLS §15.23), never integral.
    And,
    /// Short-circuit `||` — always `boolean` (JLS §15.24), never integral.
    Or,
    /// Single-`&`: the boolean-logical operator on boolean operands and the
    /// bitwise operator on integral ones, so its result type is a function of
    /// the operand types (JLS §15.22). Kept apart from [`BinaryOp::And`]
    /// precisely because that is not true of `&&`.
    BitAnd,
    /// Single-`|` — the `|` half of the rule on [`BinaryOp::BitAnd`].
    BitOr,
    Xor,
    Shl,
    Shr,
    UShr,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    /// Kotlin `x in collection` — desugars to `collection.contains(x)`.
    In,
    /// Kotlin `x !in collection` — desugars to `!collection.contains(x)`.
    NotIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    /// Java's unary `+`, which promotes its operand (JLS 15.15.3), so `+b` on
    /// a `byte` is an `int`.
    Plus,
    Neg,
    Not,
    BitNot,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Literal {
    pub kind: LiteralKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LiteralKind {
    Unit,
    Bool(bool),
    /// An `int`-typed integer literal (`1`, `0x1F`, `0b101`) — no `L`/`l` suffix.
    Int(i64),
    /// A `long`-typed integer literal (`1L`, `1l`).
    Long(i64),
    /// A `float`-typed floating-point literal (`1f`, `1F`).
    Float(f32),
    /// A `double`-typed floating-point literal (`1.0`, `1d`, `1D`) — Java/Kotlin's
    /// default floating-point type when no suffix is written.
    Double(f64),
    /// A character literal, as the UTF-16 code unit a JVM `char` holds, so a
    /// lone surrogate such as `'\uD800'` keeps its value.
    Char(u16),
    String(SmolStr),
    Null,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pub segments: Box<[SmolStr]>,
}
