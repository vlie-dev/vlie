// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The kinds, tags and optional properties of completion items and symbols.

use serde_json::{Value, json};
use vlie_lsp_protocol::capabilities::CapabilityFilter;

fn filtered(capabilities: Value, method: &str, mut message: Value) -> Value {
    let filter = CapabilityFilter::new();
    filter.set_client(capabilities);
    filter.apply(method, &mut message);
    message
}

/// The kind a symbol of `kind` has for a client that declares `capabilities`.
fn symbol_kind(capabilities: Value, kind: i64) -> Value {
    filtered(
        capabilities,
        "textDocument/documentSymbol",
        json!([{"name": "x", "kind": kind}]),
    )[0]["kind"]
        .take()
}

/// The kind a completion item of `kind` has for a client that declares
/// `capabilities`.
fn completion_kind(capabilities: Value, kind: i64) -> Value {
    filtered(
        capabilities,
        "completionItem/resolve",
        json!({"label": "x", "kind": kind}),
    )["kind"]
        .take()
}

fn symbol_kinds(set: &Value) -> Value {
    json!({"textDocument": {"documentSymbol": {"symbolKind": {"valueSet": set}}}})
}

fn completion_kinds(set: &Value) -> Value {
    json!({"textDocument": {"completion": {"completionItemKind": {"valueSet": set}}}})
}

/// Without a value set a client takes the kinds of LSP 3.0, 1 to 18. The
/// later ones, by their numbers in `SymbolKind` and `CompletionItemKind`,
/// become the nearest of those.
#[test]
fn kinds_past_the_baseline_become_their_nearest_baseline_kind() {
    for (kind, name, nearest) in [
        (19, "Object as Class", 5),
        (20, "Key as Field", 8),
        (21, "Null as Variable", 13),
        (22, "EnumMember as Field", 8),
        (23, "Struct as Class", 5),
        (24, "Event as Field", 8),
        (25, "Operator as Function", 12),
        (26, "TypeParameter as Class", 5),
    ] {
        assert_eq!(symbol_kind(json!({}), kind), nearest, "{name}");
    }
    for (kind, name, nearest) in [
        (19, "Folder as File", 17),
        (20, "EnumMember as Enum", 13),
        (21, "Constant as Variable", 6),
        (22, "Struct as Class", 7),
        (23, "Event as Field", 5),
        (24, "Operator as Function", 3),
        (25, "TypeParameter as Text", 1),
    ] {
        assert_eq!(completion_kind(json!({}), kind), nearest, "{name}");
    }
    for kind in 1..=18 {
        assert_eq!(symbol_kind(json!({}), kind), kind, "symbol");
        assert_eq!(completion_kind(json!({}), kind), kind, "completion item");
    }
}

/// A kind the client lists passes unchanged, and one it lacks falls to the
/// nearest one it lists.
#[test]
fn a_kind_falls_back_only_where_the_client_lacks_it() {
    let listed = symbol_kinds(&json!([5, 26]));
    assert_eq!(symbol_kind(listed.clone(), 26), 26);
    assert_eq!(symbol_kind(listed, 19), 5);
    let listed = completion_kinds(&json!([6, 21]));
    assert_eq!(completion_kind(listed.clone(), 21), 21);
    assert_eq!(completion_kind(listed, 6), 6);
}

/// A set can leave out even a baseline kind. The client then gets the first
/// known kind it lists, and a set with no known kind is no choice.
#[test]
fn kind_fallback_stays_in_a_restricted_client_value_set() {
    for (set, kind, taken) in [
        (json!([5]), 6, 5),
        // TypeParameter would read as a Class, which this client lacks too.
        (json!([12, 13]), 26, 12),
        (json!([0, 27, -1, "5", 13, 12]), 26, 13),
        (json!([]), 26, 5),
        (json!([0, 27]), 26, 5),
    ] {
        assert_eq!(symbol_kind(symbol_kinds(&set), kind), taken, "{set}");
    }
    for (set, kind, taken) in [
        (json!([1]), 2, 1),
        (json!([26, 0, 14, 7]), 22, 7),
        (json!([26, 0, 14]), 22, 14),
        (json!([26]), 22, 7),
    ] {
        assert_eq!(
            completion_kind(completion_kinds(&set), kind),
            taken,
            "{set}"
        );
    }
}

/// The client's own order decides the fallback, however long and repetitive
/// its list is.
#[test]
fn a_large_kind_set_keeps_its_first_known_choice() {
    let mut kinds = vec![Value::from(26); 10_000];
    kinds.extend([Value::from(u32::MAX), Value::from(5), Value::from(26)]);
    let capabilities = symbol_kinds(&Value::from(kinds));
    assert_eq!(symbol_kind(capabilities.clone(), 6), 26);
    assert_eq!(symbol_kind(capabilities.clone(), 5), 5);
    assert_eq!(symbol_kind(capabilities, 23), 5);
}

/// Document and workspace symbols have a capability each, for a flat answer of
/// `SymbolInformation` too.
#[test]
fn flat_document_symbols_use_the_document_symbol_capability() {
    let capabilities = json!({
        "textDocument": {"documentSymbol": {
            "symbolKind": {"valueSet": [26]}, "tagSupport": {"valueSet": [1]}
        }},
        "workspace": {"symbol": {"symbolKind": {"valueSet": [5]}}}
    });
    let value = json!([{"name": "T", "kind": 26, "deprecated": true,
        "location": {"uri": "file:///A.java", "range": {}}}]);
    let document = filtered(
        capabilities.clone(),
        "textDocument/documentSymbol",
        value.clone(),
    );
    assert_eq!(document[0]["kind"], 26);
    assert_eq!(document[0]["tags"], json!([1]));
    assert!(document[0].get("deprecated").is_none());
    let workspace = filtered(capabilities, "workspace/symbol", value);
    assert_eq!(workspace[0]["kind"], 5);
    assert!(workspace[0].get("tags").is_none());
}

/// Every level of a hierarchy is filtered as its root is.
#[test]
fn nested_symbols_are_filtered_at_every_level() {
    let symbols = filtered(
        json!({}),
        "textDocument/documentSymbol",
        json!([
            {"name": "A", "kind": 26, "tags": [1], "children": [
                {"name": "b", "kind": 22, "children": [{"name": "c", "kind": 25, "tags": [1]}]},
                {"name": "d", "kind": 21}
            ]},
            {"name": "E", "kind": 23}
        ]),
    );
    assert_eq!(
        symbols,
        json!([
            {"name": "A", "kind": 5, "children": [
                {"name": "b", "kind": 8, "children": [{"name": "c", "kind": 12}]},
                {"name": "d", "kind": 13}
            ]},
            {"name": "E", "kind": 5}
        ])
    );
}

/// A symbol's `deprecated` has no capability, so it stays for a client that
/// doesn't take the tag that replaced it.
#[test]
fn a_symbol_trades_deprecated_for_the_tag_only_with_tag_support() {
    let tagged = json!({"textDocument": {"documentSymbol": {"tagSupport": {"valueSet": [1]}}}});
    let other = json!({"textDocument": {"documentSymbol": {"tagSupport": {"valueSet": []}}}});
    for (capabilities, symbol, expected) in [
        (&tagged, json!({"deprecated": true}), json!({"tags": [1]})),
        (
            &tagged,
            json!({"deprecated": true, "tags": [1]}),
            json!({"tags": [1]}),
        ),
        (&tagged, json!({"deprecated": false}), json!({})),
        (
            &other,
            json!({"deprecated": true, "tags": [1]}),
            json!({"deprecated": true}),
        ),
        (
            &json!({}),
            json!({"deprecated": true, "tags": [1]}),
            json!({"deprecated": true}),
        ),
    ] {
        let shown = filtered(
            capabilities.clone(),
            "textDocument/documentSymbol",
            json!([symbol]),
        );
        assert_eq!(shown[0], expected, "{symbol} for {capabilities}");
    }
}

fn item(capabilities: &Value, item: Value) -> Value {
    filtered(
        json!({"textDocument": {"completion": {"completionItem": capabilities}}}),
        "completionItem/resolve",
        item,
    )
}

/// Each optional property of a completion item has a capability of its own.
#[test]
fn a_completion_property_needs_its_own_capability() {
    let full = json!({
        "label": "f", "labelDetails": {"detail": "()"}, "preselect": true,
        "commitCharacters": ["."], "insertTextMode": 2, "deprecated": true
    });
    assert_eq!(item(&json!({}), full.clone()), json!({"label": "f"}));
    for (capability, value, property) in [
        ("labelDetailsSupport", json!(true), "labelDetails"),
        ("preselectSupport", json!(true), "preselect"),
        ("commitCharactersSupport", json!(true), "commitCharacters"),
        (
            "insertTextModeSupport",
            json!({"valueSet": [2]}),
            "insertTextMode",
        ),
        ("deprecatedSupport", json!(true), "deprecated"),
    ] {
        let expected = json!({"label": "f", property: full[property]});
        assert_eq!(
            item(&json!({capability: value}), full.clone()),
            expected,
            "{capability}"
        );
    }
    let other_mode = json!({"insertTextModeSupport": {"valueSet": [1]}});
    assert_eq!(item(&other_mode, full), json!({"label": "f"}));
}

/// A client that takes the deprecated tag gets the tag alone, also when it
/// takes the older property too.
#[test]
fn the_deprecated_tag_replaces_the_deprecated_property() {
    let both = json!({"tagSupport": {"valueSet": [1]}, "deprecatedSupport": true});
    for (given, expected) in [
        (json!({"deprecated": true}), json!({"tags": [1]})),
        (
            json!({"deprecated": true, "tags": [1]}),
            json!({"tags": [1]}),
        ),
        (json!({"deprecated": false}), json!({})),
        (json!({"tags": [1, 2]}), json!({"tags": [1]})),
        (json!({"tags": [2]}), json!({})),
    ] {
        assert_eq!(item(&both, given.clone()), expected, "{given}");
    }
}

/// An `InsertReplaceEdit` keeps both ranges for a client that takes one, and
/// becomes a plain edit of the range it replaces for any other. A plain edit
/// stays.
#[test]
fn an_insert_replace_edit_needs_its_capability() {
    let edit = json!({"textEdit": {"newText": "f", "insert": {"i": 0}, "replace": {"r": 0}}});
    assert_eq!(
        item(&json!({"insertReplaceSupport": true}), edit.clone()),
        edit
    );
    assert_eq!(
        item(&json!({}), edit),
        json!({"textEdit": {"newText": "f", "range": {"r": 0}}})
    );
    let plain = json!({"textEdit": {"newText": "f", "range": {"r": 1}}});
    assert_eq!(item(&json!({}), plain.clone()), plain);
}

/// The items of a list and of a plain array are filtered alike, and an answer
/// without items passes.
#[test]
fn both_forms_of_a_completion_answer_are_filtered() {
    let given = json!([{"label": "a", "preselect": true}, {"label": "b", "kind": 21}]);
    let expected = json!([{"label": "a"}, {"label": "b", "kind": 6}]);
    assert_eq!(
        filtered(json!({}), "textDocument/completion", given.clone()),
        expected
    );
    assert_eq!(
        filtered(
            json!({}),
            "textDocument/completion",
            json!({"isIncomplete": true, "items": given})
        ),
        json!({"isIncomplete": true, "items": expected})
    );
    for empty in [Value::Null, json!([]), json!({"isIncomplete": true})] {
        assert_eq!(
            filtered(json!({}), "textDocument/completion", empty.clone()),
            empty
        );
    }
}
