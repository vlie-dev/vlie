// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds every Java and Kotlin use of the changed method or constructor and
//! rewrites the calls to the new signature.

use std::cmp::Reverse;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::positioning::significant_range;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::*;

use super::FileEditsMap;
use super::call_checks::{Receiver, check_caller_access, check_not_shadowed, receiver};
use super::call_locals::hoist_reordered_and_removed;
use super::call_sites::{CallSite, UseSite, classify_use};
use super::clash::{ParamSource, ResolvedSignature};
use super::constructors::{constructor_extra_sites, rewrite_implicit_super_calls};
use super::exceptions::{
    check_catches_stay_reachable, check_java_checked_exceptions, check_reference_exceptions,
};
use super::family::FamilyMember;
use super::imports::rewrite_file_imports;
use super::list_text::{Item, replace_items};
use super::named_calls::rewrite_kotlin_named_call;
use super::own_calls::check_own_calls;
use super::type_checks::TypeChecks;
use crate::refactor::change_signature::Refusal;
use crate::refactor::change_signature::call::{Argument, Call};
use crate::refactor::change_signature::edits::Edits;
use crate::refactor::change_signature::effects::Evaluation;
use crate::refactor::change_signature::hoist::trailing_range;
use crate::refactor::change_signature::list::List;
use crate::refactor::types::TypeWriter;
use crate::references::{ReferenceKind, aliased_references, find_references};
use crate::rename::kotlin_name;
use crate::transaction::TransactionError;

/// The change of one file's calls.
pub(super) struct FileCalls<'a, 'db> {
    pub(super) db: &'db VlieDatabase,
    pub(super) evaluation: &'a Evaluation<'a>,
    pub(super) sig: &'a ResolvedSignature<'db>,
    pub(super) family: &'a [FamilyMember<'db>],
    pub(super) symbols: &'a [DefKind<'db>],
}

/// The uses in one file: the range of each name, and whether it is that of
/// an import.
type Sites = Vec<(TextRange, bool)>;

/// Rewrites every use of `family` to the signature `sig` in `file_edits`.
/// Where the old signature stays as a delegating overload, only a call on
/// `super` changes: the overload would call the overriding method again.
///
/// # Errors
/// Returns the [`Refusal`] of a use that can't mean the same afterwards.
pub(super) fn rewrite_all_calls<'db>(
    db: &'db VlieDatabase,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
    file_edits: &mut FileEditsMap,
) -> Result<(), TransactionError> {
    let symbols: Vec<DefKind<'db>> = family.iter().map(|m| m.symbol).collect();
    for (file, sites) in use_sites(db, family)? {
        db.unwind_if_revision_cancelled();
        rewrite_file_calls(db, family, &symbols, sig, (file, &sites), file_edits)?;
    }
    for entry in family.iter().filter(|entry| entry.is_constructor) {
        rewrite_implicit_super_calls(db, entry, sig, file_edits)?;
    }
    Ok(())
}

/// The uses of `family` by file. A file of several compilations counts once.
fn use_sites(
    db: &VlieDatabase,
    family: &[FamilyMember<'_>],
) -> Result<Vec<(FileId, Sites)>, TransactionError> {
    let mut by_file: Vec<(FileId, Sites)> = Vec::new();
    let mut positions: FxHashMap<SmolStr, usize> = FxHashMap::default();
    let mut seen: FxHashSet<(usize, TextRange)> = FxHashSet::default();
    let mut add = |file: FileId, range: TextRange, import: bool| {
        let source = db
            .lookup_file(file)
            .ok_or(TransactionError::MissingFile(file))?;
        let position = *positions.entry(source.path(db).clone()).or_insert_with(|| {
            by_file.push((file, Vec::new()));
            by_file.len() - 1
        });
        if seen.insert((position, range)) {
            by_file[position].1.push((range, import));
        }
        Ok::<(), TransactionError>(())
    };
    for entry in family {
        db.unwind_if_revision_cancelled();
        for reference in find_references(db, &entry.symbol, false) {
            if reference.kind != ReferenceKind::Declaration {
                let import = reference.kind == ReferenceKind::Import;
                add(reference.file, reference.range, import)?;
            }
        }
        for (file, range) in aliased_references(db, &entry.symbol) {
            add(file, range, false)?;
        }
        if entry.is_constructor {
            for (file, range) in constructor_extra_sites(db, entry)? {
                add(file, range, false)?;
            }
        }
    }
    Ok(by_file)
}

fn rewrite_file_calls<'db>(
    db: &'db VlieDatabase,
    family: &[FamilyMember<'db>],
    symbols: &[DefKind<'db>],
    sig: &ResolvedSignature<'db>,
    (file, sites): (FileId, &Sites),
    file_edits: &mut FileEditsMap,
) -> Result<(), TransactionError> {
    let source = db
        .lookup_file(file)
        .ok_or(TransactionError::MissingFile(file))?;
    let generated = vlie_salsa::is_generated(db, source);
    if generated && !sig.keep_delegating_overload && !sites.is_empty() {
        return Err(Refusal::GeneratedCall.into());
    }
    let parse = vlie_parse_queries::queries::full_cst(db, source);
    let root = parse.cst();
    let mut calls: Vec<CallSite> = Vec::new();
    let mut renamed: Vec<TextRange> = Vec::new();
    let mut imports: Vec<SyntaxToken> = Vec::new();
    for &(range, import) in sites {
        let token = root
            .covering_element(range)
            .into_token()
            .ok_or(Refusal::NotACall)?;
        if import {
            imports.push(token);
            continue;
        }
        match classify_use(db, source, &token, family, sig)? {
            UseSite::Reference(node) => {
                check_reference(db, source, &root, (&node, range), family, sig)?;
                if !sig.keep_delegating_overload {
                    renamed.push(range);
                }
            }
            UseSite::Call(site) => {
                let node = &site.call.node;
                check_java_checked_exceptions(db, source, node, family, sig)?;
                if sig.keep_delegating_overload && !matches!(receiver(node), Receiver::Super) {
                    continue;
                }
                if generated {
                    return Err(Refusal::GeneratedCall.into());
                }
                let whole = node.text_range();
                if parse
                    .errors
                    .iter()
                    .any(|error| error.range.intersect(whole).is_some())
                {
                    return Err(Refusal::SyntaxError.into());
                }
                check_caller_access(db, source, &root, range.start(), family, sig, Some(node))?;
                check_catches_stay_reachable(db, source, node, family, sig)?;
                check_not_shadowed(db, source, &root, node, family, sig)?;
                calls.push(site);
            }
        }
    }

    // An outer call takes the text of the calls in its arguments.
    calls.sort_by_key(|site| {
        let range = site.call.node.text_range();
        (range.end(), Reverse(range.start()))
    });
    calls.dedup_by_key(|site| site.call.node.text_range());

    let evaluation = Evaluation {
        db,
        file: source,
        root: &root,
    };
    let job = FileCalls {
        db,
        evaluation: &evaluation,
        sig,
        family,
        symbols,
    };
    let (edits, added_imports) = file_edits.entry_for(file);
    rewrite_file_imports(db, source, &root, family, &imports, sig, edits);
    for range in renamed {
        job.rename(range, edits);
    }
    let mut locals: FxHashSet<SmolStr> = FxHashSet::default();
    for site in &calls {
        db.unwind_if_revision_cancelled();
        job.rewrite_call(site, edits, added_imports, &mut locals)?;
    }
    check_own_calls(&job, &calls)?;
    Ok(())
}

/// Checks that the method reference `node`, whose name is at `name`, still
/// fits where it stands.
fn check_reference<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    root: &SyntaxNode,
    (node, name): (&SyntaxNode, TextRange),
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    check_reference_exceptions(db, file, node, family, sig)?;
    if sig.keep_delegating_overload {
        // The overload would call the overriding method again.
        return match receiver(node) {
            Receiver::Super => Err(Refusal::MethodReference),
            Receiver::None | Receiver::Expression(_) => Ok(()),
        };
    }
    if sig.shape_changed {
        return Err(Refusal::MethodReference);
    }
    check_caller_access(db, file, root, name.start(), family, sig, None)
}

impl<'db> FileCalls<'_, 'db> {
    pub(super) fn is_kotlin(&self) -> bool {
        self.evaluation
            .file
            .language(self.evaluation.db)
            .is_kotlin()
    }

    /// Writes the new method name at `range`, unless an alias stands there.
    fn rename(&self, range: TextRange, edits: &mut Edits) {
        let sig = self.sig;
        let source = self.evaluation.file.content(self.evaluation.db);
        if !sig.name_changed
            || sig.is_constructor
            || vlie_parse_queries::identifier_name(&source[range]) != sig.old_name.as_str()
        {
            return;
        }
        if self.is_kotlin() {
            edits.replace(range, kotlin_name(&sig.new_name));
        } else {
            edits.replace(range, sig.new_name.as_str());
        }
    }

    fn rewrite_call(
        &self,
        site: &CallSite,
        edits: &mut Edits,
        imports: &mut Vec<SmolStr>,
        locals: &mut FxHashSet<SmolStr>,
    ) -> Result<(), Refusal> {
        let (evaluation, sig, call) = (self.evaluation, self.sig, &site.call);
        self.rename(site.name, edits);
        let mut checks =
            TypeChecks::new(self.db, evaluation.file, evaluation.root, self.family, sig);
        checks.check_result(&call.node)?;
        if sig.param_types_changed {
            checks.check_arguments(call)?;
        }
        let named = call
            .arguments
            .iter()
            .any(|argument| argument.name.is_some());
        if !sig.call_args_changed && !named {
            return Ok(());
        }
        let list = call.list.as_ref().and_then(List::of);
        if call.list.is_some() && list.is_none() {
            return Err(Refusal::SyntaxError);
        }
        if named {
            return rewrite_kotlin_named_call(self, site, list.as_ref(), edits, imports);
        }
        let hoisted = hoist_reordered_and_removed(self, call, edits, imports, locals)?;
        self.write_arguments(site, list.as_ref(), &hoisted, edits, imports)
    }

    /// Writes the arguments of a call that names none of them. `hoisted` has
    /// the local that holds an argument evaluated before the call.
    fn write_arguments(
        &self,
        site: &CallSite,
        list: Option<&List>,
        hoisted: &FxHashMap<usize, String>,
        edits: &mut Edits,
        imports: &mut Vec<SmolStr>,
    ) -> Result<(), Refusal> {
        let (evaluation, sig, call) = (self.evaluation, self.sig, &site.call);
        let source = evaluation.file.content(evaluation.db);
        let at = significant_range(evaluation.root, call.node.text_range()).start();
        let mut writer = TypeWriter::new(self.db, evaluation.file, at);
        let mut items: Vec<Item> = Vec::new();
        let mut keeps_lambda = false;
        for (place, param) in sig.params.iter().enumerate() {
            let old = match &param.source {
                ParamSource::Existing(old) => *old,
                ParamSource::Added { default } => {
                    if let Some(default) = default {
                        items.push(Item {
                            old: None,
                            text: default.render(self.db, evaluation.file, at, &mut writer)?,
                        });
                    }
                    continue;
                }
            };
            for (index, argument) in arguments_for(call, old) {
                let local = hoisted.get(&index);
                if argument.position.is_none() && place + 1 == sig.params.len() && local.is_none() {
                    keeps_lambda = true;
                    continue;
                }
                let text = local.cloned().unwrap_or_else(|| {
                    let range = argument
                        .position
                        .zip(list)
                        .map(|(position, list)| list.item(position))
                        .unwrap_or_else(|| {
                            significant_range(evaluation.root, argument.value.text_range())
                        });
                    edits.text(source, range)
                });
                items.push(Item {
                    old: argument.position,
                    text,
                });
            }
        }
        imports.extend(writer.imports().iter().cloned());
        write_list(call, source, &items, keeps_lambda, site.name, edits)
    }
}

/// The arguments of `call` for the old parameter `old`, with their indexes.
pub(super) fn arguments_for(call: &Call, old: usize) -> impl Iterator<Item = (usize, &Argument)> {
    call.arguments
        .iter()
        .enumerate()
        .filter(move |(_, argument)| argument.parameter == Some(old))
}

/// Puts `items` into the parentheses of `call`, which gets them where it has
/// none. A lambda behind them stays there where `keeps_lambda`.
///
/// # Errors
/// Returns [`Refusal::SyntaxError`] where the call lacks a parenthesis.
pub(super) fn write_list(
    call: &Call,
    source: &str,
    items: &[Item],
    keeps_lambda: bool,
    name: TextRange,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let has_lambda = call.arguments.last().is_some_and(|a| a.position.is_none());
    let lambda = if has_lambda {
        Some(trailing_range(call).ok_or(Refusal::SyntaxError)?)
    } else {
        None
    };
    if let Some(list) = &call.list {
        replace_items(list, source, items, edits)?;
        if let Some(lambda) = lambda.filter(|_| !keeps_lambda) {
            edits.replace(lambda, "");
        }
        return Ok(());
    }
    let texts: Vec<&str> = items.iter().map(|item| item.text.as_str()).collect();
    let list = format!("({})", texts.join(", "));
    match lambda {
        Some(lambda) if !keeps_lambda => edits.replace(lambda, list),
        Some(lambda) if !items.is_empty() => edits.insert(lambda.start(), &list),
        None if call.node.kind() == ENUM_CONSTANT && !items.is_empty() => {
            edits.insert(name.end(), &list);
        }
        _ => {}
    }
    Ok(())
}
