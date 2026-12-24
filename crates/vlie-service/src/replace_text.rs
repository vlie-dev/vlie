// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The quick fix for a diagnostic whose analysis already computed the
//! rewrite: it replaces the diagnostic's range with the text the diagnostic
//! carries (SPC-0370, SPC-1854), importing the type the text names.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language, TextReplacement, TypeName};
use vlie_salsa::{Db, SourceFile};

use crate::fixes::{FixData, FixProvider};
use crate::formatting::FormatOptions;
use crate::imports::{ImportBlock, declares_type};
use crate::transaction::{RefactoringTransaction, TransactionError};

/// Rewrite the theme 54 library calls the analysis reports.
pub(crate) struct ReplaceText;

impl FixProvider for ReplaceText {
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

    fn offer(
        &self,
        db: &dyn Db,
        file: SourceFile,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        let Some(replacement) = diagnostic.replacement() else {
            return Vec::new();
        };
        let (text, import) = spell(db, file, replacement);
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

    fn compute(
        &self,
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::ReplaceText {
            start,
            end,
            text,
            import,
        } = data
        else {
            return None;
        };
        Some(replace(
            db,
            file,
            (*start, *end),
            text,
            import.as_deref(),
            options,
        ))
    }
}

/// The text of `replacement` with each type it names spelled as the file can
/// resolve it, and the type to import: a type that another declaration or
/// import of the file binds to its simple name is written in full, any other
/// is written by its simple name and imported when it needs an import.
fn spell(
    db: &dyn Db,
    file: SourceFile,
    replacement: &TextReplacement,
) -> (String, Option<SmolStr>) {
    let block = ImportBlock::of(db, file);
    let mut text = replacement.text.to_string();
    let mut import = None;
    let mut names: Vec<&TypeName> = replacement.names.iter().collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.at));
    for name in names {
        let simple = name.fqn.rsplit('.').next().unwrap_or(&name.fqn);
        let bound_elsewhere =
            declares_type(db, file, simple) || block.conflicting(simple, &name.fqn).is_some();
        if bound_elsewhere {
            let at = name.at as usize;
            if text.get(at..at + simple.len()) == Some(simple) {
                text.replace_range(at..at + simple.len(), &name.fqn);
            }
        } else if name.import && !block.imports_type(&name.fqn) {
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

fn replace(
    db: &dyn Db,
    file: SourceFile,
    (start, end): (u32, u32),
    text: &str,
    import: Option<&str>,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let content = file.content(db);
    // The range must still hold text, on character boundaries.
    if start >= end || content.get(start as usize..end as usize).is_none() {
        return Err(TransactionError::StaleContent(id));
    }
    // The analysis wrote the text as the source spells it, so it is applied
    // as it is and the formatter leaves the surrounding lines alone.
    let range = TextRange::new(start.into(), end.into());
    let mut transaction = RefactoringTransaction::new("Simplify library call");
    transaction.edit(db, id, range, text)?;
    let block = ImportBlock::of(db, file);
    let import_edit = import
        .filter(|fqn| !block.imports_type(fqn))
        .and_then(|fqn| block.edit(content, &[], &[fqn.into()], options.imports));
    if let Some((range, text)) = import_edit {
        let (range, text) = crate::formatting::normalize_generated_edit(
            content,
            range,
            text,
            file.language(db),
            options,
        );
        transaction.edit(db, id, range, text)?;
    }
    transaction.validate(db)
}
