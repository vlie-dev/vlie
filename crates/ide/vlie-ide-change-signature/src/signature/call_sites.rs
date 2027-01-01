// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What each use of the changed method or constructor is: a call, with the
//! old parameter that every argument is for, or a method reference.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_binary_declarations::KotlinValueParam;
use vlie_item_tree::LastArgument;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::*;

use super::clash::ResolvedSignature;
use super::family::{FamilyMember, param_node_name, value_parameter_nodes};
use crate::navigation::{delegation_symbol_at, symbol_at};
use crate::refactor::change_signature::Refusal;
use crate::refactor::change_signature::call::{Argument, Call, java_call, kotlin_call, label};

/// A call of the changed method or constructor.
pub(super) struct CallSite {
    pub(super) call: Call,
    /// The name of the method or class, or `this` or `super`.
    pub(super) name: TextRange,
    /// The old parameter names of the declaration that it calls, which a
    /// Kotlin call can write.
    pub(super) parameter_names: Vec<SmolStr>,
}

/// A use of the changed method or constructor.
pub(super) enum UseSite {
    Call(CallSite),
    /// The name in a Java method reference or a Kotlin callable reference.
    Reference(SyntaxNode),
}

/// Reads the use of a member of `family` that `token` names.
///
/// # Errors
/// Returns [`Refusal::NotACall`] for a use of another kind, and
/// [`Refusal::ArgumentMismatch`] for a call whose arguments don't fit.
pub(super) fn classify_use<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    token: &SyntaxToken,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<UseSite, Refusal> {
    let parent = token.parent().ok_or(Refusal::NotACall)?;
    if let Some(reference) = parent
        .ancestors()
        .take(4)
        .find(|n| matches!(n.kind(), METHOD_REF_EXPR | KT_CALLABLE_REF))
    {
        return Ok(UseSite::Reference(reference));
    }
    let kotlin = file.language(db).is_kotlin();
    let call = match (sig.is_constructor, kotlin) {
        (true, false) => java_constructor_call(token),
        (true, true) => kotlin_constructor_call(token),
        (false, false) => java_call(parent),
        (false, true) => kotlin_call(&parent),
    };
    let mut call = call.ok_or(Refusal::NotACall)?;
    let mut parameter_names = sig.old_param_names.clone();
    if kotlin {
        if call
            .arguments
            .iter()
            .any(|argument| argument.name.is_some())
            && let Some(names) = called_parameter_names(db, file, token, family)
        {
            parameter_names = names;
        }
        match_kotlin_args(&mut call, &parameter_names, sig)?;
    } else {
        match_java_args(&mut call, sig)?;
    }
    Ok(UseSite::Call(CallSite {
        call,
        name: token.text_range(),
        parameter_names,
    }))
}

/// The parameter names of the member of `family` that `token` names.
fn called_parameter_names(
    db: &VlieDatabase,
    file: SourceFile,
    token: &SyntaxToken,
    family: &[FamilyMember<'_>],
) -> Option<Vec<SmolStr>> {
    let at = token.text_range().start();
    let symbol: DefKind<'_> =
        symbol_at(db, file, at).or_else(|| delegation_symbol_at(db, file, at))?;
    let member = family.iter().find(|member| member.symbol == symbol)?;
    let (_, params) = value_parameter_nodes(&member.cst_node(db)?)?;
    params.iter().map(param_node_name).collect()
}

/// The arguments in the parentheses `list` of a Java call.
fn java_arguments(list: &SyntaxNode) -> Vec<Argument> {
    list.children()
        .enumerate()
        .map(|(position, value)| Argument {
            value,
            name: None,
            parameter: None,
            position: Some(position),
        })
        .collect()
}

fn java_constructor_call(token: &SyntaxToken) -> Option<Call> {
    let parent = token.parent()?;
    if let Some(constant) = parent
        .ancestors()
        .take(2)
        .find(|n| n.kind() == ENUM_CONSTANT)
    {
        let list = constant.children().find(|c| c.kind() == ARG_LIST);
        return Some(Call {
            arguments: list.as_ref().map(java_arguments).unwrap_or_default(),
            list,
            callee: constant.clone(),
            node: constant,
        });
    }
    if matches!(token.kind(), THIS_KW | SUPER_KW) {
        // `<T>this(1)` and `outer.super(1)` have the keyword in the call.
        let node = parent.ancestors().take(2).find(|n| n.kind() == CALL_EXPR)?;
        let list = node.children().find(|c| c.kind() == ARG_LIST)?;
        return Some(Call {
            arguments: java_arguments(&list),
            list: Some(list),
            callee: parent,
            node,
        });
    }
    java_creation(&parent)
}

/// The `new C(...)` whose class `name` is in the name of.
pub(super) fn java_creation(name: &SyntaxNode) -> Option<Call> {
    let node = name.ancestors().find(|a| a.kind() == NEW_EXPR)?;
    let list = node.children().find(|c| c.kind() == ARG_LIST)?;
    if name.text_range().start() >= list.text_range().start() {
        return None;
    }
    Some(Call {
        callee: node.first_child().filter(|c| *c != list)?,
        arguments: java_arguments(&list),
        list: Some(list),
        node,
    })
}

fn kotlin_constructor_call(token: &SyntaxToken) -> Option<Call> {
    let parent = token.parent()?;
    if parent.kind() == KT_NAME_REF
        && let Some(call) = kotlin_call(&parent)
    {
        return Some(call);
    }
    let node = parent.ancestors().find(|a| {
        matches!(
            a.kind(),
            KT_CONSTRUCTOR_DELEGATION_CALL | KT_DELEGATION_SPECIFIER | KT_CALL_EXPR
        )
    })?;
    let list = node.children().find(|c| c.kind() == KT_VALUE_ARG_LIST)?;
    let arguments = list
        .children()
        .filter(|c| c.kind() == KT_VALUE_ARG)
        .enumerate()
        .map(|(position, argument)| {
            let value = argument.last_child()?;
            Some(Argument {
                name: label(&argument)
                    .filter(|(_, name)| *name != value)
                    .map(|(name, _)| name),
                value,
                parameter: None,
                position: Some(position),
            })
        })
        .collect::<Option<_>>()?;
    Some(Call {
        // `super(1)` has no node of its own for the keyword.
        callee: node
            .first_child()
            .filter(|c| *c != list)
            .unwrap_or_else(|| node.clone()),
        node,
        list: Some(list),
        arguments,
    })
}

fn match_java_args(call: &mut Call, sig: &ResolvedSignature<'_>) -> Result<(), Refusal> {
    let count = sig.old_param_count;
    let variadic = sig.old_param_varargs.last() == Some(&true);
    let passed = call.arguments.len();
    if passed != count && !(variadic && passed + 1 >= count) {
        return Err(Refusal::ArgumentMismatch);
    }
    for (position, argument) in call.arguments.iter_mut().enumerate() {
        argument.parameter = Some(position.min(count.saturating_sub(1)));
    }
    Ok(())
}

fn match_kotlin_args(
    call: &mut Call,
    names: &[SmolStr],
    sig: &ResolvedSignature<'_>,
) -> Result<(), Refusal> {
    let params: Vec<KotlinValueParam> = names
        .iter()
        .zip(&sig.old_param_varargs)
        .map(|(name, &is_vararg)| KotlinValueParam {
            name: name.clone(),
            has_default: false,
            is_vararg,
        })
        .collect();
    let names: Vec<_> = call.arguments.iter().map(|a| a.name.clone()).collect();
    let last = if call.arguments.last().is_some_and(|a| a.position.is_none()) {
        LastArgument::ToLastParameter
    } else {
        LastArgument::InOrder
    };
    let matched = vlie_item_tree::map_kotlin_call_args(&params, call.arguments.len(), &names, last)
        .ok_or(Refusal::ArgumentMismatch)?;
    let variadic = params.iter().position(|p| p.is_vararg);
    for (argument, parameter) in call.arguments.iter_mut().zip(matched) {
        argument.parameter = Some(parameter.or(variadic).ok_or(Refusal::ArgumentMismatch)?);
    }
    Ok(())
}
