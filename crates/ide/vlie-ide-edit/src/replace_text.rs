// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The quickfix code action for a diagnostic whose analysis already computed the
//! rewrite: it replaces the diagnostic's range with the text the diagnostic
//! carries (SPC-0370, SPC-1854), importing the type the text names.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, TextReplacement, TypeName};
use vlie_parse_queries::positioning::token_at_offset;

use crate::cursor_scope::NamePlace;
use crate::fixes::{CodeActionData, CodeActionProvider, CodeActionContext};

/// Rewrite the theme 54 library calls the analysis reports.
pub struct ReplaceText;

impl CodeActionProvider for ReplaceText {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::ReplaceText { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::TemporaryObjectOnStringParse,
            DiagnosticKind::TemporaryObjectOnToString,
            DiagnosticKind::ManualPrimitiveHashCode,
            DiagnosticKind::HashOfHashCode,
            DiagnosticKind::DoubleDateComparison,
            DiagnosticKind::ManualHashCombination,
        ]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("replace-text")
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        let Some(replacement) = diagnostic.replacement() else {
            return Vec::new();
        };
        let (db, file) = context.file();
        let Some((text, import)) = spell(context, replacement) else {
            return Vec::new();
        };
        let content = file.content(db);
        let text = separated(content, replacement.range, text);
        vec![(
            replacement.title.to_string(),
            CodeActionData::ReplaceText {
                start: replacement.range.start().into(),
                end: replacement.range.end().into(),
                text: text.into(),
                import,
            },
        )]
    }
}

/// The text of `replacement` with each type it names spelled as the file can
/// resolve it, and the type an import has to bind: a type whose simple name
/// means something else in the file or at the place is written in full, any
/// other by its simple name. The type is named also where the file imports it
/// already, so a batch that removes unused imports keeps that one. `None` where
/// neither spelling names the type.
fn spell(
    context: &mut CodeActionContext<'_>,
    replacement: &TextReplacement,
) -> Option<(String, Option<SmolStr>)> {
    let (db, file) = context.file();
    let root = context.root().clone();
    let token = token_at_offset(&root, replacement.range.start()).right_biased()?;
    let place = NamePlace {
        db,
        file,
        map: &vlie_name_resolution::file_import_map(db, file),
        root: &root,
        token: &token,
    };
    let mut text = replacement.text.to_string();
    let mut import = None;
    let mut names: Vec<&TypeName> = replacement.names.iter().collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.at));
    for name in names {
        let simple = name.fqn.rsplit('.').next().unwrap_or(&name.fqn);
        let bound_elsewhere = context.declares_type(simple)
            || context.imports().conflicting(simple, &name.fqn).is_some()
            || !place.leaves_name_to(simple, &name.fqn);
        if bound_elsewhere {
            let package = name.fqn.split('.').next().unwrap_or(&name.fqn);
            if !place.names_package(package, false) {
                return None;
            }
            let at = name.at as usize;
            if text.get(at..at + simple.len()) == Some(simple) {
                text.replace_range(at..at + simple.len(), &name.fqn);
            }
        } else if name.import {
            import = Some(name.fqn.clone());
        }
    }
    Some((text, import))
}

/// `text` with a space on each side that would otherwise join it to an
/// identifier of the code around `range`, as `return` and `Long` would.
fn separated(content: &str, range: TextRange, text: String) -> String {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let before = content
        .get(..usize::from(range.start()))
        .and_then(|head| head.chars().next_back());
    let after = content
        .get(usize::from(range.end())..)
        .and_then(|tail| tail.chars().next());
    let mut text = text;
    if before.is_some_and(part) && text.chars().next().is_some_and(part) {
        text.insert(0, ' ');
    }
    if after.is_some_and(part) && text.chars().next_back().is_some_and(part) {
        text.push(' ');
    }
    text
}
