// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn bounded_results_keep_diagnostic_objects_and_text_in_sync() {
    let input = [
        request(
            1,
            "tools/call",
            params(json!({"script":"diagnostics"})),
            MODERN,
        ),
        request(
            2,
            "tools/call",
            params(json!({"script":"diagnostics","max_output_bytes":512})),
            MODERN,
        ),
        request(
            3,
            "tools/call",
            params(json!({"script":"diagnostics","max_output_bytes":256})),
            MODERN,
        ),
    ];
    let output = exchange(&Fixture::default(), frames(&input), 3);
    let full = &reply(&output, 1)["result"];
    let blocks = full["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 4);
    let structured_text: Value = serde_json::from_str(blocks[3]["text"].as_str().unwrap()).unwrap();
    assert_eq!(structured_text, full["structuredContent"]);
    assert_eq!(
        full["structuredContent"]["diagnostics"][0]["file"],
        "A.java"
    );
    assert_eq!(
        full["content"][0]["text"],
        "A.java:1:1: error[J06004]: small"
    );
    let limited = &reply(&output, 2)["result"];
    assert!(limited.to_string().len() <= 512);
    assert_eq!(
        limited["structuredContent"]["diagnostics"],
        json!([full["structuredContent"]["diagnostics"][0]])
    );
    assert_eq!(limited["content"], json!([full["content"][0]]));
    assert_eq!(limited["truncated"], true);
    assert_eq!(
        limited["summary"],
        json!({"omittedResults":2,"omittedFiles":1})
    );
    let smallest = &reply(&output, 3)["result"];
    assert!(smallest.to_string().len() <= 256);
    assert_eq!(
        smallest["summary"],
        json!({"omittedResults":3,"omittedFiles":2})
    );
}

#[test]
fn modern_success_responses_include_server_identity_within_the_result_bound() {
    let input = [
        request(1, "server/discover", json!({}), MODERN),
        request(2, "tools/list", json!({}), MODERN),
        request(3, "resources/list", json!({}), MODERN),
        request(4, "resources/templates/list", json!({}), MODERN),
        request(5, "resources/read", json!({"uri":"vlie://api"}), MODERN),
        request(
            6,
            "tools/call",
            params(json!({"script":"printing","max_output_bytes":256})),
            MODERN,
        ),
        request(
            7,
            "tools/call",
            params(json!({"script":true,"max_output_bytes":256})),
            MODERN,
        ),
        request(
            8,
            "tools/call",
            params(json!({"script":"large-error","max_output_bytes":256})),
            MODERN,
        ),
    ];
    let output = exchange(&Fixture::default(), frames(&input), input.len());
    for id in 1..=7 {
        let result = &reply(&output, id)["result"];
        assert_eq!(
            result["_meta"]["io.modelcontextprotocol/serverInfo"],
            json!({"name":"vlie","version":"1.2.3"}),
            "request {id}: {result}"
        );
        assert_eq!(result["resultType"], "complete");
        if id >= 6 {
            assert!(result.to_string().len() <= 256, "{result}");
        }
    }
    let bounded = &reply(&output, 8)["result"];
    assert!(bounded.to_string().len() <= 256, "{bounded}");
    assert_eq!(bounded["isError"], true);
    assert!(
        bounded.get("_meta").is_none(),
        "the advisory identity must not displace a fitting error: {bounded}"
    );
    assert_eq!(reply(&output, 6)["result"]["content"][0]["text"], "7");
}

#[test]
fn modern_script_print_is_never_an_mcp_logging_message() {
    let host = Fixture::default();
    let ((), result) = session(&host, |send, replies| {
        let mut call = request(
            1,
            "tools/call",
            params(json!({"script":"private-print"})),
            MODERN,
        );
        call["params"]["_meta"]["io.modelcontextprotocol/logLevel"] = json!("info");
        send.send(frames(&[call])).unwrap();
        let response = receive(&replies);
        assert_eq!(response["id"], 1, "{response}");
        assert!(response.get("method").is_none());
        assert!(!response.to_string().contains("fixture-secret"));
        assert!(!response.to_string().contains("fixture@example.invalid"));
        send.send(frames(&[request(2, "server/discover", json!({}), MODERN)]))
            .unwrap();
        let discovery = receive(&replies);
        assert!(discovery["result"]["capabilities"].get("logging").is_none());
    });
    result.unwrap();
    assert_eq!(
        host.printed.lock().as_slice(),
        ["password=fixture-secret; email=fixture@example.invalid\n"]
    );
}

#[test]
fn modern_offered_results_carry_the_published_payload_shapes() {
    let schema = json!({"type":"object","properties":{"n":{"type":"integer"}}});
    let host = Fixture {
        scripts: parking_lot::Mutex::new(vec![PackagedScript {
            name: "count".into(),
            description: "Counts files.".into(),
            arguments: schema.clone(),
        }]),
        ..Fixture::default()
    };
    let input = [
        request(1, "server/discover", json!({}), MODERN),
        request(2, "tools/list", json!({}), MODERN),
        request(3, "resources/list", json!({}), MODERN),
        request(4, "resources/templates/list", json!({}), MODERN),
        request(5, "resources/read", json!({"uri":"vlie://api"}), MODERN),
        request(
            6,
            "resources/read",
            json!({"uri":"vlie://scripts/count"}),
            MODERN,
        ),
        request(
            7,
            "tools/call",
            params(json!({"script":"printing"})),
            MODERN,
        ),
    ];
    let output = exchange(&host, frames(&input), input.len());
    let identity = json!({"io.modelcontextprotocol/serverInfo":{"name":"vlie","version":"1.2.3"}});
    for id in 1..=7 {
        let response = reply(&output, id);
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], id);
        assert!(response.get("error").is_none());
        let result = &response["result"];
        assert_eq!(result["resultType"], "complete");
        assert_eq!(result["_meta"], identity);
        if id <= 6 {
            assert_eq!(result["ttlMs"], 0);
            assert_eq!(result["cacheScope"], "private");
        }
        assert!(result.get("inputRequests").is_none());
        assert!(result.get("requestState").is_none());
    }
    let discovery = &reply(&output, 1)["result"];
    assert_eq!(discovery["supportedVersions"], json!([MODERN, LEGACY]));
    assert_eq!(
        discovery["capabilities"],
        json!({"tools":{},"resources":{"listChanged":true}})
    );
    assert!(discovery.get("instructions").is_none());
    let tools = &reply(&output, 2)["result"]["tools"];
    let [tool] = tools.as_array().unwrap().as_slice() else {
        panic!("one tool: {tools}");
    };
    assert_eq!(tool["name"], "vlie_eval");
    assert!(
        tool["description"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    assert_eq!(
        tool["annotations"],
        json!({"destructiveHint":true,"readOnlyHint":false})
    );
    for optional in ["_meta", "icons", "title", "outputSchema"] {
        assert!(tool.get(optional).is_none(), "{optional}: {tool}");
    }
    let input_schema = &tool["inputSchema"];
    assert_eq!(input_schema["type"], "object");
    assert!(input_schema.get("$schema").is_none());
    let properties = &input_schema["properties"];
    for (name, kind) in [
        ("script", "string"),
        ("name", "string"),
        ("args", "object"),
        ("no_sync", "boolean"),
        ("disk", "boolean"),
        ("base", "string"),
        ("mode", "string"),
        ("verify", "string"),
        ("allow_dirty", "boolean"),
        ("max_output_bytes", "integer"),
        ("max_steps", "integer"),
    ] {
        assert_eq!(properties[name]["type"], kind, "{name}: {properties}");
    }
    assert_eq!(properties.as_object().unwrap().len(), 11);
    assert_eq!(
        reply(&output, 3)["result"]["resources"],
        json!([
            {"uri":"vlie://api","name":"Vlie API","mimeType":"text/plain"},
            {"uri":"vlie://scripts/count","name":"count","description":"Counts files.","mimeType":"application/schema+json"}
        ])
    );
    assert_eq!(reply(&output, 4)["result"]["resourceTemplates"], json!([]));
    for id in 2..=4 {
        assert!(reply(&output, id)["result"].get("nextCursor").is_none());
    }
    assert_eq!(
        reply(&output, 5)["result"]["contents"],
        json!([{
            "uri":"vlie://api","mimeType":"text/plain","text":"fixture API\nsecond line"
        }])
    );
    assert_eq!(
        reply(&output, 6)["result"]["contents"],
        json!([{
            "uri":"vlie://scripts/count","mimeType":"application/schema+json","text":format!("{schema:#}")
        }])
    );
    let tool_result = &reply(&output, 7)["result"];
    assert_eq!(tool_result["isError"], false);
    assert_eq!(tool_result["content"][0], json!({"type":"text","text":"7"}));
    assert_eq!(tool_result["structuredContent"], json!({"diagnostics":[]}));
    let copy: Value =
        serde_json::from_str(tool_result["content"][1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(copy, tool_result["structuredContent"]);
    let mut invalid = vec![request(1, "resources/read", json!({}), MODERN)];
    for (index, uri) in [
        json!(null),
        json!(false),
        json!(12),
        json!([]),
        json!({}),
        json!("relative/path"),
        json!("https://example.com/"),
        json!("vlie://scripts/../count"),
    ]
    .into_iter()
    .enumerate()
    {
        invalid.push(request(
            index as u32 + 2,
            "resources/read",
            json!({"uri":uri}),
            MODERN,
        ));
    }
    let output = exchange(&host, frames(&invalid), invalid.len());
    for id in 1..=invalid.len() as u32 {
        let error = reply(&output, id);
        assert_eq!(error["error"]["code"], -32602, "{error}");
        assert!(error.get("result").is_none());
    }
}

#[test]
fn oversized_text_and_errors_keep_the_longest_fitting_prefix() {
    let (output, result) = session(&Fixture::default(), |send, replies| {
        let input = [
            request(
                1,
                "tools/call",
                params(json!({"script":"large-text"})),
                MODERN,
            ),
            request(
                2,
                "tools/call",
                params(json!({"script":"large-error","max_output_bytes":256})),
                MODERN,
            ),
        ];
        send.send(frames(&input)).unwrap();
        [receive(&replies), receive(&replies)]
    });
    result.unwrap();
    for (id, budget, is_error) in [(1, 262_144, false), (2, 256, true)] {
        let result = &reply(&output, id)["result"];
        assert_eq!(result["isError"], is_error);
        assert_eq!(result["truncated"], true);
        assert_eq!(
            result["summary"],
            json!({"omittedResults":1,"omittedFiles":0,"partialResults":1})
        );
        let source = large_text(is_error);
        let prefix = result["content"][0]["text"].as_str().unwrap();
        assert!(!prefix.is_empty() && prefix.len() < source.len() && source.starts_with(prefix));
        if is_error {
            assert!(prefix.starts_with("invalid Starlark"));
        }
        assert!(result.to_string().len() <= budget);
        let next = source[prefix.len()..].chars().next().unwrap();
        let mut longer = result.clone();
        longer["content"][0]["text"] = json!(format!("{prefix}{next}"));
        assert!(longer.to_string().len() > budget);
    }
}

/// REQ-0767: truncation drops diagnostics and never the record of where the
/// text of a file without any came from. An answer without room for it is an
/// error.
#[test]
fn bounded_results_keep_the_text_sources_of_clean_files() {
    let call = |id, limit: u64| {
        request(
            id,
            "tools/call",
            params(json!({"script":"sources","max_output_bytes":limit})),
            MODERN,
        )
    };
    let input = [call(1, 512), call(2, 256)];
    let output = exchange(&Fixture::default(), frames(&input), 2);
    let limited = &reply(&output, 1)["result"];
    assert!(limited.to_string().len() <= 512, "{limited}");
    assert_eq!(limited["truncated"], true, "{limited}");
    let content = limited["content"].as_array().unwrap();
    assert_eq!(content[0]["text"], "1");
    assert_eq!(content.last().unwrap()["text"], SOURCES);
    let refused = &reply(&output, 2)["result"];
    assert!(refused.to_string().len() <= 256, "{refused}");
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(
        refused["content"].as_array().unwrap().last().unwrap()["text"],
        SOURCES
    );
}
