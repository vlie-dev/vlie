// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Range extraction and revalidation of the original expression.

mod java;
mod kotlin;

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_common::{ContentHash, Language, SyntaxKind};
use vlie_parser::{SyntaxNode, positioning::significant_range};
use vlie_salsa::{Db, SourceFile};
use vlie_types::{Type, TypeFlags, TypeKind};

use super::selection::{self, Selection, pick};
use crate::fixes::{ActionKind, FixData, FixProvider};
use crate::formatting::FormatOptions;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// Extracts an expression into an initialized local binding.
pub(crate) struct ExtractLocal;
const TITLE: &str = "Extract to local variable";

impl FixProvider for ExtractLocal {
    fn kind(&self) -> ActionKind {
        ActionKind::Extract
    }
    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }
    fn id(&self, data: &FixData) -> SmolStr {
        if matches!(
            data,
            FixData::ExtractLocal {
                replace_all_occurrences: true,
                ..
            }
        ) {
            "extract-local-variable:all".into()
        } else {
            "extract-local-variable".into()
        }
    }
    fn offer_range(
        &self,
        db: &dyn Db,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, FixData)> {
        let parse = vlie_parser::queries::full_cst(db, file);
        let root = parse.cst();
        let Some(selection) = pick(&root, file.language(db), range) else {
            return Vec::new();
        };
        if parse
            .errors
            .iter()
            .any(|error| error.range.intersect(selection.range).is_some())
        {
            return Vec::new();
        }
        let Some(ty) = expression_type(db, file, &selection) else {
            return Vec::new();
        };
        if declaration(db, file, &root, &selection, ty).is_none() {
            return Vec::new();
        }
        let range = selection.range;
        let expression_hash = ContentHash::of(
            &file.content(db)[usize::from(range.start())..usize::from(range.end())],
        );
        let data = |replace_all_occurrences| FixData::ExtractLocal {
            start: range.start().into(),
            end: range.end().into(),
            expression_hash,
            replace_all_occurrences,
        };
        let mut actions = vec![(
            TITLE.to_owned(),
            data(db.extract_local_options().replace_all_occurrences),
        )];
        if !db.extract_local_options().replace_all_occurrences
            && typed_occurrences(db, file, &root, &selection, ty).len() > 1
        {
            actions.push((format!("{TITLE} (replace all occurrences)"), data(true)));
        }
        actions
    }
    fn compute(
        &self,
        _: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::ExtractLocal {
            start,
            end,
            expression_hash,
            replace_all_occurrences,
        } = data
        else {
            return None;
        };
        Some(compute(
            db,
            file,
            *start,
            *end,
            *expression_hash,
            *replace_all_occurrences,
            options,
        ))
    }
}

// Parentheses have no HIR expression of their own. Locate the exact inner
// expression, including file-scope script statements.
fn expression_site<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    selection: &Selection,
) -> Option<(vlie_hir::FunctionLoc<'db>, vlie_hir::ExprId<'db>)> {
    let mut node = selection.node.clone();
    while matches!(
        node.kind(),
        SyntaxKind::PAREN_EXPR | SyntaxKind::KT_PAREN_EXPR
    ) {
        node = node.first_child()?;
    }
    let ptr = vlie_hir::CstPtr::new(node.text_range(), node.kind());
    let mut owners = crate::cursor_scope::bodies_at(db, file, &node);
    if owners.is_empty() {
        owners = crate::navigation::file_bodies(db, file);
    }
    owners.into_iter().find_map(|func| {
        let body = vlie_hir::function_body(db, func);
        Some((func, *body.source_map.expr_map.get(&ptr)?))
    })
}

fn expression_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    selection: &Selection,
) -> Option<Type<'db>> {
    let (func, expr) = expression_site(db, file, selection)?;
    let inference = vlie_infer::inference(db, func);
    let ty = inference
        .contextual_integer_type(expr)
        .or_else(|| inference.expr_types.get(expr))?;
    (!ty.has_error(db)
        && !ty.flags(db).intersects(TypeFlags::SOLVER_STATE)
        && !matches!(
            ty.kind(db),
            TypeKind::Error | TypeKind::Never | TypeKind::Unit
        ))
    .then_some(ty)
}

fn typed_occurrences(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    selection: &Selection,
    ty: Type<'_>,
) -> Vec<Selection> {
    selection::occurrences(db, file, root, selection, &|candidate| {
        expression_type(db, file, candidate) == Some(ty)
    })
}

struct Declaration {
    text: String,
    name: String,
    imports: Vec<SmolStr>,
}

fn declaration(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    selection: &Selection,
    ty: Type<'_>,
) -> Option<Declaration> {
    let mut call = selection.node.clone();
    if matches!(
        call.kind(),
        SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
    ) && let Some(selector) = call.last_child()
    {
        call = selector;
    }
    let base = matches!(
        call.kind(),
        SyntaxKind::CALL_EXPR | SyntaxKind::KT_CALL_EXPR
    )
    .then(|| call.first_child())
    .flatten()
    .and_then(|callee| {
        callee
            .descendants_with_tokens()
            .filter_map(|it| it.into_token())
            .filter(|token| token.kind() == SyntaxKind::IDENT)
            .last()
    })
    .map(|token| token.text().trim_matches('`').to_owned())
    .or_else(|| match ty.kind(db) {
        TypeKind::Applied { base, .. } => base.fqn(db).class_path.last().map(ToString::to_string),
        _ => None,
    })
    .unwrap_or_else(|| "value".to_owned());
    let base = base
        .strip_prefix("get")
        .filter(|name| name.starts_with(char::is_uppercase))
        .unwrap_or(&base);
    let mut chars = base.chars();
    let base = format!("{}{}", chars.next()?.to_lowercase(), chars.as_str());
    let base = if file.language(db) == Language::Java
        && !java::valid_name(db, file, &base)
        && !java::valid_name(db, file, &format!("{base}2"))
    {
        "value".to_owned()
    } else {
        base
    };
    let mut names: rustc_hash::FxHashSet<_> = root
        .descendants_with_tokens()
        .filter_map(|it| it.into_token())
        .filter(|token| token.kind() == SyntaxKind::IDENT)
        .map(|token| token.text().trim_matches('`').to_owned())
        .collect();
    if let Some(cursor) =
        crate::cursor_scope::cursor_scope(db, file, root, TextRange::empty(selection.range.start()))
    {
        names.extend(
            vlie_resolve::visible_names_at(
                db,
                cursor.func,
                cursor.scope,
                vlie_resolve::Namespace::Value,
                Some(&base),
            )
            .into_iter()
            .map(|candidate| candidate.name.to_string()),
        );
    }
    let name = std::iter::once(base.clone())
        .chain((2..).map(|index| format!("{base}{index}")))
        .find(|name| {
            !names.contains(name)
                && match file.language(db) {
                    Language::Java => java::valid_name(db, file, name),
                    _ => true,
                }
        })?;
    match file.language(db) {
        Language::Java => java::declaration(db, file, selection, ty, &name),
        Language::Kotlin | Language::KotlinScript => {
            kotlin::declaration(db, file, selection, ty, &name)
        }
        _ => None,
    }
}

fn compute(
    db: &dyn Db,
    file: SourceFile,
    start: u32,
    end: u32,
    hash: ContentHash,
    all: bool,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let stale = || TransactionError::StaleContent(id);
    let source = file.content(db);
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = parse.cst();
    let selection = selection::anchored(&root, file.language(db), source, start, end, hash)
        .ok_or_else(stale)?;
    if parse
        .errors
        .iter()
        .any(|error| error.range.intersect(selection.range).is_some())
    {
        return Err(stale());
    }
    let ty = expression_type(db, file, &selection).ok_or_else(stale)?;
    let choices = if all {
        typed_occurrences(db, file, &root, &selection, ty)
    } else {
        vec![selection.clone()]
    };
    let first = choices.first().ok_or_else(stale)?;
    let declaration = declaration(db, file, &root, first, ty).ok_or_else(stale)?;
    let at = significant_range(&root, first.statement.text_range()).start();
    let prefix = &source[..usize::from(at)];
    let line = prefix.rsplit('\n').next().unwrap_or_default();
    let indent: String = line
        .chars()
        .take_while(|ch| matches!(ch, ' ' | '\t'))
        .collect();
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut tx = RefactoringTransaction::new(TITLE);
    // When the statement starts a line, place the generated declaration at
    // its line start. The formatter can then normalize its leading layout,
    // while the statement's original indentation stays in the source.
    let (offset, generated) = if line == indent {
        (
            at - rowan::TextSize::of(line),
            format!("{indent}{}{newline}", declaration.text),
        )
    } else {
        (at, format!("{}{newline}{indent}", declaration.text))
    };
    let (range, mut text) = crate::formatting::normalize_generated_edit(
        source,
        TextRange::empty(offset),
        generated,
        file.language(db),
        options,
    );
    let import = super::types::import_edit(db, file, &declaration.imports, options);
    if let Some((import_range, import_text)) = import {
        if range == import_range && range.is_empty() {
            text.insert_str(0, &import_text);
        } else {
            tx.edit(db, id, import_range, import_text)?;
        }
    }
    tx.edit(db, id, range, text)?;
    for occurrence in choices {
        tx.edit(db, id, occurrence.range, declaration.name.as_str())?;
    }
    tx.validate(db)
}

#[cfg(test)]
mod tests;
