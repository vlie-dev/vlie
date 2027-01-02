// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, LiteralKind, MemberId};
use vlie_inference_candidate_preparation::bare_call_receiver_selection::Callees;
use vlie_inference_context::state::CallCandidates;
use vlie_inference_expression_disambiguation::{
    bare_call_priority, callable_values, callback_candidate_filtering, extension_conventions,
    extension_overload_candidates, function_value_applicability, member_extension_candidates,
    qualified_call_candidates,
};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, IntegerConstant, Nullability, PrimitiveType, Type, TypeKind};

use super::{class, context, expression, function, nominal};

mod argument_attribution;
mod callback_bounds;
mod candidate_selection;
mod value_invocation;
