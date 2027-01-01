// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The text of the resource `vlie://api` and the published reference.

use std::fmt::Write as _;

use vlie_extension_abi::SCRIPT_API_VERSION;

use super::describe::{overview, signature};
use super::{TYPES, Type};

/// What a script is, which no declaration of a binding says.
const SCRIPTS: &str = "\
A script is one Starlark file. It returns the value of its last expression, or
of `main(args)` when it defines `main`. The value is written as JSON. `print`
goes to the log. Nothing outside the workspace is readable and `load` is off.

A script declares its arguments as `ARGS = {\"name\": arg.string(doc = \"...\")}`,
one statement at the top level, and reads them as `args.name` in `main`.

A transform can define `main(ctx, args)` and return `ctx.edits`. Its staged
changes form a validated transaction on the host's snapshot. `ctx` also names
the workspace in inline text. `api(\"edits\")` lists the edit primitives.
`api(\"tx\")` lists the transaction staging calls. Use `dry_run` to preview
changes or `commit` to apply them in a trusted workspace. Open files in
version-capable attached editors change in their buffers and stay unsaved;
the atomic writer writes the remaining files. `restore_incomplete` means
some edits may remain. The default `read_only` mode refuses staging calls.
";

/// The most columns a line of the reference's prose takes, as the
/// repository's Markdown does.
const WIDTH: usize = 72;

/// `text` as lines of at most [`WIDTH`] columns, the first after `marker` and
/// the rest indented below it. A code span stays on one line.
fn wrap(out: &mut String, marker: &str, text: &str) {
    let indent = marker.chars().count();
    let mut code = false;
    let words = text.split(|c: char| {
        code ^= c == '`';
        c.is_whitespace() && !code
    });
    out.push_str(marker);
    let mut column = indent;
    for word in words.filter(|word| !word.is_empty()) {
        let chars = word.chars().count();
        if column > indent && column + 1 + chars > WIDTH {
            let _ = write!(out, "\n{:indent$}", "");
            column = indent;
        }
        if column > indent {
            out.push(' ');
            column += 1;
        }
        out.push_str(word);
        column += chars;
    }
    out.push('\n');
}

/// A blank line, then `text` wrapped.
fn paragraph(out: &mut String, text: &str) {
    out.push('\n');
    wrap(out, "", text);
}

/// The text of the resource `vlie://api`: what `api()` returns, and how to go
/// deeper.
pub fn resource_text() -> String {
    format!(
        "{SCRIPTS}\nExplore the API from a script, one level at a time. `api()` returns:\n\n{}\n\n\
         Then `api(\"ws\")` lists an area's calls, `api(\"ws.find\")` explains one call, and\n\
         `api(\"MethodDecl\")` or `api(value)` gives a type's fields.\n",
        overview().json()
    )
}

/// The published reference: every declaration, as Markdown.
pub fn reference() -> String {
    let mut out = format!("# Vlie script API {SCRIPT_API_VERSION}\n");
    paragraph(
        &mut out,
        "This file is generated from the declarations in `crates/vlie-script`; do not edit it. \
         A script reads the same with `api()`.",
    );
    for text in SCRIPTS.split("\n\n") {
        paragraph(&mut out, text);
    }
    for ty in TYPES {
        section(&mut out, ty);
    }
    out
}

fn section(out: &mut String, ty: &Type) {
    let _ = write!(out, "\n## `{}`\n", ty.name);
    paragraph(out, ty.doc);
    if let Some(base) = ty.base {
        paragraph(out, &format!("It also has all that `{}` has.", base.name));
    }
    if !ty.fields.is_empty() {
        out.push('\n');
    }
    for field in ty.fields {
        let text = format!("`{}: {}`: {}", field.name, field.ty, field.doc);
        wrap(out, "- ", &text);
    }
    for method in ty.methods {
        let _ = write!(out, "\n### `{}.{}`\n", ty.name, method.name);
        let stability = method.stability.as_str();
        paragraph(out, &format!("`{}` ({stability})", signature(method)));
        paragraph(out, method.doc);
        if !method.params.is_empty() || !method.errors.is_empty() {
            out.push('\n');
        }
        for param in method.params {
            wrap(out, "- ", &format!("`{}`: {}", param.name, param.doc));
        }
        for error in method.errors {
            wrap(out, "- ", &format!("Fails when {error}."));
        }
        paragraph(out, &format!("Limits: {}", method.limits));
        let _ = write!(out, "\n```python\n{}\n```\n", method.example);
    }
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn a_wrapped_line_keeps_each_code_span_whole() {
        let mut out = String::new();
        let span = "`workspace.files(glob: str = \"**\", limit: int = 1000)`";
        let text = format!("The call {span} lists files, in path order, {span} too.");
        wrap(&mut out, "- ", &text);
        assert_eq!(
            out,
            format!("- The call {span} lists\n  files, in path order,\n  {span} too.\n")
        );
    }
}
