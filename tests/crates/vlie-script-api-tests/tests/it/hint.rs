// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_script_api::hint;

fn error(text: &str) -> starlark::Error {
    starlark::Error::new_other(std::io::Error::other(text.to_owned()))
}

#[test]
fn unknown_attributes_suggest_the_owning_type_and_close_member() {
    for (owner, attribute, expected) in [
        ("workspace", "fnd", "api(\"workspace.find\")"),
        ("declaration", "paramz", "api(\"MethodDecl.params\")"),
        ("struct", "lin", "`line`"),
        ("namespace", "inte", "api(\"arg.int\")"),
    ] {
        let message = error(&format!(
            "Object of type `{owner}` has no attribute `{attribute}`"
        ));
        let hint = hint(&message, None).unwrap();
        assert!(hint.contains(expected), "{message}: {hint}");
    }
}

#[test]
fn malformed_or_unrelated_errors_do_not_gain_misleading_api_hints() {
    for message in [
        "Object of type `workspace has no attribute `find`",
        "Object of type `workspace` has no attribute `find",
        "Object of type `unrecognized` has no attribute `find`",
        "division by zero",
        "Missing required argument x",
    ] {
        assert_eq!(hint(&error(message), Some("workspace")), None, "{message}");
    }
}

#[starlark::starlark_module]
fn calls(builder: &mut starlark::environment::GlobalsBuilder) {
    fn find(target: &str) -> starlark::Result<String> {
        let text = target.to_owned();
        Ok(text)
    }
    fn rename_preview(target: &str) -> starlark::Result<String> {
        let text = target.to_owned();
        Ok(text)
    }
    fn unrelated(target: &str) -> starlark::Result<String> {
        let text = target.to_owned();
        Ok(text)
    }
}

#[starlark::starlark_module]
fn argument_calls(builder: &mut starlark::environment::GlobalsBuilder) {
    fn int(#[starlark(require = named)] doc: &str) -> starlark::Result<String> {
        let text = doc.to_owned();
        Ok(text)
    }
}

#[test]
fn native_argument_errors_resolve_owner_global_and_namespace_call_frames() {
    use starlark::{
        environment::{GlobalsBuilder, Module},
        eval::Evaluator,
        syntax::{AstModule, Dialect},
    };
    let globals = GlobalsBuilder::standard()
        .with(calls)
        .with_namespace("arg", argument_calls)
        .build();
    for (source, owner, expected) in [
        (
            "find(1)",
            Some("workspace"),
            Some("see api(\"workspace.find\")"),
        ),
        ("find(1)", Some("unknown"), None),
        ("find(1)", None, None),
        (
            "rename_preview(1)",
            None,
            Some("see api(\"rename_preview\")"),
        ),
        ("arg.int(1)", None, Some("see api(\"arg.int\")")),
        ("int(1,2,3)", None, None),
        ("unrelated(1)", Some("workspace"), None),
    ] {
        let ast = AstModule::parse("hint.star", source.to_owned(), &Dialect::Standard).unwrap();
        let result = Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            let error = eval.eval_module(ast, &globals).unwrap_err();
            hint(&error, owner)
        });
        assert_eq!(result.as_deref(), expected, "{source}");
    }
}
