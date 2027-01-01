// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether each rewritten call still means the changed method beside the
//! other methods of its name.

use rustc_hash::FxHashMap;
use salsa::Database as _;
use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_inference_bodies::{ChangedArgument, ChangedCall};
use vlie_item_tree::Modifiers;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind::ENUM_CONSTANT;
use vlie_type_model::{PrimitiveType, Type};

use super::call_checks::{Receiver, receiver};
use super::call_sites::CallSite;
use super::calls::{FileCalls, arguments_for};
use super::clash::{ParamSource, ResolvedSignature};
use super::default_expr::ResolvedDefault;
use super::family::member_function_item;
use crate::refactor::change_signature::call::Call;
use crate::refactor::change_signature::{Refusal, conflicts};
use crate::refactor::extract::expression_site;

/// Checks that no other overload takes one of `sites`, the rewritten calls of
/// a file, from the changed method (JLS 15.12.2, and Kotlin's overload
/// resolution). The number of the arguments rules most overloads out.
///
/// # Errors
/// Returns [`Refusal::OtherOverload`] for a call that another one takes, that
/// would be ambiguous, or of which neither is known, and
/// [`Refusal::UnresolvedCall`] for one whose overloads are unknown.
pub(super) fn check_own_calls<'db>(
    calls: &FileCalls<'_, 'db>,
    sites: &[CallSite],
) -> Result<(), Refusal> {
    let (db, sig, kotlin) = (calls.db, calls.sig, calls.is_kotlin());
    if !sig.name_changed && !sig.call_args_changed && !sig.param_types_changed {
        return Ok(());
    }
    let file = calls.evaluation.file;
    let other = || Refusal::OtherOverload(sig.new_name.clone());
    let is_static = calls.family.first().is_some_and(|member| {
        member_function_item(db, member.member)
            .is_some_and(|item| item.modifiers.contains(Modifiers::STATIC))
    });
    let mut asked: Vec<(FunctionLoc<'db>, Vec<ChangedCall<'db>>)> = Vec::new();
    let mut places: FxHashMap<FunctionLoc<'db>, usize> = FxHashMap::default();
    for site in sites {
        db.unwind_if_revision_cancelled();
        let call = &site.call;
        let arguments = new_arguments(db, call, sig, kotlin);
        let rivals = conflicts::rivals_of_family(
            db,
            calls.evaluation,
            calls.symbols,
            call,
            &sig.new_name,
            sig.name_changed,
            arguments.len(),
        )?;
        // An import or a local function can bring another method of the name.
        let by_name = sig.name_changed
            && !sig.is_constructor
            && (kotlin || is_static)
            && matches!(receiver(&call.node), Receiver::None);
        if rivals.is_empty() && !by_name && !sig.keep_delegating_overload {
            continue;
        }
        let named = call
            .arguments
            .iter()
            .any(|argument| argument.name.is_some());
        let known = arguments.into_iter().collect::<Option<Vec<_>>>();
        let site = call_expression(db, file, &call.node);
        let (Some(arguments), Some((func, expr)), false) = (known, site, named) else {
            if rivals.is_empty() {
                continue;
            }
            return Err(other());
        };
        let place = *places.entry(func).or_insert_with(|| {
            asked.push((func, Vec::new()));
            asked.len() - 1
        });
        asked[place].1.push(ChangedCall {
            call: expr,
            rivals,
            arguments,
        });
    }
    for (func, changed) in &asked {
        db.unwind_if_revision_cancelled();
        if !sig.after.keeps_calls(db, *func, changed) {
            return Err(other());
        }
    }
    Ok(())
}

/// The expression that the call `node` was lowered to, for an enum constant
/// that of its value.
fn call_expression<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
) -> Option<(FunctionLoc<'db>, ExprId<'db>)> {
    if node.kind() != ENUM_CONSTANT {
        return expression_site(db, file, node);
    }
    let func = crate::cursor_scope::bodies_around(db, file, node)
        .into_iter()
        .find(|&func| vlie_hir_queries::is_enum_constant(db, func))?;
    Some((
        func,
        vlie_hir_queries::function_body(db, func).body.body_expr?,
    ))
}

/// The arguments of `call` after the change, `None` in place of one whose
/// type only the method that takes it decides.
fn new_arguments<'db>(
    db: &'db dyn Db,
    call: &Call,
    sig: &ResolvedSignature<'db>,
    kotlin: bool,
) -> Vec<Option<ChangedArgument<'db>>> {
    let mut arguments = Vec::new();
    for param in &sig.params {
        match &param.source {
            ParamSource::Existing(old) => arguments.extend(
                arguments_for(call, *old).map(|(index, _)| Some(ChangedArgument::Written(index))),
            ),
            ParamSource::Added { default } => arguments.extend(
                default
                    .iter()
                    .map(|default| added_type(db, default, kotlin).map(ChangedArgument::Added)),
            ),
        }
    }
    arguments
}

/// The type of the new argument `default`. A Kotlin integer constant has none
/// of its own: it is an `Int` where the method takes one, and a `Long` too.
fn added_type<'db>(
    db: &'db dyn Db,
    default: &ResolvedDefault<'db>,
    kotlin: bool,
) -> Option<Type<'db>> {
    use PrimitiveType::{Byte, Int, Long, Short};
    let is_integer = |ty| {
        matches!(
            vlie_inference_bodies::primitive_of(db, ty),
            Some(Byte | Short | Int | Long)
        )
    };
    default
        .ty
        .filter(|&ty| !ty.has_error(db) && !(kotlin && is_integer(ty)))
}
