// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Packaged scripts, their resources, and what a script prints.

use super::*;

fn script(name: &str) -> PackagedScript {
    PackagedScript {
        name: name.into(),
        description: format!("Runs {name}."),
        arguments: json!({"type":"object","properties":{"n":{"type":"integer"}}}),
    }
}

fn with_scripts(names: &[&str]) -> Fixture {
    Fixture {
        scripts: parking_lot::Mutex::new(names.iter().map(|name| script(name)).collect()),
        ..Fixture::default()
    }
}

/// A script is a resource whose content is its argument schema, and the tool
/// list stays as it is (REQ-0663, REQ-0779).
#[test]
fn a_script_is_listed_read_and_called_by_its_name() {
    for version in [MODERN, LEGACY] {
        let mut input = startup(version);
        input.extend([
            request(2, "resources/list", json!({}), version),
            request(
                3,
                "resources/read",
                json!({"uri":"vlie://scripts/count"}),
                version,
            ),
            request(
                4,
                "resources/read",
                json!({"uri":"vlie://scripts/none"}),
                version,
            ),
            request(
                5,
                "tools/call",
                params(json!({"name":"count","args":{"n":2},"no_sync":true})),
                version,
            ),
            request(
                6,
                "tools/call",
                params(json!({"name":"untrusted"})),
                version,
            ),
        ]);
        let output = exchange(&with_scripts(&["count"]), frames(&input), 6);
        let listed = &reply(&output, 2)["result"]["resources"];
        assert_eq!(listed.as_array().unwrap().len(), 2);
        assert_eq!(
            listed[1],
            json!({
                "uri":"vlie://scripts/count","name":"count","description":"Runs count.",
                "mimeType":"application/schema+json"
            })
        );
        let content = &reply(&output, 3)["result"]["contents"][0];
        assert_eq!(content["uri"], "vlie://scripts/count");
        assert_eq!(
            serde_json::from_str::<Value>(content["text"].as_str().unwrap()).unwrap(),
            script("count").arguments
        );
        assert_eq!(reply(&output, 4)["error"]["code"], -32602);
        assert_eq!(
            reply(&output, 4)["error"]["data"]["uri"],
            "vlie://scripts/none"
        );
        assert_eq!(
            reply(&output, 5)["result"]["content"][0]["text"],
            "count|{\"n\":2}|true"
        );
        let refusal = &reply(&output, 6)["error"];
        assert_eq!(refusal["code"], -32010);
        assert!(
            refusal["message"]
                .as_str()
                .unwrap()
                .contains("vlie sync --trust")
        );
    }
}

/// REQ-0790: the log is a message of its own, before the result, for a
/// client that asked for its level.
#[test]
fn printed_text_goes_to_the_log_the_client_asked_for() {
    let call = |id: u32, level: Option<&str>| {
        let mut call = request(
            id,
            "tools/call",
            params(json!({"script":"printing"})),
            MODERN,
        );
        if let Some(level) = level {
            call["params"]["_meta"]["io.modelcontextprotocol/logLevel"] = json!(level);
        }
        call
    };
    let printed = json!({
        "jsonrpc":"2.0","method":"notifications/message",
        "params":{"level":"info","logger":"script","data":"one\ntwo\n"}
    });
    let input = [
        call(1, None),
        call(2, Some("error")),
        call(3, Some("debug")),
        call(4, Some("loud")),
    ];
    let output = exchange(&Fixture::default(), frames(&input), 5);
    for id in 1..=3 {
        assert_eq!(reply(&output, id)["result"]["content"][0]["text"], "7");
    }
    assert_eq!(reply(&output, 4)["error"]["code"], -32602);
    let logs: Vec<_> = output.iter().filter(|f| f["method"].is_string()).collect();
    assert_eq!(logs, [&printed]);

    // The older revision has one level for the whole session.
    let mut input = startup(LEGACY);
    let print = |id| {
        request(
            id,
            "tools/call",
            params(json!({"script":"printing"})),
            LEGACY,
        )
    };
    input.push(print(2));
    let output = exchange(&Fixture::default(), frames(&input), 3);
    assert_eq!(output[1], printed);
    let mut input = startup(LEGACY);
    input.push(request(
        2,
        "logging/setLevel",
        json!({"level":"error"}),
        LEGACY,
    ));
    input.push(print(3));
    let output = exchange(&Fixture::default(), frames(&input), 3);
    assert_eq!(reply(&output, 3)["result"]["content"][0]["text"], "7");
}

/// A cut JSON value would read as a whole one of another meaning.
#[test]
fn a_result_that_does_not_fit_is_an_error_and_never_cut() {
    let call = |id: u32, script: &str, limit: usize| {
        let args = json!({"script":script,"max_output_bytes":limit});
        request(id, "tools/call", params(args), MODERN)
    };
    let input = [
        call(1, "large-result", 262_144),
        call(2, "large-result", 256),
        call(3, "printing", 256),
    ];
    let output = exchange(&Fixture::default(), frames(&input), 3);
    for id in [1, 2] {
        let result = &reply(&output, id)["result"];
        assert_eq!(result["isError"], true);
        assert!(
            result["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("max_output_bytes")
        );
    }
    assert_eq!(reply(&output, 3)["result"]["isError"], false);
}

/// REQ-0663: each revision's own way of telling a client.
#[test]
fn a_changed_script_set_is_announced_to_the_clients_that_listen() {
    let listen = |id: u32, notifications: Value| {
        let params = json!({"notifications":notifications});
        request(id, "subscriptions/listen", params, MODERN)
    };
    let id = "io.modelcontextprotocol/subscriptionId";
    let change = |host: &Fixture, name: &str| host.scripts.lock().push(script(name));

    let host = with_scripts(&["one"]);
    let (replies, result) = session(&host, |send, replies| {
        send.send(frames(&[
            listen(
                1,
                json!({"resourcesListChanged":true,"toolsListChanged":true}),
            ),
            listen(2, json!({"toolsListChanged":true})),
            listen(3, json!({"resourcesListChanged":true})),
            listen(4, json!({"resourcesListChanged":7})),
        ]))
        .unwrap();
        let first = receive(&replies);
        assert_eq!(first["method"], "notifications/subscriptions/acknowledged");
        assert_eq!(
            first["params"],
            json!({"_meta":{id:1},"notifications":{"resourcesListChanged":true}})
        );
        assert_eq!(receive(&replies)["params"]["notifications"], json!({}));
        assert_eq!(receive(&replies)["params"]["_meta"][id], 3);
        assert_eq!(receive(&replies)["error"]["code"], -32602);
        change(&host, "two");
        for listener in [1, 3] {
            let told = receive(&replies);
            assert_eq!(told["method"], "notifications/resources/list_changed");
            assert_eq!(told["params"]["_meta"][id], listener);
        }
        // A cancelled subscription ends without a response.
        let cancel = json!({
            "jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}
        });
        send.send(frames(&[
            cancel,
            request(5, "tools/list", json!({}), MODERN),
        ]))
        .unwrap();
        assert_eq!(receive(&replies)["id"], 5);
        change(&host, "three");
        assert_eq!(receive(&replies)["params"]["_meta"][id], 3);
        replies
    });
    result.unwrap();
    assert!(replies.try_iter().next().is_none());

    let host = with_scripts(&["one"]);
    let ((), result) = session(&host, |send, replies| {
        let mut input = startup(LEGACY);
        input.push(request(2, "ping", json!({}), LEGACY));
        send.send(frames(&input)).unwrap();
        assert_eq!(receive(&replies)["id"], 1);
        assert_eq!(receive(&replies)["id"], 2);
        change(&host, "two");
        assert_eq!(
            receive(&replies),
            json!({"jsonrpc":"2.0","method":"notifications/resources/list_changed"})
        );
    });
    result.unwrap();
}
