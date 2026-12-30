// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source suppressions for `@SuppressWarnings`, `@Suppress`, `@SuppressLint`,
//! line comments, Checkstyle ranges, and XML `tools:ignore` (SPC-0240).
//!
//! [`suppressions`] reads one file's tree and text into owned scopes and
//! names. An annotation counts by its resolved type and the constant value of
//! its arguments.
//! `all_diagnostics` uses each diagnostic's suppression offset to find
//! applicable scopes.

use std::sync::Arc;

use rowan::{NodeOrToken, TextRange, TextSize, WalkEvent};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Severity, SuppressionTool, SyntaxKind};
use vlie_salsa::{Db, SourceFile};

mod annotations;
mod comments;
mod xml;

use annotations::Annotations;
use comments::Comments;

/// One suppression: the text it covers and the names it lists.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Suppression {
    /// The annotated declaration, expression, or use-site target, the whole
    /// file for `@file:Suppress`, a comment-selected line, or a Checkstyle range.
    pub scope: TextRange,
    /// The listed names, interpreted according to [`Self::source`].
    pub names: Box<[SmolStr]>,
    /// The source form and its suppression vocabulary.
    pub source: SuppressionSource,
}

/// The source form that determines which names a suppression recognizes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SuppressionSource {
    /// A Java `@SuppressWarnings` or deprecated declaration accepts Vlie codes,
    /// javac lint categories, `"all"` for `vlie_only` checks, and declared
    /// suppression names.
    Java,
    /// A Kotlin `@Suppress` accepts Vlie codes, kotlinc diagnostic names,
    /// `"all"` for `vlie_only` checks, and declared suppression names.
    Kotlin,
    /// A `// noinspection` comment accepts Vlie codes and declared Vlie or
    /// Android Lint names.
    Comment,
    /// An `@SuppressLint` annotation or XML `tools:ignore` attribute accepts
    /// Vlie codes and declared Android Lint issue IDs.
    AndroidLint,
    /// A same-line marker or Checkstyle range.
    Marker(SuppressionTool),
}

impl Suppression {
    /// Whether this suppression's names silence `kind`, wherever it covers,
    /// in a file where `kind`'s level before any configuration is `base`:
    /// the [`DiagnosticKind`] matcher of the source form decides, and a
    /// compiler error there answers to no name except where it says so.
    pub fn silences(&self, kind: DiagnosticKind, base: Severity) -> bool {
        if let SuppressionSource::Marker(tool) = self.source
            && self.names.is_empty()
        {
            return kind.suppressed_by_marker(tool, None, base);
        }
        self.names.iter().any(|name| match self.source {
            SuppressionSource::Java => kind.suppressed_by_lint_or_code(name, base),
            SuppressionSource::Kotlin => kind.suppressed_by_kotlinc_or_code(name, base),
            SuppressionSource::Comment => kind.suppressed_by_comment(name, base),
            SuppressionSource::AndroidLint => kind.suppressed_by_android_lint(name, base),
            SuppressionSource::Marker(tool) => kind.suppressed_by_marker(tool, Some(name), base),
        })
    }
}

/// Keep at most `cap` files' suppressions.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    suppressions::set_lru_capacity(db, cap);
}

/// Every suppression in `file`.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn suppressions(db: &dyn Db, file: SourceFile) -> Arc<[Suppression]> {
    let text = file.content(db);
    if file
        .path(db)
        .rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
    {
        return Arc::from(xml::tools_ignore(text));
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let mut annotations = Annotations::new(db, file);
    let mut comments = Comments::new(text);
    for event in root.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(NodeOrToken::Node(node)) => annotations.visit(&root, &node),
            WalkEvent::Enter(NodeOrToken::Token(token))
                if token.kind() == SyntaxKind::LINE_COMMENT =>
            {
                comments.visit(&token);
            }
            _ => {}
        }
    }
    annotations.finish().chain(comments.finish()).collect()
}

/// Whether one of `suppressions` covers `diagnostic`'s suppression offset,
/// its start unless the emitter named another, and names it, where the
/// diagnostic's level before any configuration is `base`.
pub fn is_suppressed(
    suppressions: &[Suppression],
    diagnostic: &Diagnostic,
    base: Severity,
) -> bool {
    silenced_at(
        suppressions,
        diagnostic.kind,
        diagnostic.suppression_offset(),
        base,
    )
}

/// Whether one of `suppressions` covers `offset` and names `kind`, whose
/// level there before any configuration is `base`. A scope ends before the
/// text that follows it, so what starts right behind an annotated
/// declaration isn't covered.
pub(crate) fn silenced_at(
    suppressions: &[Suppression],
    kind: DiagnosticKind,
    offset: TextSize,
    base: Severity,
) -> bool {
    suppressions
        .iter()
        .any(|s| s.scope.contains(offset) && s.silences(kind, base))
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

    /// An annotation argument that is a constant of another file follows an
    /// edit of that constant, in both languages.
    #[test]
    fn a_constant_edited_in_another_file_changes_what_an_annotation_names() {
        let (mut warm, java) =
            TestDb::single_java("class Use { @SuppressWarnings(Names.NAME) java.util.List raw; }");
        let (kotlin, _) = warm.add_kotlin("@Suppress(Names.NAME)\nval x = 1");
        let names =
            |value: &str| format!("class Names {{ static final String NAME = \"{value}\"; }}");
        let (constants, _) = warm.add_java(&names("rawtypes"));
        // A constant's type is `String`, which a database without a JDK lacks.
        warm.add_java("package java.lang; public final class String {}");
        warm.seal_workspace();
        let read = |db: &TestDb| {
            [java, kotlin].map(|file| {
                suppressions(db.db(), file)
                    .iter()
                    .flat_map(|suppression| suppression.names.to_vec())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(read(&warm), [["rawtypes"], ["rawtypes"]]);

        warm.set_file_text(constants, &names("unchecked"));
        assert_eq!(read(&warm), [["unchecked"], ["unchecked"]]);
    }
}
