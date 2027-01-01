// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a use of a simple name writes the declaration's qualified name instead
//! (`QualifyName`, SPC-0370), and where it can't.

use rowan::{TextRange, TextSize};
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::positioning::token_at_offset;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use crate::cursor_scope::NamePlace;
use crate::transaction::TextEdit;

/// A use of a simple name.
pub(super) struct NameUse {
    /// The name, without the `$` of a string template.
    pub(super) range: TextRange,
    token: SyntaxToken,
}

impl NameUse {
    /// The first use of `name` in `range` that a qualified name can replace. A
    /// name after a `.` is qualified already, and one after `::` takes no
    /// package.
    pub(super) fn find(root: &SyntaxNode, range: TextRange, name: &str) -> Option<Self> {
        if !root.text_range().contains_range(range) {
            return None;
        }
        let first = token_at_offset(root, range.start()).right_biased()?;
        let (token, range) = std::iter::successors(Some(first), SyntaxToken::next_token)
            .take_while(|token| token.text_range().start() < range.end())
            .find_map(|token| {
                let written = if token.kind() == SyntaxKind::STRING_REF {
                    token.text().trim_start_matches('$')
                } else {
                    token.text()
                };
                let end = token.text_range().end();
                let at = TextRange::new(end - TextSize::of(written), end);
                (vlie_parse_queries::identifier_name(written) == name).then_some((token, at))
            })?;
        let before = std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
            .find(|token| !token.kind().is_trivia());
        let qualifiable = token.kind() == SyntaxKind::STRING_REF
            || !before.is_some_and(|token| {
                matches!(
                    token.kind(),
                    SyntaxKind::DOT | SyntaxKind::SAFE_DOT | SyntaxKind::COLON_COLON
                )
            });
        qualifiable.then_some(Self { range, token })
    }

    /// The edit that writes `fqn` in place of the name, in the backticks and
    /// the braces its place asks for.
    pub(super) fn qualify(&self, fqn: &str, language: Language) -> TextEdit {
        let path = if language.is_kotlin() {
            SmolStr::from(crate::rename::kotlin_path(fqn))
        } else {
            SmolStr::new(fqn)
        };
        let new_text = if self.token.kind() == SyntaxKind::STRING_REF {
            // `$a.b` reads `a` alone.
            format_smolstr!("{{{path}}}")
        } else {
            path
        };
        TextEdit {
            range: self.range,
            new_text,
        }
    }

    /// Whether the first segment of `fqn` still names a package here, where
    /// the diagnostic is of `kind`, which tells a type position from an
    /// expression.
    pub(super) fn reaches(
        &self,
        db: &dyn Db,
        file: SourceFile,
        root: &SyntaxNode,
        kind: DiagnosticKind,
        fqn: &str,
    ) -> bool {
        let head = fqn.split('.').next().unwrap_or(fqn);
        let method_reference = std::iter::successors(self.token.next_token(), |t| t.next_token())
            .find(|token| !token.kind().is_trivia())
            .is_some_and(|token| token.kind() == SyntaxKind::COLON_COLON);
        let type_position = !method_reference
            && matches!(
                kind,
                DiagnosticKind::UnresolvedTypeRef | DiagnosticKind::KUnresolvedTypeRef
            );
        let place = NamePlace {
            db,
            file,
            map: &vlie_name_resolution::file_import_map(db, file),
            root,
            token: &self.token,
        };
        place.names_package(head, type_position)
    }
}
