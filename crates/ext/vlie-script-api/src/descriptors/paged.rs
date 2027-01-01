// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the paged script API.

use crate::{Type, field, record};

/// The declaration of `Page`.
pub const PAGE: Type = record(
    "Page",
    "Part of a longer answer.",
    "workspace.find(\"p.Shape\")",
    &[
        field("items", "list[any]", "The items."),
        field("total", "int", "How many there are in all."),
        field("truncated", "bool", "Whether some are left out."),
    ],
);
