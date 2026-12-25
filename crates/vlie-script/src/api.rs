// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The script API's host calls: what each answers and how settled it is.
//!
//! The table is the one place a call's stability is written (REQ-0795). The
//! host refuses an experimental call to a script whose range doesn't admit
//! it, and [`reference`] prints the same marks for a script's author.

use std::fmt::Write as _;

use vlie_ext_abi::SCRIPT_API_VERSION;
use vlie_starlark::Stability;

/// One host call.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct HostCall {
    /// The object it is called on and its name, `file.outline`.
    pub name: &'static str,
    /// Its parameters as a script writes them.
    pub params: &'static str,
    /// How settled it is.
    pub stability: Stability,
    /// What it answers.
    pub doc: &'static str,
}

const fn stable(name: &'static str, params: &'static str, doc: &'static str) -> HostCall {
    HostCall {
        name,
        params,
        stability: Stability::Stable,
        doc,
    }
}

const fn experimental(name: &'static str, params: &'static str, doc: &'static str) -> HostCall {
    HostCall {
        name,
        params,
        stability: Stability::Experimental,
        doc,
    }
}

/// Every host call.
pub const HOST_CALLS: &[HostCall] = &[
    stable(
        "workspace.files",
        "glob = \"**\", limit = 1000",
        "the source files whose workspace path matches, in path order",
    ),
    stable(
        "workspace.file",
        "path",
        "the source file at a workspace path, or `None`",
    ),
    stable(
        "workspace.find",
        "target, limit = 1000",
        "the declarations a target selects: a name, `Type#member`, `path::name` or `path:line:column`",
    ),
    stable(
        "workspace.symbols",
        "query, limit = 1000",
        "the workspace declarations whose names match, best first, at most 256",
    ),
    stable(
        "workspace.diagnostics",
        "paths = [\"**\"], limit = 1000",
        "the diagnostics of the files the globs match, as `vlie check --format json` prints them, without `fixes`",
    ),
    stable(
        "file.declarations",
        "",
        "every declaration of the file, in source order",
    ),
    stable(
        "file.outline",
        "",
        "the file's declarations as a tree of `name`, `kind`, `location`, `deprecated` and `children`",
    ),
    stable("file.diagnostics", "", "the file's diagnostics"),
    stable(
        "file.node_at",
        "location",
        "the innermost syntax node there",
    ),
    stable(
        "file.type_at",
        "location",
        "the type of the expression or declaration there, or `None`",
    ),
    stable(
        "file.resolve",
        "location",
        "the declarations the name there refers to",
    ),
    experimental(
        "file.completions",
        "location",
        "the completions there, best first",
    ),
    experimental(
        "file.fixes",
        "diagnostic",
        "the quick fixes of one of the file's diagnostics, each a `title` and an `edit`",
    ),
    stable(
        "declaration.refs",
        "limit = 1000",
        "its references, the declaration itself left out: `location` and `kind`",
    ),
    stable(
        "declaration.impls",
        "limit = 1000",
        "the workspace types that extend it or the members that override it",
    ),
    stable(
        "declaration.callers",
        "limit = 1000",
        "the declarations that call it: `declaration` and the calls' `sites`, up to `limit` each, with `total` and `truncated`",
    ),
    stable(
        "declaration.callees",
        "limit = 1000",
        "the declarations it calls: `declaration` and the calls' `sites`, up to `limit` each, with `total` and `truncated`",
    ),
    stable(
        "declaration.supertypes",
        "limit = 1000",
        "a type's direct supertypes",
    ),
    stable(
        "declaration.subtypes",
        "limit = 1000",
        "a type's direct subtypes",
    ),
    stable(
        "declaration.hover",
        "",
        "the hover text the editor shows, as Markdown, or `None`",
    ),
    experimental(
        "rename_preview",
        "declaration, new_name, limit = 1000",
        "what a rename would change, applying nothing: `edits` and `moves`, up to `limit` each, `total_edits`, `total_moves` and `truncated`",
    ),
];

/// The host call `name` names.
pub(crate) fn host_call(name: &str) -> Option<&'static HostCall> {
    HOST_CALLS.iter().find(|call| call.name == name)
}

const OBJECTS: &str = "\
A script is one Starlark file. It returns the value of its last expression, or
of `main(args)` when it defines `main`. The value is written as JSON. `print`
goes to the log. Nothing outside the workspace is readable and `load` is off.

A script declares its arguments as `ARGS = {\"name\": arg.string(doc = \"...\")}`,
one statement at the top level, and reads them as `args.name` in `main`. The
statement is read before the script runs, so it names only `arg`. The kinds are
`arg.string`, `arg.int`, `arg.bool`, `arg.enum(values)`, `arg.list`,
`arg.path` and `arg.target`. Each takes `doc` and `default`. A `target`
argument arrives as the declaration it selects.

A call with a `limit` returns `items`, `total` and `truncated` unless it says
otherwise. Other lists are plain. Lists are in path and position order, library
declarations last.

Values:
- file: `path`, `language`
- location: `path`, `line`, `column`, `end_line`, `end_column`, counted from 1
  in characters. A call that takes a location also takes `(line, column)`, or
  the `start` of a diagnostic's range.
- declaration: `kind`, `name`, `target`, `location`, `language`, `owner`,
  `type`, and what its kind has: `access`, `modifiers`, `annotations`,
  `params`, `returns`, `type_params`, `fields`, `methods`, `constructors`,
  `properties`, `nested`, `record_components`, `imports`, `superclass`,
  `interfaces`. A `target` selects the same declaration in a later run.
- parameters, record components, type parameters, annotations and imports are
  declarations too, of the kinds `parameter`, `record_component`,
  `type_parameter`, `annotation_use` and `import`, and `owner` is what they
  belong to. A parameter's `target` is its position. An annotation has
  `qualified_name` and `values`, an import `path`, `static` and `star`. Both
  name another declaration, which their `target`, `type` and calls are about.
- diagnostic: `file`, `range`, `severity`, `code`, `message` and the other
  fields of `vlie check --format json`.
- node: `kind`, `text`, `text_range`, `location`, `is_token`, `parent`,
  `children`. The text of a node starts with the space before it.

These values, their fields and the argument kinds are stable. Each call below
says whether it is, and a packaged script may make an experimental one only
when the `script_api` range of its manifest holds this version.
";

/// The text a script's author reads: the values, then every host call.
pub fn reference() -> String {
    let mut out = format!("Vlie script API {SCRIPT_API_VERSION}\n\n{OBJECTS}\nCalls:\n");
    for call in HOST_CALLS {
        let _ = writeln!(
            out,
            "- {}({}) [{}]: {}",
            call.name,
            call.params,
            call.stability.as_str(),
            call.doc
        );
    }
    out
}
