// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The edits of a changed parameter list: the declaration, its
//! documentation, and every call.

use std::cmp::Reverse;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_parse_queries::SyntaxToken;
use vlie_syntax_kind::SyntaxKind::*;

use super::call::{Argument, Call};
use super::declaration::Declaration;
use super::edits::Edits;
use super::effects::{Effects, Evaluation, tokens};
use super::list::List;
use super::{Change, Refusal, conflicts, doc, hoist};
use crate::references::{ReferenceKind, aliased_references, find_references};
use crate::transaction::{RefactoringTransaction, TransactionError};

/// Make `change` to `declaration` and to its calls.
pub fn rewrite(
    declaration: &Declaration<'_>,
    change: Change<'_>,
    label: String,
) -> Result<RefactoringTransaction, TransactionError> {
    let db = declaration.db;
    conflicts::signature(declaration, change)?;
    let own = declaration.file.file_id(db);
    // The compilations of one file read the same text, so its first view
    // stands for all of them, and the declaration's for its own file.
    let mut uses: Vec<(FileId, Vec<TextRange>)> = vec![(own, Vec::new())];
    let mut positions: FxHashMap<SmolStr, usize> =
        std::iter::once((declaration.file.path(db).clone(), 0)).collect();
    // An import names every overload, whatever its parameters.
    let spelled = find_references(db, &declaration.symbol(), false)
        .into_iter()
        .filter(|reference| reference.kind != ReferenceKind::Import)
        .map(|reference| (reference.file, reference.range));
    for (file, range) in spelled.chain(aliased_references(db, &declaration.symbol())) {
        let path = db
            .lookup_file(file)
            .ok_or(TransactionError::MissingFile(file))?
            .path(db);
        let position = *positions.entry(path.clone()).or_insert_with(|| {
            uses.push((file, Vec::new()));
            uses.len() - 1
        });
        uses[position].1.push(range);
    }
    let mut transaction = RefactoringTransaction::new(label);
    for (file, names) in uses {
        for (range, text) in file_edits(declaration, change, file, &names)? {
            transaction.edit(db, file, range, text)?;
        }
    }
    Ok(transaction)
}

fn file_edits(
    declaration: &Declaration<'_>,
    change: Change<'_>,
    file: FileId,
    names: &[TextRange],
) -> Result<Vec<(TextRange, String)>, TransactionError> {
    let db = declaration.db;
    let source = db
        .lookup_file(file)
        .ok_or(TransactionError::MissingFile(file))?;
    if !names.is_empty() && vlie_salsa::is_generated(db, source) {
        return Err(Refusal::GeneratedCall.into());
    }
    let parse = vlie_parse_queries::queries::full_cst(db, source);
    let root = parse.cst();
    let evaluation = Evaluation {
        db,
        file: source,
        root: &root,
    };
    let mut calls = names
        .iter()
        .map(|range| {
            let name = root
                .covering_element(*range)
                .into_token()
                .ok_or(Refusal::NotACall)?;
            Call::at(&name, declaration, &evaluation)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if calls.iter().any(|call| {
        let range = call.node.text_range();
        parse
            .errors
            .iter()
            .any(|error| error.range.intersect(range).is_some())
    }) {
        return Err(Refusal::SyntaxError.into());
    }
    // A call in an argument comes before the call around it, and a call on
    // another's value after that one.
    calls.sort_by_key(|call| {
        let range = call.node.text_range();
        (range.end(), Reverse(range.start()))
    });
    calls.dedup_by_key(|call| call.callee.text_range());
    let mut edits = Edits::default();
    for call in &calls {
        let mut site = Site {
            evaluation: &evaluation,
            declaration,
            edits: &mut edits,
            call,
            list: call.list.as_ref().and_then(List::of),
        };
        if call.list.is_some() && site.list.is_none() {
            return Err(Refusal::SyntaxError.into());
        }
        match change {
            Change::Remove(index) => site.remove(index)?,
            Change::Swap(left) => site.swap(left)?,
            Change::Add(added) => site.add(added)?,
        }
    }
    if file == declaration.file.file_id(db) {
        declare(declaration, change, source.content(db), &mut edits)?;
    }
    Ok(edits.into_edits())
}

/// The edits of the declaration.
fn declare(
    declaration: &Declaration<'_>,
    change: Change<'_>,
    source: &str,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let list = List::of(&declaration.list).ok_or(Refusal::SyntaxError)?;
    match change {
        Change::Remove(index) => {
            let position = declaration.position(index);
            if position >= list.len() {
                return Err(Refusal::SyntaxError);
            }
            for range in list.removal(&(position..position + 1)) {
                edits.replace(range, "");
            }
            document(declaration, index, edits);
        }
        Change::Swap(left) => {
            let left = declaration.position(left);
            if left + 1 >= list.len() {
                return Err(Refusal::SyntaxError);
            }
            edits.swap(source, &list.swaps(left));
        }
        Change::Add(added) => {
            list.insert_at(edits, added.index, &added.source);
        }
    }
    Ok(())
}

/// Delete the `@param` tag of the parameter at `index`.
fn document(declaration: &Declaration<'_>, index: usize, edits: &mut Edits) {
    let comment = declaration
        .node
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .take_while(|token| token.kind().is_trivia())
        .filter(|token: &SyntaxToken| token.kind() == DOC_COMMENT)
        .last();
    let (Some(comment), Some(name)) = (comment, declaration.name(index)) else {
        return;
    };
    let name = vlie_parse_queries::identifier_name(name.text());
    if let Some(tag) = doc::parameter_tag(comment.text(), name)
        && let (Ok(start), Ok(end)) = (TextSize::try_from(tag.start), TextSize::try_from(tag.end))
    {
        let at = comment.text_range().start();
        edits.replace(TextRange::new(at + start, at + end), "");
    }
}

/// One call while its edits are made.
struct Site<'a, 'db> {
    evaluation: &'a Evaluation<'a>,
    declaration: &'a Declaration<'db>,
    edits: &'a mut Edits,
    call: &'a Call,
    list: Option<List>,
}

impl Site<'_, '_> {
    fn source(&self) -> &str {
        self.evaluation.file.content(self.evaluation.db)
    }

    /// Whether the call is in Kotlin.
    fn is_kotlin(&self) -> bool {
        self.call.node.kind() == KT_CALL_EXPR
    }

    /// The effects of evaluating `argument` and passing it to the parameter
    /// at `index`.
    fn passed(&self, argument: &Argument, index: usize) -> Effects {
        let value = hoist::spread(&argument.value).unwrap_or_else(|| argument.value.clone());
        let mut effects = self.evaluation.of(&value);
        if self.unboxes(argument, index) {
            effects |= Effects::THROW;
        }
        effects
    }

    /// Whether passing `argument` to the parameter at `index` unboxes it,
    /// which throws for null.
    fn unboxes(&self, argument: &Argument, index: usize) -> bool {
        self.declaration.takes_primitive(index) && !self.evaluation.is_primitive(&argument.value)
    }

    fn remove(&mut self, index: usize) -> Result<(), Refusal> {
        let call = self.call;
        let removed: Vec<&Argument> = call.of(index).collect();
        if removed.is_empty() && self.declaration.default_effects(index).matter() {
            return Err(Refusal::DefaultEffect);
        }
        conflicts::overload(
            self.evaluation,
            self.declaration,
            call,
            call.arguments.len() - removed.len(),
        )?;
        for argument in &removed {
            let effects = self.passed(argument, index);
            if effects.matter() {
                hoist::hoist(
                    self.evaluation,
                    self.edits,
                    call,
                    argument,
                    effects,
                    self.unboxes(argument, index),
                    &removed,
                )?;
            }
        }
        let positions: Vec<usize> = removed.iter().filter_map(|a| a.position).collect();
        if let (Some(list), Some(&first), Some(&last)) =
            (&self.list, positions.first(), positions.last())
        {
            for range in list.removal(&(first..last + 1)) {
                self.edits.replace(range, "");
            }
        }
        if removed.iter().any(|argument| argument.position.is_none()) {
            let range = hoist::trailing_range(call).ok_or(Refusal::SyntaxError)?;
            let left = if self.list.is_some() { "" } else { "()" };
            self.edits.replace(range, left);
        }
        Ok(())
    }

    fn add(&mut self, added: &super::defaults::AddedParameter) -> Result<(), Refusal> {
        if self.is_kotlin() {
            let parameters = super::call::parameters_after(self.declaration, Change::Add(added));
            let mapped = self
                .call
                .kotlin_mapping(&parameters)
                .ok_or(Refusal::ArgumentMismatch)?;
            let variadic = parameters.iter().position(|parameter| parameter.is_vararg);
            for (argument, mapped) in self.call.arguments.iter().zip(mapped) {
                let old = argument.parameter.ok_or(Refusal::ArgumentMismatch)?;
                let expected = old + usize::from(old >= added.index);
                if mapped.or(variadic) != Some(expected) {
                    return Err(Refusal::ArgumentMismatch);
                }
            }
            return conflicts::overload(
                self.evaluation,
                self.declaration,
                self.call,
                self.call.arguments.len(),
            );
        }
        self.add_java(added)
    }

    fn add_java(&mut self, added: &super::defaults::AddedParameter) -> Result<(), Refusal> {
        let count = self.declaration.parameters.len();
        // The added parameter uses the next unused identity. Choose the
        // shortest generated overload retaining every supplied argument.
        let mut target: Vec<_> = (0..count).collect();
        target.insert(added.index, count);
        if self.declaration.jvm_overloads() {
            while let Some(position) = target
                .iter()
                .rposition(|&index| index == count || self.declaration.has_default(index))
            {
                if self.call.of(target[position]).next().is_some() {
                    break;
                }
                target.remove(position);
            }
        }
        let missing: Vec<_> = target
            .iter()
            .copied()
            .filter(|&index| {
                (index == count || !self.declaration.is_vararg(index))
                    && self.call.of(index).next().is_none()
            })
            .collect();
        conflicts::overload(
            self.evaluation,
            self.declaration,
            self.call,
            self.call.arguments.len() + missing.len(),
        )?;
        let list = self.list.as_ref().ok_or(Refusal::SyntaxError)?;
        for index in missing {
            if index == count
                && added.index == count
                && count > 0
                && self.declaration.is_vararg(count - 1)
            {
                return Err(Refusal::Vararg);
            }
            let value = if index == count {
                added.java_value.clone()
            } else {
                super::defaults::existing_java_default(self.declaration, index)
            }
            .ok_or(Refusal::DefaultValue)?;
            let position = target
                .iter()
                .position(|&parameter| parameter == index)
                .ok_or(Refusal::ArgumentMismatch)?;
            let next = self
                .call
                .arguments
                .iter()
                .find(|argument| {
                    argument
                        .parameter
                        .is_some_and(|parameter| target[position + 1..].contains(&parameter))
                })
                .and_then(|argument| argument.position);
            let end = list.len()
                - usize::from(
                    self.declaration
                        .item
                        .modifiers
                        .contains(vlie_item_tree::Modifiers::SUSPEND),
                );
            list.insert_at(self.edits, next.unwrap_or(end), &value);
        }
        Ok(())
    }

    fn swap_omitted(&mut self, left: usize) -> Result<(), Refusal> {
        if self.call.of(left).next().is_none()
            && self.call.of(left + 1).next().is_none()
            && self
                .declaration
                .default_effects(left)
                .order_matters(self.declaration.default_effects(left + 1))
        {
            return Err(Refusal::EvaluationOrder);
        }
        if self.is_kotlin() {
            self.name_from(left)?;
            if let Some(second) = self.call.of(left + 1).next() {
                self.unwrap_lambda(second, left + 1)?;
            }
            return Ok(());
        }
        // If a Java overload provided only the left default of the pair,
        // moving it right makes the omitted right default part of that
        // overload. Pass that default explicitly instead.
        if self.declaration.has_default(left)
            && self.declaration.has_default(left + 1)
            && let Some(first) = self.call.of(left).next()
        {
            let value = super::defaults::existing_java_default(self.declaration, left + 1)
                .ok_or(Refusal::DefaultValue)?;
            conflicts::overload(
                self.evaluation,
                self.declaration,
                self.call,
                self.call.arguments.len() + 1,
            )?;
            let position = first.position.ok_or(Refusal::ArgumentMismatch)?;
            let list = self.list.as_ref().ok_or(Refusal::SyntaxError)?;
            self.edits
                .insert(list.item(position).start(), &format!("{value}, "));
        }
        Ok(())
    }

    fn swap(&mut self, left: usize) -> Result<(), Refusal> {
        let call = self.call;
        conflicts::overload(
            self.evaluation,
            self.declaration,
            call,
            call.arguments.len(),
        )?;
        let (Some(first), Some(second)) = (call.of(left).next(), call.of(left + 1).next()) else {
            return self.swap_omitted(left);
        };
        if first.name.is_some() || second.name.is_some() {
            self.name_from(left)?;
            return self.unwrap_lambda(second, left + 1);
        }
        let a = self.passed(first, left);
        let b = self.passed(second, left + 1);
        if a.order_matters(b)
            || self
                .evaluation
                .relies_on(&second.value, a, tokens(&first.value))
        {
            // Named arguments keep their order, so they are evaluated in it.
            self.name_from(left)?;
            return self.unwrap_lambda(second, left + 1);
        }
        let list = self.list.as_ref().ok_or(Refusal::SyntaxError)?;
        let position = first.position.ok_or(Refusal::SyntaxError)?;
        let source = self.evaluation.file.content(self.evaluation.db);
        match second.position {
            Some(_) => self.edits.swap(source, &list.swaps(position)),
            None => {
                let at = list.item(position).start();
                let lambda = self.take_lambda()?;
                self.edits.insert(at, &format!("{lambda}, "));
            }
        }
        Ok(())
    }

    /// Name each positional argument from the parameter at `left` on, whose
    /// positions stop selecting their parameters.
    fn name_from(&mut self, left: usize) -> Result<(), Refusal> {
        if !self.is_kotlin() || !self.declaration.is_kotlin() {
            return Err(Refusal::EvaluationOrder);
        }
        let call = self.call;
        for argument in &call.arguments {
            let index = argument.parameter.ok_or(Refusal::ArgumentMismatch)?;
            if index < left || argument.name.is_some() || argument.position.is_none() {
                continue;
            }
            if self.declaration.is_vararg(index) {
                return Err(Refusal::Unnameable);
            }
            let name = self.declaration.name(index).ok_or(Refusal::SyntaxError)?;
            let at = vlie_parse_queries::positioning::significant_range(
                self.evaluation.root,
                argument.value.text_range(),
            )
            .start();
            self.edits.insert(at, &format!("{} = ", name.text()));
        }
        Ok(())
    }

    /// Move a trailing lambda into the parentheses by the name of its
    /// parameter, at `index`, which stops being the last one.
    fn unwrap_lambda(&mut self, argument: &Argument, index: usize) -> Result<(), Refusal> {
        if argument.position.is_some() {
            return Ok(());
        }
        let name = self.declaration.name(index).ok_or(Refusal::SyntaxError)?;
        let range = hoist::trailing_range(self.call).ok_or(Refusal::SyntaxError)?;
        let lambda = self.edits.text(self.source(), range).trim().to_owned();
        if let Some(list) = self.list.as_ref() {
            self.edits.replace(range, "");
            list.append(self.edits, &format!("{} = {lambda}", name.text()));
        } else {
            // The trailing range starts after any explicit type arguments.
            self.edits
                .replace(range, format!("({} = {lambda})", name.text()));
        }
        Ok(())
    }

    /// Delete the trailing lambda and return its text.
    fn take_lambda(&mut self) -> Result<String, Refusal> {
        let range = hoist::trailing_range(self.call).ok_or(Refusal::SyntaxError)?;
        let text = self.edits.text(self.source(), range).trim().to_owned();
        self.edits.replace(range, "");
        Ok(text)
    }
}
