// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn modern_wire_envelopes_correlate_valid_ids_and_reject_invalid_messages() {
    let mut messages = Vec::new();
    let ids = [
        json!(""),
        json!("0"),
        json!(0),
        json!(-1),
        json!(i64::MIN),
        json!(u64::MAX),
    ];
    for id in &ids {
        let mut frame = request(0, "server/discover", json!({}), MODERN);
        frame["id"] = id.clone();
        frame["futureField"] = json!({"value":null});
        frame["params"]["futureParam"] = json!([1, "two", false]);
        frame["params"]["_meta"]["com.example/opaque"] = json!({"nested":[null,true]});
        frame["params"]["_meta"]["traceparent"] =
            json!("00-0af7651916cd43dd8448eb211c80319c-00f067aa0ba902b7-01");
        messages.push(frame);
    }
    let correlated_errors = [
        (
            json!({"jsonrpc":"1.0","id":"version","method":"tools/list"}),
            "version",
            -32600,
        ),
        (
            json!({"id":"missing-version","method":"tools/list"}),
            "missing-version",
            -32600,
        ),
        (
            json!({"jsonrpc":"2.0","id":"method-type","method":false}),
            "method-type",
            -32600,
        ),
        (
            json!({"jsonrpc":"2.0","id":"response","result":{"resultType":"complete"}}),
            "response",
            -32600,
        ),
        (
            json!({"jsonrpc":"2.0","id":"params-type","method":"tools/list","params":null}),
            "params-type",
            -32602,
        ),
    ];
    messages.extend(correlated_errors.iter().map(|(frame, _, _)| frame.clone()));
    let mut unknown = request(11, "unknown/method", json!({}), MODERN);
    unknown["id"] = json!("unknown");
    messages.push(unknown);
    let mut version = request(12, "server/discover", json!({}), "2099-12-31");
    version["id"] = json!("unsupported");
    messages.push(version);
    let mut resource = request(
        13,
        "resources/read",
        json!({"uri":"vlie://missing"}),
        MODERN,
    );
    resource["id"] = json!("resource");
    messages.push(resource);
    // Unknown or malformed notifications cannot produce responses.
    messages.push(json!({"jsonrpc":"2.0","method":"notifications/example","params":{}}));
    messages.push(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":[]}));
    let invalid_ids = [
        json!(null),
        json!(false),
        json!(1.5),
        json!(1.0),
        json!([]),
        json!({}),
    ];
    for id in &invalid_ids {
        let mut frame = request(0, "tools/list", json!({}), MODERN);
        frame["id"] = id.clone();
        messages.push(frame);
    }
    messages.extend([
        json!(null),
        json!(true),
        json!(17),
        json!("not a request"),
        json!([]),
        json!([request(1, "tools/list", json!({}), MODERN)]),
    ]);
    let mut input = frames(&messages);
    input.extend_from_slice(b"{bad json\n\xff\n");
    let expected = ids.len() + correlated_errors.len() + 3 + invalid_ids.len() + 6 + 2;
    let output = exchange(&Fixture::default(), input, expected);
    for (response, id) in output.iter().zip(&ids) {
        assert_eq!(&response["id"], id);
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["result"]["resultType"], "complete");
        assert!(response.get("error").is_none());
    }
    for ((_, id, code), response) in correlated_errors.iter().zip(output.iter().skip(ids.len())) {
        assert_eq!(response["id"], *id, "{response}");
        assert_eq!(response["error"]["code"], *code, "{response}");
    }
    let error = |id: &str| output.iter().find(|frame| frame["id"] == id).unwrap();
    assert_eq!(error("unknown")["error"]["code"], -32601);
    assert_eq!(
        error("unsupported")["error"],
        json!({"code":-32022,"message":"Unsupported protocol version","data":{"supported":[MODERN, LEGACY],"requested":"2099-12-31"}})
    );
    assert_eq!(
        error("resource")["error"],
        json!({"code":-32602,"message":"Resource not found","data":{"uri":"vlie://missing"}})
    );
    for response in &output[ids.len()..] {
        assert_eq!(response["jsonrpc"], "2.0", "{response}");
        assert!(response.get("result").is_none(), "{response}");
        assert!(response["error"]["code"].is_i64());
        assert!(
            response["error"]["message"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
    }
    let uncorrelated: Vec<_> = output
        .iter()
        .filter(|frame| frame.get("id").is_none())
        .collect();
    assert_eq!(uncorrelated.len(), invalid_ids.len() + 8);
    for frame in &uncorrelated[..invalid_ids.len() + 6] {
        assert_eq!(frame["error"]["code"], -32600, "{frame}");
    }
    for frame in &uncorrelated[invalid_ids.len() + 6..] {
        assert_eq!(frame["error"]["code"], -32700, "{frame}");
    }
}

#[test]
fn every_modern_method_requires_its_own_metadata_envelope() {
    let mut messages = Vec::new();
    let mut id = 1u32;
    for (method, arguments) in [
        ("server/discover", json!({})),
        ("tools/list", json!({})),
        ("tools/call", params(json!({"script":"never run"}))),
        ("resources/list", json!({})),
        ("resources/templates/list", json!({})),
        ("resources/read", json!({"uri":"vlie://api"})),
        ("subscriptions/listen", json!({"notifications":{}})),
    ] {
        for meta in [
            None,
            Some(json!(null)),
            Some(json!([])),
            Some(json!({})),
            Some(json!({"io.modelcontextprotocol/protocolVersion":MODERN})),
            Some(json!({"io.modelcontextprotocol/clientCapabilities":{}})),
            Some(
                json!({"io.modelcontextprotocol/protocolVersion":true,"io.modelcontextprotocol/clientCapabilities":{}}),
            ),
            Some(
                json!({"io.modelcontextprotocol/protocolVersion":MODERN,"io.modelcontextprotocol/clientCapabilities":[]}),
            ),
        ] {
            let mut frame = request(id, method, arguments.clone(), MODERN);
            let params = frame["params"].as_object_mut().unwrap();
            if let Some(meta) = meta {
                params.insert("_meta".into(), meta);
            } else {
                params.remove("_meta");
            }
            messages.push(frame);
            id += 1;
        }
    }
    messages.push(request(id, "server/discover", json!({}), MODERN));
    let output = exchange(&Fixture::default(), frames(&messages), messages.len());
    for id in 1..id {
        let response = reply(&output, id);
        assert_eq!(
            response["error"]["code"], -32602,
            "request {id}: {response}"
        );
        assert!(response.get("result").is_none());
    }
    assert_eq!(
        reply(&output, id)["result"]["supportedVersions"],
        json!([MODERN, LEGACY])
    );
}

#[test]
fn modern_requests_validate_optional_metadata_before_dispatch() {
    const INFO: &str = "io.modelcontextprotocol/clientInfo";
    const LEVEL: &str = "io.modelcontextprotocol/logLevel";
    let mut input = Vec::new();
    for (index, (key, value)) in [
        (INFO, json!(null)),
        (INFO, json!({"name":"fixture"})),
        (INFO, json!({"name":"fixture","version":1})),
        (LEVEL, json!("verbose")),
        (LEVEL, json!(false)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut frame = request(index as u32 + 1, "tools/list", json!({}), MODERN);
        frame["params"]["_meta"][key] = value;
        input.push(frame);
    }
    let mut valid = request(6, "tools/list", json!({}), MODERN);
    valid["params"]["_meta"][INFO] = json!({"name":"fixture","version":"1"});
    valid["params"]["_meta"][LEVEL] = json!("warning");
    valid["params"]["_meta"]["com.example/opaque"] = json!({"other":true});
    input.extend([valid, request(7, "tools/list", json!({}), MODERN)]);

    let output = exchange(&Fixture::default(), frames(&input), input.len());
    for id in 1..=5 {
        assert_eq!(reply(&output, id)["error"]["code"], -32602);
    }
    for id in [6, 7] {
        assert_eq!(
            reply(&output, id)["result"]["tools"][0]["name"],
            "vlie_eval"
        );
    }
}

#[test]
fn modern_requests_validate_nested_client_metadata() {
    const INFO: &str = "io.modelcontextprotocol/clientInfo";
    const CAPS: &str = "io.modelcontextprotocol/clientCapabilities";
    let invalid = [
        (CAPS, json!({"roots":false})),
        (CAPS, json!({"roots":{"listChanged":"yes"}})),
        (CAPS, json!({"roots":{"listChanged":null}})),
        (CAPS, json!({"sampling":[]})),
        (CAPS, json!({"sampling":{"context":null}})),
        (CAPS, json!({"sampling":{"tools":true}})),
        (CAPS, json!({"elicitation":{"form":1}})),
        (CAPS, json!({"elicitation":{"url":[]}})),
        (CAPS, json!({"experimental":{"demo":true}})),
        (CAPS, json!({"extensions":{"com.example/demo":false}})),
        (CAPS, json!({"extensions":{"demo":{}}})),
        (CAPS, json!({"extensions":{"com.-example/demo":{}}})),
        (CAPS, json!({"extensions":{"com.example/demo/extra":{}}})),
        (INFO, json!({"name":"fixture","version":"1","title":1})),
        (
            INFO,
            json!({"name":"fixture","version":"1","description":null}),
        ),
        (
            INFO,
            json!({"name":"fixture","version":"1","websiteUrl":false}),
        ),
        (INFO, json!({"name":"fixture","version":"1","icons":[{}]})),
        (
            INFO,
            json!({"name":"fixture","version":"1","icons":[{"src":"https://example.com/icon.png","sizes":[32]}]}),
        ),
        (
            INFO,
            json!({"name":"fixture","version":"1","icons":[{"src":"https://example.com/icon.png","mimeType":1}]}),
        ),
        (
            INFO,
            json!({"name":"fixture","version":"1","icons":[{"src":"https://example.com/icon.png","theme":"auto"}]}),
        ),
    ];
    let count = invalid.len() as u32;
    let mut input: Vec<_> = invalid
        .into_iter()
        .enumerate()
        .map(|(index, (key, value))| {
            let mut frame = request(index as u32 + 1, "tools/list", json!({}), MODERN);
            frame["params"]["_meta"][key] = value;
            frame
        })
        .collect();
    let mut valid = request(count + 1, "tools/list", json!({}), MODERN);
    valid["params"]["_meta"][CAPS] = json!({
        "roots":{"listChanged":true,"future":42}, "sampling":{"context":{},"tools":{},"future":true},
        "elicitation":{"form":{},"url":{}}, "experimental":{"demo":{}},
        "extensions":{"com.example/demo-feature_1.v2":{}}, "future":37
    });
    valid["params"]["_meta"][INFO] = json!({
        "name":"fixture", "version":"1", "title":"Fixture", "description":"Example",
        "websiteUrl":"https://example.com/", "future":true,
        "icons":[{"src":"https://example.com/icon.png","mimeType":"image/png","sizes":["32x32"],"theme":"dark"}]
    });
    input.push(valid);
    let output = exchange(&Fixture::default(), frames(&input), input.len());
    for id in 1..=count {
        assert_eq!(reply(&output, id)["error"]["code"], -32602, "request {id}");
    }
    assert_eq!(
        reply(&output, count + 1)["result"]["tools"][0]["name"],
        "vlie_eval"
    );
}

#[test]
fn modern_request_continuation_fields_are_validated_without_reusing_state() {
    let mut input = Vec::new();
    let mut id = 1;
    for (method, base) in [
        ("resources/read", json!({"uri":"vlie://api"})),
        ("tools/call", params(json!({"script":"never run"}))),
    ] {
        for (field, invalid) in [("inputResponses", json!([])), ("requestState", json!(123))] {
            let mut args = base.clone();
            args[field] = invalid;
            input.push(request(id, method, args, MODERN));
            id += 1;
        }
        // An unknown response is ignored; Vlie has not requested any input.
        // A state token cannot select an earlier call, because Vlie never issues one.
        let mut args = base;
        args["inputResponses"] = json!({"unknown":{"arbitrary":"data"}});
        args["requestState"] = json!("client-supplied state");
        input.push(request(id, method, args, MODERN));
        id += 1;
    }
    let output = exchange(&Fixture::default(), frames(&input), input.len());
    for id in [1, 2, 4, 5] {
        assert_eq!(reply(&output, id)["error"]["code"], -32602, "request {id}");
    }
    for id in [3, 6] {
        let result = &reply(&output, id)["result"];
        assert_eq!(result["resultType"], "complete");
        assert!(result.get("requestState").is_none());
        assert!(result.get("inputRequests").is_none());
    }
}

#[test]
fn modern_lists_finish_without_cursor_and_reject_unissued_cursors() {
    let mut input = Vec::new();
    let mut lists = Vec::new();
    let mut invalid = Vec::new();
    let mut id = 1;
    for (method, key) in [
        ("tools/list", "tools"),
        ("resources/list", "resources"),
        ("resources/templates/list", "resourceTemplates"),
    ] {
        input.push(request(id, method, json!({}), MODERN));
        lists.push((id, key));
        id += 1;
        for cursor in [
            json!("unissued"),
            json!(""),
            json!(null),
            json!(3),
            json!([]),
            json!({}),
        ] {
            input.push(request(id, method, json!({"cursor":cursor}), MODERN));
            invalid.push(id);
            id += 1;
        }
    }
    let output = exchange(&Fixture::default(), frames(&input), input.len());
    for (id, key) in lists {
        let result = &reply(&output, id)["result"];
        assert!(result[key].is_array(), "{result}");
        assert!(result.get("nextCursor").is_none(), "{result}");
    }
    for id in invalid {
        assert_eq!(
            reply(&output, id)["error"]["code"],
            -32602,
            "{}",
            reply(&output, id)
        );
    }
}

#[test]
fn modern_discovery_does_not_offer_unimplemented_methods() {
    let methods = [
        ("prompts/list", json!({})),
        ("prompts/get", json!({"name":"example"})),
        (
            "completion/complete",
            json!({"ref":{"type":"ref/prompt","name":"example"},"argument":{"name":"x","value":""}}),
        ),
        ("resources/subscribe", json!({"uri":"vlie://api"})),
        ("resources/unsubscribe", json!({"uri":"vlie://api"})),
        ("ping", json!({})),
        ("logging/setLevel", json!({"level":"info"})),
        ("initialize", json!({})),
        ("roots/list", json!({})),
        (
            "sampling/createMessage",
            json!({"messages":[],"maxTokens":1}),
        ),
        (
            "elicitation/create",
            json!({"message":"example","requestedSchema":{"type":"object","properties":{}}}),
        ),
        ("tasks/list", json!({})),
    ];
    let mut input = vec![request(1, "server/discover", json!({}), MODERN)];
    input.extend(
        methods
            .into_iter()
            .enumerate()
            .map(|(index, (method, params))| request(index as u32 + 2, method, params, MODERN)),
    );
    let output = exchange(&Fixture::default(), frames(&input), input.len());
    assert_eq!(
        reply(&output, 1)["result"]["capabilities"],
        json!({"tools":{},"resources":{"listChanged":true}})
    );
    for id in 2..=input.len() as u32 {
        assert_eq!(reply(&output, id)["error"]["code"], -32601, "{id}");
    }
}

#[test]
fn modern_metadata_without_version_does_not_inherit_legacy_state() {
    let mut input = startup(LEGACY);
    let mut incomplete = request(2, "tools/list", json!({}), MODERN);
    incomplete["params"]["_meta"]
        .as_object_mut()
        .unwrap()
        .remove("io.modelcontextprotocol/protocolVersion");
    input.extend([
        incomplete,
        request(3, "tools/list", json!({}), LEGACY),
        request(4, "tools/list", json!({}), MODERN),
    ]);
    let output = exchange(&Fixture::default(), frames(&input), 4);
    assert_eq!(reply(&output, 2)["error"]["code"], -32602);
    assert_eq!(reply(&output, 3)["result"]["tools"][0]["name"], "vlie_eval");
    assert!(reply(&output, 3)["result"].get("resultType").is_none());
    assert_eq!(reply(&output, 4)["result"]["resultType"], "complete");
}

#[test]
fn explicit_legacy_version_cannot_carry_modern_metadata() {
    const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
    let mut input = startup(LEGACY);
    for (index, (key, value)) in [
        (
            "io.modelcontextprotocol/clientCapabilities",
            json!({"roots":{}}),
        ),
        ("io.modelcontextprotocol/clientInfo", json!(false)),
        ("io.modelcontextprotocol/logLevel", json!("info")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut frame = request(index as u32 + 2, "tools/list", json!({}), LEGACY);
        frame["params"]["_meta"][VERSION] = json!(LEGACY);
        frame["params"]["_meta"][key] = value;
        input.push(frame);
    }
    let mut legacy = request(5, "tools/list", json!({}), LEGACY);
    legacy["params"]["_meta"][VERSION] = json!(LEGACY);
    input.extend([legacy, request(6, "tools/list", json!({}), MODERN)]);
    let output = exchange(&Fixture::default(), frames(&input), 6);
    for id in 2..=4 {
        assert_eq!(reply(&output, id)["error"]["code"], -32602, "request {id}");
    }
    assert_eq!(reply(&output, 5)["result"]["tools"][0]["name"], "vlie_eval");
    assert_eq!(reply(&output, 6)["result"]["resultType"], "complete");
}

/// The `disk` argument is off unless given, and is a boolean.
#[test]
fn the_disk_argument_defaults_to_false_and_is_a_boolean() {
    let call = |id, arguments| request(id, "tools/call", params(arguments), MODERN);
    let input = [
        call(1, json!({"script":"disk"})),
        call(2, json!({"script":"disk","disk":true})),
        call(3, json!({"script":"disk","disk":"true"})),
    ];
    let output = exchange(&Fixture::default(), frames(&input), 3);
    let text = |id| reply(&output, id)["result"]["content"][0]["text"].clone();
    assert_eq!(text(1), "false");
    assert_eq!(text(2), "true");
    assert_eq!(reply(&output, 3)["result"]["isError"], true);
    assert_eq!(text(3), "disk must be a boolean");
}
