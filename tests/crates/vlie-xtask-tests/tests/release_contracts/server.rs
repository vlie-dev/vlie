// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::release::server::*;
    use std::{ffi::OsStr, time::{Duration, Instant}};
    use anyhow::{Context as _, Result};
    use serde_json::json;

    /// Spawn an inline POSIX shell stub directly through `/bin/sh -c`,
    /// avoiding temporary executable files and Linux `ETXTBSY` races.
    fn spawn_sh(script: &str, framing: Framing, timeout: Duration) -> Result<JsonRpcServer> {
        JsonRpcServer::spawn(OsStr::new("/bin/sh"), ["-c", script], &[], framing, timeout)
    }

    fn stub_binary() -> Result<std::ffi::OsString> {
        if let Some(path) = std::env::var_os("NEXTEST_BIN_EXE_xtask-test-stub")
            .or_else(|| std::env::var_os("CARGO_BIN_EXE_xtask-test-stub"))
        {
            return Ok(path);
        }
        let exe = std::env::current_exe().context("locating current test executable")?;
        let name = format!("xtask-test-stub{}", std::env::consts::EXE_SUFFIX);
        if let Some(candidate) = exe
            .ancestors()
            .skip(1)
            .map(|dir| dir.join(&name))
            .find(|path| path.is_file())
        {
            return Ok(candidate.into_os_string());
        }
        anyhow::bail!("missing test helper binary {name} above {}", exe.display());
    }

    #[test]
    fn content_length_framing_handles_retries_server_requests_and_wait_for() -> Result<()> {
        let server_bin = stub_binary()?;
        let mut server = JsonRpcServer::spawn(
            &server_bin,
            std::iter::empty::<&str>(),
            &[("VLIE_TEST_STUB_MODE", "server-lsp-retries".into())],
            Framing::ContentLength,
            Duration::from_secs(10),
        )?;
        let reply = server.request("initialize", &json!({}))?;
        assert_eq!(reply["result"]["ok"], json!(true));
        server.wait_for("indexed")?;
        server.finish()?;
        Ok(())
    }

    #[test]
    fn newline_delimited_framing_handles_requests() -> Result<()> {
        let server_bin = stub_binary()?;
        let mut server = JsonRpcServer::spawn(
            &server_bin,
            std::iter::empty::<&str>(),
            &[("VLIE_TEST_STUB_MODE", "server-mcp-echo".into())],
            Framing::NewlineDelimited,
            Duration::from_secs(10),
        )?;
        let reply = server.request("tools/call", &json!({"name": "vlie_eval"}))?;
        assert_eq!(reply["result"]["echo"], json!("tools/call"));
        server.finish()?;
        Ok(())
    }

    #[test]
    fn request_fails_after_twenty_retryable_cancellations() -> Result<()> {
        let server_bin = stub_binary()?;
        let mut server = JsonRpcServer::spawn(
            &server_bin,
            std::iter::empty::<&str>(),
            &[("VLIE_TEST_STUB_MODE", "server-mcp-cancel".into())],
            Framing::NewlineDelimited,
            Duration::from_secs(10),
        )?;
        let err = server
            .request("textDocument/hover", &json!({}))
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("textDocument/hover: the server kept cancelling the request"),
            "{err:#}"
        );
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
        // Three seconds of notifications, each well within the limit.
        let chatter = "i=0; while [ $i -lt 60 ]; do printf '{\"method\":\"note\"}\\n'; \
                       sleep 0.05; i=$((i+1)); done";
        let limit = Duration::from_millis(300);
        for wait in [
            (|server| server.request("silent", &json!({})).map(drop))
                as fn(&mut JsonRpcServer) -> Result<()>,
            |server| server.wait_for("silent"),
        ] {
            let mut server = spawn_sh(chatter, Framing::NewlineDelimited, limit)?;
            let started = Instant::now();
            let error = wait(&mut server).unwrap_err().to_string();
            assert!(error.contains("no answer to silent"), "{error}");
            assert!(started.elapsed() < Duration::from_secs(2), "{error}");
        }
        Ok(())
    }

    #[test]
    fn finish_and_drop_do_not_block_on_descendant_holding_stdout() -> Result<()> {
        // Spawn a background descendant that retains stdout open for 30s while
        // the server itself exits immediately (modeling a static BOLT writer).
        let holder = "(sleep 30) &\nexit 0";

        let started = Instant::now();
        let server = spawn_sh(holder, Framing::ContentLength, Duration::from_secs(5))?;
        server.finish()?;
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "finish blocked on descendant retaining stdout: {:?}",
            started.elapsed()
        );

        let started_drop = Instant::now();
        let server_drop = spawn_sh(holder, Framing::ContentLength, Duration::from_secs(5))?;
        drop(server_drop);
        assert!(
            started_drop.elapsed() < Duration::from_secs(3),
            "drop blocked on descendant retaining stdout: {:?}",
            started_drop.elapsed()
        );
        Ok(())
    }
}
