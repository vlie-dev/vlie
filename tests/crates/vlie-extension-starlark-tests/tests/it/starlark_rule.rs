// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use crate::support::sandbox_symbols;
    use std::collections::BTreeSet;
    use vlie_extension_starlark::{LoadError, RuleModule};

    /// Reviewed list of every global symbol exposed to repository rule files:
    /// Starlark standard globals plus `struct`, with no filesystem, network,
    /// clock, or random-number builtins (`REQ-1399`).
    const REVIEWED_RULE_GLOBALS: &[&str] = &[
        "False",
        "None",
        "True",
        "abs",
        "all",
        "any",
        "bool",
        "bytes",
        "chr",
        "dict",
        "dir",
        "enumerate",
        "fail",
        "float",
        "getattr",
        "hasattr",
        "hash",
        "int",
        "len",
        "list",
        "max",
        "min",
        "ord",
        "range",
        "repr",
        "reversed",
        "sorted",
        "str",
        "struct",
        "tuple",
        "type",
        "zip",
    ];

    /// REQ-1399: static check listing every rule-file global (and its
    /// documented parameters and members) to verify no filesystem, network,
    /// clock, or random-number builtin is exposed.
    #[test]
    fn rule_file_globals_expose_no_ambient_capabilities() {
        let exposed = sandbox_symbols(false);
        let names: BTreeSet<&str> = exposed.iter().map(|s| s.name.as_str()).collect();
        let reviewed: BTreeSet<&str> = REVIEWED_RULE_GLOBALS.iter().copied().collect();
        let unreviewed: Vec<_> = names.difference(&reviewed).collect();
        assert!(
            unreviewed.is_empty(),
            "unreviewed rule-file globals: {unreviewed:?}"
        );
        let missing: Vec<_> = reviewed.difference(&names).collect();
        assert!(
            missing.is_empty(),
            "expected rule-file globals missing: {missing:?}"
        );

        let references = format!("VALUES = [{}]\n", REVIEWED_RULE_GLOBALS.join(", "));
        let loaded = RuleModule::load("reviewed.star", &references).unwrap();
        assert_eq!(loaded.exported_names(), ["VALUES"]);
        for name in super::super::starlark_plugin::REVIEWED_SYMBOLS {
            if !reviewed.contains(name) {
                let source = format!("X = {name}\n");
                assert!(
                    matches!(
                        RuleModule::load("rule.star", &source),
                        Err(LoadError::Starlark(_))
                    ),
                    "{name}"
                );
            }
        }

        let forbidden_words = [
            "file",
            "fs",
            "open",
            "path",
            "read",
            "write",
            "net",
            "http",
            "socket",
            "url",
            "time",
            "clock",
            "date",
            "datetime",
            "now",
            "rand",
            "random",
            "env",
            "os",
            "sys",
            "exec",
            "proc",
            "shell",
            "subprocess",
            "io",
        ];
        let forbidden_substrings = [
            "file",
            "http",
            "socket",
            "clock",
            "datetime",
            "random",
            "exec",
            "shell",
            "subprocess",
        ];

        for symbol in &exposed {
            for ident in std::iter::once(&symbol.name)
                .chain(&symbol.parameters)
                .chain(&symbol.members)
            {
                let lower = ident.to_ascii_lowercase();
                for segment in lower.split('_') {
                    assert!(
                        !forbidden_words.contains(&segment),
                        "rule-file global `{}` exposes forbidden capability via `{ident}` (matched word `{segment}`)",
                        symbol.name
                    );
                }
                for word in forbidden_substrings {
                    assert!(
                        !lower.contains(word),
                        "rule-file global `{}` exposes forbidden capability via `{ident}` (matched `{word}`)",
                        symbol.name
                    );
                }
            }
        }

        // Ambient names and `load(...)` must fail to evaluate in a rule file.
        for ambient in [
            "open",
            "os",
            "sys",
            "io",
            "time",
            "datetime",
            "random",
            "getenv",
            "environ",
            "exec",
            "eval",
            "subprocess",
            "socket",
            "http",
            "urllib",
            "read_file",
            "write_file",
            "__import__",
        ] {
            let source = format!("X = {ambient}\n");
            assert!(
                matches!(
                    RuleModule::load("rule.star", &source),
                    Err(LoadError::Starlark(_))
                ),
                "`{ambient}` must be unbound in a rule file"
            );
        }
        assert!(matches!(
            RuleModule::load("rule.star", "load(\"other.star\", \"x\")\n"),
            Err(LoadError::Starlark(_))
        ));
    }
}
