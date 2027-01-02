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
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity, SuppressionTool};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

mod annotations;
mod comments;
mod xml;
#[cfg(feature = "test-utils")]
pub use xml::TAG_BYTES_SCANNED;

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
        self.silences_matching(kind, base, |name| {
            kind.suppressed_by_kotlinc_or_code(name, base)
        })
    }

    fn silences_matching(
        &self,
        kind: DiagnosticKind,
        base: Severity,
        kotlin: impl Fn(&str) -> bool,
    ) -> bool {
        if let SuppressionSource::Marker(tool) = self.source
            && self.names.is_empty()
        {
            return kind.suppressed_by_marker(tool, None, base);
        }
        self.names.iter().any(|name| match self.source {
            SuppressionSource::Java => kind.suppressed_by_lint_or_code(name, base),
            SuppressionSource::Kotlin => kotlin(name),
            SuppressionSource::Comment => kind.suppressed_by_comment(name, base),
            SuppressionSource::AndroidLint => kind.suppressed_by_android_lint(name, base),
            SuppressionSource::Marker(tool) => kind.suppressed_by_marker(tool, Some(name), base),
        })
    }
}

/// Keep at most `cap` files' suppressions.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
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
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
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
    suppressions.iter().any(|s| {
        s.scope.contains(diagnostic.suppression_offset())
            && s.silences_matching(diagnostic.kind, base, |name| {
                diagnostic.suppressed_by_kotlinc_or_code(name, base)
            })
    })
}

/// Whether one of `suppressions` covers `offset` and names `kind`, whose
/// level there before any configuration is `base`. A scope ends before the
/// text that follows it, so what starts right behind an annotated
/// declaration isn't covered.
pub fn silenced_at(
    suppressions: &[Suppression],
    kind: DiagnosticKind,
    offset: TextSize,
    base: Severity,
) -> bool {
    suppressions
        .iter()
        .any(|s| s.scope.contains(offset) && s.silences(kind, base))
}
