// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every editor integration that shows semantic tokens maps every entry of
//! the legend (SPC-0880). An editor knows the LSP 3.17 names itself, so a
//! client maps each name beyond them. Helix requests no semantic tokens.

use std::path::Path;

use serde_json::Value;
use vlie_ide_semantic_tokens::{TOKEN_MODIFIERS, TOKEN_TYPES};

/// The token types LSP 3.17 predefines.
const PREDEFINED_TYPES: &[&str] = &[
    "namespace",
    "type",
    "class",
    "enum",
    "interface",
    "struct",
    "typeParameter",
    "parameter",
    "variable",
    "property",
    "enumMember",
    "event",
    "function",
    "method",
    "macro",
    "keyword",
    "modifier",
    "comment",
    "string",
    "number",
    "regexp",
    "operator",
    "decorator",
];

/// The token modifiers LSP 3.17 predefines.
const PREDEFINED_MODIFIERS: &[&str] = &[
    "declaration",
    "definition",
    "readonly",
    "static",
    "deprecated",
    "abstract",
    "async",
    "modification",
    "documentation",
    "defaultLibrary",
];

fn own(legend: &[&'static str], predefined: &[&str]) -> Vec<&'static str> {
    legend
        .iter()
        .filter(|name| !predefined.contains(name))
        .copied()
        .collect()
}

fn types() -> Vec<&'static str> {
    own(TOKEN_TYPES, PREDEFINED_TYPES)
}

fn modifiers() -> Vec<&'static str> {
    own(TOKEN_MODIFIERS, PREDEFINED_MODIFIERS)
}

fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../editors")
        .join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn json(path: &str) -> Value {
    serde_json::from_str(&read(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn visual_studio_code_contributes_every_name() {
    let manifest = json("vscode/package.json");
    let contributes = &manifest["contributes"];
    let declared: Vec<&str> = contributes["semanticTokenModifiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|modifier| modifier["id"].as_str())
        .collect();
    assert_eq!(declared, modifiers());
    for language in ["java", "kotlin"] {
        let scopes = contributes["semanticTokenScopes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry["language"] == language)
            .map(|entry| &entry["scopes"]);
        for selector in types()
            .into_iter()
            .map(str::to_owned)
            .chain(modifiers().into_iter().map(|m| format!("*.{m}")))
        {
            assert!(
                scopes.is_some_and(|s| s[&selector].is_array()),
                "{language}: {selector}"
            );
        }
    }
}

#[test]
fn neovim_links_every_name() {
    let lua = read("neovim/lua/vlie/highlights.lua");
    for name in types() {
        assert!(lua.contains(&format!("'@lsp.type.{name}'")), "{name}");
    }
    for name in modifiers() {
        assert!(lua.contains(&format!("'@lsp.mod.{name}'")), "{name}");
    }
}

#[test]
fn zed_ships_a_rule_for_every_name() {
    for language in ["java", "kotlin"] {
        let path = format!("zed/languages/{language}/semantic_token_rules.json");
        let rules = json(&path);
        let rules: Vec<&Value> = rules.as_array().into_iter().flatten().collect();
        for name in types() {
            assert!(
                rules.iter().any(|rule| rule["token_type"] == name),
                "{path}: {name}"
            );
        }
        for name in modifiers() {
            assert!(
                rules.iter().any(|rule| rule["token_modifiers"]
                    .as_array()
                    .is_some_and(|m| m.len() == 1 && m[0] == name)),
                "{path}: {name}"
            );
        }
    }
}

#[test]
fn emacs_gives_every_name_a_face() {
    let elisp = read("emacs/vlie.el");
    for name in types().into_iter().chain(modifiers()) {
        assert!(elisp.contains(&format!("(\"{name}\" . vlie-")), "{name}");
    }
}

#[test]
fn sublime_text_scopes_every_name() {
    let settings = read("sublime/LSP-vlie.sublime-settings");
    for name in types() {
        assert!(settings.contains(&format!("\"{name}\": \"")), "{name}");
    }
    for name in modifiers() {
        assert!(settings.contains(&format!(".{name}\": \"")), "{name}");
    }
}

/// coc.nvim's client keeps a copy of the legend, which must be the server's.
#[test]
fn vim_links_every_name() {
    let source = read("vim/coc-vlie/src/highlights.ts");
    for (constant, legend) in [
        ("TOKEN_TYPES", TOKEN_TYPES),
        ("TOKEN_MODIFIERS", TOKEN_MODIFIERS),
    ] {
        let list = source
            .split_once(&format!("export const {constant} = ["))
            .and_then(|(_, rest)| rest.split_once("];"))
            .map(|(list, _)| list)
            .unwrap_or_default();
        let copied: Vec<&str> = list
            .split(',')
            .map(|name| name.trim().trim_matches('"'))
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(copied, legend, "{constant}");
    }
    for name in types() {
        let group = name[..1].to_uppercase() + &name[1..];
        assert!(source.contains(&format!("CocSemType{group} ")), "{name}");
    }
    for name in modifiers() {
        assert!(source.contains(&format!("[\"{name}\", ")), "{name}");
    }
}
