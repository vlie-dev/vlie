// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared helpers for `vlie-ide-signature` unit tests.

use rowan::{NodeOrToken, TextSize};
use vlie_core::Language;
use vlie_ide_signature::{Call, SignatureHelp, call_of, call_resolution, signature_help};
use vlie_ide_symbol_queries::access::Access;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{AvailabilityLevel, SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

/// Splits `text` at its single `|` cursor marker into `(offset, source)`.
pub fn cursor(text: &str) -> (TextSize, String) {
    let at = text.find('|').expect("cursor marker `|`");
    let offset = TextSize::from(u32::try_from(at).expect("offset fits in u32"));
    (offset, text.replacen('|', "", 1))
}

/// Evaluates `signature_help` on a single-file workspace at `level`.
pub fn single_help(
    level: AvailabilityLevel,
    language: Language,
    text: &str,
) -> Option<SignatureHelp> {
    let (offset, source) = cursor(text);
    let mut db = TestDb::at_availability(level);
    let file = db.add_file_lang(&source, language).0;
    db.seal_workspace();
    signature_help(db.db(), file, offset)
}

/// Evaluates `signature_help` on a multi-file workspace at `level`, with the
/// cursor inside `active_source` at `active_path`.
pub fn workspace_help(
    level: AvailabilityLevel,
    others: &[(&str, &str, Language)],
    active_path: &str,
    active_source: &str,
    language: Language,
) -> Option<SignatureHelp> {
    let (offset, source) = cursor(active_source);
    let mut db = TestDb::at_availability(level);
    for &(path, content, lang) in others {
        db.add_file_at(path, content, lang);
    }
    let file = db.add_file_at(active_path, &source, language).0;
    db.seal_workspace();
    signature_help(db.db(), file, offset)
}

/// Returns `(active_label, active_parameter)` from `help`.
pub fn active_summary(help: &SignatureHelp) -> (&str, Option<usize>) {
    let sig = &help.signatures[help.active_signature];
    (sig.label.as_str(), sig.active_parameter)
}

/// Returns all signature labels in `help` in their reported order.
pub fn ordered_labels(help: &SignatureHelp) -> Vec<String> {
    help.signatures.iter().map(|s| s.label.clone()).collect()
}

/// Returns all signature labels in `help`, sorted for order-independent checks.
pub fn sorted_labels(help: &SignatureHelp) -> Vec<String> {
    let mut labels = ordered_labels(help);
    labels.sort();
    labels
}

/// Finds the innermost `ARG_LIST` or `KT_VALUE_ARG_LIST` enclosing `offset`.
pub fn arg_list_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxNode> {
    let before = vlie_parse_queries::positioning::significant_token_before(root, offset)?;
    before
        .parent_ancestors()
        .filter(|n| {
            matches!(
                n.kind(),
                SyntaxKind::ARG_LIST | SyntaxKind::KT_VALUE_ARG_LIST
            )
        })
        .find(|list| {
            let paren = |kind| {
                list.children_with_tokens()
                    .filter_map(NodeOrToken::into_token)
                    .find(|t| t.kind() == kind)
            };
            paren(SyntaxKind::L_PAREN).is_some_and(|open| open.text_range().end() <= offset)
                && paren(SyntaxKind::R_PAREN)
                    .is_none_or(|close| offset <= close.text_range().start())
        })
}

/// Builds a sealed single-file `TestDb` at `FullSemantic`, returning
/// `(db, file, offset)`.
pub fn semantic_file(language: Language, text: &str) -> (TestDb, SourceFile, TextSize) {
    let (offset, source) = cursor(text);
    let mut db = TestDb::new();
    let file = db.add_file_lang(&source, language).0;
    db.seal_workspace();
    (db, file, offset)
}

/// Resolves the call enclosing `offset` in `file` via `call_of` and
/// `call_resolution`, returning `(access, arg_list, call)`.
pub fn resolve_at<'db>(
    db: &'db TestDb,
    file: SourceFile,
    offset: TextSize,
) -> Option<(Access<'db>, SyntaxNode, Call<'db>)> {
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let list = arg_list_at(&root, offset)?;
    let call_node = call_of(&list)?;
    let written = vlie_parse_queries::positioning::significant_range(&root, call_node.text_range());
    let access = Access::at(db.db(), file, &root, written.start());
    let resolved = call_resolution(&access, call_node.text_range())?;
    Some((access, list, resolved))
}
