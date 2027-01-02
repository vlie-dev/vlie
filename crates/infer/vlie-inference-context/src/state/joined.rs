// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The open inference problems that join an enclosing invocation's.

use vlie_hir_queries::ExprId;
use vlie_inference_constraints::Bound;
use vlie_salsa::TypeId;
use vlie_type_model::{InferVarId, Type};

use super::ReferencedMethod;

/// A Java or Kotlin generic invocation (or Java diamond creation) in argument
/// or lambda-result position whose target is not yet a proper type, kept so
/// that the enclosing invocation can solve it jointly (JLS 18.5.2, K2
/// `Partial` and postponed-atom completion): the enclosing call adds the
/// nested call's inference variables and bounds to its own inference context
/// and meets the nested return type with the enclosing parameter, rather than
/// solving the nested call alone first.
///
/// Every type keeps the callee's placeholders, owned by `owner`, as a
/// `Problem`'s do.
#[derive(Clone, Debug)]
pub struct NestedCall<'db> {
    /// The nested invocation or diamond creation.
    pub call: ExprId<'db>,
    /// The owner of the nested callee's type-parameter placeholders.
    pub owner: TypeId<'db>,
    /// Each type parameter's declared bounds (JLS 18.1.3).
    pub declared_bounds: Vec<Vec<Type<'db>>>,
    /// `(parameter, argument)` pairs of the nested call's own arguments.
    pub pairs: Vec<(Type<'db>, Type<'db>)>,
    /// The nested call's own arguments that are nested calls in turn.
    pub joined: Vec<Joined<'db>>,
    /// The declared return type, which meets the enclosing parameter.
    pub ret: Type<'db>,
    /// The type parameters the callee's `throws` clause names.
    pub throws: Vec<u16>,
    /// The variables the enclosing check phase resolved before it
    /// attributed one of `pending`, each with its instantiation (JLS
    /// 18.5.2.2).
    pub exact: Vec<(u16, Type<'db>)>,
    /// Bounds gathered from attributed Kotlin builder lambdas.
    pub recorded: Vec<(InferVarId, Bound<'db>)>,
    /// The nested call's implicitly typed lambdas and inexact method
    /// references not attributed yet, each with its pair in `pairs`: their
    /// input variables are resolved in the enclosing invocation's context,
    /// which attributes them (JLS 18.5.2.2).
    pub pending: Vec<(usize, ExprId<'db>)>,
}

/// One argument of an invocation that joins its inference: the index of its
/// pair in the invocation's pairs, and what it joins.
#[derive(Clone, Debug)]
pub struct Joined<'db> {
    pub pair: usize,
    pub kind: JoinedKind<'db>,
}

/// What a joined argument brings to the enclosing invocation's bound set.
#[derive(Clone, Debug)]
pub enum JoinedKind<'db> {
    /// A generic method call or a diamond: its problem, whose return type
    /// meets the parameter.
    Call(Box<NestedCall<'db>>),
    /// A Kotlin branching argument (`if`, `when`, `try`, `?:`, block) whose
    /// leaf values each meet the enclosing parameter (with the Elvis LHS
    /// meeting the nullable form of the parameter).
    Branches(Vec<BranchResult<'db>>),
    /// A lambda whose body is attributed: an explicitly typed one, or an
    /// implicitly typed one the check phase attributed once its input
    /// variables were resolved (JLS 18.5.2.2).
    Lambda(JoinedLambda<'db>),
    /// An inexact method reference whose compatibility constraints wait
    /// until the function type's inputs are instantiated (JLS 18.5.2.2).
    MethodRef(JoinedReference<'db>),
}

/// One leaf branch value of a joined Kotlin branching argument.
#[derive(Clone, Debug)]
pub struct BranchResult<'db> {
    /// The branch's nested generic call or concrete type.
    pub value: LambdaResult<'db>,
    /// Whether this leaf sits on the nullable left-hand side of an Elvis
    /// (`?:`) operator, so it constrains the nullable form of the parameter.
    pub nullable_target: bool,
}

/// A reference supplies either the method's own inference problem or an
/// already attributed signature (JLS 18.2.1).
#[derive(Clone, Debug)]
pub enum JoinedReference<'db> {
    /// The referenced method's type variables join the enclosing call.
    Generic(ReferencedMethod<'db>),
    /// The signature selected against the resolved target inputs, with an
    /// unbound instance reference's receiver included in its parameters.
    Signature {
        params: Box<[Type<'db>]>,
        ret: Type<'db>,
    },
}

/// What an attributed lambda brings to an invocation's bound set:
/// `‹lambda → T›` reduces to `‹Fi = Gi›` for each declared parameter type
/// `Fi` of an explicitly typed lambda and the function type's parameter
/// `Gi`, and to `‹e → R›` for each result expression `e` and the function
/// type's result `R`, each on its own, with no common type formed across
/// them (JLS 18.2.1, 15.27.3). A body with no result expression adds no
/// result constraint, whether it is void-compatible or can't complete
/// normally. A generic call or diamond among the results propagates its
/// inference context into the invocation's, as javac's `Infer` does
/// (`shouldPropagate`).
#[derive(Clone, Debug)]
pub struct JoinedLambda<'db> {
    /// The declared parameter types of an explicitly typed lambda; `None`
    /// for an implicitly typed one, whose parameters are the function
    /// type's own and bound nothing.
    pub params: Option<Vec<Type<'db>>>,
    /// One entry per result expression.
    pub results: Vec<LambdaResult<'db>>,
}

/// One result expression of a joined lambda.
#[derive(Clone, Debug)]
pub enum LambdaResult<'db> {
    /// A generic call or diamond that kept its problem.
    Call(Box<NestedCall<'db>>),
    /// A Kotlin branching expression (`if`/`when`/`try`/`?:`) containing nested
    /// generic calls at its leaves.
    Branches(Box<[BranchResult<'db>]>),
    /// Any other result, by its type.
    Type(Type<'db>),
}

const _: () = assert!(std::mem::size_of::<LambdaResult<'_>>() <= 32);
const _: () = assert!(std::mem::size_of::<JoinedKind<'_>>() <= 96);
