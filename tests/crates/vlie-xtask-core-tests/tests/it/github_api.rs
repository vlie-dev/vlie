// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_test_mocks::xtask_github::ScriptedGitHub;
use vlie_xtask_core::github::{GitHub, Response, encode_query};

fn ok(text: &str) -> Response {
    Response {
        success: true,
        stdout: text.as_bytes().to_vec(),
        stderr: Vec::new(),
    }
}

fn error(text: &str) -> Response {
    Response {
        success: false,
        stdout: Vec::new(),
        stderr: text.as_bytes().to_vec(),
    }
}

#[test]
fn github_reads_all_paginated_items_and_sends_the_repository_path() {
    let transport =
        ScriptedGitHub::new([Ok(ok(r#"[{"items":[1,2]},{"items":[]},{"items":[3]}]"#))]);
    let github = GitHub::with_transport("owner/repository", &transport);
    assert_eq!(github.repository(), "owner/repository");
    assert_eq!(
        github.list("artifacts", Some("items")).unwrap(),
        [json!(1), json!(2), json!(3)]
    );
    let calls = transport.calls();
    assert_eq!(calls[0].path, "repos/owner/repository/artifacts");
    assert_eq!(
        calls[0].arguments,
        ["--method", "GET", "--paginate", "--slurp"]
    );
    assert_eq!(calls[0].input, None);
}

#[test]
fn github_retries_only_nonclient_failures_and_stops_at_three_attempts() {
    let transport = ScriptedGitHub::new([
        Ok(error("temporary (HTTP 503)")),
        Ok(error("unavailable")),
        Ok(ok("42")),
    ]);
    let github = GitHub::with_transport("o/r", &transport);
    assert_eq!(github.get("runs/1").unwrap(), json!(42));
    assert_eq!(transport.delays(), [1, 2]);
    assert_eq!(transport.calls().len(), 3);

    let transport = ScriptedGitHub::new([Ok(error("not found (HTTP 404)"))]);
    let github = GitHub::with_transport("o/r", &transport);
    assert!(
        github
            .get("runs/2")
            .unwrap_err()
            .to_string()
            .contains("HTTP 404")
    );
    assert_eq!(transport.calls().len(), 1);
    assert!(transport.delays().is_empty());

    let transport =
        ScriptedGitHub::new([Ok(error("first")), Ok(error("second")), Ok(error("third"))]);
    let github = GitHub::with_transport("o/r", &transport);
    assert!(
        github
            .delete("run")
            .unwrap_err()
            .to_string()
            .ends_with("third")
    );
    assert_eq!(transport.calls().len(), 3);
    assert_eq!(transport.delays(), [1, 2]);
}

#[test]
fn github_propagates_transport_and_json_errors() {
    let transport = ScriptedGitHub::new([Err(anyhow::anyhow!("gh missing"))]);
    let github = GitHub::with_transport("o/r", &transport);
    assert_eq!(github.get("x").unwrap_err().to_string(), "gh missing");
    assert_eq!(transport.calls().len(), 1);
    assert!(transport.delays().is_empty());

    for (response, expected) in [
        ("{", "parsing the GitHub API"),
        ("{}", "expected a list of pages"),
        ("[{}]", "holds no list"),
    ] {
        let transport = ScriptedGitHub::new([Ok(ok(response))]);
        let github = GitHub::with_transport("o/r", &transport);
        assert!(
            github
                .list("x", None)
                .unwrap_err()
                .to_string()
                .contains(expected)
        );
    }
}

#[test]
fn github_patch_and_delete_use_their_own_methods() {
    let transport = ScriptedGitHub::new([Ok(ok("true")), Ok(ok(""))]);
    let github = GitHub::with_transport("o/r", &transport);
    let payload = json!({"body": "some text"});
    assert_eq!(github.patch("issues/1", &payload).unwrap(), json!(true));
    github.delete("issues/1").unwrap();
    let calls = transport.calls();
    assert_eq!(calls[0].arguments, ["--method", "PATCH"]);
    assert_eq!(
        calls[0].input.as_deref(),
        Some(payload.to_string().as_str())
    );
    assert_eq!(calls[1].arguments, ["--method", "DELETE"]);
    assert_eq!(calls[1].input, None);
}

#[test]
fn github_post_is_sent_once_even_after_an_ambiguous_server_error() {
    let payload = json!({"title":"report"});
    let transport = ScriptedGitHub::new([Ok(error("temporary (HTTP 503)")), Ok(ok("true"))]);
    let github = GitHub::with_transport("o/r", &transport);
    assert!(github.post_once("issues", &payload).is_err());
    assert_eq!(transport.calls().len(), 1);
    assert_eq!(transport.calls()[0].arguments, ["--method", "POST"]);
    assert_eq!(
        transport.calls()[0].input.as_deref(),
        Some(payload.to_string().as_str())
    );
    assert!(transport.delays().is_empty());
}

#[test]
fn github_query_encoding_preserves_unicode_and_escapes_delimiters() {
    assert_eq!(encode_query("a b+c/é?&="), "a+b%2Bc%2F%C3%A9%3F%26%3D");
    assert_eq!(encode_query(""), "");
}
