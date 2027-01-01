// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the place script API.

use crate::{Type, field, record};

/// The declaration of `Location`.
pub(crate) const LOCATION: Type = record(
    "Location",
    "A host-issued 1-based character range.",
    "workspace.find(\"p.Shape#area\").items[0].location",
    &[
        field(
            "path",
            "str",
            "The workspace path, or `vlie-lib:///...` in a library.",
        ),
        field("line", "int", "The first line."),
        field("column", "int", "The first column, in characters."),
        field("end_line", "int", "The last line."),
        field("end_column", "int", "The column past the end."),
    ],
);

/// The declaration of `Range`.
pub const RANGE: Type = record(
    "Range",
    "A diagnostic's range.",
    "workspace.diagnostics().items[0].range",
    &[
        field("start", "Position", "The first position."),
        field("end", "Position", "The position past the last."),
    ],
);

/// The declaration of `Position`.
pub(crate) const POSITION_TYPE: Type = record(
    "Position",
    "A position from 0, in UTF-16 units.",
    "workspace.diagnostics().items[0].range.start",
    &[
        field("line", "int", "The line."),
        field("character", "int", "The column."),
    ],
);
