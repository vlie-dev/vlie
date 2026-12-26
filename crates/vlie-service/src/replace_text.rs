// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The quick fix for a diagnostic whose analysis already computed the
//! rewrite: it replaces the diagnostic's range with the text the diagnostic
//! carries (SPC-0370, SPC-1854), importing the type the text names.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language, TextReplacement, TypeName};

use crate::fixes::{FixData, FixProvider, QuickFixContext};

/// Rewrite the theme 54 library calls the analysis reports.
pub(crate) struct ReplaceText;

impl FixProvider for ReplaceText {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(data, FixData::ReplaceText { .. })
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

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("replace-text")
    }

    fn offer(
        &self,
        context: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        let Some(replacement) = diagnostic.replacement() else {
            return Vec::new();
        };
        let (db, file) = context.file();
        let (text, import) = spell(context, replacement);
        let content = file.content(db);
        let text = separated(content, replacement.range, text);
        vec![(
            replacement.title.to_string(),
            FixData::ReplaceText {
                start: replacement.range.start().into(),
                end: replacement.range.end().into(),
                text: text.into(),
                import,
            },
        )]
    }
}

/// The text of `replacement` with each type it names spelled as the file can
/// resolve it, and the type to import: a type that another declaration or
/// import of the file binds to its simple name is written in full, any other
/// is written by its simple name and imported when it needs an import.
fn spell(
    context: &mut QuickFixContext<'_>,
    replacement: &TextReplacement,
) -> (String, Option<SmolStr>) {
    let mut text = replacement.text.to_string();
    let mut import = None;
    let mut names: Vec<&TypeName> = replacement.names.iter().collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.at));
    for name in names {
        let simple = name.fqn.rsplit('.').next().unwrap_or(&name.fqn);
        let bound_elsewhere = context.declares_type(simple)
            || context.imports().conflicting(simple, &name.fqn).is_some();
        if bound_elsewhere {
            let at = name.at as usize;
            if text.get(at..at + simple.len()) == Some(simple) {
                text.replace_range(at..at + simple.len(), &name.fqn);
            }
        } else if name.import && !context.imports().imports_type(&name.fqn) {
            import = Some(name.fqn.clone());
        }
    }
    (text, import)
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

/// `fix` without its import, which goes to `imports` so a batch of fixes
/// inserts it once.
pub(crate) fn take_import(fix: &FixData, imports: &mut Vec<SmolStr>) -> FixData {
    match fix {
        FixData::ReplaceText {
            start,
            end,
            text,
            import,
        } => {
            imports.extend(import.iter().cloned());
            FixData::ReplaceText {
                start: *start,
                end: *end,
                text: text.clone(),
                import: None,
            }
        }
        other => other.clone(),
    }
}
