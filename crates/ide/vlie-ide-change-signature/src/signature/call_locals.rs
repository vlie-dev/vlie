// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Arguments evaluated before the call, where the new signature has them in
//! another order or not at all.

use std::fmt::Write as _;

use rowan::TextSize;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::ast::java::{Expr, make as java_make};
use vlie_parse_queries::ast::kotlin::{KtExpr, make as kotlin_make};
use vlie_parse_queries::positioning::significant_range;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind::*;
use vlie_type_model::{PrimitiveType, TypeKind};

use super::calls::FileCalls;
use super::clash::{ParamSource, ResolvedSignature};
use super::exceptions::added_defaults;
use super::options::{SideEffectPolicy, check_java_identifier};
use crate::navigation::symbol_at;
use crate::refactor::change_signature::Refusal;
use crate::refactor::change_signature::call::{Argument, Call};
use crate::refactor::change_signature::edits::Edits;
use crate::refactor::change_signature::effects::{Effects, Evaluation, results, tokens};
use crate::refactor::change_signature::hoist::{
    enclosing_statement, infers_from_parameter, spread, statement_of,
};
use crate::refactor::types::{Slot, TypeSyntax, TypeWriter};
use crate::rename::kotlin_name;

/// What evaluating `argument` and passing it to its old parameter does.
pub(super) fn passed_effects(
    evaluation: &Evaluation<'_>,
    argument: &Argument,
    sig: &ResolvedSignature<'_>,
) -> Effects {
    let value = spread(&argument.value).unwrap_or_else(|| argument.value.clone());
    let mut effects = evaluation.of(&value);
    if unboxes(evaluation, argument, sig) {
        effects |= Effects::THROW;
    }
    effects
}

/// Whether passing `argument` to its old parameter unboxes it, which throws
/// for null.
pub(super) fn unboxes(
    evaluation: &Evaluation<'_>,
    argument: &Argument,
    sig: &ResolvedSignature<'_>,
) -> bool {
    argument.parameter.is_some_and(|old| {
        let primitive = sig.old_param_types[old]
            .is_some_and(|ty| matches!(ty.kind(evaluation.db), TypeKind::Primitive(_)));
        primitive && !sig.old_param_varargs[old] && !evaluation.is_primitive(&argument.value)
    })
}

/// Checks that no other code compiles only after the evaluation of
/// `argument`, which `effects` describe and the call no longer has: code that
/// reads a name by a type proven there, or a local assigned there.
///
/// # Errors
/// Returns [`Refusal::EvaluationOrder`] where some may.
pub(super) fn check_dropped(
    evaluation: &Evaluation<'_>,
    call: &Call,
    argument: &Argument,
    effects: Effects,
) -> Result<(), Refusal> {
    let assigns = argument.value.descendants().any(|node| {
        node.kind() == ASSIGN_EXPR
            && node.first_child().is_some_and(|target| {
                let name = significant_range(evaluation.root, target.text_range()).start();
                target.kind() == NAME_EXPR
                    && matches!(
                        symbol_at(evaluation.db, evaluation.file, name),
                        Some(DefKind::Local { .. })
                    )
            })
    });
    let function = call
        .node
        .ancestors()
        .filter(|n| n.kind() == KT_FUN_DECL)
        .last();
    let around = function.as_ref().unwrap_or(evaluation.root);
    if assigns || evaluation.relies_on(around, effects, tokens(&argument.value)) {
        return Err(Refusal::EvaluationOrder);
    }
    Ok(())
}

/// The arguments that have to be evaluated before the call, by their index.
#[derive(Default)]
struct Hoisted {
    arguments: Vec<usize>,
    /// Those of them whose parameter is removed.
    removed: FxHashSet<usize>,
    effects: Effects,
}

/// Which arguments of `call` to evaluate before it, so that all of them keep
/// their order.
///
/// # Errors
/// Returns [`Refusal::EvaluationOrder`] where the options refuse to keep what
/// a removed argument does.
fn arguments_to_hoist(
    evaluation: &Evaluation<'_>,
    call: &Call,
    sig: &ResolvedSignature<'_>,
) -> Result<Hoisted, Refusal> {
    let effects: Vec<Effects> = call
        .arguments
        .iter()
        .map(|argument| passed_effects(evaluation, argument, sig))
        .collect();
    let places: Vec<Option<usize>> = call
        .arguments
        .iter()
        .map(|argument| {
            sig.params.iter().position(|param| {
                matches!(param.source, ParamSource::Existing(old)
                    if argument.parameter == Some(old))
            })
        })
        .collect();
    let mut hoisted = Hoisted::default();
    let matters = |index: usize| places[index].is_none() && effects[index].matter();
    if (0..places.len()).any(matters) {
        match sig.side_effect_policy {
            SideEffectPolicy::Refuse => return Err(Refusal::EvaluationOrder),
            SideEffectPolicy::Drop => {
                for index in (0..places.len()).filter(|&index| matters(index)) {
                    check_dropped(evaluation, call, &call.arguments[index], effects[index])?;
                }
            }
            SideEffectPolicy::KeepAsStatement => {
                hoisted.removed = (0..places.len()).filter(|&index| matters(index)).collect();
            }
        }
    }

    // Whether `second` can only be evaluated after `first`.
    let follows = |second: usize, first: usize| {
        let (before, after) = (&call.arguments[first].value, &call.arguments[second].value);
        effects[first].order_matters(effects[second])
            || evaluation.relies_on(after, effects[first], tokens(before))
    };
    // An argument that trades places with a later one, or stands before one
    // that leaves the call, is evaluated before the call as well.
    let mut moved: FxHashSet<usize> = hoisted.removed.clone();
    let mut last: Option<usize> = hoisted.removed.iter().copied().max();
    for (first, place) in places.iter().enumerate() {
        let Some(place) = place else {
            continue;
        };
        for (second, other) in places.iter().enumerate().skip(first + 1) {
            let overtakes = match other {
                Some(other) => place > other,
                None => hoisted.removed.contains(&second),
            };
            if overtakes && follows(second, first) {
                moved.extend([first, second]);
                last = last.max(Some(second));
            }
        }
    }
    for index in (0..last.map_or(0, |last| last + 1)).rev() {
        if moved.contains(&index)
            || places[index].is_some()
                && hoisted.arguments.iter().any(|&later| follows(later, index))
        {
            hoisted.arguments.push(index);
            hoisted.effects |= effects[index];
        }
    }
    hoisted.arguments.reverse();
    Ok(hoisted)
}

/// Evaluates before the statement of `call` what its arguments no longer
/// evaluate in order, and returns the local that holds each one kept.
///
/// # Errors
/// Returns [`Refusal::EvaluationOrder`] and the refusals of
/// [`enclosing_statement`] where no place before the call evaluates the same.
pub(super) fn hoist_reordered_and_removed<'db>(
    calls: &FileCalls<'_, 'db>,
    call: &Call,
    edits: &mut Edits,
    imports: &mut Vec<SmolStr>,
    used: &mut FxHashSet<SmolStr>,
) -> Result<FxHashMap<usize, String>, Refusal> {
    let (evaluation, sig) = (calls.evaluation, calls.sig);
    let kotlin = evaluation.file.language(evaluation.db).is_kotlin();
    let source = evaluation.file.content(evaluation.db);
    let hoisted = arguments_to_hoist(evaluation, call, sig)?;
    let mut locals: FxHashMap<usize, String> = FxHashMap::default();
    if hoisted.arguments.is_empty() {
        return Ok(locals);
    }

    let mut before = evaluation.of_callee(&call.callee);
    let statement = enclosing_statement(evaluation, &call.node, &mut before)?;
    let start = call.arguments[0].value.text_range().start();
    let relies = |index: &usize| {
        let earlier = tokens(&statement).take_while(|token| token.text_range().end() <= start);
        evaluation.relies_on(&call.arguments[*index].value, before, earlier)
    };
    if hoisted.effects.order_matters(before) || hoisted.arguments.iter().any(relies) {
        return Err(Refusal::EvaluationOrder);
    }
    let at = significant_range(evaluation.root, statement.text_range()).start();
    let separator = statement_separator(source, at, kotlin);
    let mut names = enclosing_identifiers(&statement);
    // A new argument stands behind the locals and can't declare their names.
    names.extend(
        added_defaults(sig)
            .flat_map(|default| default.declared())
            .cloned(),
    );
    let mut writer = TypeWriter::new(calls.db, evaluation.file, at);
    let mut statements = String::new();
    for index in hoisted.arguments {
        let argument = &call.arguments[index];
        let value = spread(&argument.value).unwrap_or_else(|| argument.value.clone());
        if hoisted.removed.contains(&index) {
            let value = statement_of(evaluation, argument, unboxes(evaluation, argument, sig))?;
            let range = significant_range(evaluation.root, value.text_range());
            let end = if kotlin { "" } else { ";" };
            let _ = write!(statements, "{}{end}{separator}", edits.text(source, range));
            continue;
        }
        let old = argument.parameter.ok_or(Refusal::ArgumentMismatch)?;
        let base = &sig.old_param_names[old];
        let name = fresh_name(evaluation.db, evaluation.file, base, &names, used);
        let local = local_declaration(calls, (&value, old), &name, edits, &mut writer)?;
        let _ = write!(statements, "{local}{separator}");
        let passed = if kotlin {
            // A spread stays one, or an array would be passed as an element.
            let star = if spread(&argument.value).is_some() {
                "*"
            } else {
                ""
            };
            format!("{star}{}", kotlin_name(&name))
        } else {
            name
        };
        locals.insert(index, passed);
    }
    edits.insert(at, &statements);
    imports.extend(writer.imports().iter().cloned());
    Ok(locals)
}

/// Whether the Kotlin `value`, an argument for the old parameter `old`, has
/// the parameter's type only because it is passed there: a local of it would
/// get another type or none.
fn needs_expected_type(
    evaluation: &Evaluation<'_>,
    sig: &ResolvedSignature<'_>,
    value: &SyntaxNode,
    old: usize,
) -> bool {
    let int = sig.old_param_types[old].is_some_and(|ty| {
        matches!(
            ty.kind(evaluation.db),
            TypeKind::Primitive(PrimitiveType::Int)
        )
    });
    let number = |node: &SyntaxNode| {
        let text = node.text().to_string();
        matches!(node.kind(), KT_LITERAL_EXPR | KT_UNARY_EXPR)
            && text
                .trim()
                .trim_start_matches(['-', '+'])
                .starts_with(|c: char| c.is_ascii_digit())
    };
    infers_from_parameter(evaluation, value) || !int && results(value).iter().any(number)
}

/// The declaration of the local `local_name` with the value `value`, an
/// argument for the old parameter `old`.
fn local_declaration<'db>(
    calls: &FileCalls<'_, 'db>,
    (value, old): (&SyntaxNode, usize),
    local_name: &str,
    edits: &Edits,
    writer: &mut TypeWriter<'db>,
) -> Result<String, Refusal> {
    let (evaluation, sig) = (calls.evaluation, calls.sig);
    let source = evaluation.file.content(evaluation.db);
    let val_range = significant_range(evaluation.root, value.text_range());
    let val_text = edits.text(source, val_range);

    if evaluation.file.language(evaluation.db).is_kotlin() {
        if needs_expected_type(evaluation, sig, value, old) {
            return Err(Refusal::NoStatement);
        }
        let ident: kotlin_make::Identifier = local_name
            .parse()
            .map_err(|_| Refusal::UnrepresentableType)?;
        let parsed = vlie_parse_queries::parse_text(
            "Init.kt",
            &format!("val x = {val_text}\n"),
            Language::Kotlin,
            vlie_parse_queries::ParseMode::Full,
        );
        if let Some(kt_expr) = parsed
            .cst()
            .descendants()
            .find_map(KtExpr::cast)
            .filter(|e| e.syntax().text().to_string().trim() == val_text.trim())
        {
            let decl =
                kotlin_make::property(kotlin_make::Binding::Val, &ident, None, Some(&kt_expr));
            return Ok(decl.syntax().text().to_string());
        }
        return Ok(format!("val {} = {val_text}", kotlin_name(local_name)));
    }

    let ty = crate::expression_types::expression_type(calls.db, evaluation.file, val_range)
        .or_else(|| sig.old_param_types[old])
        .ok_or(Refusal::UnrepresentableType)?;
    let TypeSyntax::Java(ast_ty) = writer
        .write(ty, Slot::Other)
        .map_err(|_| Refusal::UnrepresentableType)?
    else {
        return Err(Refusal::UnrepresentableType);
    };
    let release =
        vlie_salsa::resolve_target_versions(evaluation.db, evaluation.file.file_id(evaluation.db))
            .java;
    let ident = check_java_identifier(local_name, release, java_make::NameContext::Ordinary)?;
    let parsed = vlie_parse_queries::parse_text(
        "Init.java",
        &format!("class P {{ void m() {{ Object x = {val_text}; }} }}\n"),
        Language::Java,
        vlie_parse_queries::ParseMode::Full,
    );
    let init_expr = parsed
        .cst()
        .descendants()
        .find(|n| n.kind() == DECLARATOR)
        .and_then(|d| d.children().find_map(Expr::cast))
        .ok_or(Refusal::SyntaxError)?;
    let decl = java_make::local_variable(&[], &ast_ty, &ident, &init_expr);
    Ok(decl.syntax().text().to_string())
}

/// What separates a statement inserted at `at` from the one there.
fn statement_separator(source: &str, at: TextSize, is_kotlin: bool) -> String {
    let line = source[..usize::from(at)]
        .rsplit('\n')
        .next()
        .unwrap_or_default();
    let starts_line = line.trim().is_empty() && usize::from(at) > line.len();
    if !starts_line {
        if is_kotlin {
            "; ".to_owned()
        } else {
            " ".to_owned()
        }
    } else {
        format!("{}{line}", vlie_formatter::line_ending(source))
    }
}

/// The names in the function or class around `statement`.
fn enclosing_identifiers(statement: &SyntaxNode) -> FxHashSet<SmolStr> {
    let scope = statement
        .ancestors()
        .find(|n| {
            matches!(
                n.kind(),
                METHOD_DECL | CONSTRUCTOR_DECL | KT_FUN_DECL | CLASS_BODY | KT_CLASS_BODY
            )
        })
        .unwrap_or_else(|| statement.clone());
    scope
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| t.kind() == IDENT)
        .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
        .collect()
}

/// A name for a local, `base` where that is free, that nothing uses yet.
fn fresh_name(
    db: &dyn Db,
    file: SourceFile,
    base: &str,
    scope_names: &FxHashSet<SmolStr>,
    used: &mut FxHashSet<SmolStr>,
) -> String {
    let release = vlie_salsa::resolve_target_versions(db, file.file_id(db)).java;
    let is_valid = |candidate: &str| {
        if file.language(db).is_kotlin() {
            candidate.parse::<kotlin_make::Identifier>().is_ok()
        } else {
            java_make::Identifier::new(candidate, release, java_make::NameContext::Ordinary).is_ok()
        }
    };
    let clean = if is_valid(base) { base } else { "arg" };
    if !scope_names.contains(clean) && !used.contains(clean) {
        used.insert(SmolStr::new(clean));
        return clean.to_owned();
    }
    for n in 0u32.. {
        let candidate = format!("{clean}{n}");
        if is_valid(&candidate)
            && !scope_names.contains(candidate.as_str())
            && !used.contains(candidate.as_str())
        {
            used.insert(SmolStr::new(&candidate));
            return candidate;
        }
    }
    unreachable!("unbounded counter always finds an unused local name")
}
