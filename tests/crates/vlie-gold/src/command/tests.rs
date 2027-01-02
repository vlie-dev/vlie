// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn output_expectations_reject_mismatches() {
    let expected: OutputExpectation = serde_json::from_str(
        r#"{
        "line_prefixes":["summary", "done"], "contains":["ok"],
        "excludes":["bad"], "without_diagnostic_codes":true
    }"#,
    )
    .unwrap();
    assert!(
        expected
            .verify("stdout", b"summary ok\ndone\n", expand_version, None)
            .is_ok()
    );
    for output in [
        "summary ok\ndone\nextra",
        "summary\ndone",
        "summary ok bad\ndone",
        "summary ok J12345\ndone",
        "summary ok K12345\ndone",
        "summary ok\nwrong",
    ] {
        assert!(
            expected
                .verify("stdout", output.as_bytes(), expand_version, None)
                .is_err(),
            "{output}"
        );
    }
    let exact: OutputExpectation = serde_json::from_str(r#"{"exact":"${version}"}"#).unwrap();
    assert!(
        exact
            .verify(
                "stdout",
                env!("CARGO_PKG_VERSION").as_bytes(),
                expand_version,
                None
            )
            .is_ok()
    );
    assert!(
        exact
            .verify("stdout", b"wrong", expand_version, None)
            .is_err()
    );
    assert!(
        exact
            .verify("stdout", &[0xff], expand_version, None)
            .is_err()
    );
}

#[test]
fn structured_stream_expectations_check_members_and_exact_lines() {
    let expected: OutputExpectation = serde_json::from_str(
        r#"{
        "json_contains":{"groups":[{"name":"a","members":[{"code":"J01001","level":"off"}]}]}
    }"#,
    )
    .unwrap();
    let valid =
        r#"{"groups":[{"name":"a","members":[{"code":"J01001","level":"off","extra":1}]}]}"#;
    assert!(
        expected
            .verify("stdout", valid.as_bytes(), expand_version, None)
            .is_ok()
    );
    for wrong in [valid.replace("off", "warning"), valid.replace("J01001", "J01002"),
        valid.replace("members", "other"), "not JSON".to_owned(),
        r#"{"groups":[{"name":"a","members":[]},{"name":"b","members":[{"code":"J01001","level":"off"}]}]}"#.to_owned()] {
        assert!(expected.verify("stdout", wrong.as_bytes(), expand_version, None).is_err());
    }
    let lines: OutputExpectation =
        serde_json::from_str(r#"{"lines_contain":["one","two"]}"#).unwrap();
    assert!(
        lines
            .verify("stdout", b"extra\none\ntwo\n", expand_version, None)
            .is_ok()
    );
    assert!(
        lines
            .verify("stdout", b"one two\n", expand_version, None)
            .is_err()
    );
    assert!(
        lines
            .verify("stdout", b"one\ntwos\n", expand_version, None)
            .is_err()
    );
}

#[test]
fn empty_json_arrays_require_empty_results() {
    let empty: OutputExpectation =
        serde_json::from_str(r#"{"json_contains":{"items":[]}}"#).unwrap();
    assert!(
        empty
            .verify("stdout", br#"{"items":[]}"#, expand_version, None)
            .is_ok()
    );
    for wrong in [r#"{"items":[1]}"#, r#"{"items":{}}"#, r#"{}"#] {
        assert!(
            empty
                .verify("stdout", wrong.as_bytes(), expand_version, None)
                .is_err()
        );
    }
    let edit: OutputExpectation =
        serde_json::from_str(r#"{"json_lines":[{"edits":[{"newText":""}]}]}"#).unwrap();
    assert!(
        edit.verify("stdout", br#"{"edits":[]}"#, expand_version, None)
            .is_err()
    );
    assert!(
        edit.verify(
            "stdout",
            br#"{"edits":[{"newText":""}]}"#,
            expand_version,
            None
        )
        .is_ok()
    );
}

#[test]
fn json_line_expectations_check_order_count_and_members() {
    let expected: OutputExpectation = serde_json::from_str(
        r#"{
        "json_lines":[{"code":"J01001"},{"code":"K01001"}]
    }"#,
    )
    .unwrap();
    let valid = "{\"code\":\"J01001\"}\n{\"code\":\"K01001\",\"extra\":1}\n";
    assert!(
        expected
            .verify("output", valid.as_bytes(), expand_version, None)
            .is_ok()
    );
    for wrong in [
        "{\"code\":\"J01001\"}\n",
        "not JSON",
        "{\"code\":\"K01001\"}\n{\"code\":\"J01001\"}\n",
    ] {
        assert!(
            expected
                .verify("output", wrong.as_bytes(), expand_version, None)
                .is_err()
        );
    }
    let members: OutputExpectation = serde_json::from_str(
        r#"{
        "json_lines_contain":[{"code":"K01001"}]
    }"#,
    )
    .unwrap();
    assert!(
        members
            .verify("output", valid.as_bytes(), expand_version, None)
            .is_ok()
    );
    assert!(
        members
            .verify("output", b"{\"code\":\"J01001\"}\n", expand_version, None)
            .is_err()
    );
}

#[test]
fn json_array_string_fields_require_every_member() {
    let records: OutputExpectation = serde_json::from_str(
        r#"{
        "json_lines_count": 1,
        "json_array_string_fields": {"/0/actions": ["/id", "/title"]}
    }"#,
    )
    .unwrap();
    let valid = br#"{"actions":[{"id":"first","title":"One"},{"id":"second","title":"Two"}]}"#;
    assert!(
        records
            .verify("stdout", valid, expand_version, None)
            .is_ok()
    );
    for wrong in [
        r#"{"actions":[{"id":"first","title":"One"},{"title":"Two"}]}"#,
        r#"{"actions":[{"id":"first","title":"One"},{"id":7,"title":"Two"}]}"#,
        r#"{"actions":[{"id":"first","title":"One"},{"id":"second","title":null}]}"#,
        r#"{"actions":[{"id":"first","title":"One"},"second"]}"#,
        r#"{"actions":[]}"#,
        r#"{"actions":{"id":"first","title":"One"}}"#,
        r#"{}"#,
    ] {
        assert!(
            records
                .verify("stdout", wrong.as_bytes(), expand_version, None)
                .is_err(),
            "{wrong}"
        );
    }

    let invalid: OutputExpectation = serde_json::from_str(
        r#"{
        "json_array_string_fields": {"/items": []}
    }"#,
    )
    .unwrap();
    assert!(
        invalid
            .verify(
                "stdout",
                br#"{"items":[{"id":"one"}]}"#,
                expand_version,
                None
            )
            .is_err()
    );

    let document: OutputExpectation = serde_json::from_str(
        r#"{
        "json_array_string_fields": {"/items": ["/meta/name"]}
    }"#,
    )
    .unwrap();
    assert!(
        document
            .verify(
                "stdout",
                br#"{"items":[{"meta":{"name":"one"}},{"meta":{"name":"two"}}]}"#,
                expand_version,
                None
            )
            .is_ok()
    );
    assert!(
        document
            .verify(
                "stdout",
                br#"{"items":[{"meta":{"name":"one"}},{"meta":{}}]}"#,
                expand_version,
                None
            )
            .is_err()
    );
}

#[test]
fn extended_stream_expectations_reject_changed_observations() {
    let sandbox = Sandbox::new(&BTreeMap::new()).unwrap();
    let workspace = Some(sandbox.workspace.as_path());
    write_fixture_bytes(
        &sandbox.workspace,
        Path::new("nested/reference"),
        b"row one\nrow two\n",
    )
    .unwrap();
    let text: OutputExpectation = serde_json::from_str(
        r#"{
        "reference_lines":{"file":"nested/reference","contains":"row","take":1},
        "line_count":1,"substring_counts":{"row":1},"starts_with":"row ",
        "max_line_length":7,"min_length":7,"ends_with":"one\n"
    }"#,
    )
    .unwrap();
    assert!(
        text.verify("stdout", b"row one\n", expand_version, workspace)
            .is_ok()
    );
    assert!(
        text.verify("stdout", b"row two\n", expand_version, workspace)
            .is_err()
    );
    let json: OutputExpectation = serde_json::from_str(
        r#"{
        "json_lines_count":2,"json_line_counts":[{"matches":{"code":"A"},"count":1}],
        "json_lines_exclude_field":[{"matches":{"code":"B"},"pointer":"/edits"}],
        "json_array_lengths":{"/0/edits":1},"json_field_values":{"/0/edits/0":"fix"},
        "json_fields_present":["/1/code"],"json_fields_absent":["/0/other"]
    }"#,
    )
    .unwrap();
    let valid = "{\"code\":\"A\",\"edits\":[\"fix\"]}\n{\"code\":\"B\"}\n";
    assert!(
        json.verify("stdout", valid.as_bytes(), expand_version, workspace)
            .is_ok()
    );
    for wrong in [
        valid.replace("fix", "bad"),
        valid.replace("\"B\"", "\"A\""),
        valid.replace("\"B\"}", "\"B\",\"edits\":[]}"),
        valid.replace("[\"fix\"]", "[]"),
    ] {
        assert!(
            json.verify("stdout", wrong.as_bytes(), expand_version, workspace)
                .is_err()
        );
    }
    write_fixture_bytes(
        &sandbox.workspace,
        Path::new("nested/json"),
        valid.as_bytes(),
    )
    .unwrap();
    let reference: OutputExpectation = serde_json::from_str(r#"{
        "json_field_same_as":[{"pointer":"/edits","file":"nested/json","reference_pointer":"/0/edits"}]
    }"#).unwrap();
    assert!(
        reference
            .verify("stdout", br#"{"edits":["fix"]}"#, expand_version, workspace)
            .is_ok()
    );
    assert!(
        reference
            .verify("stdout", br#"{"edits":[]}"#, expand_version, workspace)
            .is_err()
    );
}

#[test]
fn mixed_json_records_keep_structured_checks_among_text_lines() {
    let expected: OutputExpectation = serde_json::from_str(
        r#"{
        "mixed_json_lines":true,"json_lines_count":1,
        "json_lines_contain":[{"kind":"finished","status":"ok"}]
    }"#,
    )
    .unwrap();
    let output = b"progress\n{\"kind\":\"finished\",\"status\":\"ok\"}\nsummary\n";
    assert!(
        expected
            .verify("stderr", output, expand_version, None)
            .is_ok()
    );
    for wrong in [
        b"progress\nsummary\n".as_slice(),
        b"{malformed}\n",
        b"{\"kind\":\"finished\",\"status\":\"bad\"}\n",
    ] {
        assert!(
            expected
                .verify("stderr", wrong, expand_version, None)
                .is_err()
        );
    }
    let strict: OutputExpectation = serde_json::from_str(r#"{"json_lines_count":1}"#).unwrap();
    assert!(
        strict
            .verify("stderr", output, expand_version, None)
            .is_err()
    );
}

#[test]
fn command_environment_isolates_daemon_settings_and_expands_fixture_values() {
    let process_config = std::env::var_os(vlie_test_support::TEST_CONFIG_HOME_ENV)
        .expect("isolated test configuration root");
    let process_cache = std::env::var_os("VLIE_TEST_CACHE_HOME").expect("isolated test cache root");
    assert_eq!(
        std::env::var_os("XDG_CONFIG_HOME").as_ref(),
        Some(&process_config)
    );
    assert_eq!(
        std::env::var_os("XDG_CACHE_HOME").as_ref(),
        Some(&process_cache)
    );
    assert!(Path::new(&process_config).is_dir());
    assert!(Path::new(&process_cache).is_dir());
    let sandbox = Sandbox::new(&BTreeMap::new()).unwrap();
    let fixture: Fixture = serde_json::from_str(
        r#"{"cases":[{
        "args":[],"exit":0,"env":{"VLIE_DAEMON_ADDRESS":"explicit",
        "VLIE_DAEMON_TOKEN_FILE":"${workspace_path:secrets/key}","VLIE_NO_DAEMON":null}
    }]}"#,
    )
    .unwrap();
    let command = sandbox
        .command(&fixture.cases[0], Path::new("client"))
        .unwrap();
    let variables: BTreeMap<_, _> = command.get_envs().collect();
    let variable = |key: &str| variables.get(std::ffi::OsStr::new(key)).copied().flatten();
    assert_eq!(
        variable("VLIE_DAEMON_ADDRESS"),
        Some(std::ffi::OsStr::new("explicit"))
    );
    assert_eq!(
        variable("VLIE_DAEMON_TOKEN_FILE"),
        Some(sandbox.workspace.join("secrets").join("key").as_os_str())
    );
    assert_eq!(variable("HOME"), Some(sandbox.home.as_os_str()));
    assert_eq!(
        variable("XDG_CONFIG_HOME"),
        Some(sandbox.config.as_os_str())
    );
    assert_eq!(variable("XDG_CACHE_HOME"), Some(sandbox.cache.as_os_str()));
    assert_ne!(process_config.as_os_str(), sandbox.config.as_os_str());
    assert_ne!(process_cache.as_os_str(), sandbox.cache.as_os_str());
    for name in [
        "VLIE_DAEMON_ADDR",
        "VLIE_PATH_MAP",
        "VLIE_DAEMON_TOKEN",
        "VLIE_NO_DAEMON",
        "VLIE_DAEMON_DIR",
        "VLIE_DAEMON_ENABLED",
        "VLIE_LOG",
        "RUST_LOG",
        "VLIE_PHASES",
        "VLIE_TIMINGS",
        "VLIE_MEMORY",
        "VLIE_ALLOC_STATS",
        "NO_COLOR",
    ] {
        assert_eq!(variables.get(std::ffi::OsStr::new(name)), Some(&None));
    }
    let expected: OutputExpectation =
        serde_json::from_str(r#"{"json_contains":{"root":"${workspace_path:nested/file}"}}"#)
            .unwrap();
    let actual = serde_json::json!({"root": sandbox.workspace.join("nested").join("file")});
    assert!(
        expected
            .verify(
                "stdout",
                actual.to_string().as_bytes(),
                |text| sandbox.expand(text),
                None
            )
            .is_ok()
    );
    assert!(
        expected
            .verify(
                "stdout",
                b"{\"root\":\"wrong\"}",
                |text| sandbox.expand(text),
                None
            )
            .is_err()
    );
}

#[test]
fn file_exclusions_scan_every_sandbox_tree() {
    let sandbox = Sandbox::new(&BTreeMap::new()).unwrap();
    let excludes = ["fixture-secret".to_owned()];
    assert!(sandbox.verify_file_exclusions(&excludes).is_ok());
    for root in [&sandbox.workspace, &sandbox.home, &sandbox.config] {
        let path = root.join("hidden-leak");
        std::fs::write(&path, "prefix fixture-secret suffix").unwrap();
        assert!(sandbox.verify_file_exclusions(&excludes).is_err());
        std::fs::remove_file(path).unwrap();
    }
    assert!(sandbox.verify_file_exclusions(&excludes).is_ok());
}

#[test]
fn sandbox_snapshots_distinguish_file_and_directory_changes() {
    let sandbox = Sandbox::new(&BTreeMap::new()).unwrap();
    let fresh = sandbox.snapshot().unwrap();
    assert!(fresh.is_empty());
    write_files(
        &sandbox.home,
        &BTreeMap::from([(PathBuf::from("nested/file"), "first".into())]),
    )
    .unwrap();
    let populated = sandbox.snapshot().unwrap();
    assert_ne!(fresh, populated);
    assert_eq!(populated[&sandbox.home.join("nested")], None);
    std::fs::write(sandbox.home.join("nested/file"), "second").unwrap();
    assert_ne!(populated, sandbox.snapshot().unwrap());
    assert_eq!(sandbox.expand("${home}"), sandbox.home.to_string_lossy());
    assert_eq!(
        sandbox.expand("${config}"),
        sandbox.config.to_string_lossy()
    );
    assert_eq!(
        sandbox.expand("${workspace}"),
        sandbox.workspace.to_string_lossy()
    );
    let fixture: Fixture = serde_json::from_str(r#"{"scenarios":[[]]}"#).unwrap();
    assert!(fixture.run(Path::new("unused")).is_err());
}

#[test]
fn file_expectations_check_presence_content_and_toml_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let expected: FileExpectation = serde_json::from_str(
        r##"{
        "content":{"contains":["# comment"]},
        "toml_fields":{"project.java_version":17,"project.other":null},
        "toml_present":["project.kotlin_version"]
    }"##,
    )
    .unwrap();
    let absent: FileExpectation = serde_json::from_str(r#"{"absent":true}"#).unwrap();
    assert!(absent.verify(&path, expand_version, None).is_ok());
    assert!(expected.verify(&path, expand_version, None).is_err());
    let text = "# comment\n[project]\njava_version = 17\nkotlin_version = '2.0'\n";
    std::fs::write(&path, text).unwrap();
    assert!(expected.verify(&path, expand_version, None).is_ok());
    assert!(absent.verify(&path, expand_version, None).is_err());
    for invalid in [
        text.replace("17", "18"),
        text.replace("kotlin_version", "typo"),
        text.replace("# comment", "# different"),
        format!("{text}other=1\n"),
        "# comment\ninvalid TOML".to_owned(),
    ] {
        std::fs::write(&path, invalid).unwrap();
        assert!(expected.verify(&path, expand_version, None).is_err());
    }
    let present: FileExpectation = serde_json::from_str("{}").unwrap();
    std::fs::write(&path, [0xff, 0x00]).unwrap();
    assert!(present.verify(&path, expand_version, None).is_ok());
    assert!(expected.verify(&path, expand_version, None).is_err());
    let empty: FileExpectation = serde_json::from_str(r#"{"toml_empty":true}"#).unwrap();
    std::fs::write(&path, "# comment").unwrap();
    assert!(empty.verify(&path, expand_version, None).is_ok());
    std::fs::write(&path, text).unwrap();
    assert!(empty.verify(&path, expand_version, None).is_err());
}

#[cfg(unix)]
#[test]
fn fixture_paths_cannot_follow_links_outside_the_sandbox() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("linked")).unwrap();
    assert!(fixture_path(root.path(), Path::new("linked/file")).is_err());
    assert!(fixture_path(root.path(), Path::new("linked")).is_err());
    assert!(fixture_path(root.path(), Path::new("normal/file")).is_ok());
}

#[test]
fn fixture_discovery_rejects_unknown_and_duplicate_selections() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("tests/commands");
    let nested = directory.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    for name in ["a.json", "b.txt"] {
        std::fs::write(nested.join(name), "{}").unwrap();
    }
    std::fs::write(directory.join("c.json"), "{}").unwrap();
    let a = "tests/commands/nested/a.json";
    assert_eq!(
        selected_fixtures(root.path(), &directory, None)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        selected_fixtures(root.path(), &directory, Some(a)).unwrap()[0].0,
        a
    );
    for selection in ["unknown".to_owned(), format!("{a}\n{a}")] {
        assert!(selected_fixtures(root.path(), &directory, Some(&selection)).is_err());
    }
    assert!(fixture_path(root.path(), Path::new("nested/file")).is_ok());
    for bad in ["", "../outside", "/absolute", "nested/../../outside"] {
        assert!(fixture_path(root.path(), Path::new(bad)).is_err());
    }
    let empty: Fixture = serde_json::from_str(r#"{"cases":[]}"#).unwrap();
    assert!(empty.run(Path::new("unused")).is_err());
}
