// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java change signature refactoring (`refactor.rewrite`): edits name, return
//! type, access modifier, parameters, and `throws` clause across the override
//! family and every Java and Kotlin call site in one transaction.

mod after;
mod body;
mod call_checks;
mod call_locals;
mod call_sites;
mod calls;
mod clash;
mod compared;
mod constructors;
mod declaration;
mod default_expr;
mod default_kotlin;
mod default_members;
mod default_place;
mod default_reader;
mod delegate;
mod exceptions;
pub mod family;
mod imports;
mod kotlin_decl;
pub mod list_text;
mod named_calls;
mod names;
pub mod options;
mod own_calls;
mod resolve;
mod rules;
mod type_checks;
mod type_vars;

use std::collections::BTreeMap;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database as _;
use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_hir_queries::DefKind;
use vlie_parse_queries::SyntaxToken;
use vlie_parse_queries::positioning::significant_range;
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::*;

pub use options::ChangeSignatureOptions;
pub use options::{
    OPT_ACCESS, OPT_KEEP_DELEGATING_OVERLOAD, OPT_KEEP_SIDE_EFFECTS, OPT_NAME, OPT_PARAMETERS,
    OPT_RETURN_TYPE, OPT_THROWS,
};

use crate::fixes::{
    CodeActionData, CodeActionKind, CodeActionProvider, OptionKind, RefactoringOption,
};
use crate::formatting::FormatOptions;
use crate::navigation::{header_name, symbol_at, symbol_view};
use crate::refactor::change_signature::{Refusal, edits::Edits};
use crate::refactor::types::import_edit;
use crate::symbol::SymbolId;
use crate::transaction::{RefactoringTransaction, TransactionError};
use after::After;
use body::prepare_body_edits;
use calls::rewrite_all_calls;
use clash::signature_clash;
use declaration::edit_declaration_header;
use exceptions::check_bodies_throw_less;
pub use exceptions::throws_more;
use family::{
    FamilyMember, member_constructor_item, member_function_item, override_family, param_node_name,
    value_parameter_nodes,
};
use names::check_written_names;
use options::{AccessModifier, CurrentParam, CurrentSignature, SignatureOptionSpec};
use resolve::resolve_signature;
use rules::{check_declaration_rules, check_delegating_call};
use type_checks::TypeChecks;

/// Code-action provider for Java Change Signature (`refactor.rewrite`),
/// offered on a Java method or constructor declaration or call.
pub struct ChangeSignature;

impl CodeActionProvider for ChangeSignature {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("change-signature")
    }

    fn options(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        let CodeActionData::ChangeSignature { target, .. } = data else {
            return Vec::new();
        };
        let Some(symbol) = target.resolve(db) else {
            return Vec::new();
        };
        if !matches!(symbol, DefKind::Function(_) | DefKind::Constructor(_)) {
            return Vec::new();
        }
        option_specs(db, file, symbol)
            .into_iter()
            .map(|spec| {
                let kind = match spec.key.as_str() {
                    OPT_ACCESS => OptionKind::Choice(vec![
                        SmolStr::new_static("public"),
                        SmolStr::new_static("protected"),
                        SmolStr::new_static("package"),
                        SmolStr::new_static("private"),
                    ]),
                    OPT_KEEP_DELEGATING_OVERLOAD => OptionKind::Choice(vec![
                        SmolStr::new_static("false"),
                        SmolStr::new_static("true"),
                    ]),
                    OPT_KEEP_SIDE_EFFECTS => OptionKind::Choice(vec![
                        SmolStr::new_static("true"),
                        SmolStr::new_static("false"),
                        SmolStr::new_static("refuse"),
                    ]),
                    _ => OptionKind::Text,
                };
                RefactoringOption {
                    key: spec.key,
                    label: spec.label,
                    kind,
                    default: Some(spec.default),
                }
            })
            .collect()
    }

    fn requires_input_prompt(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ChangeSignature { .. })
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        let Some((symbol, title_name)) = target_at(db, file, range) else {
            return Vec::new();
        };
        let view = symbol_view(db, file);
        let Ok(family) = override_family(db, view, symbol) else {
            return Vec::new();
        };
        let Some(primary) = primary_member(&family, symbol) else {
            return Vec::new();
        };
        if primary.file.language(db) != Language::Java
            || read_current_signature(db, primary).is_none()
        {
            return Vec::new();
        }
        let Some(target) = SymbolId::of(db, &symbol) else {
            return Vec::new();
        };
        vec![(
            format!("Change signature of '{title_name}'"),
            CodeActionData::ChangeSignature {
                target,
                options: BTreeMap::new(),
            },
        )]
    }

    fn compute(
        &self,
        _: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        format: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        self.compute_with_options(&[], db, file, data, format, &[])
    }

    fn compute_with_options(
        &self,
        _: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        format: &FormatOptions,
        refactor_options: &[(String, String)],
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let CodeActionData::ChangeSignature { target, options } = data else {
            return None;
        };
        if refactor_options.is_empty() {
            return Some(change_signature_with_answers(
                db, file, target, options, format,
            ));
        }
        let mut merged = options.clone();
        let mut seen = FxHashSet::default();
        for (key, value) in refactor_options {
            if !seen.insert(key.as_str()) {
                return Some(Err(TransactionError::InvalidOption {
                    key: SmolStr::from(key),
                    reason: format!("duplicate option `{key}` for `change-signature`"),
                }));
            }
            merged.insert(SmolStr::from(key), SmolStr::from(value));
        }
        Some(change_signature_with_answers(
            db, file, target, &merged, format,
        ))
    }
}

/// Shared per-file [`Edits`] and import accumulator ensuring body parameter
/// renames, call-site rewrites (including recursive/`super.` calls), and
/// declaration header edits compose cleanly with zero overlapping ranges.
#[derive(Default)]
pub(super) struct FileEditsMap {
    order: Vec<FileId>,
    seen: FxHashSet<FileId>,
    edits: FxHashMap<FileId, Edits>,
    imports: FxHashMap<FileId, Vec<SmolStr>>,
}

impl FileEditsMap {
    fn record(&mut self, fid: FileId) {
        if self.seen.insert(fid) {
            self.order.push(fid);
        }
    }

    pub(super) fn edits_for(&mut self, fid: FileId) -> &mut Edits {
        self.record(fid);
        self.edits.entry(fid).or_default()
    }

    pub(super) fn entry_for(&mut self, fid: FileId) -> (&mut Edits, &mut Vec<SmolStr>) {
        self.record(fid);
        (
            self.edits.entry(fid).or_default(),
            self.imports.entry(fid).or_default(),
        )
    }
}

/// Declares the interactive options (keys, labels, defaults) for `target`.
pub fn option_specs(
    db: &dyn Db,
    file: SourceFile,
    target: DefKind<'_>,
) -> Vec<SignatureOptionSpec> {
    let view = symbol_view(db, file);
    let Ok(family) = override_family(db, view, target) else {
        return Vec::new();
    };
    let Some(primary) = primary_member(&family, target) else {
        return Vec::new();
    };
    if primary.file.language(db) != Language::Java {
        return Vec::new();
    }
    let Some(current) = read_current_signature(db, primary) else {
        return Vec::new();
    };
    current.option_specs()
}

/// Applies `options` to `target` (a Java method or constructor), updating its
/// entire override family and every Java and Kotlin call site in one validated
/// [`RefactoringTransaction`].
///
/// # Errors
/// Returns [`TransactionError::Refused`] when a member is outside workspace
/// sources, an overload/erasure/functional-interface/access clash occurs, an
/// option or default expression is invalid, a removed parameter is still used,
/// an added checked exception is unhandled by a caller, or a method/callable
/// reference or side-effecting call cannot be rewritten safely.
pub fn change_signature(
    db: &VlieDatabase,
    file: SourceFile,
    target: DefKind<'_>,
    options: &ChangeSignatureOptions,
    format: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let view = symbol_view(db, file);
    let family = override_family(db, view, target)?;
    let primary = primary_member(&family, target).ok_or(Refusal::SyntaxError)?;
    let current = read_current_signature(db, primary).ok_or(Refusal::SyntaxError)?;
    let mut resolved = resolve_signature(db, primary, &current, options)?;
    check_declaration_rules(db, &family, &resolved)?;
    check_written_names(db, &family, &resolved)?;
    signature_clash(db, &family, &resolved)?;
    check_delegating_call(db, &family, &resolved)?;
    resolved.after = After::of(db, &family, &resolved);
    resolved.after.check_other_calls(db, &family, &resolved)?;

    let mut file_edits = FileEditsMap::default();
    for entry in &family {
        db.unwind_if_revision_cancelled();
        let fid = entry.file.file_id(db);
        prepare_body_edits(db, entry, &resolved, file_edits.edits_for(fid))?;
        let root = vlie_parse_queries::queries::full_cst(db, entry.file).cst();
        TypeChecks::new(db, entry.file, &root, &family, &resolved).check_body(entry)?;
    }
    check_bodies_throw_less(db, &family, &resolved)?;

    // A call takes the edits inside its arguments along, those of an overrider
    // in an anonymous class there too, so the declarations come first.
    for entry in &family {
        let fid = entry.file.file_id(db);
        let (edits, imports) = file_edits.entry_for(fid);
        edit_declaration_header(db, entry, &resolved, edits, imports)?;
    }
    rewrite_all_calls(db, &family, &resolved, &mut file_edits)?;
    resolved.after.check_bodies(db)?;

    let mut tx = RefactoringTransaction::new(format!("Change signature of '{}'", current.name));
    for fid in file_edits.order {
        let source = db
            .lookup_file(fid)
            .ok_or(TransactionError::MissingFile(fid))?;
        let mut edits = file_edits
            .edits
            .remove(&fid)
            .map(Edits::into_edits)
            .unwrap_or_default();
        if let Some(mut imports) = file_edits.imports.remove(&fid) {
            imports.sort();
            imports.dedup();
            if !imports.is_empty()
                && let Some((range, text)) = import_edit(db, source, &imports, format)
            {
                edits.push((range, text));
            }
        }
        edits.sort_by_key(|(r, _)| (r.start(), r.end()));
        for (range, text) in edits {
            tx.edit(db, fid, range, text)?;
        }
    }

    tx.validate(db)
}

/// `change_signature` for the option texts a caller gives by key, as an
/// editor or a script does. The keys are the `OPT_*` constants, and a key left
/// out keeps what the declaration has.
///
/// # Errors
/// Returns [`TransactionError::StaleContent`] when `target` no longer names a
/// Java method or constructor, [`TransactionError::Refused`] for an unknown
/// key or a malformed value, and what `change_signature` returns.
pub fn change_signature_with_answers(
    db: &VlieDatabase,
    file: SourceFile,
    target: &SymbolId,
    answers: &BTreeMap<SmolStr, SmolStr>,
    format: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let stale = || TransactionError::StaleContent(file.file_id(db));
    let symbol = target.resolve(db).ok_or_else(stale)?;
    if !matches!(symbol, DefKind::Function(_) | DefKind::Constructor(_)) {
        return Err(stale());
    }
    let view = symbol_view(db, file);
    let family = override_family(db, view, symbol)?;
    let primary = primary_member(&family, symbol).ok_or_else(stale)?;
    let current = read_current_signature(db, primary).ok_or_else(stale)?;
    let options = ChangeSignatureOptions::from_answers(&current, answers)?;
    change_signature(db, file, symbol, &options, format)
}

/// Locates a Java method or constructor declaration or call at `range`.
fn target_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    range: TextRange,
) -> Option<(DefKind<'db>, SmolStr)> {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let token = vlie_parse_queries::positioning::token_at_offset(&root, range.start())
        .next()
        .or_else(|| {
            range.start().checked_sub(1.into()).and_then(|prev| {
                vlie_parse_queries::positioning::token_at_offset(&root, prev).next()
            })
        })?;

    if let Some(decl) = token
        .parent_ancestors()
        .find(|n| matches!(n.kind(), METHOD_DECL | CONSTRUCTOR_DECL))
    {
        let body_start = decl
            .children()
            .find(|c| c.kind() == BLOCK)
            .map(|b| significant_range(&root, b.text_range()).start());
        let in_header = body_start.is_none_or(|start| range.end() <= start);
        if in_header && let Some(name_tok) = header_name(&decl) {
            let sym = symbol_at(db, file, name_tok.text_range().start())?;
            if matches!(sym, DefKind::Function(_) | DefKind::Constructor(_)) {
                return Some((sym, SmolStr::new(name_tok.text())));
            }
        }
    }

    if let Some(sym) = call_target_at(db, file, &token) {
        let title_name = match sym {
            DefKind::Function(m) => member_function_item(db, m)?.name.as_str().into(),
            DefKind::Constructor(m) => m.owner.fqn(db).class_path.last()?.clone(),
            _ => return None,
        };
        return Some((sym, title_name));
    }

    None
}

fn call_target_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    if let Some(sym) = symbol_at(db, file, token.text_range().start())
        && matches!(sym, DefKind::Function(_) | DefKind::Constructor(_))
    {
        return Some(sym);
    }
    for anc in token.parent_ancestors() {
        match anc.kind() {
            CALL_EXPR => {
                let list = anc.children().find(|c| c.kind() == ARG_LIST)?;
                let callee_tok = anc
                    .descendants_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .filter(|t| {
                        matches!(t.kind(), IDENT | THIS_KW | SUPER_KW)
                            && t.text_range().end() <= list.text_range().start()
                    })
                    .last()?;
                let sym = symbol_at(db, file, callee_tok.text_range().start()).or_else(|| {
                    crate::navigation::delegation_symbol_at(
                        db,
                        file,
                        callee_tok.text_range().start(),
                    )
                })?;
                if matches!(sym, DefKind::Function(_) | DefKind::Constructor(_)) {
                    return Some(sym);
                }
            }
            NEW_EXPR => {
                let list = anc.children().find(|c| c.kind() == ARG_LIST)?;
                let type_tok = anc
                    .descendants_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .filter(|t| {
                        t.kind() == IDENT && t.text_range().end() <= list.text_range().start()
                    })
                    .last()?;
                let sym = symbol_at(db, file, type_tok.text_range().start())?;
                if matches!(sym, DefKind::Constructor(_)) {
                    return Some(sym);
                }
            }
            BLOCK | METHOD_DECL | CONSTRUCTOR_DECL => break,
            _ => {}
        }
    }
    None
}

fn primary_member<'a, 'db>(
    family: &'a [FamilyMember<'db>],
    target: DefKind<'db>,
) -> Option<&'a FamilyMember<'db>> {
    family
        .iter()
        .find(|m| m.symbol == target)
        .or_else(|| family.first())
}

/// Read the current written signature for a family member.
pub fn read_current_signature(db: &dyn Db, entry: &FamilyMember<'_>) -> Option<CurrentSignature> {
    let source = entry.file.content(db);
    let root = vlie_parse_queries::queries::full_cst(db, entry.file).cst();
    let node = entry.cst_node(db)?;
    let (_, param_nodes) = value_parameter_nodes(&node)?;

    let params = param_nodes
        .iter()
        .map(|p| {
            let is_vararg = p
                .children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .any(|t| t.kind() == ELLIPSIS);
            let ty_node = p
                .children()
                .find(|c| matches!(c.kind(), CLASS_TYPE | PRIMITIVE_TYPE | ARRAY_TYPE))?;
            let ty_range = significant_range(&root, ty_node.text_range());
            let mut ty = source[std::ops::Range::<usize>::from(ty_range)].to_owned();
            if let Some(dims) = p.children().find(|c| c.kind() == DIMENSIONS) {
                ty.push_str(dims.text().to_string().trim());
            }
            let name = param_node_name(p)?;
            Some(CurrentParam {
                ty: SmolStr::new(ty),
                name,
                is_vararg,
            })
        })
        .collect::<Option<Vec<_>>>()?;

    let throws: Vec<SmolStr> = node
        .children()
        .find(|c| c.kind() == THROWS_LIST)
        .into_iter()
        .flat_map(|list| list.children())
        .filter(|c| matches!(c.kind(), CLASS_TYPE | PRIMITIVE_TYPE | ARRAY_TYPE))
        .map(|c| {
            let r = significant_range(&root, c.text_range());
            SmolStr::new(&source[std::ops::Range::<usize>::from(r)])
        })
        .collect();

    if entry.is_constructor {
        let item = member_constructor_item(db, entry.member)?;
        let name = header_name(&node)?.text().into();
        return Some(CurrentSignature {
            is_constructor: true,
            name,
            return_type: None,
            access: AccessModifier::from_visibility(item.visibility),
            params,
            throws,
        });
    }

    let item = member_function_item(db, entry.member)?;
    let return_type = if node
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .any(|t| t.kind() == VOID_KW)
    {
        Some(SmolStr::new_static("void"))
    } else {
        let ty_node = node
            .children()
            .find(|c| matches!(c.kind(), CLASS_TYPE | PRIMITIVE_TYPE | ARRAY_TYPE))?;
        let r = significant_range(&root, ty_node.text_range());
        let mut ty = source[std::ops::Range::<usize>::from(r)].to_owned();
        if let Some(dims) = node.children().find(|c| c.kind() == DIMENSIONS) {
            ty.push_str(dims.text().to_string().trim());
        }
        Some(SmolStr::new(ty))
    };

    Some(CurrentSignature {
        is_constructor: false,
        name: item.name.as_str().into(),
        return_type,
        access: AccessModifier::from_visibility(item.visibility),
        params,
        throws,
    })
}
