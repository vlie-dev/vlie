// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure state records stored in `crate::context::InferenceContext` and shared across walk crates.

mod candidates;
mod changed_signatures;
mod joined;
mod lowering;
mod references;

use vlie_hir_queries::{ExprId, ParameterlessLambda};
use vlie_salsa::TypeId;
use vlie_type_model::Type;

pub use candidates::{
    Applicability, CallCandidates, CallDiagnosis, CallSelection, Candidate, CandidateResult,
    DiamondSelection, JavaProperty, JavaPropertyAccessor, KotlinArgumentMapping, OwnTypeParams,
    Phase, Receiver, ReceiverSelection, Site, TypeArgFit,
};
pub use changed_signatures::{ChangedMethod, ChangedSignatures, NewOverload, ReferencedAfter};
pub use joined::{
    BranchResult, Joined, JoinedKind, JoinedLambda, JoinedReference, LambdaResult, NestedCall,
};
pub use lowering::{
    BodyInferenceWithFacts, BodyLoweringFacts, CapturedMutableLocal, CapturedWrite, Coercion,
    CoercionKind, LoweringFactsInput, LoweringInvocation, LoweringLambdaReceiver,
    LoweringReferenceSite, is_coercion_error,
};
pub use references::{
    Declaration, ExactMethod, ExactMethodRef, MemberArity, ReferenceSite, ReferencedMethod,
};

/// A call's argument expressions and the types attributed to those expressions.
pub struct CallArguments<'a, 'db, T> {
    /// Argument expressions in written order.
    pub exprs: &'a [ExprId<'db>],
    /// Corresponding argument types in the same order.
    pub types: &'a [T],
}

/// Class type-argument substitution pair `(owner, args)`.
pub type ClsSubst<'db> = (TypeId<'db>, Vec<Type<'db>>);

/// The two stages of Kotlin capture inference. The first stage provides
/// assignment types and lexical environments. Only the completing stage
/// reads member assignment types and completed lexical ancestors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InferenceStage {
    /// Provide grounded types to the inference dependency graph.
    Types,
    /// Walk with the types of capturing writes available.
    Complete,
    /// Member assignment revalidation with a supplied lexical environment.
    Validate,
}

/// The implicit parameter that `it` names somewhere.
#[derive(Copy, Clone)]
pub struct ImplicitIt<'db> {
    /// The lambda whose parameter it is.
    pub lambda: ParameterlessLambda<'db>,
    /// The parameter's type. `None` where the walk doesn't know the lambda's
    /// target, which may then give the lambda no parameter at all.
    pub ty: Option<Type<'db>>,
}
