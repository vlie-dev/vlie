// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The page that connects a coding agent by hand, held against the binary:
//! every configuration block on it starts a server.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::Stdio;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use serde_json::{Value, json};

const PAGE: &str = include_str!("../../../../../skills/README.md");

/// The language and text of each fenced block.
fn fenced_blocks(page: &str) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    let mut open: Option<(String, String)> = None;
    for event in Parser::new(page) {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language))) => {
                open = Some((language.into_string(), String::new()));
            }
            Event::Text(text) => {
                if let Some((_, source)) = &mut open {
                    source.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => blocks.extend(open.take()),
            _ => {}
        }
    }
    blocks
}

/// The server entry of a configuration block; `None` for a shell block.
fn server_entry(language: &str, source: &str) -> Option<Value> {
    let document: Value = match language {
        "sh" => return None,
        "json" => serde_json::from_str(source).unwrap(),
        other => panic!("unchecked `{other}` block:\n{source}"),
    };
    // Each agent names its table of servers its own way, and one takes the
    // command and its arguments as one list.
    let tables = ["mcpServers", "context_servers", "mcp"];
    let servers = tables.iter().find_map(|table| document.get(table));
    let mut entry = match servers {
        Some(servers) => servers["vlie"].clone(),
        None => document,
    };
    if let Some(words) = entry["command"].as_array() {
        let (command, args) = words.split_first().unwrap();
        (entry["command"], entry["args"]) = (command.clone(), json!(args));
    }
    Some(entry)
}

/// Starts the server `entry` names, as its client would in `project`, and
/// returns the answers to `initialize`, `tools/list` and the page's first
/// question.
fn talk(entry: &Value) -> Vec<Value> {
    let keys = entry.as_object().unwrap().keys();
    for key in keys {
        assert!(["type", "command", "args"].contains(&key.as_str()), "{key}");
    }
    assert!(
        entry
            .get("type")
            .is_none_or(|kind| kind == "stdio" || kind == "local")
    );
    assert_eq!(entry["command"], "vlie", "{entry}");

    let project = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let folder = project.path().to_str().unwrap();
    let args: Vec<String> = entry["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap().replace("${workspaceFolder}", folder))
        .collect();
    // An entry that names its root works from any directory.
    let start = if args.iter().any(|arg| arg == "--root") {
        elsewhere.path()
    } else {
        project.path()
    };
    let mut child = crate::vlie_command()
        .args(args)
        .current_dir(start)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut send = |message: Value| writeln!(stdin, "{message}").unwrap();
    let mut receive = || {
        let mut line = String::new();
        assert!(stdout.read_line(&mut line).unwrap() > 0, "server exited");
        serde_json::from_str::<Value>(&line).unwrap()
    };

    send(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},
            "clientInfo":{"name":"page","version":"1"},
        }}),
    );
    let mut answers = vec![receive()];
    send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    answers.push(receive());
    send(json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
        "params":{"name":"vlie_eval","arguments":{"script":"api()"}}}));
    answers.push(receive());

    drop(stdin);
    assert!(child.wait().unwrap().success());
    answers
}

#[test]
fn every_configuration_on_the_agent_page_starts_the_server() {
    let entries: Vec<Value> = fenced_blocks(PAGE)
        .iter()
        .filter_map(|(language, source)| server_entry(language, source))
        .collect();
    // The generic entry, then one for each of the three agents.
    assert_eq!(entries.len(), 4);

    for entry in &entries {
        let answers = talk(entry);
        assert_eq!(answers[0]["result"]["serverInfo"]["name"], "vlie");
        assert_eq!(answers[1]["result"]["tools"][0]["name"], "vlie_eval");

        // The page tells the reader which areas the first answer lists.
        let text = answers[2]["result"]["content"][0]["text"].as_str().unwrap();
        let api: Value = serde_json::from_str(text).unwrap();
        for area in api["areas"].as_object().unwrap().keys() {
            assert!(PAGE.contains(&format!("`{area}`")), "page omits {area}");
        }
    }
}
