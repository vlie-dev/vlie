// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the syntax script API.

use crate::{Type, field, record};

/// The declaration of `Node`.
pub const NODE: Type = Type {
    name: "Node",
    doc: "A syntax node or token of one file.",
    example: "workspace.file(\"src/p/Shape.java\").node_at((8, 5))",
    base: None,
    fields: &[
        field("kind", "str", "The syntax kind."),
        field("text", "str", "Its text, with the space before it."),
        field("text_range", "TextRange", "Its byte range in the file."),
        field("location", "Location", "Where it is."),
        field("is_token", "bool", "Whether it is a token."),
        field("parent", "Node | None", "The node around it."),
        field("children", "list[Node]", "Its nodes and tokens, in order."),
    ],
    methods: &[],
};

/// The declaration of `TextRange`.
pub const TEXT_RANGE: Type = record(
    "TextRange",
    "A range of bytes.",
    "workspace.file(\"src/p/Shape.java\").node_at((8, 5)).text_range",
    &[
        field("start", "int", "The first byte."),
        field("end", "int", "The byte past the last."),
    ],
);
