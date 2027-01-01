// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the file script API.

use vlie_extension_starlark::Stability;
use crate::{Method, Param, Pass, Type, field, record, PLAIN};

/// The declaration of `file`.
pub const FILE: Type = Type {
    name: "file",
    doc: "A source file and what is in it.",
    example: "workspace.file(\"src/p/Shape.java\")",
    base: None,
    fields: &[
        field("path", "str", "Its workspace path."),
        field("language", "str", "`java`, `kotlin` or `kotlin_script`."),
    ],
    methods: &[
        Method {
            name: "declarations",
            params: &[],
            returns: "list[Declaration]",
            doc: "Every declaration of the file, in source order.",
            errors: &[],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").declarations()",
        },
        Method {
            name: "outline",
            params: &[],
            returns: "list[OutlineEntry]",
            doc: "The file's declarations as a tree.",
            errors: &[],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").outline()",
        },
        Method {
            name: "diagnostics",
            params: &[],
            returns: "list[Diagnostic]",
            doc: "The file's diagnostics, as `vlie check` reports them.",
            errors: &[],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").diagnostics()",
        },
        Method {
            name: "node_at",
            params: &[Param {
                name: "location",
                ty: "Location | tuple",
                default: None,
                passed: Pass::Positional,
                doc: "A location in this file, a `(line, column)` pair counted from 1, or the `start` of a diagnostic's range.",
            }],
            returns: "Node | None",
            doc: "The innermost syntax node there.",
            errors: &["a `location` that is in another file or outside this one"],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").node_at((8, 5))",
        },
        Method {
            name: "type_at",
            params: &[Param {
                name: "location",
                ty: "Location | tuple",
                default: None,
                passed: Pass::Positional,
                doc: "A location in this file, a `(line, column)` pair counted from 1, or the `start` of a diagnostic's range.",
            }],
            returns: "TypeRef | None",
            doc: "The type of the expression or declaration there.",
            errors: &["a `location` that is in another file or outside this one"],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").type_at((8, 52))",
        },
        Method {
            name: "resolve",
            params: &[Param {
                name: "location",
                ty: "Location | tuple",
                default: None,
                passed: Pass::Positional,
                doc: "A location in this file, a `(line, column)` pair counted from 1, or the `start` of a diagnostic's range.",
            }],
            returns: "list[Declaration]",
            doc: "The declarations the name there refers to.",
            errors: &["a `location` that is in another file or outside this one"],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\").resolve((8, 52))",
        },
        Method {
            name: "completions",
            params: &[Param {
                name: "location",
                ty: "Location | tuple",
                default: None,
                passed: Pass::Positional,
                doc: "A location in this file, a `(line, column)` pair counted from 1, or the `start` of a diagnostic's range.",
            }],
            returns: "Completions",
            doc: "The completions there, best first.",
            errors: &["a `location` that is in another file or outside this one"],
            limits: PLAIN,
            stability: Stability::Experimental,
            example: "workspace.file(\"src/p/Shape.java\").completions((8, 52))",
        },
        Method {
            name: "code_actions",
            params: &[Param {
                name: "diagnostic",
                ty: "Diagnostic",
                default: None,
                passed: Pass::Positional,
                doc: "One of this file's diagnostics.",
            }],
            returns: "list[CodeAction]",
            doc: "The `quickfix` code actions of one of the file's diagnostics.",
            errors: &["the diagnostic is another file's or is gone"],
            limits: PLAIN,
            stability: Stability::Experimental,
            example: "workspace.file(\"src/p/Shape.java\").code_actions(workspace.file(\"src/p/Shape.java\").diagnostics()[0])",
        },
    ],
};

/// The declaration of `OutlineEntry`.
pub(crate) const OUTLINE_ENTRY: Type = record(
    "OutlineEntry",
    "One declaration of a file's outline.",
    "workspace.file(\"src/p/Shape.java\").outline()[0]",
    &[
        field("name", "str", "The declared name."),
        field("kind", "str", "Its kind, as a declaration's `kind`."),
        field("location", "Location", "Where the name is."),
        field("deprecated", "bool", "Whether it is deprecated."),
        field(
            "children",
            "list[OutlineEntry]",
            "The declarations inside it.",
        ),
    ],
);

/// The declaration of `Completions`.
pub(crate) const COMPLETIONS: Type = record(
    "Completions",
    "The answer of `file.completions`.",
    "workspace.file(\"src/p/Shape.java\").completions((8, 52))",
    &[
        field("items", "list[Completion]", "The completions, best first."),
        field("incomplete", "bool", "Whether typing more gives others."),
    ],
);

/// The declaration of `Completion`.
pub(crate) const COMPLETION: Type = record(
    "Completion",
    "One completion.",
    "workspace.file(\"src/p/Shape.java\").completions((8, 52)).items[0]",
    &[
        field("label", "str", "What the editor lists."),
        field("kind", "str", "What it completes to, such as `method`."),
        field("detail", "str | None", "Its signature or type."),
        field(
            "insert",
            "str | None",
            "The text inserted, when it isn't the label.",
        ).shown_by("[c for c in workspace.file(\"src/t/Postfix.kt\").completions((2, 10)).items if c.insert][0].insert"),
        field("import_name", "str | None", "The name it would import.").shown_by("[c for c in workspace.file(\"src/t/Partial.java\").completions((4, 20)).items if c.import_name][0].import_name"),
        field("deprecated", "bool", "Whether it is deprecated."),
    ],
);

/// The declaration of `CodeAction`.
pub(crate) const FIX: Type = record(
    "CodeAction",
    "One `quickfix` code action of a diagnostic.",
    "workspace.file(\"src/p/Shape.java\").code_actions(workspace.file(\"src/p/Shape.java\").diagnostics()[0])[0]",
    &[
        field(
            "id",
            "str",
            "The stable identifier of the code action, such as `add-import:java.util.List`.",
        ),
        field("title", "str", "What it does."),
        field(
            "edit",
            "struct",
            "The LSP `WorkspaceEdit`: UTF-16 text edits by file URI.",
        ),
    ],
);
