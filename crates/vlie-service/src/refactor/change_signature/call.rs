// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The calls of a function, each with the parameter every argument is for.

use smol_str::SmolStr;
use vlie_common::SyntaxKind::*;
use vlie_def::{KotlinValueParam, LastArgument, Modifiers};
use vlie_parser::{SyntaxNode, SyntaxToken};

use super::declaration::Declaration;
use super::effects::Evaluation;
use super::{Change, Refusal};

/// One call.
pub(in crate::refactor) struct Call {
    /// The call, a trailing lambda included.
    pub(in crate::refactor) node: SyntaxNode,
    /// What it calls.
    pub(in crate::refactor) callee: SyntaxNode,
    /// The arguments in parentheses, absent from `f { }`.
    pub(in crate::refactor) list: Option<SyntaxNode>,
    pub(in crate::refactor) arguments: Vec<Argument>,
}

/// One argument.
pub(in crate::refactor) struct Argument {
    /// The expression.
    pub(in crate::refactor) value: SyntaxNode,
    /// The name it gives, as `a` in Kotlin's `f(a = 1)`.
    pub(in crate::refactor) name: Option<SmolStr>,
    /// The index of the parameter it is for. A Kotlin extension's receiver,
    /// which Java passes as an argument, is for none.
    pub(in crate::refactor) parameter: Option<usize>,
    /// Its position in the parentheses, or `None` for a trailing lambda.
    pub(in crate::refactor) position: Option<usize>,
}

impl Call {
    /// The call that names the function `declaration` with `name`.
    ///
    /// # Errors
    ///
    /// The use isn't a call, or its arguments don't fit the parameters.
    pub(super) fn at(
        name: &SyntaxToken,
        declaration: &Declaration<'_>,
        evaluation: &Evaluation<'_>,
    ) -> Result<Self, Refusal> {
        let mut call = Self::syntax_at(name).ok_or(Refusal::NotACall)?;
        if call.node.kind() == CALL_EXPR {
            call.match_java(declaration, evaluation)?;
        } else {
            call.match_kotlin(declaration)?;
        }
        Ok(call)
    }

    /// A call's syntax and argument shapes, before mapping them to a declaration.
    pub(super) fn syntax_at(name: &SyntaxToken) -> Option<Self> {
        let named = name.parent()?;
        match named.kind() {
            NAME_REF => java_call(named),
            KT_NAME_REF => kotlin_call(&named),
            _ => None,
        }
    }

    /// The arguments for the parameter at `index`.
    pub(super) fn of(&self, index: usize) -> impl Iterator<Item = &Argument> {
        self.arguments
            .iter()
            .filter(move |argument| argument.parameter == Some(index))
    }

    fn match_java(
        &mut self,
        declaration: &Declaration<'_>,
        evaluation: &Evaluation<'_>,
    ) -> Result<(), Refusal> {
        let parameters = declaration.parameters.len();
        let receivers = usize::from(declaration.item.receiver_type.is_some());
        let continuations = usize::from(declaration.item.modifiers.contains(Modifiers::SUSPEND));
        let count = self
            .arguments
            .len()
            .checked_sub(receivers + continuations)
            .ok_or(Refusal::ArgumentMismatch)?;
        let variadic =
            continuations == 0 && parameters > 0 && declaration.is_vararg(parameters - 1);
        // Arity alone cannot distinguish generated overloads with a vararg.
        // Read the parameter count of the actual JVM member inference chose.
        let projected_count = if declaration.jvm_overloads()
            && (0..parameters).any(|index| declaration.is_vararg(index))
        {
            let access = crate::access::Access::at(
                evaluation.db,
                evaluation.file,
                evaluation.root,
                self.node.text_range().start(),
            );
            let Some(crate::signature::Call::Members(resolution)) =
                crate::signature::call_resolution(&access, self.node.text_range())
            else {
                return Err(Refusal::UnresolvedCall);
            };
            let member = resolution.resolved.ok_or(Refusal::UnresolvedCall)?;
            let method = crate::navigation::type_decl(evaluation.db, access.view, member.owner)
                .member(evaluation.db, member.index)
                .ok_or(Refusal::UnresolvedCall)?;
            let vlie_def::MemberDeclKind::Method { params, .. } = method.kind else {
                return Err(Refusal::ArgumentMismatch);
            };
            params
                .len()
                .checked_sub(receivers + continuations)
                .ok_or(Refusal::ArgumentMismatch)?
        } else if variadic && count + 1 >= parameters {
            parameters
        } else {
            count
        };
        let kept = declaration
            .java_parameters(projected_count)
            .filter(|kept| kept.len() == projected_count)
            .ok_or(Refusal::ArgumentMismatch)?;
        let variadic = continuations == 0
            && kept
                .last()
                .is_some_and(|&index| declaration.is_vararg(index));
        if count != kept.len() && !(variadic && count + 1 >= kept.len()) {
            return Err(Refusal::ArgumentMismatch);
        }
        for (position, argument) in self.arguments.iter_mut().enumerate() {
            argument.parameter = position.checked_sub(receivers).and_then(|index| {
                if variadic && index >= kept.len() {
                    kept.last().copied()
                } else {
                    kept.get(index).copied()
                }
            });
        }
        Ok(())
    }

    pub(super) fn kotlin_mapping(
        &self,
        parameters: &[KotlinValueParam],
    ) -> Option<Vec<Option<usize>>> {
        let names: Vec<_> = self.arguments.iter().map(|a| a.name.clone()).collect();
        let last = if self.arguments.last().is_some_and(|a| a.position.is_none()) {
            LastArgument::ToLastParameter
        } else {
            LastArgument::InOrder
        };
        vlie_def::map_kotlin_call_args(parameters, self.arguments.len(), &names, last)
    }

    fn match_kotlin(&mut self, declaration: &Declaration<'_>) -> Result<(), Refusal> {
        let parameters = kotlin_parameters(declaration);
        let matched = self
            .kotlin_mapping(&parameters)
            .ok_or(Refusal::ArgumentMismatch)?;
        let variadic = parameters.iter().position(|p| p.is_vararg);
        for (argument, parameter) in self.arguments.iter_mut().zip(matched) {
            argument.parameter = Some(parameter.or(variadic).ok_or(Refusal::ArgumentMismatch)?);
        }
        Ok(())
    }
}

pub(super) fn kotlin_parameters(declaration: &Declaration<'_>) -> Vec<KotlinValueParam> {
    declaration
        .item
        .params
        .iter()
        .enumerate()
        .map(|(index, parameter)| KotlinValueParam {
            name: parameter.name.as_str().into(),
            has_default: declaration.has_default(index),
            is_vararg: declaration.is_vararg(index),
        })
        .collect()
}

/// The parameters `declaration` has once `change` is made.
pub(super) fn parameters_after(
    declaration: &Declaration<'_>,
    change: Change<'_>,
) -> Vec<KotlinValueParam> {
    change.apply(0, kotlin_parameters(declaration), |added| {
        KotlinValueParam {
            name: added.name.clone(),
            has_default: true,
            is_vararg: false,
        }
    })
}

pub(in crate::refactor) fn java_call(name: SyntaxNode) -> Option<Call> {
    let mut callee = name;
    // `this.<A>f()` holds its name directly.
    if callee.parent()?.kind() != CALL_EXPR {
        callee = callee.parent()?;
        if !matches!(callee.kind(), NAME_EXPR | FIELD_ACCESS_EXPR) {
            return None;
        }
    }
    let node = callee.parent().filter(|node| node.kind() == CALL_EXPR)?;
    let list = node.children().find(|child| child.kind() == ARG_LIST)?;
    if callee.text_range().start() >= list.text_range().start() {
        return None;
    }
    let arguments = list
        .children()
        .enumerate()
        .map(|(position, value)| Argument {
            value,
            name: None,
            parameter: None,
            position: Some(position),
        })
        .collect();
    // The value a call is made on comes first in either form.
    let callee = node.first_child().filter(|first| *first != list)?;
    Some(Call {
        node,
        callee,
        list: Some(list),
        arguments,
    })
}

pub(in crate::refactor) fn kotlin_call(name: &SyntaxNode) -> Option<Call> {
    let mut callee = name.clone();
    if let Some(parent) = name.parent()
        && (parent.kind() == KT_NAME_EXPR
            || matches!(parent.kind(), KT_DOT_EXPR | KT_SAFE_ACCESS_EXPR)
                && parent.last_child().as_ref() == Some(name))
    {
        callee = parent;
    }
    if callee.kind() == KT_NAME_EXPR
        && let Some(parent) = callee.parent()
        && matches!(parent.kind(), KT_DOT_EXPR | KT_SAFE_ACCESS_EXPR)
        && parent.last_child().as_ref() == Some(&callee)
    {
        callee = parent;
    }
    let called = |inner: &SyntaxNode| {
        inner
            .parent()
            .filter(|outer| outer.kind() == KT_CALL_EXPR)
            .filter(|outer| outer.first_child().as_ref() == Some(inner))
    };
    let part = |node: &SyntaxNode| node.children().nth(1);
    let mut node = called(&callee)?;
    if node.children().count() == 2 && part(&node)?.kind() == KT_TYPE_ARG_LIST {
        node = called(&node)?;
    }
    let list = node.children().find(|c| c.kind() == KT_VALUE_ARG_LIST);
    let mut arguments: Vec<Argument> = match &list {
        Some(list) => list
            .children()
            .filter(|child| child.kind() == KT_VALUE_ARG)
            .enumerate()
            .map(|(position, argument)| {
                let value = argument.last_child()?;
                Some(Argument {
                    name: label(&argument)
                        .filter(|(_, label)| *label != value)
                        .map(|l| l.0),
                    value,
                    parameter: None,
                    position: Some(position),
                })
            })
            .collect::<Option<_>>()?,
        None => Vec::new(),
    };
    let lambda = if list.is_some() {
        called(&node)
            .filter(|outer| part(outer).is_some_and(|second| is_lambda(&second)))
            .and_then(|outer| {
                let lambda = part(&outer);
                node = outer;
                lambda
            })
    } else {
        Some(node.last_child().filter(is_lambda)?)
    };
    if let Some(value) = lambda {
        arguments.push(Argument {
            value,
            name: None,
            parameter: None,
            position: None,
        });
    }
    Some(Call {
        node,
        callee,
        list,
        arguments,
    })
}

/// The name a Kotlin argument gives, with the node that writes it.
pub(in crate::refactor) fn label(argument: &SyntaxNode) -> Option<(SmolStr, SyntaxNode)> {
    let name = argument.first_child()?;
    let equals = argument
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .any(|token| token.kind() == EQ);
    if !equals || name.kind() != KT_NAME_REF {
        return None;
    }
    // The node also holds the comments before the name.
    let token = name
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|token| !token.kind().is_trivia())?;
    Some((vlie_parser::identifier_name(token.text()).into(), name))
}

/// Whether `node` can follow the parentheses of a call: a lambda, with the
/// labels and annotations before it.
pub(in crate::refactor) fn is_lambda(node: &SyntaxNode) -> bool {
    match node.kind() {
        KT_LAMBDA_EXPR => true,
        KT_LABELED_EXPR | KT_ANNOTATED_EXPR => node
            .descendants()
            .any(|child| child.kind() == KT_LAMBDA_EXPR),
        _ => false,
    }
}
