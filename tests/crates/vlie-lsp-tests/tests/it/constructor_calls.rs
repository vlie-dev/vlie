// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::session::session_on;

#[tokio::test]
async fn kotlin_constructor_calls_share_navigation_and_signature_targets() {
    let kotlin = "package p

class Box constructor(val number: Int) {
    constructor(text: String) : this(0)
}
class Config constructor(val count: Int = 0, val ready: Boolean)
class Plain(val key: Int)

fun primary() = Box(1)
fun secondary() = Box(\"text\")
fun named() = Config(ready = true)
fun java() = JavaBox(42)
fun javaMany() = JavaBox(1, 2)
fun implicit() = Plain(5)
";
    let java = "package p;\npublic class JavaBox { public JavaBox(int value) {} public JavaBox(int... values) {} }\n";
    let (mut client, _workspace, uris) = session_on(
        &[("p/Calls.kt", kotlin), ("p/JavaBox.java", java)],
        json!({"textDocument": {"definition": {"linkSupport": true}}}),
    )
    .await;
    let cases = [
        ("Box(1)", 0, "constructor(val number", "number", 0),
        ("Box(\"text\")", 0, "constructor(text", "text", 0),
        ("Config(ready", 0, "constructor(val count", "ready", 1),
        ("JavaBox(42)", 1, "JavaBox(int value", "value", 0),
        ("JavaBox(1, 2)", 1, "JavaBox(int...", "values", 0),
        ("Plain(5)", 0, "Plain(val key", "key", 0),
    ];
    let position = |source: &str, needle: &str, advance: usize| {
        let offset = source.find(needle).expect("source marker") + advance;
        let before = &source[..offset];
        json!({
            "line": before.bytes().filter(|&b| b == b'\n').count(),
            "character": before.rsplit('\n').next().expect("line").len()
        })
    };
    let at = |file: usize, position: Value| json!({"textDocument": {"uri": uris[file]}, "position": position});
    for (index, (call, file, declaration, parameter, active_parameter)) in
        cases.into_iter().enumerate()
    {
        let id = (index as i64) * 5 + 2;
        let call_position = position(kotlin, call, 0);
        let source = [kotlin, java][file];
        let declaration_position = position(source, declaration, 0);
        let definition = client
            .request(id, "textDocument/definition", at(0, call_position.clone()))
            .await;
        let link = &definition["result"][0];
        assert_eq!(link["targetUri"], uris[file], "{call}: {definition}");
        assert_eq!(
            link["targetSelectionRange"]["start"], declaration_position,
            "{call}: {definition}"
        );

        let mut params = at(file, declaration_position);
        params["context"] = json!({"includeDeclaration": false});
        let refs = client
            .request(id + 1, "textDocument/references", params)
            .await;
        assert_eq!(refs["result"][0]["uri"], uris[0], "{call}: {refs}");
        assert_eq!(
            refs["result"][0]["range"]["start"], call_position,
            "{call}: {refs}"
        );
        assert_eq!(
            refs["result"].as_array().expect("references").len(),
            1,
            "{call}: {refs}"
        );

        let highlights = client
            .request(
                id + 2,
                "textDocument/documentHighlight",
                at(0, call_position.clone()),
            )
            .await;
        let ranges = highlights["result"].as_array().expect("highlights");
        assert!(
            ranges.iter().any(|h| h["range"]["start"] == call_position),
            "{call}: {highlights}"
        );
        assert_eq!(
            ranges.len(),
            if file == 0 { 2 } else { 1 },
            "{call}: {highlights}"
        );

        let help = client
            .request(
                id + 3,
                "textDocument/signatureHelp",
                at(0, position(kotlin, call, call.find('(').expect("call") + 1)),
            )
            .await;
        let result = &help["result"];
        let active = result["activeSignature"]
            .as_u64()
            .expect("active signature") as usize;
        let signature = &result["signatures"][active];
        let label = signature["label"].as_str().expect("signature label");
        assert!(label.contains(&format!("{parameter}:")), "{call}: {help}");
        assert_eq!(
            result["activeParameter"], active_parameter,
            "{call}: {help}"
        );
        assert!(signature.get("activeParameter").is_none(), "{call}: {help}");
    }

    let prepared = client
        .request(
            32,
            "textDocument/prepareCallHierarchy",
            at(0, position(kotlin, "Box(1)", 0)),
        )
        .await;
    let item = &prepared["result"][0];
    assert_eq!(item["name"], "Box", "{prepared}");
    let callers = client
        .request(33, "callHierarchy/incomingCalls", json!({"item": item}))
        .await;
    assert_eq!(callers["result"][0]["from"]["name"], "primary", "{callers}");
    assert_eq!(
        callers["result"].as_array().expect("callers").len(),
        1,
        "{callers}"
    );

    let mut params = at(0, position(kotlin, "Box(1)", 0));
    params["newName"] = json!("Crate");
    let renamed = client.request(34, "textDocument/rename", params).await;
    let edits = renamed["result"]["changes"][&uris[0]]
        .as_array()
        .expect("rename edits");
    assert_eq!(edits.len(), 3, "{renamed}");
    for spelling in ["Box constructor", "Box(1)", "Box(\"text\")"] {
        let expected = position(kotlin, spelling, 0);
        assert!(
            edits
                .iter()
                .any(|edit| { edit["range"]["start"] == expected && edit["newText"] == "Crate" }),
            "{spelling}: {renamed}"
        );
    }
}

#[tokio::test]
async fn implicit_kotlin_constructions_and_primary_name_boundaries() {
    let kotlin = "package p
class Bare
class BareBody { fun n() = 1 }
class BareGen<T>
class Holder { class Nested }
class Plain(val key: Int)
fun bare() = Bare()
fun body() = BareBody()
fun generic() = BareGen<String>()
fun nested() = Holder.Nested()
fun plain() = Plain(5)
";
    let (mut client, _workspace, uris) = session_on(
        &[("p/Calls.kt", kotlin)],
        json!({"textDocument": {"definition": {"linkSupport": true}}}),
    )
    .await;
    let uri = &uris[0];
    let position = |needle: &str, advance: usize| {
        let before = &kotlin[..kotlin.find(needle).expect("source marker") + advance];
        json!({"line": before.bytes().filter(|&b| b == b'\n').count(),
               "character": before.rsplit('\n').next().expect("line").len()})
    };
    let at = |pos: Value| json!({"textDocument": {"uri": uri}, "position": pos});
    let cases = [
        ("Bare()", "class Bare\n", "Bare"),
        ("BareBody()", "class BareBody", "BareBody"),
        ("BareGen<String>()", "class BareGen", "BareGen"),
        ("Nested()", "class Nested", "Nested"),
    ];
    for (i, (call, declaration, name)) in cases.into_iter().enumerate() {
        let id = (i as i64) * 5 + 2;
        let pos = position(call, 0);
        let declared = position(declaration, "class ".len());
        let defined = client
            .request(id, "textDocument/definition", at(pos.clone()))
            .await;
        assert_eq!(
            defined["result"][0]["targetSelectionRange"]["start"], declared,
            "{defined}"
        );
        let hovered = client
            .request(id + 1, "textDocument/hover", at(pos.clone()))
            .await;
        assert!(
            hovered["result"]["contents"]["value"]
                .as_str()
                .is_some_and(|s| s.contains(name)),
            "{hovered}"
        );
        let signature = client
            .request(
                id + 2,
                "textDocument/signatureHelp",
                at(position(call, call.len() - 1)),
            )
            .await;
        assert_eq!(
            signature["result"]["signatures"][0]["label"],
            format!("{name}()"),
            "{signature}"
        );
        let mut params = at(declared.clone());
        params["context"] = json!({"includeDeclaration": true});
        let refs = client
            .request(id + 3, "textDocument/references", params)
            .await;
        assert_eq!(
            refs["result"].as_array().expect("references").len(),
            2,
            "{refs}"
        );
        assert!(
            refs["result"]
                .as_array()
                .expect("references")
                .iter()
                .any(|r| r["range"]["start"] == pos),
            "{refs}"
        );
        let highlights = client
            .request(id + 4, "textDocument/documentHighlight", at(pos))
            .await;
        assert_eq!(
            highlights["result"].as_array().expect("highlights").len(),
            2,
            "{highlights}"
        );
    }
    let class_end = position("class Plain", "class Plain".len());
    let hierarchy = client
        .request(
            22,
            "textDocument/prepareTypeHierarchy",
            at(class_end.clone()),
        )
        .await;
    assert_eq!(hierarchy["result"][0]["name"], "Plain", "{hierarchy}");
    let prepared = client
        .request(23, "textDocument/prepareRename", at(class_end))
        .await;
    assert_eq!(
        prepared["result"]["range"]["start"],
        position("class Plain", "class ".len()),
        "{prepared}"
    );
    let hovered = client
        .request(24, "textDocument/hover", at(position("Plain(5)", 0)))
        .await;
    assert!(
        hovered["result"]["contents"]["value"]
            .as_str()
            .is_some_and(|s| s.contains("Plain(val key: Int)")),
        "{hovered}"
    );
    let mut params = at(position("Bare()", 0));
    params["newName"] = json!("Renamed");
    let renamed = client.request(25, "textDocument/rename", params).await;
    let edits = renamed["result"]["changes"][uri]
        .as_array()
        .expect("rename edits");
    assert_eq!(edits.len(), 2, "{renamed}");
    assert!(
        edits
            .iter()
            .any(|e| e["range"]["start"] == position("Bare()", 0)),
        "{renamed}"
    );
}
