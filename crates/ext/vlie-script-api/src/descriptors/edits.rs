// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the edits script API.

use crate::{Method, Param, Pass, Type};
use vlie_extension_starlark::Stability;

pub(super) const fn param(name: &'static str, ty: &'static str, doc: &'static str) -> Param {
    Param {
        name,
        ty,
        doc,
        default: None,
        passed: Pass::Positional,
    }
}

const FILE: Param = param("file", "file", "A source file.");
const NAME: Param = param("name", "str", "The dotted import path.");
const LOCATION: Param = param("location", "Location", "A host-issued source location.");
const TEXT: Param = param("text", "str", "The source text.");

pub(super) const fn method(
    name: &'static str,
    params: &'static [Param],
    doc: &'static str,
    example: &'static str,
) -> Method {
    Method {
        name,
        params,
        returns: "None",
        doc,
        errors: &["the primitive is refused"],
        limits: "100 ticks, plus one per edit and replacement byte.",
        stability: Stability::Experimental,
        example,
    }
}

/// The transform edit API, discovered through `api("edits")`.
pub const EDITS: Type = Type {
    name: "edits",
    doc: "Staged transform edits.",
    example: "ctx.edits",
    base: None,
    fields: &[],
    methods: &[
        method(
            "rename",
            &[
                param("declaration", "Declaration", "The declaration to rename."),
                param("new_name", "str", "Its new name."),
            ],
            "Rename a declaration and its uses.",
            "ctx.edits.rename(ctx.find('p.Shape#area').items[0], 'surface')",
        ),
        method(
            "move_package",
            &[FILE, param("package", "str", "The new package.")],
            "Change a file's package.",
            "ctx.edits.move_package(ctx.file('src/p/Shape.java'), 'newpkg')",
        ),
        method(
            "add_import",
            &[FILE, NAME],
            "Add an import.",
            "ctx.edits.add_import(ctx.file('src/p/Shape.java'), 'java.util.Map')",
        ),
        method(
            "remove_import",
            &[FILE, NAME],
            "Remove an import.",
            "ctx.edits.remove_import(ctx.file('src/p/Shape.java'), 'java.util.List')",
        ),
        method(
            "replace",
            &[LOCATION, TEXT],
            "Replace source text.",
            "ctx.edits.replace(ctx.find('p.Shape').items[0].location, 'Form')",
        ),
        method(
            "insert_before",
            &[LOCATION, TEXT],
            "Insert before a location.",
            "ctx.edits.insert_before(ctx.find('p.Shape').items[0].location, '/* note */ ')",
        ),
        method(
            "insert_after",
            &[LOCATION, TEXT],
            "Insert after a location.",
            "ctx.edits.insert_after(ctx.find('p.Shape').items[0].location, ' /* note */')",
        ),
        method(
            "delete",
            &[LOCATION],
            "Delete source text.",
            "ctx.edits.delete(ctx.find('p.Shape').items[0].location)",
        ),
        method(
            "next_pass",
            &[],
            "Request another pass on the staged output.",
            "ctx.edits.next_pass()",
        ),
    ],
};
