// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin calls of an override that name some of their arguments.

use smol_str::SmolStr;
use vlie_parse_queries::positioning::significant_range;

use super::call_locals::{check_dropped, passed_effects, unboxes};
use super::call_sites::CallSite;
use super::calls::{FileCalls, write_list};
use super::clash::ParamSource;
use super::list_text::Item;
use super::options::SideEffectPolicy;
use crate::refactor::change_signature::Refusal;
use crate::refactor::change_signature::call::Argument;
use crate::refactor::change_signature::edits::Edits;
use crate::refactor::change_signature::hoist;
use crate::refactor::change_signature::list::List;
use crate::refactor::types::TypeWriter;
use crate::rename::kotlin_name;

/// Rewrites a call that names arguments. The arguments keep their order, and
/// with it that of their evaluation: one whose place no longer says which
/// parameter it is for gets the name of that parameter.
///
/// # Errors
/// Returns [`Refusal::EvaluationOrder`] or [`Refusal::NoStatement`] for an
/// argument that can't be removed.
pub(super) fn rewrite_kotlin_named_call<'db>(
    calls: &FileCalls<'_, 'db>,
    site: &CallSite,
    list: Option<&List>,
    edits: &mut Edits,
    imports: &mut Vec<SmolStr>,
) -> Result<(), Refusal> {
    let (evaluation, sig, call) = (calls.evaluation, calls.sig, &site.call);
    let source = evaluation.file.content(evaluation.db);
    let place_of = |old: usize| {
        sig.params
            .iter()
            .position(|param| matches!(param.source, ParamSource::Existing(o) if o == old))
    };

    let removed: Vec<&Argument> = call
        .arguments
        .iter()
        .filter(|argument| {
            argument
                .parameter
                .is_some_and(|old| place_of(old).is_none())
        })
        .collect();
    for argument in &removed {
        let effects = passed_effects(evaluation, argument, sig);
        if !effects.matter() {
            continue;
        }
        match sig.side_effect_policy {
            SideEffectPolicy::KeepAsStatement => {
                let unboxes = unboxes(evaluation, argument, sig);
                hoist::hoist(
                    evaluation, edits, call, argument, effects, unboxes, &removed,
                )?;
            }
            SideEffectPolicy::Drop => check_dropped(evaluation, call, argument, effects)?,
            SideEffectPolicy::Refuse => return Err(Refusal::EvaluationOrder),
        }
    }

    let mut items: Vec<Item> = Vec::new();
    let mut keeps_lambda = false;
    let mut naming = false;
    for argument in &call.arguments {
        let Some((old, place)) = argument
            .parameter
            .and_then(|old| Some((old, place_of(old)?)))
        else {
            continue;
        };
        if argument.position.is_none() && place + 1 == sig.params.len() {
            keeps_lambda = true;
            continue;
        }
        let param = &sig.params[place];
        let name = if param.name_changed {
            &param.name
        } else {
            &site.parameter_names[old]
        };
        naming |= argument.name.is_some() || argument.position.is_none() || place != old;
        let value = significant_range(evaluation.root, argument.value.text_range());
        // The item has the comments beside the value too.
        let mut range = argument
            .position
            .zip(list)
            .map_or(value, |(position, list)| list.item(position));
        let mut text = String::new();
        if naming && argument.name.is_none() {
            text = format!("{} = ", kotlin_name(name));
        } else if argument.name.is_some() && param.name_changed {
            text = format!("{} = ", kotlin_name(name));
            range = rowan::TextRange::new(value.start(), range.end());
        }
        text.push_str(&edits.text(source, range));
        items.push(Item {
            old: argument.position,
            text,
        });
    }

    let at = significant_range(evaluation.root, call.node.text_range()).start();
    let mut writer = TypeWriter::new(calls.db, evaluation.file, at);
    for param in &sig.params {
        if let ParamSource::Added {
            default: Some(default),
        } = &param.source
        {
            let value = default.render(calls.db, evaluation.file, at, &mut writer)?;
            items.push(Item {
                old: None,
                text: format!("{} = {value}", kotlin_name(&param.name)),
            });
        }
    }
    imports.extend(writer.imports().iter().cloned());
    write_list(call, source, &items, keeps_lambda, site.name, edits)
}
