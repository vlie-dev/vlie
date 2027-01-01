// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Turning an argument into a statement before the statement that holds its
//! call.

use rowan::TextRange;
use vlie_common::SyntaxKind::*;
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;
use vlie_parser::positioning::significant_range;

use super::call::{Argument, Call, is_lambda};
use super::edits::Edits;
use super::effects::{Effects, Evaluation, results, strip_parens, tokens};
use super::{Refusal, is_expression};
use crate::signature::Call as Resolution;

/// Insert the value of `argument` of `call`, whose evaluation has `effects`,
/// as a statement of its own. `unboxes` says whether the call unboxes the
/// value, and `removed` are the arguments that leave the call with it.
///
/// # Errors
///
/// The value can't stand as a statement, or evaluating it there would change
/// what the program does.
pub(in crate::refactor) fn hoist(
    evaluation: &Evaluation<'_>,
    edits: &mut Edits,
    call: &Call,
    argument: &Argument,
    effects: Effects,
    unboxes: bool,
    removed: &[&Argument],
) -> Result<(), Refusal> {
    let kotlin = call.node.kind() == KT_CALL_EXPR;
    let value = statement_of(evaluation, argument, unboxes)?;
    let mut before = evaluation.of_callee(&call.callee);
    for earlier in &call.arguments {
        if earlier.value == argument.value {
            break;
        }
        if !removed.iter().any(|gone| gone.value == earlier.value) {
            before |= evaluation.of(spread(&earlier.value).as_ref().unwrap_or(&earlier.value));
        }
    }
    let statement = enclosing_statement(evaluation, &call.node, &mut before)?;
    let source = evaluation.file.content(evaluation.db);
    let range = significant_range(evaluation.root, value.text_range());
    let earlier = tokens(&statement).take_while(|token| token.text_range().end() <= range.start());
    if effects.order_matters(before) || evaluation.relies_on(&value, before, earlier) {
        return Err(Refusal::EvaluationOrder);
    }
    let at = significant_range(evaluation.root, statement.text_range()).start();
    let text = edits.text(source, range);
    let line = source[..usize::from(at)]
        .rsplit('\n')
        .next()
        .unwrap_or_default();
    let starts_line = line.trim().is_empty() && usize::from(at) > line.len();
    let end = if kotlin { "" } else { ";" };
    let separator = if !starts_line {
        if kotlin {
            "; ".to_owned()
        } else {
            " ".to_owned()
        }
    } else {
        format!("{}{line}", vlie_formatter::line_ending(source))
    };
    edits.insert(at, &format!("{text}{end}{separator}"));
    Ok(())
}

/// The value a spread argument `*values` passes the elements of.
pub(in crate::refactor) fn spread(value: &SyntaxNode) -> Option<SyntaxNode> {
    (value.kind() == KT_SPREAD_EXPR)
        .then(|| value.first_child())
        .flatten()
}

/// The expression that keeps what evaluating `argument` does, where the
/// language lets it stand as a statement.
///
/// # Errors
///
/// [`Refusal::NoStatement`] for another value, and for one that the call
/// `unboxes`: a statement leaves the value unused.
pub(in crate::refactor) fn statement_of(
    evaluation: &Evaluation<'_>,
    argument: &Argument,
    unboxes: bool,
) -> Result<SyntaxNode, Refusal> {
    if unboxes {
        return Err(Refusal::NoStatement);
    }
    let kotlin = evaluation.file.language(evaluation.db).is_kotlin();
    let value = spread(&argument.value).unwrap_or_else(|| argument.value.clone());
    // `x instanceof A a` declares `a` for the code after it.
    if value
        .descendants()
        .any(|node| matches!(node.kind(), TYPE_PATTERN | RECORD_PATTERN))
    {
        return Err(Refusal::NoStatement);
    }
    let value = strip_parens(value);
    let stands = if kotlin {
        // `label@` and annotations would apply to the statement.
        !matches!(value.kind(), KT_LABELED_EXPR | KT_ANNOTATED_EXPR)
            && !infers_from_parameter(evaluation, &value)
    } else {
        // JLS 14.8.
        match value.kind() {
            CALL_EXPR | NEW_EXPR | ASSIGN_EXPR | POSTFIX_EXPR => true,
            UNARY_EXPR => value
                .children_with_tokens()
                .any(|child| matches!(child.kind(), PLUS_PLUS | MINUS_MINUS)),
            _ => false,
        }
    };
    stands.then_some(value).ok_or(Refusal::NoStatement)
}

/// Whether an expression that gives the Kotlin `value` its result takes a type
/// that only the parameter decides, as in `take(emptyList())`.
pub(in crate::refactor) fn infers_from_parameter(
    evaluation: &Evaluation<'_>,
    value: &SyntaxNode,
) -> bool {
    results(value).iter().any(|result| match result.kind() {
        // The parameter can give the lambda its own parameters.
        KT_LAMBDA_EXPR => true,
        KT_CALL_EXPR => leaves_type_open(evaluation, result),
        _ => false,
    })
}

fn leaves_type_open(evaluation: &Evaluation<'_>, call: &SyntaxNode) -> bool {
    let (db, file) = (evaluation.db, evaluation.file);
    if names_type_arguments(call) {
        return false;
    }
    let start = significant_range(evaluation.root, call.text_range()).start();
    let access = crate::access::Access::at(db, file, evaluation.root, start);
    let member = match crate::signature::call_resolution(&access, call.text_range()) {
        Some(Resolution::Members(call)) => call.resolved,
        Some(Resolution::DefaultConstructor(class)) => {
            let decl = crate::navigation::type_decl(db, access.view, class);
            return !decl.type_params(db).is_empty();
        }
        None => None,
    };
    let Some(member) = member else {
        // The value of a function type, or a call that isn't understood.
        return false;
    };
    let decl = crate::navigation::type_decl(db, access.view, member.owner);
    let constructs = decl
        .member(db, member.index)
        .is_some_and(|m| matches!(m.kind, vlie_def::MemberDeclKind::Constructor { .. }));
    let open: Vec<String> = if constructs {
        decl.type_params(db)
            .iter()
            .map(|p| p.name.to_string())
            .collect()
    } else {
        vlie_infer::method_type_param_names(db, access.view, member.owner, member.index)
            .unwrap_or_default()
    };
    let passed = crate::moniker::param_type_refs(db, access.view, member.owner, member.index);
    open.iter()
        .any(|name| !passed.iter().any(|ty| mentions(ty, name)))
}

/// Whether the Kotlin `call` writes its own type arguments: `f<A>` is the
/// callee of `f<A>(..)`, which is the callee of `f<A>(..) { }`.
fn names_type_arguments(call: &SyntaxNode) -> bool {
    let callee = |call: &SyntaxNode| call.first_child().filter(|c| c.kind() == KT_CALL_EXPR);
    let last = |call: &SyntaxNode| call.last_child();
    let takes_lambda = last(call).as_ref().is_some_and(is_lambda);
    let mut inner = callee(call);
    if takes_lambda
        && let Some(parenthesized) = inner
            .as_ref()
            .filter(|c| last(c).is_some_and(|list| list.kind() == KT_VALUE_ARG_LIST))
    {
        inner = callee(parenthesized);
    }
    inner
        .and_then(|callee| last(&callee))
        .is_some_and(|list| list.kind() == KT_TYPE_ARG_LIST)
}

/// Whether `ty` names `name`, a type parameter, at any depth.
fn mentions(ty: &TypeRef, name: &str) -> bool {
    let mut pending = vec![ty];
    while let Some(ty) = pending.pop() {
        match ty.unannotated() {
            TypeRef::Named {
                name: named,
                type_args,
                ..
            } => {
                if named.as_str() == name {
                    return true;
                }
                pending.extend(type_args.iter());
            }
            TypeRef::TypeVariable { name: named, .. } if named.as_str() == name => return true,
            TypeRef::Array { element, .. } => pending.push(element),
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                ..
            } => {
                pending.extend(context.iter().chain(params.iter()));
                pending.extend(receiver.as_deref());
                pending.push(ret);
            }
            TypeRef::Wildcard {
                bound: Some((_, bound)),
            } => pending.push(bound),
            TypeRef::DefinitelyNonNull(inner) => pending.push(inner),
            TypeRef::Intersection(parts) => pending.extend(parts.iter()),
            _ => {}
        }
    }
    false
}

/// The statement that evaluates `call` exactly once, collecting in `before`
/// what it evaluates ahead of the call.
pub(in crate::refactor) fn enclosing_statement(
    evaluation: &Evaluation<'_>,
    call: &SyntaxNode,
    before: &mut Effects,
) -> Result<SyntaxNode, Refusal> {
    let refused = Err(Refusal::NoStatementBefore);
    let mut child = call.clone();
    // `x?.f(a)` evaluates `a` only where `x` isn't null.
    if safe_access(&child) {
        return refused;
    }
    while let Some(parent) = child.parent() {
        if holds_statements(evaluation, &parent) {
            return Ok(child);
        }
        let first = parent.first_child().as_ref() == Some(&child);
        match parent.kind() {
            EXPR_STMT
            | RETURN_STMT
            | THROW_STMT
            | KT_JUMP_EXPR
            | PAREN_EXPR
            | KT_PAREN_EXPR
            | DECLARATOR
            | KT_PROPERTY_DECL
            | KT_VALUE_ARG
            | CAST_EXPR
            | KT_AS_EXPR
            | INSTANCEOF_EXPR
            | KT_IS_EXPR
            | UNARY_EXPR
            | KT_UNARY_EXPR
            | KT_POSTFIX_EXPR
            | FIELD_ACCESS_EXPR
            | KT_DOT_EXPR
            | KT_SPREAD_EXPR
            | KT_DESTRUCTURING_DECL => {}
            // A later declarator can name an earlier one.
            LOCAL_VAR_DECL
                if parent
                    .children()
                    .find(|part| part.kind() == DECLARATOR)
                    .as_ref()
                    == Some(&child) => {}
            // The rest runs only where the first operand lets it.
            IF_STMT | KT_IF_EXPR | TERNARY_EXPR | KT_ELVIS_EXPR | SWITCH_STMT | SWITCH_EXPR
            | KT_SAFE_ACCESS_EXPR
                if first => {}
            BINARY_EXPR | KT_BINARY_EXPR | KT_INFIX_EXPR | ARRAY_ACCESS_EXPR => {
                let conditional = parent
                    .children_with_tokens()
                    .any(|part| matches!(part.kind(), AMP_AMP | PIPE_PIPE));
                if conditional && !first {
                    return refused;
                }
                *before |= evaluated_before(evaluation, &parent, &child);
            }
            ASSIGN_EXPR | KT_ASSIGNMENT_STMT if !first => {
                let plain = parent.children_with_tokens().any(|part| part.kind() == EQ);
                let target = parent.first_child();
                let name = target
                    .as_ref()
                    .is_some_and(|t| matches!(t.kind(), NAME_EXPR | KT_NAME_EXPR));
                if !(plain && name) {
                    *before |= evaluated_before(evaluation, &parent, &child);
                }
            }
            ARG_LIST | KT_VALUE_ARG_LIST => {
                for argument in parent.children().take_while(|part| *part != child) {
                    let value = if argument.kind() == KT_VALUE_ARG {
                        argument.last_child().ok_or(Refusal::SyntaxError)?
                    } else {
                        argument
                    };
                    *before |= evaluation.of(spread(&value).as_ref().unwrap_or(&value));
                }
            }
            CALL_EXPR | KT_CALL_EXPR => {
                let callee = parent.first_child().ok_or(Refusal::SyntaxError)?;
                if !first {
                    // `this(..)` and `super(..)` come before any statement.
                    if matches!(callee.kind(), THIS_EXPR | SUPER_EXPR) || safe_access(&parent) {
                        return refused;
                    }
                    *before |= evaluation.of_callee(&callee);
                }
            }
            NEW_EXPR => *before |= evaluated_before(evaluation, &parent, &child),
            _ => return refused,
        }
        child = parent;
    }
    refused
}

/// The effects of the operands of `parent` before `child`.
fn evaluated_before(
    evaluation: &Evaluation<'_>,
    parent: &SyntaxNode,
    child: &SyntaxNode,
) -> Effects {
    let mut effects = Effects::NONE;
    for operand in parent
        .children()
        .take_while(|part| part != child)
        .filter(|part| is_expression(part.kind()))
    {
        effects |= evaluation.of(&operand);
    }
    effects
}

/// Whether `call` is written `x?.f(..)`.
fn safe_access(call: &SyntaxNode) -> bool {
    std::iter::successors(call.first_child(), SyntaxNode::first_child)
        .take_while(|callee| matches!(callee.kind(), KT_CALL_EXPR | KT_SAFE_ACCESS_EXPR))
        .any(|callee| callee.kind() == KT_SAFE_ACCESS_EXPR)
}

/// Whether the children of `node` are statements that run one after another.
fn holds_statements(evaluation: &Evaluation<'_>, node: &SyntaxNode) -> bool {
    match node.kind() {
        BLOCK | SWITCH_CASE => true,
        // An unbraced branch is a statement alone.
        KT_BLOCK => {
            node.children_with_tokens()
                .any(|child| child.kind() == L_BRACE)
                || node
                    .parent()
                    .is_some_and(|parent| parent.kind() == KT_LAMBDA_EXPR)
        }
        KT_SOURCE_FILE => {
            evaluation.file.language(evaluation.db) == vlie_common::Language::KotlinScript
        }
        _ => false,
    }
}

/// The text a removal of a trailing lambda takes: the lambda and the space
/// before it.
pub(in crate::refactor) fn trailing_range(call: &Call) -> Option<TextRange> {
    let lambda = call.arguments.last().filter(|a| a.position.is_none())?;
    let before = lambda.value.first_token()?.prev_token();
    let start = std::iter::successors(before, vlie_parser::SyntaxToken::prev_token)
        .find(|token| !token.kind().is_trivia())?
        .text_range()
        .end();
    let end = lambda.value.text_range().end();
    Some(TextRange::new(start, end))
}
