// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source suppressions for `@SuppressWarnings`, `@Suppress` and `// noinspection`
//! (SPC-0240).
//!
//! [`suppressions`] reads one file's tree and text into owned scopes and names.
//! `all_diagnostics` uses each diagnostic's suppression offset to find
//! applicable scopes.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Severity, SyntaxKind};
use vlie_parser::ast::kotlin::{KtParamList, KtPropertyDecl};
use vlie_parser::{AstNode, SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};

/// One suppression: the text it covers and the names it lists.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Suppression {
    /// The annotated declaration, expression, or use-site target, the whole
    /// file for `@file:Suppress`, or the line after a `// noinspection` comment.
    pub scope: rowan::TextRange,
    /// The listed names, interpreted according to [`Self::source`].
    pub names: Box<[SmolStr]>,
    /// The source form and its suppression vocabulary.
    pub source: SuppressionSource,
}

/// The source form that determines which names a suppression recognizes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SuppressionSource {
    /// A Java annotation or deprecated declaration accepts javac lint categories and Vlie codes.
    Java,
    /// A Kotlin annotation accepts kotlinc diagnostic names and Vlie codes.
    Kotlin,
    /// A `// noinspection` comment accepts Vlie codes only.
    Comment,
}

impl Suppression {
    /// Whether this suppression's names silence `kind`, wherever it covers,
    /// in a file where `kind`'s level before any configuration is `base`:
    /// a compiler error there answers to no name.
    pub fn silences(&self, kind: DiagnosticKind, base: Severity) -> bool {
        self.names.iter().any(|name| match self.source {
            SuppressionSource::Java => kind.suppressed_by_lint_or_code(name, base),
            SuppressionSource::Kotlin => kind.suppressed_by_kotlinc_or_code(name, base),
            SuppressionSource::Comment => kind.suppressed_by_code(name, base),
        })
    }
}

/// Keep at most `cap` files' suppressions.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    suppressions::set_lru_capacity(db, cap);
}

/// Every suppression in `file`, in source order.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn suppressions(db: &dyn Db, file: SourceFile) -> Arc<[Suppression]> {
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let mut out = Vec::new();
    for node in root.descendants() {
        match node.kind() {
            SyntaxKind::ANNOTATION => java_annotation(&node, &mut out),
            SyntaxKind::KT_ANNOTATION => kotlin_annotation(&root, &node, &mut out),
            kind if is_deprecatable_java_declaration(kind) => java_deprecated(&node, &mut out),
            _ => {}
        }
    }
    let text = file.content(db);
    for token in root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::LINE_COMMENT)
    {
        noinspection(text, &token, &mut out);
    }
    Arc::from(out)
}

/// Whether one of `suppressions` covers `diagnostic`'s suppression offset,
/// its start unless the emitter named another, and names it, where the
/// diagnostic's level before any configuration is `base`.
pub fn is_suppressed(
    suppressions: &[Suppression],
    diagnostic: &Diagnostic,
    base: Severity,
) -> bool {
    let start = diagnostic.suppression_offset();
    suppressions
        .iter()
        .any(|s| s.scope.contains_inclusive(start) && s.silences(diagnostic.kind, base))
}

/// The last identifier of a name reference, so `java.lang.SuppressWarnings`
/// and `SuppressWarnings` both read as `SuppressWarnings`.
fn simple_name(name_ref: &SyntaxNode) -> Option<SmolStr> {
    name_ref
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .last()
        .map(|t| SmolStr::new(t.text()))
}

/// `@SuppressWarnings("a")` or `@SuppressWarnings({"a", "b"})` on a Java
/// declaration covers the declaration it modifies.
fn java_annotation(annotation: &SyntaxNode, out: &mut Vec<Suppression>) {
    let Some(name_ref) = annotation.children().next() else {
        return;
    };
    if simple_name(&name_ref).as_deref() != Some("SuppressWarnings") {
        return;
    }
    let Some(target) = vlie_parser::ast::java::Annotation::cast(annotation.clone())
        .and_then(|a| a.modified_declaration())
    else {
        return;
    };
    let names: Box<[SmolStr]> = annotation
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::STRING_LITERAL)
        .filter_map(|t| {
            let text = t.text();
            text.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .map(SmolStr::new)
        })
        .collect();
    if !names.is_empty() {
        out.push(Suppression {
            scope: target.text_range(),
            names,
            source: SuppressionSource::Java,
        });
    }
}

/// Whether a Java declaration of `kind` can be deprecated so that uses see it
/// (javac's `Symbol.isDeprecatableViaAnnotation`): a type, a method, a
/// constructor, a field or an enum constant, and no local variable,
/// parameter or package.
fn is_deprecatable_java_declaration(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::ENUM_CONSTANT
    )
}

/// A deprecated Java declaration covers itself for `deprecation`, as javac's
/// `Lint.augment` drops that category inside a symbol it marks deprecated,
/// whether by `@Deprecated` or by a doc comment's `@deprecated` tag, so a
/// deprecated method's `@Deprecated` parameter or a call it makes to another
/// deprecated method is no warning.
fn java_deprecated(decl: &SyntaxNode, out: &mut Vec<Suppression>) {
    let annotated = vlie_parser::ast::java::modifier_annotations(decl).any(|a| {
        let name = a
            .syntax()
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .flat_map(|n| {
                n.descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| t.text().to_string())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
            .join(".");
        name == "Deprecated" || name == "java.lang.Deprecated"
    });
    if annotated || vlie_parser::doc_comment::deprecated_by_doc_comment(decl) {
        out.push(Suppression {
            scope: decl.text_range(),
            names: Box::new([SmolStr::new_static("deprecation")]),
            source: SuppressionSource::Java,
        });
    }
}

/// Selects the CST node covered by a Kotlin annotation.
fn kotlin_annotation_scope(root: &SyntaxNode, annotation: &SyntaxNode) -> Option<rowan::TextRange> {
    let parent = annotation.parent()?;
    let mut tokens = annotation
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let target = tokens.nth(1).filter(|token| {
        token.kind() == SyntaxKind::IDENT
            && tokens
                .next()
                .is_some_and(|colon| colon.kind() == SyntaxKind::COLON)
    });

    match target.as_ref().map(SyntaxToken::text) {
        Some("file") if parent == *root => Some(root.text_range()),
        Some(target) if parent.kind() == SyntaxKind::KT_MODIFIER_LIST => {
            let declaration = parent.parent()?;
            // Kotlin permits `@param:` on primary constructor parameters.
            if target == "param"
                && matches!(
                    declaration.kind(),
                    SyntaxKind::KT_CLASS_PARAM | SyntaxKind::KT_PARAM
                )
                && declaration
                    .parent()
                    .and_then(|list| list.parent())
                    .is_some_and(|owner| owner.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
            {
                return Some(declaration.text_range());
            }
            let property = KtPropertyDecl::cast(declaration)?;
            match target {
                "get" => property.getter().map(|getter| getter.syntax().text_range()),
                "set" => property.setter().map(|setter| setter.syntax().text_range()),
                "setparam" => {
                    let setter = property.setter()?;
                    let params = setter.syntax().children().find_map(KtParamList::cast)?;
                    params
                        .params()
                        .next()
                        .map(|param| param.syntax().text_range())
                }
                "property" => Some(property.syntax().text_range()),
                _ => None,
            }
        }
        None => match parent.kind() {
            SyntaxKind::KT_MODIFIER_LIST => parent.parent().map(|decl| decl.text_range()),
            SyntaxKind::KT_ANNOTATED_EXPR => Some(parent.text_range()),
            _ => None,
        },
        Some(_) => None,
    }
}

/// Records each `@Suppress` entry in a Kotlin annotation.
fn kotlin_annotation(root: &SyntaxNode, annotation: &SyntaxNode, out: &mut Vec<Suppression>) {
    let Some(scope) = kotlin_annotation_scope(root, annotation) else {
        return;
    };
    for entry in annotation
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
    {
        let Some(name_ref) = entry
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
            .last()
        else {
            continue;
        };
        if simple_name(&name_ref).as_deref() != Some("Suppress") {
            continue;
        }
        let names: Box<[SmolStr]> = entry
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
            .map(|arg| {
                arg.descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| t.kind() == SyntaxKind::STRING_TEMPLATE_PART)
                    .map(|t| t.text().to_string())
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty())
            .map(SmolStr::new)
            .collect();
        if !names.is_empty() {
            out.push(Suppression {
                scope,
                names,
                source: SuppressionSource::Kotlin,
            });
        }
    }
}

/// `// noinspection A, B` covers the line after the comment (REQ-1268).
fn noinspection(text: &str, comment: &SyntaxToken, out: &mut Vec<Suppression>) {
    let Some(rest) = comment
        .text()
        .strip_prefix("//")
        .map(str::trim_start)
        .and_then(|s| s.strip_prefix("noinspection"))
    else {
        return;
    };
    if !rest.starts_with(char::is_whitespace) {
        return;
    }
    let names: Box<[SmolStr]> = rest
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(SmolStr::new)
        .collect();
    if names.is_empty() {
        return;
    }
    let after = usize::from(comment.text_range().end());
    let Some(newline) = text.get(after..).and_then(|rest| rest.find('\n')) else {
        return;
    };
    let line_start = after + newline + 1;
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |n| line_start + n);
    out.push(Suppression {
        scope: rowan::TextRange::new(
            rowan::TextSize::from(line_start as u32),
            rowan::TextSize::from(line_end as u32),
        ),
        names,
        source: SuppressionSource::Comment,
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    use super::suppressions;

    #[test]
    fn kotlin_edit_refreshes_compiler_name_suppression_for_only_that_file() {
        let source = r#"
    @Suppress("UNRELATED")
    fun example() {
        var x = 1
        (x) = 2
    }
    "#;
        let edited = source.replace("UNRELATED", "wrapped_lhs_in_assignment_warning");
        let (mut warm, file) = TestDb::single_kotlin(source);
        let (other, _) = warm.add_kotlin("@file:Suppress(\"K09018\")\nclass Other");
        let other_entries = suppressions(warm.db(), other);
        let wrapped = DiagnosticKind::KWrappedLhsInAssignment;
        assert_eq!(
            crate::all_diagnostics(warm.db(), file)
                .iter()
                .filter(|diagnostic| diagnostic.kind == wrapped)
                .count(),
            1
        );

        warm.set_file_text(file, &edited);
        let diagnostics = crate::all_diagnostics(warm.db(), file);
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.kind != wrapped)
        );
        let (mut fresh, fresh_file) = TestDb::single_kotlin(&edited);
        fresh.add_kotlin("@file:Suppress(\"K09018\")\nclass Other");
        assert_eq!(diagnostics, crate::all_diagnostics(fresh.db(), fresh_file));
        assert_eq!(
            suppressions(warm.db(), file),
            suppressions(fresh.db(), fresh_file)
        );
        assert!(Arc::ptr_eq(&other_entries, &suppressions(warm.db(), other)));
    }
}
