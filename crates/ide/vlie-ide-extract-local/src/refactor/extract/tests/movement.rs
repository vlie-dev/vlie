// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What moving an expression in front of its statement can change: the type
//! its place gave it, the order of evaluation, and the values it shares.

use super::*;

/// `text` after extracting the first `expression` alone with `options`, or
/// `None` where that isn't offered.
pub(super) fn extracted(
    language: Language,
    text: &str,
    expression: &str,
    options: &[(String, String)],
) -> Option<Result<String, TransactionError>> {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Byte {}");
    db.add_java("package java.lang; public final class String {}");
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(text, expression));
    let (_, action) = actions.first()?;
    Some(
        crate::fixes::compute_code_action_with_options(
            db.db(),
            file,
            action,
            &FormatOptions::default(),
            options,
        )
        .map(|tx| crate::transaction::apply(text, &tx.file_edits[0].edits)),
    )
}
