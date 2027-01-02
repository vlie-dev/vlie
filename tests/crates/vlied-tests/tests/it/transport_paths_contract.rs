// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_transport::paths` covering `attach`,
//! `prepare_worker`, and `translate_cli` across every supported and refused
//! command, root-policy enforcement, and overlay confinement.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use clap::Parser as _;
use vlie::cli::{BenchScenario, Cli, Commands};
use vlie::daemon::{Call, Method, RequestId};
use vlie_sync_dispatch::path_map::{PathMap, SESSION_PATHS_VAR, SessionPaths};
use vlied_transport::listen::{Origin, RootPolicy};
use vlied_transport::paths::{attach, prepare_worker, translate_cli};

fn make_call(args: &[&str], directory: &Path, path_map: Vec<String>) -> Call {
    Call {
        request_id: RequestId::parse("req-paths").unwrap(),
        client_pid: 42,
        engine: OsString::from("/usr/bin/vlied"),
        args: args.iter().map(OsString::from).collect(),
        path_map,
        directory: directory.as_os_str().to_owned(),
        environment: vec![
            (OsString::from("KEEP"), OsString::from("1")),
            (OsString::from(SESSION_PATHS_VAR), OsString::from("stale")),
        ],
        umask: None,
        stdout_terminal: false,
        stderr_terminal: false,
        one_stream: false,
        no_release_check: false,
    }
}

fn mapped_session(daemon_root: &Path, client_root: &Path) -> SessionPaths {
    let canon = daemon_root.canonicalize().expect("canon daemon");
    let map =
        PathMap::new(&[format!("{}:{}", client_root.display(), canon.display())]).expect("map");
    SessionPaths::attach(map, client_root.to_path_buf(), Path::new("."), &[], &[])
        .expect("session paths")
}

#[test]
fn attach_returns_none_without_policy_and_rejects_unavailable_commands() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().canonicalize().unwrap();

    // 1. Empty path_map + empty allow/token policy -> Ok(None) (unconfined).
    let unconfined = make_call(&["check", "--project", "."], &root, Vec::new());
    assert!(
        attach(
            &unconfined,
            Method::Command,
            Origin::Local,
            &RootPolicy::default()
        )
        .expect("unconfined attach")
        .is_none()
    );

    // 2. Token roots alone do not confine an Origin::Local call.
    let token_only = RootPolicy {
        token: vec![root.clone()],
        ..RootPolicy::default()
    };
    assert!(
        attach(&unconfined, Method::Command, Origin::Local, &token_only)
            .expect("local ignores token_roots")
            .is_none()
    );

    // 3. Invalid CLI arguments under a confined attachment return an error.
    let policy = RootPolicy {
        allow: vec![root.clone()],
        ..RootPolicy::default()
    };
    let bad_args = make_call(&["--no-such-flag"], &root, Vec::new());
    assert!(attach(&bad_args, Method::Command, Origin::Local, &policy).is_err());

    // 4. Commands unavailable in a confined attachment (sync, trust, doctor, rename, lsp --settings-schema,
    //    or wrong Method pairing) fail with PermissionDenied.
    for (args, method) in [
        (&["sync"][..], Method::Command),
        (&["trust", "--grant", "."][..], Method::Command),
        (&["doctor"][..], Method::Command),
        (&["rename", "A#x", "y"][..], Method::Command),
        (&["lsp", "--settings-schema"][..], Method::Lsp),
        (&["lsp"][..], Method::Command),
        (&["check"][..], Method::Lsp),
    ] {
        let call = make_call(args, &root, Vec::new());
        let err = attach(&call, method, Origin::Local, &policy).expect_err("must refuse");
        assert_eq!(err.kind(), ErrorKind::PermissionDenied, "{args:?}: {err}");
    }
}

#[test]
fn attach_enforces_allow_roots_token_roots_and_origin_separation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ws_allowed = dir.path().join("allowed");
    let ws_other = dir.path().join("other");
    std::fs::create_dir_all(&ws_allowed).unwrap();
    std::fs::create_dir_all(&ws_other).unwrap();
    let canon_allowed = ws_allowed.canonicalize().unwrap();
    let canon_other = ws_other.canonicalize().unwrap();

    // 1. Address origin enforces `token` roots even when `allow` also grants `ws_other`.
    let policy = RootPolicy {
        allow: vec![canon_allowed.clone(), canon_other.clone()],
        token: vec![canon_allowed.clone()],
        libraries: Vec::new(),
    };
    let ok_call = make_call(&["check", "--project", "."], &canon_allowed, Vec::new());
    let session = attach(&ok_call, Method::Command, Origin::Address, &policy)
        .expect("allowed under both")
        .expect("confined session");
    assert_eq!(session.root(), canon_allowed.as_path());

    let denied_call = make_call(&["check", "--project", "."], &canon_other, Vec::new());
    assert!(
        attach(&denied_call, Method::Command, Origin::Address, &policy).is_err(),
        "token_roots must reject ws_other on Origin::Address"
    );
    assert!(
        attach(&denied_call, Method::Command, Origin::Local, &policy)
            .expect("Origin::Local only checks allow")
            .is_some()
    );

    // 2. Supported command shapes attach cleanly (lsp, mcp, bench query, run, eval, fmt, fix, def).
    for (args, method) in [
        (&["lsp"][..], Method::Lsp),
        (&["lsp"][..], Method::LspReconnect),
        (&["mcp", "--root", "."][..], Method::Command),
        (&["bench", "query", ".", "symbols"][..], Method::Command),
        (&["run", "--root", ".", "pkg"][..], Method::Command),
        (&["eval", "--root", ".", "1"][..], Method::Command),
        (&["fmt", "A.java"][..], Method::Command),
        (
            &["fix", "--project-dir", ".", "--restore", "r1"][..],
            Method::Command,
        ),
        (&["def", "--root", ".", "A"][..], Method::Command),
    ] {
        let call = make_call(args, &canon_allowed, Vec::new());
        let attached = attach(&call, method, Origin::Local, &policy)
            .unwrap_or_else(|e| panic!("attach failed for {args:?}: {e}"));
        assert!(attached.is_some(), "{args:?}");
    }
}

#[test]
fn prepare_worker_replaces_existing_session_paths_env_and_sets_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let canon = dir.path().canonicalize().unwrap();
    let client_root = PathBuf::from("/client/ws");
    let session = mapped_session(&canon, &client_root);

    let mut call = make_call(&["check"], &client_root, Vec::new());
    prepare_worker(&mut call, &session).expect("prepare_worker");

    assert_eq!(PathBuf::from(&call.directory), canon);
    let session_vars: Vec<_> = call
        .environment
        .iter()
        .filter(|(k, _)| k == SESSION_PATHS_VAR)
        .collect();
    assert_eq!(
        session_vars.len(),
        1,
        "stale SESSION_PATHS_VAR must be replaced"
    );
    let decoded: SessionPaths =
        serde_json::from_str(session_vars[0].1.to_str().unwrap()).expect("valid JSON");
    assert_eq!(decoded.root(), canon.as_path());
    assert!(
        call.environment
            .iter()
            .any(|(k, v)| k == "KEEP" && v == "1"),
        "other env vars must be preserved"
    );
}

#[test]
fn translate_cli_covers_check_overlay_confinement_and_forbidden_flags() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ws = dir.path().join("ws");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let canon_ws = ws.canonicalize().unwrap();
    let client_root = PathBuf::from("/client/ws");
    let session = mapped_session(&canon_ws, &client_root);

    // 1. Happy path: translates --config, project, paths, --overlay (disk + stdin "-"),
    //    --baseline, --output, and forces `no_sync = true`; separate check translates `--file`.
    let mut cli = Cli::try_parse_from([
        "vlie",
        "--config",
        "/client/ws/.vlie.toml",
        "check",
        "--project",
        "/client/ws",
        "--overlay",
        "src/A.java=/client/ws/src/overlay.java",
        "--overlay",
        "src/B.java=-",
        "--baseline",
        "/client/ws/baseline.json",
        "--output",
        "/client/ws/out.sarif",
        "/client/ws/src",
    ])
    .expect("parse check");
    translate_cli(&mut cli, &session).expect("translate check");
    assert_eq!(
        cli.config.as_deref(),
        Some(canon_ws.join(".vlie.toml").as_path())
    );
    let Some(Commands::Check(check)) = cli.command else {
        panic!("expected Check");
    };
    assert!(check.no_sync, "confined check must force no_sync");
    assert_eq!(check.project, canon_ws);
    assert_eq!(check.paths, vec![canon_ws.join("src")]);
    assert_eq!(
        check.overlay[0],
        (
            canon_ws.join("src/A.java"),
            canon_ws.join("src/overlay.java")
        )
    );
    assert_eq!(
        check.overlay[1],
        (canon_ws.join("src/B.java"), PathBuf::from("-"))
    );
    assert_eq!(
        check.baseline.as_deref(),
        Some(canon_ws.join("baseline.json").as_path())
    );
    assert_eq!(
        check.output.as_deref(),
        Some(canon_ws.join("out.sarif").as_path())
    );

    let mut file_cli = Cli::try_parse_from([
        "vlie",
        "check",
        "--project",
        "/client/ws",
        "--file",
        "/client/ws/src/A.java",
    ])
    .expect("parse check --file");
    translate_cli(&mut file_cli, &session).expect("translate check --file");
    let Some(Commands::Check(file_check)) = file_cli.command else {
        panic!("expected Check");
    };
    assert_eq!(
        file_check.file.as_deref(),
        Some(canon_ws.join("src/A.java").as_path())
    );

    // 2. Regression: `--overlay` target escaping workspace (`../outside/Evil.java`) must be rejected
    //    by `session.check_workspace` with PermissionDenied even when `/client/outside` is mapped as a library root.
    let canon_outside = outside.canonicalize().unwrap();
    let lib_map = PathMap::new(&[
        format!("{}:{}", client_root.display(), canon_ws.display()),
        format!("/client/outside:{}", canon_outside.display()),
    ])
    .expect("lib map");
    let lib_session = SessionPaths::attach(
        lib_map,
        client_root,
        Path::new("."),
        std::slice::from_ref(&canon_ws),
        std::slice::from_ref(&canon_outside),
    )
    .expect("lib session");
    let mut escaped_overlay = Cli::try_parse_from([
        "vlie",
        "check",
        "--project",
        "/client/ws",
        "--overlay",
        "../outside/Evil.java=-",
    ])
    .expect("parse escaped overlay");
    let err = translate_cli(&mut escaped_overlay, &lib_session)
        .expect_err("overlay target outside workspace must fail confinement");
    assert_eq!(err.kind(), ErrorKind::PermissionDenied, "{err}");

    // 3. Forbidden flags in confined check: --base, --changed-since, --staged, --session-probe.
    for args in [
        &["vlie", "check", "--base", "HEAD"][..],
        &["vlie", "check", "--changed-since", "HEAD"][..],
        &["vlie", "check", "--staged"][..],
        &["vlie", "check", "--session-probe", "wait"][..],
    ] {
        let mut forbidden = Cli::try_parse_from(args).expect("parse forbidden check");
        let err = translate_cli(&mut forbidden, &session).expect_err("must reject");
        assert_eq!(err.kind(), ErrorKind::PermissionDenied, "{args:?}: {err}");
    }
}

#[test]
fn translate_cli_covers_run_eval_navigation_fmt_fix_mcp_lsp_and_bench() {
    let dir = tempfile::tempdir().expect("tempdir");
    let canon_ws = dir.path().canonicalize().unwrap();
    let client_root = PathBuf::from("/client/ws");
    let session = mapped_session(&canon_ws, &client_root);

    // 1. `bench query`: translates project_dir and file.
    let mut bench = Cli::try_parse_from([
        "vlie",
        "bench",
        "query",
        "--file",
        "/client/ws/A.java",
        "/client/ws",
        "symbols",
    ])
    .unwrap();
    translate_cli(&mut bench, &session).expect("bench query");
    let Some(Commands::Bench {
        scenario: BenchScenario::Query {
            project_dir, file, ..
        },
    }) = bench.command
    else {
        panic!("expected Bench Query");
    };
    assert_eq!(project_dir, canon_ws);
    assert_eq!(file.as_deref(), Some(canon_ws.join("A.java").as_path()));

    // 2. `run` with `.star` script + `--diff`, vs packaged name, vs forbidden `--base`.
    let mut run_star = Cli::try_parse_from([
        "vlie",
        "run",
        "--root",
        "/client/ws",
        "--diff",
        "/client/ws/out.diff",
        "/client/ws/my.star",
    ])
    .unwrap();
    translate_cli(&mut run_star, &session).expect("run .star");
    let Some(Commands::Run {
        script,
        workspace,
        transform,
        ..
    }) = run_star.command
    else {
        panic!("expected Run");
    };
    assert!(workspace.no_sync);
    assert_eq!(script, canon_ws.join("my.star").to_string_lossy());
    assert_eq!(
        transform.diff.as_deref(),
        Some(canon_ws.join("out.diff").as_path())
    );

    let mut run_base = Cli::try_parse_from([
        "vlie",
        "run",
        "--root",
        "/client/ws",
        "--base",
        "HEAD",
        "pkg",
    ])
    .unwrap();
    assert_eq!(
        translate_cli(&mut run_base, &session).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );

    // 3. `eval`: happy path vs forbidden `--base`.
    let mut eval_ok = Cli::try_parse_from(["vlie", "eval", "--root", "/client/ws", "1"]).unwrap();
    translate_cli(&mut eval_ok, &session).expect("eval ok");
    let mut eval_base = Cli::try_parse_from([
        "vlie",
        "eval",
        "--root",
        "/client/ws",
        "--base",
        "HEAD",
        "1",
    ])
    .unwrap();
    assert_eq!(
        translate_cli(&mut eval_base, &session).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );

    // 4. Navigation commands: def (file target & symbol target), hover, outline, symbols (source_root).
    let mut def_file =
        Cli::try_parse_from(["vlie", "def", "--root", "/client/ws", "src/A.java:1:1"]).unwrap();
    translate_cli(&mut def_file, &session).expect("def file target");
    let Some(Commands::Def(def_q)) = def_file.command else {
        panic!("expected Def");
    };
    assert!(def_q.workspace.no_sync);
    assert!(
        def_q
            .target
            .contains(&vlie_core::logical_path(&canon_ws).to_string())
    );

    let mut hover_sym =
        Cli::try_parse_from(["vlie", "hover", "--root", "/client/ws", "demo.A#m"]).unwrap();
    translate_cli(&mut hover_sym, &session).expect("hover symbol target");

    let mut outline =
        Cli::try_parse_from(["vlie", "outline", "--root", "/client/ws", "src/A.java"]).unwrap();
    translate_cli(&mut outline, &session).expect("outline");
    let Some(Commands::Outline(out_q)) = outline.command else {
        panic!("expected Outline");
    };
    assert_eq!(out_q.path, canon_ws.join("src/A.java"));

    let mut symbols = Cli::try_parse_from([
        "vlie",
        "symbols",
        "--root",
        "/client/ws",
        "--source-root",
        "src",
        "A",
    ])
    .unwrap();
    translate_cli(&mut symbols, &session).expect("symbols");
    let Some(Commands::Symbols(sym_q)) = symbols.command else {
        panic!("expected Symbols");
    };
    assert_eq!(
        sym_q.source_root.as_deref(),
        Some(canon_ws.join("src").as_path())
    );

    // 5. `fmt`: paths + --stdin-filepath translated; --changed-since refused.
    let mut fmt_ok = Cli::try_parse_from([
        "vlie",
        "fmt",
        "--stdin",
        "--stdin-filepath",
        "/client/ws/A.java",
    ])
    .unwrap();
    translate_cli(&mut fmt_ok, &session).expect("fmt stdin-filepath");
    let mut fmt_cs = Cli::try_parse_from(["vlie", "fmt", "--changed-since", "HEAD"]).unwrap();
    assert_eq!(
        translate_cli(&mut fmt_cs, &session).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );

    // 6. `fix`: target path translated + no_sync forced; --inject-stop refused.
    let mut fix_ok = Cli::try_parse_from([
        "vlie",
        "fix",
        "--project-dir",
        "/client/ws",
        "--fix",
        "organize-imports",
        "/client/ws/A.java:2:1",
    ])
    .unwrap();
    translate_cli(&mut fix_ok, &session).expect("fix target");
    let Some(Commands::Fix {
        target, no_sync, ..
    }) = fix_ok.command
    else {
        panic!("expected Fix");
    };
    assert!(no_sync);
    assert_eq!(
        target.as_deref(),
        Some(format!("{}:2:1", canon_ws.join("A.java").display()).as_str())
    );

    let mut fix_stop = Cli::try_parse_from([
        "vlie",
        "fix",
        "--project-dir",
        "/client/ws",
        "--fix",
        "organize-imports",
        "--apply",
        "--inject-stop",
        "/client/ws/A.java",
    ])
    .unwrap();
    assert_eq!(
        translate_cli(&mut fix_stop, &session).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );

    // 7. `mcp`, `lsp`, and unavailable fallback (`version`).
    let mut mcp = Cli::try_parse_from(["vlie", "mcp", "--root", "/client/ws"]).unwrap();
    translate_cli(&mut mcp, &session).expect("mcp");
    let mut lsp = Cli::try_parse_from(["vlie", "lsp"]).unwrap();
    translate_cli(&mut lsp, &session).expect("lsp");
    let mut version = Cli::try_parse_from(["vlie", "version"]).unwrap();
    assert_eq!(
        translate_cli(&mut version, &session).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}
