// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the transaction script API.

use vlie_extension_starlark::Stability;
use crate::{LIMIT, Method, PAGED, Param, Pass, Type};
use super::edits::{method, param};

const PATH: Param = param("path", "str", "A workspace source path.");
const START: Param = param(
    "start",
    "int",
    "Inclusive start in the original snapshot before staging.",
);
const END: Param = param(
    "end",
    "int",
    "Exclusive end in the original snapshot before staging.",
);
const OFFSET: Param = param(
    "offset",
    "int",
    "A UTF-8 byte offset in the original snapshot before staging.",
);
const TEXT: Param = param("text", "str", "Replacement text.");
const TARGET: Param = param("target", "str", "A unique declaration target.");
const PATHS: Param = param("paths", "list[str]", "Existing snapshot source paths.");
/// An option of `tx.change_signature`, which keeps what the declaration has
/// when the script passes none.
const fn option(name: &'static str, ty: &'static str, doc: &'static str) -> Param {
    Param {
        name,
        ty,
        default: Some("None"),
        passed: Pass::Named,
        doc,
    }
}

const UPDATE: Param = Param {
    name: "update_references",
    ty: "bool",
    default: Some("True"),
    passed: Pass::Named,
    doc: "Update references to the renamed file.",
};

pub const TX: Type = Type {
    name: "tx",
    doc: "Transaction staging.",
    example: "tx",
    base: None,
    fields: &[],
    methods: &[
        method(
            "replace",
            &[PATH, START, END, TEXT],
            "Replace a half-open UTF-8 byte range in the original snapshot.",
            "tx.replace('src/p/Shape.java', 0, 0, '// note\\n')",
        ),
        method(
            "replace_lines",
            &[PATH, START, END, TEXT],
            "Replace whole lines (one-based, end exclusive) in the original snapshot.",
            "tx.replace_lines('src/p/Shape.java', 1, 2, 'package p;\\n')",
        ),
        method(
            "insert",
            &[PATH, OFFSET, TEXT],
            "Insert at a UTF-8 byte offset in the original snapshot.",
            "tx.insert('src/p/Shape.java', 0, '// note\\n')",
        ),
        method(
            "delete",
            &[PATH, START, END],
            "Delete a half-open UTF-8 byte range in the original snapshot.",
            "tx.delete('src/p/Shape.java', 0, 0)",
        ),
        method(
            "create_file",
            &[PATH, TEXT],
            "Create a source file.",
            "tx.create_file('New.java', 'class New {}')",
        ),
        method(
            "delete_file",
            &[PATH],
            "Delete a source file.",
            "tx.delete_file('src/p/Shape.java')",
        ),
        method(
            "rename_file",
            &[
                PATH,
                param("new_name", "str", "Name in the same directory."),
                UPDATE,
            ],
            "Rename a file.",
            "tx.rename_file('src/p/Shape.java', 'Form.java')",
        ),
        method(
            "rename_symbol",
            &[TARGET, param("new_name", "str", "The new name.")],
            "Rename a declaration and its references.",
            "tx.rename_symbol('p.Shape#area', 'surface')",
        ),
        method(
            "change_signature",
            &[
                TARGET,
                option("name", "None | str", "New method name."),
                option("return_type", "None | str", "New return type, or `void`."),
                option(
                    "access",
                    "None | str",
                    "`public`, `protected`, `package` or `private`.",
                ),
                option(
                    "parameters",
                    "None | list[str] | tuple[str, ...]",
                    "The whole new list. `#0` keeps an old parameter by index, `#0 :name` \
                     renames it, `#0 Type name` retypes it, and `Type name = value` adds one \
                     with the argument every call passes. One left out is removed.",
                ),
                option(
                    "throws",
                    "None | list[str] | tuple[str, ...]",
                    "The whole new exception list.",
                ),
                Param {
                    name: "keep_delegating_overload",
                    ty: "bool",
                    default: Some("False"),
                    passed: Pass::Named,
                    doc: "Keep the old signature as an overload and leave its uses alone.",
                },
                Param {
                    name: "side_effects",
                    ty: "str",
                    default: Some("\"keep\""),
                    passed: Pass::Named,
                    doc: "What becomes of a removed argument with side effects: `keep` it as a \
                          statement, `drop` it, or `refuse`.",
                },
            ],
            "Change a Java method or constructor with its overrides and every Java and Kotlin \
             call.",
            "tx.change_signature('p.Shape#area', parameters=['#0', 'int times = 1'])",
        ),
        method(
            "add_parameter",
            &[
                TARGET,
                param("index", "int", "Zero-based position of the new parameter."),
                param(
                    "parameter",
                    "str",
                    "A Kotlin parameter with its type and default value.",
                ),
            ],
            "Add a defaulted parameter to a Kotlin function and update its Java calls.",
            "tx.add_parameter('q.caller', 0, 'side: Int = 1')",
        ),
        method(
            "apply_code_action",
            &[param(
                "code_action_id",
                "str",
                "A unique offered `quickfix` code action identifier.",
            )],
            "Apply a `quickfix` code action.",
            "tx.apply_code_action('fix-it')",
        ),
        method(
            "format",
            &[PATHS],
            "Format the staged text of existing snapshot files.",
            "tx.format(['src/p/Shape.java'])",
        ),
        method(
            "organize_imports",
            &[PATHS],
            "Organize imports in the staged text of existing snapshot files.",
            "tx.organize_imports(['src/p/Shape.java'])",
        ),
        Method {
            name: "check",
            params: &[
                Param {
                    name: "paths",
                    ty: "list[str]",
                    default: Some("[]"),
                    passed: Pass::Either,
                    doc: "Globs of the files to check; empty checks staged files and their dependents in the working set.",
                },
                LIMIT,
            ],
            returns: "Page[Diagnostic]",
            doc: "Check diagnostics on the current staged state in an isolated overlay snapshot.",
            errors: &[
                "a glob is malformed",
                "`limit` is below 1",
                "staged edits conflict or cannot be merged",
            ],
            limits: PAGED,
            stability: Stability::Experimental,
            example: "tx.check(['src/p/Shape.java'])",
        },
    ],
};
