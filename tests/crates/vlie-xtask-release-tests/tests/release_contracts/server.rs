// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
mod cases {
    use anyhow::Result;
    use serde_json::json;
    use std::{
        ffi::OsStr,
        time::{Duration, Instant},
    };
    use vlie_xtask_release::release::server::*;

    /// Spawn an inline POSIX shell stub directly through `/bin/sh -c`,
    /// avoiding temporary executable files and Linux `ETXTBSY` races.
    fn spawn_sh(script: &str, framing: Framing, timeout: Duration) -> Result<JsonRpcServer> {
        JsonRpcServer::spawn(OsStr::new("/bin/sh"), ["-c", script], &[], framing, timeout)
    }

    #[test]
    fn drop_waits_for_the_server_to_finish_after_eof() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let finished = folder.path().join("finished");
        let mut command = std::process::Command::new("sh");
        command
            .args(["-c", "cat >/dev/null; printf done > \"$1\"", "--"])
            .arg(&finished);
        let server = JsonRpcServer::spawn_command(
            &mut command,
            Framing::NewlineDelimited,
            Duration::from_secs(60),
        )?;
        drop(server);
        assert_eq!(std::fs::read(finished)?, b"done");
        Ok(())
    }

    #[test]
    fn malformed_frames_and_timeout_fail_receive() -> Result<()> {
        let in_five_seconds = || Instant::now() + Duration::from_secs(5);
        let mut s1 = spawn_sh(
            "printf 'not-a-header\\r\\n\\r\\n'",
            Framing::ContentLength,
            Duration::from_secs(5),
        )?;
        let err1 = s1.receive("bad-header", in_five_seconds()).unwrap_err();
        assert!(err1.to_string().contains("invalid header"), "{err1:#}");

        let mut s2 = spawn_sh(
            "printf '{not json\\n'",
            Framing::NewlineDelimited,
            Duration::from_secs(5),
        )?;
        let err2 = s2.receive("bad-json", in_five_seconds()).unwrap_err();
        assert!(
            err2.to_string().contains("no answer to bad-json"),
            "{err2:#}"
        );

        let mut s3 = spawn_sh(
            "sleep 10",
            Framing::NewlineDelimited,
            Duration::from_millis(100),
        )?;
        let err3 = s3
            .receive("silent", Instant::now() + Duration::from_millis(100))
            .unwrap_err();
        assert!(err3.to_string().contains("no answer to silent"), "{err3:#}");
        Ok(())
    }

    #[test]
    fn a_server_that_talks_without_answering_times_out() -> Result<()> {
        // Continuous notifications never answer the request.
        let chatter = "while :; do printf '{\"method\":\"note\"}\\n'; \
                       sleep 0.05; done";
        let limit = Duration::from_millis(300);
        for wait in [
            (|server| server.request("silent", &json!({})).map(drop))
                as fn(&mut JsonRpcServer) -> Result<()>,
            |server| server.wait_for("silent"),
        ] {
            let mut server = spawn_sh(chatter, Framing::NewlineDelimited, limit)?;
            let error = wait(&mut server).unwrap_err().to_string();
            assert!(error.contains("no answer to silent"), "{error}");
            assert!(error.contains("timed out after"), "{error}");
        }
        Ok(())
    }

    #[test]
    fn finish_and_drop_do_not_block_on_descendant_holding_stdout() -> Result<()> {
        for finish in [true, false] {
            let directory = tempfile::tempdir()?;
            let ready = directory.path().join("ready");
            let release = directory.path().join("release");
            let done = directory.path().join("done");
            let holder = format!(
                "(touch '{}'; while [ -d '{}' ] && [ ! -f '{}' ]; do sleep 0.01; done; touch '{}') &\nexit 0",
                ready.display(),
                directory.path().display(),
                release.display(),
                done.display()
            );
            let server = spawn_sh(&holder, Framing::ContentLength, Duration::from_secs(5))?;
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ready.exists() {
                assert!(Instant::now() < deadline, "descendant did not start");
                std::thread::sleep(Duration::from_millis(5));
            }
            // The descendant still owns stdout, and only the test can release it.
            if finish {
                server.finish()?;
            } else {
                drop(server);
            }
            assert!(!done.exists());
            std::fs::write(&release, "release")?;
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done.exists() {
                assert!(Instant::now() < deadline, "descendant did not finish");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }
}

#[test]
fn log_tails_keep_only_the_final_bytes_even_when_utf8_is_split() {
    use vlie_xtask_release::release::server::log_tail;

    assert_eq!(log_tail(b""), "");
    assert_eq!(log_tail(b"short"), "short");
    let mut bytes = "ignored".repeat(1_000).into_bytes();
    bytes.extend_from_slice("💡".as_bytes());
    bytes.extend(std::iter::repeat_n(b'x', 3_999));
    let tail = log_tail(&bytes);
    assert_eq!(tail, format!("�{}", "x".repeat(3_999)));
}

#[test]
fn both_framings_round_trip_multiple_messages_and_end_at_eof() {
    use serde_json::json;
    use vlie_xtask_release::release::server::Framing;

    let messages = [json!({"id": 7, "result":"🧪"}), json!({"method":"note"})];
    for framing in [Framing::ContentLength, Framing::NewlineDelimited] {
        let mut bytes = Vec::new();
        for message in &messages {
            framing.write(&mut bytes, message).unwrap();
        }
        if framing == Framing::ContentLength {
            let expected = serde_json::to_string(&messages[0]).unwrap().len();
            assert!(bytes.starts_with(format!("Content-Length: {expected}\r\n\r\n").as_bytes()));
        } else {
            assert_eq!(bytes.iter().filter(|&&byte| byte == b'\n').count(), 2);
        }
        let mut input = bytes.as_slice();
        for message in &messages {
            assert_eq!(framing.read(&mut input).unwrap().as_ref(), Some(message));
        }
        assert_eq!(framing.read(&mut input).unwrap(), None);
    }
}

#[test]
fn a_content_length_frame_accepts_optional_headers_and_rejects_bad_lengths() {
    use serde_json::json;
    use vlie_xtask_release::release::server::Framing;

    let framing = Framing::ContentLength;
    assert_eq!(
        framing
            .read(&mut "content-length: 2\r\nContent-Type: application/json\r\n\r\n{}".as_bytes())
            .unwrap(),
        Some(json!({}))
    );
    for frame in [
        "Content-Type: application/json\r\n\r\n{}",
        "Content-Length: 2\r\ncontent-length: 2\r\n\r\n{}",
        "Malformed\r\n\r\n{}",
        "Content-Length: -1\r\n\r\n{}",
        "Content-Length: 0\r\n\r\n",
        "Content-Length: 4\r\n\r\n{}",
        "Content-Length: 2\r\n",
        "Content-Length: 2\r\n\r\nxx",
        "Content-Length: 18446744073709551615\r\n\r\n{}",
    ] {
        assert!(framing.read(&mut frame.as_bytes()).is_err(), "{frame}");
    }
    assert!(framing.read(&mut &b"\xff: bad\r\n\r\n"[..]).is_err());
    assert!(
        Framing::NewlineDelimited
            .read(&mut "not-json\n".as_bytes())
            .is_err()
    );
}

mod protocol {
    use anyhow::{Result, bail};
    use serde_json::{Map, Value, json};
    use std::time::Instant;
    use vlie_test_mocks::xtask_external::ScriptedCalls;
    use vlie_xtask_release::release::server::{Framing, Session, Transport};

    struct Connection {
        framing: Framing,
        replies: ScriptedCalls<(String, Instant), Result<Value>>,
        sent: Vec<Value>,
        send_error: bool,
    }

    impl Connection {
        fn new(framing: Framing, replies: impl IntoIterator<Item = Result<Value>>) -> Self {
            Self {
                framing,
                replies: ScriptedCalls::new(replies),
                sent: Vec::new(),
                send_error: false,
            }
        }

        fn frame(&self, value: &Value) -> Result<Value> {
            let mut bytes = Vec::new();
            self.framing.write(&mut bytes, value)?;
            Ok(self.framing.read(&mut bytes.as_slice())?.unwrap())
        }
    }

    impl Transport for Connection {
        fn send(&mut self, message: Map<String, Value>) -> Result<()> {
            if self.send_error {
                bail!("closed input");
            }
            let message = self.frame(&Value::Object(message))?;
            self.sent.push(message);
            Ok(())
        }

        fn receive(&mut self, awaited: &str, deadline: Instant) -> Result<Map<String, Value>> {
            let answer = self.replies.call((awaited.to_owned(), deadline)).unwrap()?;
            match self.frame(&answer)? {
                Value::Object(object) => Ok(object),
                value => bail!("no answer to {awaited}: {value}"),
            }
        }
    }

    #[test]
    fn content_length_framing_handles_retries_server_requests_and_wait_for() -> Result<()> {
        let cancelled = |id, code| Ok(json!({"id":id,"error":{"code":code}}));
        let deadline = Instant::now();
        let mut connection = Connection::new(
            Framing::ContentLength,
            [
                Ok(
                    json!({"method":"workspace/configuration","id":"settings","params":{"items":[{}, {}]}}),
                ),
                Ok(json!({"method":"note"})),
                Ok(json!({"id":99,"result":"unrelated"})),
                cancelled(1, -32801),
                Ok(json!({"method":"client/registerCapability","id":2})),
                cancelled(2, -32802),
                Ok(json!({"id":3,"result":{"ok":true}})),
                Ok(json!({"method":"$/logTrace","params":{"message":"something else"}})),
                Ok(json!({"method":"other","params":{"message":"indexed"}})),
                Ok(json!({"method":"$/logTrace","params":{"message":"indexed 4 files"}})),
            ],
        );
        let mut session = Session::default();
        let reply = session.request(&mut connection, "initialize", &json!({}), deadline)?;
        assert_eq!(reply["result"]["ok"], json!(true));
        Session::wait_for(&mut connection, "indexed", deadline)?;
        assert_eq!(
            connection.sent,
            [
                json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
                json!({"jsonrpc":"2.0","id":"settings","result":[null,null]}),
                json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{}}),
                json!({"jsonrpc":"2.0","id":2,"result":null}),
                json!({"jsonrpc":"2.0","id":3,"method":"initialize","params":{}}),
            ]
        );
        assert_eq!(connection.replies.calls().len(), 10);
        assert!(
            connection
                .replies
                .calls()
                .iter()
                .all(|(_, when)| *when == deadline)
        );
        assert_eq!(connection.replies.calls()[6].0, "initialize");
        assert_eq!(connection.replies.calls()[7].0, "indexed");
        Ok(())
    }

    #[test]
    fn newline_delimited_framing_handles_requests() -> Result<()> {
        let deadline = Instant::now();
        let mut connection = Connection::new(
            Framing::NewlineDelimited,
            [
                Ok(json!({"id":1,"result":{"echo":"tools/call"}})),
                Ok(json!({"id":2,"error":{"code":-32603,"message":"fatal"}})),
            ],
        );
        let mut session = Session::default();
        let reply = session.request(
            &mut connection,
            "tools/call",
            &json!({"name":"vlie_eval"}),
            deadline,
        )?;
        assert_eq!(reply["result"]["echo"], json!("tools/call"));
        let fatal = session.request(&mut connection, "tools/list", &Value::Null, deadline)?;
        assert_eq!(fatal["error"]["code"], -32603);
        Session::notify(&mut connection, "exit", Value::Null)?;
        assert_eq!(
            connection.sent,
            [
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"vlie_eval"}}),
                json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":null}),
                json!({"jsonrpc":"2.0","method":"exit","params":null}),
            ]
        );
        assert_eq!(connection.replies.calls().len(), 2);
        Ok(())
    }

    #[test]
    fn request_fails_after_twenty_retryable_cancellations() {
        let deadline = Instant::now();
        let replies = (1..=20).map(|id| Ok(json!({"id":id,"error":{"code":-32802}})));
        let mut connection = Connection::new(Framing::NewlineDelimited, replies);
        let mut session = Session::default();
        let error = session
            .request(&mut connection, "textDocument/hover", &json!({}), deadline)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("textDocument/hover: the server kept cancelling the request")
        );
        assert_eq!(connection.replies.calls().len(), 20);
        assert_eq!(connection.sent.len(), 20);
        for (index, request) in connection.sent.iter().enumerate() {
            assert_eq!(request["id"], index + 1);
            assert_eq!(request["method"], "textDocument/hover");
            assert_eq!(request["params"], json!({}));
        }
    }

    #[test]
    fn connection_failure_ends_the_protocol_operation_without_an_extra_request() {
        let deadline = Instant::now();
        let mut session = Session::default();
        let mut connection = Connection::new(
            Framing::NewlineDelimited,
            [Err(anyhow::anyhow!("read failed"))],
        );
        let error = session
            .request(&mut connection, "initialize", &Value::Null, deadline)
            .unwrap_err();
        assert_eq!(error.to_string(), "read failed");
        assert_eq!(connection.sent.len(), 1);
        assert_eq!(connection.replies.calls().len(), 1);
        let mut connection = Connection::new(Framing::NewlineDelimited, []);
        connection.send_error = true;
        assert_eq!(
            session
                .request(&mut connection, "initialize", &Value::Null, deadline)
                .unwrap_err()
                .to_string(),
            "closed input"
        );
        assert!(connection.replies.calls().is_empty());
        let mut connection = Connection::new(
            Framing::NewlineDelimited,
            [Ok(json!({"id":3,"result":null}))],
        );
        assert!(
            session
                .request(&mut connection, "initialize", &Value::Null, deadline)
                .is_ok()
        );
        assert_eq!(connection.sent[0]["id"], 3);
    }

    #[test]
    fn configuration_requests_with_no_items_receive_an_empty_result() {
        let deadline = Instant::now();
        let mut connection = Connection::new(
            Framing::NewlineDelimited,
            [
                Ok(json!({"method":"workspace/configuration","id":1})),
                Ok(json!({"method":"workspace/configuration","id":"two","params":{"items":12}})),
            ],
        );
        Session::receive(&mut connection, "config", deadline).unwrap();
        Session::receive(&mut connection, "config", deadline).unwrap();
        assert_eq!(
            connection.sent,
            [
                json!({"jsonrpc":"2.0","id":1,"result":[]}),
                json!({"jsonrpc":"2.0","id":"two","result":[]}),
            ]
        );
    }
}
