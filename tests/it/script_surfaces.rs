// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's answers beside those of the editor and the command line, and
//! its cancellation, on the real MCP server.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::lsp_process::{Server, file_uri};
use crate::script_cli::{eval, run, stderr, vlie, write};

const JAVA: &str = "package p;

public class Shape {
    public int side;
    public int area(int by) { return side * by; }
    int twice() { return area(2) + this.area(side); }
}
";
const KOTLIN: &str = "package q

import p.Shape

class Square : Shape() { override fun area(by: Int) = by }
fun measure(shape: Shape) = shape.area(shape.side)
";

fn shapes() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "src/p/Shape.java", JAVA);
    write(root.path(), "src/q/use.kt", KOTLIN);
    root
}

/// A `vlie mcp` that is asked one thing at a time.
struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Mcp {
    fn start(config: &Path, root: &Path) -> Mcp {
        let mut child = vlie(config)
            .args(["mcp", "--root"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Mcp {
            child,
            stdin,
            stdout,
        }
    }

    fn send(&mut self, id: Option<u64>, (method, mut params): (&str, Value)) {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientCapabilities":{},
        });
        let mut message = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            message["id"] = json!(id);
        }
        writeln!(self.stdin, "{message}").unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn finish(mut self) {
        drop(self.stdin);
        assert!(self.child.wait().unwrap().success());
    }
}

/// REQ-0746: the diagnostics a result holds come as the objects `vlie check
/// --format json` prints, fixes included, each beside the line the text
/// format prints, and the result's own text stays what `vlie eval` prints.
#[test]
fn mcp_returns_the_diagnostics_of_a_result_as_the_command_line_prints_them() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    write(
        root.path(),
        "src/p/Bad.java",
        "package p;\n\nimport java.util.List;\n\nclass Bad {\n    int one = \"\";\n    void f() { missing(); }\n}\n",
    );
    let check = |format: &str| {
        let output = run(config.path(), root.path(), &["check", "--format", format]);
        String::from_utf8(output.stdout).unwrap()
    };
    let objects: Vec<Value> = check("json")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let has_fix = |d: &Value| d["fixes"].as_array().is_some_and(|fixes| !fixes.is_empty());
    assert!(objects.iter().any(has_fix), "{objects:?}");
    let printed = check("text");
    let lines: Vec<&str> = printed.lines().take(objects.len()).collect();

    let code = "{'found': workspace.diagnostics().items}";
    let mut mcp = Mcp::start(config.path(), root.path());
    mcp.send(Some(1), eval(json!({"script":code})));
    let reply = mcp.receive();
    mcp.finish();
    let result = &reply["result"];
    assert_eq!(result["isError"], false, "{reply}");
    assert_eq!(result["structuredContent"]["diagnostics"], json!(objects));
    let texts: Vec<&str> = result["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["text"].as_str().unwrap())
        .collect();
    let evaluated = run(config.path(), root.path(), &["eval", code]);
    assert_eq!(
        texts[0].as_bytes(),
        evaluated.stdout,
        "{}",
        stderr(&evaluated)
    );
    assert_eq!(texts[1..], lines);
}

/// REQ-0749, REQ-0788: a cancelled call gets no reply, and the server
/// answers the next one long before the cancelled script could have ended.
/// The first request arrives while the workspace loads and the second while
/// the script analyzes it, over and over.
#[test]
fn a_cancelled_call_ends_and_the_server_answers_the_next() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    write(
        root.path(),
        ".vlie.toml",
        "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
    );
    let mut mcp = Mcp::start(config.path(), root.path());
    let started = Instant::now();
    mcp.send(Some(1), eval(json!({"script":"workspace.files().total"})));
    assert_eq!(mcp.receive()["result"]["content"][0]["text"], "2\n");
    let one_call = started.elapsed();

    let endless = "def run():
    for _ in range(1000000000):
        workspace.diagnostics()
        workspace.find('p.Shape#area').items[0].refs()
run()";
    for (id, delay) in [(2, Duration::ZERO), (4, one_call * 2)] {
        mcp.send(Some(id), eval(json!({"script":endless})));
        std::thread::sleep(delay);
        let cancelled = Instant::now();
        mcp.send(None, ("notifications/cancelled", json!({"requestId":id})));
        mcp.send(Some(id + 1), eval(json!({"script":"40 + 2"})));
        let reply = mcp.receive();
        assert_eq!(reply["id"], id + 1, "{reply}");
        assert_eq!(reply["result"]["content"][0]["text"], "42\n");
        // Far below the script's ten minutes, and far above what a loaded
        // machine needs for one call.
        assert!(cancelled.elapsed() < Duration::from_secs(60));
    }
    mcp.finish();
}

/// REQ-0782: what a script reads of a declaration is what the editor shows
/// for the same place in the same workspace.
#[test]
fn a_script_and_the_language_server_give_the_same_references() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let root = root.path().canonicalize().unwrap();
    let uri = file_uri(&root.join("src/p/Shape.java"));

    let mut server = Server::start(&crate::vlie_command);
    server.initialize(&root, &json!(std::process::id()));
    server.send(
        &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"languageId":"java","version":1,"text":JAVA}
        }}),
    );
    let mut ask = |id: u64, method: &str, extra: Value| -> Value {
        // The server answers from what it has indexed, so ask until the
        // Kotlin file is part of it.
        for attempt in 0..600 {
            let id = id * 1000 + attempt;
            let mut params = json!({
                "textDocument":{"uri":uri}, "position":{"line":4,"character":15}
            });
            for (key, value) in extra.as_object().unwrap() {
                params[key] = value.clone();
            }
            server.send(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
            let reply = server.receive_until(|m| m["id"] == id && m.get("method").is_none());
            if reply.to_string().contains("use.kt") {
                return reply["result"].clone();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("the server never found the Kotlin file");
    };
    let shown = |locations: &Value| -> Vec<Value> {
        let base = format!("{}/", file_uri(&root));
        let mut places: Vec<(String, u64, u64)> = locations
            .as_array()
            .unwrap()
            .iter()
            .map(|location| {
                let start = &location["range"]["start"];
                (
                    location["uri"].as_str().unwrap().replace(&base, ""),
                    start["line"].as_u64().unwrap() + 1,
                    start["character"].as_u64().unwrap() + 1,
                )
            })
            .collect();
        places.sort();
        places.iter().map(|place| json!(place)).collect()
    };
    let references = ask(
        2,
        "textDocument/references",
        json!({"context":{"includeDeclaration":false}}),
    );
    let implementations = ask(3, "textDocument/implementation", json!({}));

    let read = |list: &str| -> Vec<Value> {
        let code = format!(
            "d = workspace.find('p.Shape#area').items[0]\n[(p.path, p.line, p.column) for p in {list}]"
        );
        let output = run(config.path(), &root, &["eval", &code]);
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{}", stderr(&output)))
    };
    let refs = read("[r.location for r in d.refs().items]");
    assert_eq!(refs.len(), 3, "{refs:?}");
    assert_eq!(refs, shown(&references));
    assert_eq!(
        read("[i.location for i in d.impls().items if i.location.path != 'src/p/Shape.java']"),
        shown(&implementations)
            .into_iter()
            .filter(|place| place[0] != "src/p/Shape.java")
            .collect::<Vec<_>>()
    );
}
