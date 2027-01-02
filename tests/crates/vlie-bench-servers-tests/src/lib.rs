// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public server comparison scenario, judge and session contract tests.

#[cfg(test)]
use vlie_test_support as _;

/// A `client/registerCapability` request registering `method` with
/// `options`, as a server sends one.
pub fn registration(method: &str, options: Value) -> Message {
    let now = Instant::now();
    let mut value = json!({
        "method": "client/registerCapability",
        "params": {"registrations": [{"id": "1", "method": method}]},
    });
    value["params"]["registrations"][0]["registerOptions"] = options;
    Message {
        value,
        first: now,
        last: now,
    }
}

use std::io::{BufReader, Write as _};

use serde_json::{Value, json};
use std::time::Instant;
use vlie_bench_harness::{
    facts::Facts, lsp_client::Message, outcome::Outcome, servers::Description,
};
use vlie_bench_harness_tests::{
    lsp::{frame, memory_connected, read_frame},
    minimal_description,
};
use vlie_bench_servers::servers::session::Session;

/// The project a session of a fake server works on: its files, the facts
/// about them and a description that waits for no notification.
pub struct Fixture {
    /// The project's directory.
    pub dir: tempfile::TempDir,
    /// The server's description.
    pub desc: Description,
    /// The facts about the project's files.
    pub facts: Facts,
}

impl Fixture {
    /// A project of `files`, each a name and its text, with the facts
    /// lines `facts` beside a line for each file.
    pub fn new(files: &[(&str, &str)], facts: &[Value]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut lines = Vec::new();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
            let file = json!({"k": "file", "file": name, "module": ":app",
                "compilation": "main", "lines": text.lines().count(), "chars": text.len()});
            lines.push(file.to_string());
        }
        lines.extend(facts.iter().map(Value::to_string));
        let summary = json!({"k": "summary", "project": "p", "jdk": "25",
            "files": files.len(), "compilations": 1, "errors": 0, "unresolved": 0, "max_unresolved": 0});
        lines.push(summary.to_string());
        let facts = Facts::parse(dir.path(), &lines.join("\n")).unwrap();
        let mut desc = minimal_description();
        desc.readiness.clear();
        Self { dir, desc, facts }
    }

    /// A session with a server that advertises `capabilities` and gives
    /// each request the result or the error `answer` returns for it,
    /// until it returns `None` and the server exits.
    pub fn session(
        &self,
        capabilities: Value,
        mut answer: impl FnMut(&Value) -> Option<Result<Value, Value>> + Send + 'static,
    ) -> Session<'_> {
        let (client, server_read, mut server) = memory_connected();
        let mut input = BufReader::new(server_read);
        std::thread::spawn(move || {
            while let Some(message) = read_frame(&mut input) {
                if message.get("id").is_none() {
                    continue;
                }
                let mut reply = json!({"jsonrpc": "2.0", "id": message["id"]});
                match answer(&message) {
                    Some(Ok(result)) => reply["result"] = result,
                    Some(Err(error)) => reply["error"] = error,
                    None => break,
                }
                if server.write_all(&frame(&reply)).is_err() {
                    break;
                }
            }
        });
        let project = self.dir.path().to_path_buf();
        let mut session = Session::over(client, &self.desc, &self.facts, project, "cold");
        session.capabilities = capabilities;
        session
    }

    /// A session with a server that sees every message the client sends,
    /// requests and notifications alike, and writes back the messages
    /// `respond` returns for it, so it can push notifications.
    pub fn scripted(
        &self,
        capabilities: Value,
        mut respond: impl FnMut(&Value) -> Vec<Value> + Send + 'static,
    ) -> Session<'_> {
        let (client, server_read, mut server) = memory_connected();
        let mut input = BufReader::new(server_read);
        std::thread::spawn(move || {
            while let Some(message) = read_frame(&mut input) {
                for reply in respond(&message) {
                    if server.write_all(&frame(&reply)).is_err() {
                        return;
                    }
                }
            }
        });
        let project = self.dir.path().to_path_buf();
        let mut session = Session::over(client, &self.desc, &self.facts, project, "cold");
        session.capabilities = capabilities;
        session
    }

    /// A session with a server that answers its `n`th request with what
    /// `answer` returns for `n`, and leaves it unanswered on `None`.
    pub fn unanswered(
        &self,
        answer: impl Fn(usize) -> Option<Value> + Send + 'static,
    ) -> Session<'_> {
        let (client, server_read, mut server) = memory_connected();
        let mut input = BufReader::new(server_read);
        std::thread::spawn(move || {
            let mut asked = 0;
            while let Some(message) = read_frame(&mut input) {
                if message.get("id").is_none() {
                    continue;
                }
                asked += 1;
                if let Some(result) = answer(asked) {
                    let reply = json!({"id": message["id"], "result": result});
                    server.write_all(&frame(&reply)).unwrap();
                }
            }
        });
        let project = self.dir.path().to_path_buf();
        Session::over(client, &self.desc, &self.facts, project, "cold")
    }

    /// A session with a server whose first bytes aren't LSP.
    pub fn broken_session(&self) -> Session<'_> {
        let (client, server_read, mut server) = memory_connected();
        server.write_all(b"Content-Length: many\r\n\r\n").unwrap();
        std::thread::spawn(move || {
            let mut input = BufReader::new(server_read);
            while read_frame(&mut input).is_some() {}
            drop(server);
        });
        let project = self.dir.path().to_path_buf();
        Session::over(client, &self.desc, &self.facts, project, "cold")
    }

    /// A session whose server has already exited.
    pub fn dead_session(&self, capabilities: Value) -> Session<'_> {
        let mut session = self.session(capabilities, |_| None);
        let error = session.request("ping", Value::Null).unwrap_err();
        assert_eq!(vlie_bench_harness::judge::failure(&error), Outcome::Crashed);
        session
    }
}

/// What a session recorded, by scenario.
pub trait Outcomes {
    /// Every outcome any figure of scenario `id` ended in, each once.
    fn outcomes(&self, id: &str) -> Vec<Outcome>;
}

impl Outcomes for Session<'_> {
    fn outcomes(&self, id: &str) -> Vec<Outcome> {
        let mut outcomes: Vec<Outcome> = self
            .results()
            .iter()
            .filter(|r| r.id == id)
            .flat_map(|r| r.outcomes.0.keys().copied())
            .collect();
        outcomes.sort();
        outcomes.dedup();
        outcomes
    }
}
