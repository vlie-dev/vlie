// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Range extraction and revalidation of the original expression.

mod java;
#[cfg(feature = "test-utils")]
pub use java::SEARCHES;
mod kotlin;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::{ContentHash, Language};
use vlie_parse_queries::{SyntaxNode, positioning::significant_range};
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeFlags, TypeKind};

use super::change_signature::effects::{Evaluation, tokens};
use super::selection::{self, Selection, pick};
use crate::formatting::FormatOptions;
use crate::transaction::{RefactoringTransaction, TransactionError};
use java::Constants;
use vlie_ide_edit::code_action_api::{CodeActionData, CodeActionKind, CodeActionProvider};

/// Extracts an expression into an initialized local binding.
pub struct ExtractLocal;
const TITLE: &str = "Extract to local variable";

impl CodeActionProvider for ExtractLocal {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Extract
    }
    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }
    fn id(&self, data: &CodeActionData) -> SmolStr {
        if matches!(
            data,
            CodeActionData::ExtractLocal {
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
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        self.offer_range_with_options(db, file, range, &[])
    }
    fn offer_range_with_options(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
        refactor_options: &[(String, String)],
    ) -> Vec<(String, CodeActionData)> {
        let parse = vlie_parse_queries::queries::full_cst(db, file);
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
        if overtakes_callee(db, file, &root, &selection) {
            return Vec::new();
        }
        let constants = Constants::around(db, file, &selection.node);
        let Some(ty) = expression_type(db, file, &constants, &selection) else {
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
        let data = |replace_all_occurrences| CodeActionData::ExtractLocal {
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
            && typed_occurrences(db, file, &root, &constants, &selection, ty).len() > 1
        {
            actions.push((format!("{TITLE} (replace all occurrences)"), data(true)));
        }
        actions
    }
    fn cli_option_keys(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
    ) -> Vec<SmolStr> {
        if !matches!(data, CodeActionData::ExtractLocal { .. }) {
            return Vec::new();
        }
        supported_option_keys(file.language(db))
            .iter()
            .map(|&key| SmolStr::from(key))
            .collect()
    }
    fn compute(
        &self,
        _: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        self.compute_with_options(&[], db, file, data, options, &[])
    }
    fn compute_with_options(
        &self,
        _: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        options: &FormatOptions,
        refactor_options: &[(String, String)],
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let CodeActionData::ExtractLocal {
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

#[derive(Clone, Default)]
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
    let mut seen = FxHashSet::default();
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
pub(in crate::refactor) fn expression_site<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
) -> Option<(
    vlie_hir_queries::FunctionLoc<'db>,
    vlie_hir_queries::ExprId<'db>,
)> {
    let mut node = node.clone();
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
        let body = vlie_hir_queries::function_body(db, func);
        let base = vlie_hir_queries::body_base_offset(db, func);
        Some((func, body.source_map.expr_for_node(&node, base)?))
    })
}

/// The type of the local variable that takes the value of `selection`.
fn expression_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    constants: &Constants<'db>,
    selection: &Selection,
) -> Option<Type<'db>> {
    let (func, expr) = expression_site(db, file, &selection.node)?;
    let inference = vlie_inference_bodies::inference(db, func);
    let ty = inference
        .contextual_integer_type(expr)
        .or_else(|| inference.expr_types.get(expr))?;
    let ty = match file.language(db) {
        Language::Java => java::narrowed_type(db, constants, &selection.node, ty),
        _ => kotlin::widened_type(db, file, &selection.node, ty),
    };
    (!ty.has_error(db)
        && !ty.flags(db).intersects(TypeFlags::SOLVER_STATE)
        && !matches!(
            ty.kind(db),
            TypeKind::Error | TypeKind::Never | TypeKind::Unit
        ))
    .then_some(ty)
}

/// Whether a call reads the value it calls before it evaluates `selection`,
/// one of its arguments, and moving the selection to the front of the
/// statement could change that value.
fn overtakes_callee(
    db: &VlieDatabase,
    file: SourceFile,
    root: &SyntaxNode,
    selection: &Selection,
) -> bool {
    let evaluation = Evaluation { db, file, root };
    let within = selection.statement.text_range();
    let mut calls = selection
        .node
        .ancestors()
        .skip(1)
        .take_while(|node| within.contains_range(node.text_range()))
        .filter(|node| {
            matches!(
                node.kind(),
                SyntaxKind::CALL_EXPR | SyntaxKind::KT_CALL_EXPR
            )
        })
        .filter_map(|call| call.first_child())
        .peekable();
    if calls.peek().is_none() {
        return false;
    }
    let effects = evaluation.of(&selection.node);
    calls.any(|callee| effects.order_matters(evaluation.of_callee(&callee)))
}

/// `overrides` with a `final` variable where the place of one of `choices`
/// takes only a constant.
fn keep_constant(
    language: Language,
    constants: &Constants<'_>,
    choices: &[Selection],
    overrides: &ExtractOverrides,
) -> Result<ExtractOverrides, TransactionError> {
    let mut overrides = overrides.clone();
    let constant = language == Language::Java
        && choices
            .iter()
            .any(|choice| java::stays_constant(constants, &choice.node));
    if constant && !*overrides.declare_final.get_or_insert(true) {
        return Err(TransactionError::InvalidOption {
            key: SmolStr::from("declare_final"),
            reason: "the expression is part of a constant that the code depends on, \
                     so its variable must be final"
                .to_owned(),
        });
    }
    Ok(overrides)
}

fn typed_occurrences<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    root: &SyntaxNode,
    constants: &Constants<'db>,
    selection: &Selection,
    ty: Type<'db>,
) -> Vec<Selection> {
    selection::occurrences(db, file, root, selection, &|candidate| {
        expression_type(db, file, constants, candidate) == Some(ty)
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
) -> FxHashSet<SmolStr> {
    let mut names: FxHashSet<SmolStr> = tokens(root)
        .filter_map(|token| match token.kind() {
            SyntaxKind::IDENT => Some(vlie_parse_queries::identifier_name(token.text()).into()),
            SyntaxKind::STRING_REF => {
                Some(vlie_parse_queries::kotlin_string_ref_name(token.text()).into())
            }
            _ => None,
        })
        .collect();
    if let Some(cursor) =
        crate::cursor_scope::cursor_scope(db, file, root, TextRange::empty(selection.range.start()))
    {
        names.extend(
            vlie_name_completion::visible_names_at(
                db,
                cursor.func,
                cursor.scope,
                vlie_name_resolution::Namespace::Value,
                Some(candidate),
                &vlie_inference_bodies::InferredFacts,
            )
            .into_iter()
            .map(|visible| visible.name),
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
        let base = if !match file.language(db) {
            Language::Java => {
                java::valid_name(db, file, &base) || java::valid_name(db, file, &format!("{base}2"))
            }
            Language::Kotlin | Language::KotlinScript => {
                kotlin::plain_name(&base) || kotlin::plain_name(&format!("{base}2"))
            }
            _ => true,
        } {
            "value".to_owned()
        } else {
            base
        };
        let names = occupied_names(db, file, root, selection, &base);
        std::iter::once(base.clone())
            .chain((2..).map(|index| format!("{base}{index}")))
            .find(|name| {
                !names.contains(name.as_str())
                    && match file.language(db) {
                        Language::Java => java::valid_name(db, file, name),
                        Language::Kotlin | Language::KotlinScript => kotlin::plain_name(name),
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
    db: &VlieDatabase,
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
    let parse = vlie_parse_queries::queries::full_cst(db, file);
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
    if overtakes_callee(db, file, &root, &selection) {
        return Err(stale());
    }
    let constants = Constants::around(db, file, &selection.node);
    let ty = expression_type(db, file, &constants, &selection).ok_or_else(stale)?;
    let choices = if all {
        typed_occurrences(db, file, &root, &constants, &selection, ty)
    } else {
        vec![selection.clone()]
    };
    let first = choices.first().ok_or_else(stale)?;
    let overrides = &keep_constant(file.language(db), &constants, &choices, overrides)?;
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
                ..overrides.clone()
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
    let newline = vlie_formatter::line_ending(source);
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
        if import_range.is_empty() && range.start() == import_range.start() {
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
