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
        self.offer_range_with_options(db, file, range, &[])
    }
    fn offer_range_with_options(
        &self,
        db: &dyn Db,
        file: SourceFile,
        range: TextRange,
        refactor_options: &[(String, String)],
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
        let use_var_override = refactor_options
            .iter()
            .find(|(key, _)| key == "use_var")
            .and_then(|(_, value)| match value.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            });
        let probe_overrides = ExtractOverrides {
            use_var: use_var_override.filter(|&enabled| enabled),
            ..ExtractOverrides::default()
        };
        if declaration(db, file, &root, &selection, ty, &probe_overrides).is_none() {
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
    fn cli_option_keys(&self, db: &dyn Db, file: SourceFile, data: &FixData) -> Vec<SmolStr> {
        if !matches!(data, FixData::ExtractLocal { .. }) {
            return Vec::new();
        }
        supported_option_keys(file.language(db))
            .iter()
            .map(|&key| SmolStr::from(key))
            .collect()
    }
    fn compute(
        &self,
        _: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        self.compute_with_options(&[], db, file, data, options, &[])
    }
    fn compute_with_options(
        &self,
        _: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
        refactor_options: &[(String, String)],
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
        let overrides = match parse_overrides(db, file, refactor_options) {
            Ok(overrides) => overrides,
            Err(err) => return Some(Err(err)),
        };
        let all = overrides
            .replace_all_occurrences
            .unwrap_or(*replace_all_occurrences);
        Some(compute(
            db,
            file,
            ExtractRequest {
                start: *start,
                end: *end,
                hash: *expression_hash,
                all,
                options,
                overrides: &overrides,
            },
        ))
    }
}

#[derive(Default)]
struct ExtractOverrides {
    name: Option<String>,
    replace_all_occurrences: Option<bool>,
    declare_final: Option<bool>,
    use_var: Option<bool>,
}

fn parse_bool_option(key: &str, value: &str) -> Result<bool, TransactionError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(TransactionError::InvalidOption {
            key: SmolStr::from(key),
            reason: format!(
                "invalid value `{value}` for option `{key}`; expected `true` or `false`"
            ),
        }),
    }
}

fn supported_option_keys(language: Language) -> &'static [&'static str] {
    if language == Language::Java {
        &[
            "name",
            "replace_all_occurrences",
            "declare_final",
            "use_var",
        ]
    } else {
        &["name", "replace_all_occurrences"]
    }
}

fn parse_overrides(
    db: &dyn Db,
    file: SourceFile,
    refactor_options: &[(String, String)],
) -> Result<ExtractOverrides, TransactionError> {
    let language = file.language(db);
    let mut seen = rustc_hash::FxHashSet::default();
    let mut overrides = ExtractOverrides::default();
    for (key, value) in refactor_options {
        if !seen.insert(key.as_str()) {
            return Err(TransactionError::InvalidOption {
                key: SmolStr::from(key),
                reason: format!("duplicate option `{key}` for `extract-local-variable`"),
            });
        }
        match key.as_str() {
            "name" => {
                let valid = match language {
                    Language::Java => java::valid_name(db, file, value),
                    Language::Kotlin | Language::KotlinScript => kotlin::valid_name(value),
                    _ => false,
                };
                if !valid {
                    return Err(TransactionError::InvalidOption {
                        key: SmolStr::from("name"),
                        reason: format!("invalid variable name `{value}` for option `name`"),
                    });
                }
                overrides.name = Some(value.clone());
            }
            "replace_all_occurrences" => {
                overrides.replace_all_occurrences = Some(parse_bool_option(key, value)?);
            }
            "declare_final" | "use_var" => {
                if language != Language::Java {
                    return Err(TransactionError::InvalidOption {
                        key: SmolStr::from(key),
                        reason: format!(
                            "option `{key}` is only supported for Java; \
                             supported options for Kotlin: name, replace_all_occurrences"
                        ),
                    });
                }
                let parsed = parse_bool_option(key, value)?;
                if key == "declare_final" {
                    overrides.declare_final = Some(parsed);
                } else {
                    overrides.use_var = Some(parsed);
                }
            }
            _ => {
                let supported = supported_option_keys(language).join(", ");
                return Err(TransactionError::InvalidOption {
                    key: SmolStr::from(key),
                    reason: format!(
                        "unknown option `{key}` for `extract-local-variable`; \
                         supported options: {supported}"
                    ),
                });
            }
        }
    }
    Ok(overrides)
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
    let mut owners = crate::cursor_scope::bodies_at(db, file, &node);
    if owners.is_empty() {
        owners = crate::navigation::file_bodies(db, file);
    }
    owners.into_iter().find_map(|func| {
        let body = vlie_hir::function_body(db, func);
        let base = vlie_hir::body_base_offset(db, func);
        Some((func, body.source_map.expr_for_node(&node, base)?))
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

fn occupied_names(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    selection: &Selection,
    candidate: &str,
) -> rustc_hash::FxHashSet<String> {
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
                Some(candidate),
                &vlie_infer::InferredFacts,
            )
            .into_iter()
            .map(|visible| visible.name.to_string()),
        );
    }
    names
}

fn declaration(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    selection: &Selection,
    ty: Type<'_>,
    overrides: &ExtractOverrides,
) -> Option<Declaration> {
    let name = if let Some(explicit) = &overrides.name {
        explicit.clone()
    } else {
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
            TypeKind::Applied { base, .. } => {
                base.fqn(db).class_path.last().map(ToString::to_string)
            }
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
        let names = occupied_names(db, file, root, selection, &base);
        std::iter::once(base.clone())
            .chain((2..).map(|index| format!("{base}{index}")))
            .find(|name| {
                !names.contains(name)
                    && match file.language(db) {
                        Language::Java => java::valid_name(db, file, name),
                        _ => true,
                    }
            })?
    };
    let defaults = db.extract_local_options();
    let declare_final = overrides.declare_final.unwrap_or(defaults.declare_final);
    let use_var = overrides.use_var.unwrap_or(defaults.use_var);
    match file.language(db) {
        Language::Java => java::declaration(db, file, selection, ty, &name, declare_final, use_var),
        Language::Kotlin | Language::KotlinScript => {
            kotlin::declaration(db, file, selection, ty, &name)
        }
        _ => None,
    }
}

#[derive(Copy, Clone)]
struct ExtractRequest<'a> {
    start: u32,
    end: u32,
    hash: ContentHash,
    all: bool,
    options: &'a FormatOptions,
    overrides: &'a ExtractOverrides,
}

fn compute(
    db: &dyn Db,
    file: SourceFile,
    request: ExtractRequest<'_>,
) -> Result<RefactoringTransaction, TransactionError> {
    let ExtractRequest {
        start,
        end,
        hash,
        all,
        options,
        overrides,
    } = request;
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
    if let Some(explicit) = &overrides.name {
        let trimmed = explicit.trim_matches('`');
        if occupied_names(db, file, &root, first, trimmed).contains(trimmed) {
            return Err(TransactionError::InvalidOption {
                key: SmolStr::from("name"),
                reason: format!(
                    "variable name `{explicit}` conflicts with an existing name in scope"
                ),
            });
        }
    }
    let Some(declaration) = declaration(db, file, &root, first, ty, overrides) else {
        if overrides.use_var == Some(false) {
            let with_var = ExtractOverrides {
                use_var: Some(true),
                name: overrides.name.clone(),
                replace_all_occurrences: overrides.replace_all_occurrences,
                declare_final: overrides.declare_final,
            };
            if declaration(db, file, &root, first, ty, &with_var).is_some() {
                return Err(TransactionError::InvalidOption {
                    key: SmolStr::from("use_var"),
                    reason: "cannot extract this expression with `use_var=false` because its type \
                     cannot be written explicitly"
                        .to_owned(),
                });
            }
        }
        return Err(stale());
    };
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
