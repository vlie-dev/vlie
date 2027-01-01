// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declarations of the arguments script API.

use vlie_extension_starlark::Stability;
use crate::{Method, Param, Pass, Type, record};

/// The declaration of `arg`.
pub const ARG: Type = Type {
    name: "arg",
    doc: "The argument types a script declares in `ARGS`.",
    example: "",
    base: None,
    fields: &[],
    methods: &[
        Method {
            name: "string",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A string argument.",
            errors: &["the default isn't a JSON value"],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.string(doc = \"What it is.\")",
        },
        Method {
            name: "int",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "An integer argument.",
            errors: &["the default isn't a JSON value"],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.int(doc = \"What it is.\")",
        },
        Method {
            name: "bool",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A `True` or `False` argument.",
            errors: &["the default isn't a JSON value"],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.bool(doc = \"What it is.\")",
        },
        Method {
            name: "list",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A list of strings.",
            errors: &["the default isn't a JSON value"],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.list(doc = \"What it is.\")",
        },
        Method {
            name: "path",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A path inside the workspace, including mapped absolute client paths.",
            errors: &[
                "the default isn't a JSON value",
                "the attachment refuses the path",
            ],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.path(doc = \"What it is.\")",
        },
        Method {
            name: "target",
            params: &[
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "A declaration target, which arrives as the declaration.",
            errors: &[
                "the default isn't a JSON value",
                "the attachment refuses the target path",
            ],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.target(doc = \"What it is.\")",
        },
        Method {
            name: "enum",
            params: &[
                Param {
                    name: "values",
                    ty: "list[str]",
                    default: None,
                    passed: Pass::Positional,
                    doc: "The words it accepts.",
                },
                Param {
                    name: "doc",
                    ty: "str",
                    default: None,
                    passed: Pass::Named,
                    doc: "What the argument is, in one line.",
                },
                Param {
                    name: "default",
                    ty: "any",
                    default: Some("..."),
                    passed: Pass::Named,
                    doc: "Its value when none is given; without one the argument is required.",
                },
            ],
            returns: "ArgSpec",
            doc: "One of some words.",
            errors: &[
                "the default isn't a JSON value",
                "`values` is empty or repeats one",
            ],
            limits: "None.",
            stability: Stability::Stable,
            example: "arg.enum([\"a\", \"b\"], doc = \"Which.\")",
        },
    ],
};

/// The declaration of `ArgSpec`.
pub const ARG_SPEC: Type = record(
    "ArgSpec",
    "One argument's declaration, a value of `ARGS`.",
    "arg.string(doc = \"What it is.\")",
    &[],
);

