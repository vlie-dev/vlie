// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the diagnostic script API.

use crate::{Type, field, record, sometimes};

/// The declaration of `Diagnostic`.
pub const DIAGNOSTIC: Type = Type {
    name: "Diagnostic",
    doc: "A diagnostic of `vlie check`; see `file.code_actions`.",
    example: "workspace.diagnostics().items[0]",
    base: None,
    fields: &[
        field("file", "str", "The workspace path."),
        field("range", "Range", "Where it is, in UTF-16 units from 0."),
        field(
            "severity",
            "str",
            "`error`, `warning`, `information` or `hint`.",
        ),
        field("code", "str", "The diagnostic code."),
        field("message", "str", "The message."),
        sometimes("tags", "list[str]", "`unnecessary` or `deprecated`."),
        sometimes(
            "relatedInformation",
            "list[RelatedInformation]",
            "Other places that explain it.",
        ),
        sometimes("rule", "str | None", "The javac lint category."),
        sometimes(
            "reportedAt",
            "Position",
            "Where javac reports it, when that isn't the start.",
        ),
        sometimes(
            "module",
            "str",
            "The build module, for one of a whole compilation.",
        ),
    ],
    methods: &[],
};

/// The declaration of `RelatedInformation`.
pub(crate) const RELATED: Type = record(
    "RelatedInformation",
    "Another place a diagnostic names.",
    "workspace.diagnostics().items[0].relatedInformation[0]",
    &[
        field("file", "str", "The workspace path."),
        field("range", "Range", "Where it is."),
        field("message", "str", "What is there."),
    ],
);
