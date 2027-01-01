// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the workspace script API.

use vlie_extension_starlark::Stability;
use crate::{LIMIT, Method, PAGED, PLAIN, Param, Pass, Type, field, record};

/// The declaration of `workspace`.
pub const WORKSPACE: Type = Type {
    name: "workspace",
    doc: "The workspace: files, declarations, diagnostics; `ws` too.",
    example: "workspace",
    base: None,
    fields: &[field("edits", "edits", "The staged edit set of this run.")],
    methods: &[
        Method {
            name: "files",
            params: &[
                Param {
                    name: "glob",
                    ty: "str",
                    default: Some("\"**\""),
                    passed: Pass::Either,
                    doc: "A glob over workspace paths; `*` stays in its directory and `**` crosses them.",
                },
                LIMIT,
            ],
            returns: "Page[file]",
            doc: "The source files whose workspace path matches, in path order.",
            errors: &["a glob is malformed", "`limit` is below 1"],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.files(\"src/**/*.java\", limit = 10)",
        },
        Method {
            name: "file",
            params: &[Param {
                name: "path",
                ty: "str",
                default: None,
                passed: Pass::Positional,
                doc: "A workspace-relative path or mapped absolute client path.",
            }],
            returns: "file | None",
            doc: "The source file at a workspace path, or `None`.",
            errors: &["the attachment refuses the path"],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.file(\"src/p/Shape.java\")",
        },
        Method {
            name: "find",
            params: &[
                Param {
                    name: "target",
                    ty: "str",
                    default: None,
                    passed: Pass::Positional,
                    doc: "A name, `Type#member`, `path::name` or `path:line:column`.",
                },
                LIMIT,
            ],
            returns: "Page[Declaration]",
            doc: "The declarations a target selects, in path order.",
            errors: &[
                "the target is malformed",
                "the attachment refuses the target path",
                "`limit` is below 1",
            ],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Shape#area\")",
        },
        Method {
            name: "symbols",
            params: &[
                Param {
                    name: "query",
                    ty: "str",
                    default: None,
                    passed: Pass::Positional,
                    doc: "Part of a name, matched as an editor's workspace symbol search does.",
                },
                LIMIT,
            ],
            returns: "Page[Declaration]",
            doc: "The declarations whose names match, best first.",
            errors: &["`limit` is below 1"],
            limits: "At most 256 matches; `total` counts all. 100 ticks, and one per item.",
            stability: Stability::Stable,
            example: "workspace.symbols(\"Shape\")",
        },
        Method {
            name: "diagnostics",
            params: &[
                Param {
                    name: "paths",
                    ty: "list[str]",
                    default: Some("[]"),
                    passed: Pass::Either,
                    doc: "Globs of the files to check; none means every file, or with `overlays` the proposed files and their dependents in the working set.",
                },
                Param {
                    name: "overlays",
                    ty: "list[dict]",
                    default: Some("[]"),
                    passed: Pass::Named,
                    doc: "Proposed file texts, each a `{\"path\": str, \"text\": str}` dict or struct, checked against saved files in a private snapshot without writing to disk.",
                },
                LIMIT,
            ],
            returns: "Page[Diagnostic]",
            doc: "The diagnostics of the files the globs match, as `vlie check --format json` prints them, without `codeActions`.",
            errors: &[
                "a glob is malformed",
                "an overlay is malformed, outside the root, not `.java`/`.kt`, over the size limit, or combined with `base`",
                "`limit` is below 1",
            ],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.diagnostics([\"src/**\"])",
        },
    ],
};

/// The declaration of `global`.
pub const GLOBAL: Type = Type {
    name: "global",
    doc: "The global functions: `api`, `skills` and `rename_preview`.",
    example: "",
    base: None,
    fields: &[],
    methods: &[
        Method {
            name: "rename_preview",
            params: &[
                Param {
                    name: "declaration",
                    ty: "Declaration",
                    default: None,
                    passed: Pass::Positional,
                    doc: "What to rename.",
                },
                Param {
                    name: "new_name",
                    ty: "str",
                    default: None,
                    passed: Pass::Positional,
                    doc: "The new simple name.",
                },
                LIMIT,
            ],
            returns: "RenamePreview",
            doc: "What a rename would change, applying nothing.",
            errors: &[
                "the declaration is a library's",
                "the rename is refused, as for a name that isn't an identifier",
                "`limit` is below 1",
            ],
            limits: "At most `limit` edits and `limit` moves, with their totals.",
            stability: Stability::Experimental,
            example: "rename_preview(workspace.find(\"p.Shape#area\").items[0], \"surface\")",
        },
        Method {
            name: "skills",
            params: &[
                Param {
                    name: "name",
                    ty: "str",
                    default: Some("..."),
                    passed: Pass::Positional,
                    doc: "A skill, reference path or section returned by skills.",
                },
                Param {
                    name: "search",
                    ty: "str",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "English keywords or a prompt; search in English even when the user writes in another language.",
                },
            ],
            returns: "dict | list | str",
            doc: "Lists, reads or searches the Agent Skills embedded in the binary.",
            errors: &["unknown name", "both name and search given"],
            limits: "At most five search matches; weak matches retain their scores.",
            stability: Stability::Stable,
            example: "skills()",
        },
        Method {
            name: "api",
            params: &[
                Param {
                    name: "name",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Positional,
                    doc: "A name such as `ws.find`, or any other value to describe its type; `api(\"str\")` describes strings.",
                },
                Param {
                    name: "search",
                    ty: "str",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "English words or a prompt to rank names and descriptions.",
                },
            ],
            returns: "dict",
            doc: "Describes the script API: `api()` the areas and types, `api(name)` one of them.",
            errors: &["`name` names nothing", "both `name` and `search` are given"],
            limits: "`api()` renders to at most 2,000 characters, an area or search to 6,000, one call, field or type to 3,000.",
            stability: Stability::Stable,
            example: "api(\"ws.find\")",
        },
    ],
};

/// The declaration of `RenamePreview`.
pub(crate) const RENAME_PREVIEW: Type = record(
    "RenamePreview",
    "What `rename_preview` would change.",
    "rename_preview(workspace.find(\"p.Shape#area\").items[0], \"surface\")",
    &[
        field(
            "edits",
            "list[TextEdit]",
            "The text edits, in path and position order.",
        ),
        field("total_edits", "int", "How many edits there are."),
        field(
            "moves",
            "list[FileMove]",
            "The files that would be renamed.",
        )
        .shown_by("rename_preview(workspace.find(\"p.Shape\").items[0], \"Form\").moves"),
        field("total_moves", "int", "How many moves there are."),
        field("truncated", "bool", "Whether `limit` cut either list."),
    ],
);

/// The declaration of `TextEdit`.
pub(crate) const TEXT_EDIT: Type = record(
    "TextEdit",
    "One edit of a rename.",
    "rename_preview(workspace.find(\"p.Shape#area\").items[0], \"surface\").edits[0]",
    &[
        field("location", "Location", "What is replaced."),
        field("new_text", "str", "What replaces it."),
    ],
);

/// The declaration of `FileMove`.
pub(crate) const FILE_MOVE: Type = record(
    "FileMove",
    "One file a rename would rename.",
    "rename_preview(workspace.find(\"p.Shape\").items[0], \"Form\").moves[0]",
    &[
        field("path", "str", "The file's workspace path."),
        field("new_name", "str", "Its new file name."),
    ],
);

