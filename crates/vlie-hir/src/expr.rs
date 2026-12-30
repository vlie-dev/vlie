// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR expression enum and related types.

use smol_str::SmolStr;
use vlie_common::JvmString;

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
        /// Java's `Outer.super` or `I.super`, or the label of Kotlin's
        /// `super@Outer`, which names an enclosing class.
        qualifier: Option<SmolStr>,
        /// The supertype Kotlin's `super<I>` selects. Java names it in
        /// `qualifier`.
        supertype: Option<TypeRef>,
    },
    /// Java's `X.class`, of type `Class<X>`.
    ClassLiteral(TypeRef),
    /// Kotlin's `X::class` or `x::class`, of type `KClass<X>`.
    ClassRef(ClassRefTarget<'db>),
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
    /// Runs `body`, then `step`, until a `break` leaves it.
    Loop {
        body: ExprId<'db>,
        /// What runs between one run of the body and the next, which a
        /// `continue` goes to: a basic `for`'s update list (JLS 14.14.1.3),
        /// or the condition test of a `do`-`while` (JLS 14.13). `None` for
        /// a loop that tests its condition first or not at all, whose
        /// `continue` goes back to the top of the body.
        step: Option<ExprId<'db>>,
        label: Option<LabelId>,
    },
    /// Java's `assert condition : message` (JLS 14.10). It evaluates nothing
    /// when assertions are disabled, which only the run decides, and the
    /// message only once the condition is false.
    Assert {
        condition: ExprId<'db>,
        message: Option<ExprId<'db>>,
    },
    /// One of the operations Java's enhanced `for` runs on `source`. The
    /// type of `source` says which code it stands for: an index into an
    /// array, or the call of a method of an `Iterable` or its iterator (JLS
    /// 14.14.2). Kotlin's `for` calls operator functions, so it lowers to
    /// calls of them.
    ForEach {
        source: ExprId<'db>,
        op: ForEachOp,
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
        /// The `label@` a Kotlin lambda or anonymous function is written
        /// under, which `return@label` names.
        label: Option<LabelId>,
        /// The rest of a Kotlin local or anonymous function's signature.
        /// `None` for a lambda literal, and for a function that writes
        /// neither part.
        signature: Option<Box<FunctionSignature<'db>>>,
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
        /// The resource that `finally` closes, for the `try` that a Java
        /// `try`-with-resources lowers to around each resource's use. When
        /// both `body` and the close throw, the exception of `body` goes on
        /// with the other added to its suppressed exceptions (JLS
        /// 14.20.3.1), where an ordinary `finally` replaces it.
        resource: Option<BindingId<'db>>,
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

impl Expr<'_> {
    /// Whether this expression performs an operation that can itself produce
    /// a non-returning value. Structural expressions take their completion
    /// from their children, without introducing another exceptional edge.
    pub fn produces_own_value(&self) -> bool {
        matches!(
            self,
            Self::Call { .. }
                | Self::FieldAccess { .. }
                | Self::Index { .. }
                | Self::LocalRef(_)
                | Self::Path(_)
                | Self::This { .. }
                | Self::Super { .. }
                | Self::Cast { .. }
                | Self::NotNullAssert(_)
                | Self::BinaryOp {
                    op: BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Mod
                        | BinaryOp::BitAnd
                        | BinaryOp::BitOr
                        | BinaryOp::Xor
                        | BinaryOp::Shl
                        | BinaryOp::Shr
                        | BinaryOp::UShr,
                    ..
                }
                | Self::UnaryOp { .. }
                | Self::PreIncrement { .. }
                | Self::PreDecrement { .. }
                | Self::PostIncrement { .. }
                | Self::PostDecrement { .. }
                | Self::Dynamic(_)
        )
    }
}

/// What a Kotlin class reference is taken of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassRefTarget<'db> {
    /// A type written as one, as in `Array<Int>::class`.
    Type(TypeRef),
    /// An expression. A bare or qualified name may still name a type, which
    /// only resolution can tell.
    Expr(ExprId<'db>),
}

/// An operation of Java's enhanced `for`, [`Expr::ForEach`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ForEachOp {
    /// Start over the source, once before the loop: the array itself, or
    /// `source.iterator()`. The other two apply to its value.
    Start,
    /// Whether an element is left: an index check, or `source.hasNext()`.
    HasNext,
    /// Take the next element: an array access, or `source.next()`.
    Next,
}

impl ForEachOp {
    /// The method the operation calls when the source isn't an array.
    pub fn method_name(self) -> &'static str {
        match self {
            ForEachOp::Start => "iterator",
            ForEachOp::HasNext => "hasNext",
            ForEachOp::Next => "next",
        }
    }
}

/// The parts of a Kotlin local or anonymous function's signature that a
/// lambda literal can't have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionSignature<'db> {
    pub receiver_type: Option<TypeRef>,
    /// Typed context parameters, separate from positional parameters.
    pub context_params: Box<[(PatId<'db>, TypeRef)]>,
    /// With the bounds of its `where` clause.
    pub type_params: Box<[vlie_def::TypeParam]>,
    /// The default value of each parameter that has one, in order. A call
    /// that omits the argument evaluates it.
    pub param_defaults: Box<[(PatId<'db>, ExprId<'db>)]>,
    /// The `vararg` parameter, whose written type is that of each argument
    /// it takes.
    pub vararg: Option<PatId<'db>>,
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
    /// Java's `==`, and Kotlin's, which calls `equals`.
    Eq,
    Ne,
    /// Kotlin's `===`, which compares identity.
    RefEq,
    /// Kotlin's `!==`.
    RefNe,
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
    /// Unary `+`. Java's promotes its operand (JLS 15.15.3), so `+b` on a
    /// `byte` is an `int`, and Kotlin's calls `unaryPlus`.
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
    /// A Kotlin unsigned integer literal without a long marker (`1u`, `0xFFU`),
    /// as its unsigned 64-bit value: one past `UInt`'s range types as `ULong`.
    UInt(u64),
    /// A Kotlin unsigned long literal (`1uL`, `0xFFUL`).
    ULong(u64),
    /// A `float`-typed floating-point literal (`1f`, `1F`).
    Float(f32),
    /// A `double`-typed floating-point literal (`1.0`, `1d`, `1D`) — Java/Kotlin's
    /// default floating-point type when no suffix is written.
    Double(f64),
    /// A character literal, as the UTF-16 code unit a JVM `char` holds, so a
    /// lone surrogate such as `'\uD800'` keeps its value.
    Char(u16),
    /// A string literal, or one literal part of a Kotlin template.
    String(JvmString),
    Null,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pub segments: Box<[SmolStr]>,
}
