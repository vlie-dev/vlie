// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The session's formatting configurations, and when a daemon table that a
//! workspace file can't set is announced (REQ-3316).

use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

use serde_json::json;
use tempfile::TempDir;
use vlie_core::{AliasImports, Language, StaticImports};
use vlie_ide_source_generation::formatting::ImportLayout;
use vlie_lsp_editor_state::format_configs::{WorkspaceFormats, import_layout};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::window_log::log_warning;
use vlie_test_mocks::lsp::Wire;

const DAEMON: &str = "[daemon]\nidle_timeout = \"1h\"\n";

/// One session's configurations over a folder of its own.
struct Session {
    formats: WorkspaceFormats,
    client: Client,
    wire: Wire,
    root: PathBuf,
    _dir: TempDir,
}

impl Session {
    fn new() -> Self {
        let (client, wire) = Wire::capture();
        let dir = tempfile::tempdir().unwrap();
        Self {
            formats: WorkspaceFormats::new(client.clone()),
            client,
            wire,
            root: dir.path().canonicalize().unwrap(),
            _dir: dir,
        }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    /// The methods of the messages sent since the last call, each with the
    /// configuration file it names.
    async fn sent(&mut self) -> Vec<(String, PathBuf)> {
        log_warning(&self.client, "end");
        let mut sent = Vec::new();
        loop {
            let message = self.wire.next().await;
            let text = message["params"]["message"].as_str().unwrap();
            if text == "end" {
                return sent;
            }
            assert_eq!(message["params"]["type"], 2, "a warning: {message}");
            let (path, _) = text.split_once(": ").unwrap();
            let method = message["method"].as_str().unwrap();
            sent.push((method.to_owned(), PathBuf::from(path)));
        }
    }
}

fn logged(path: &Path) -> (String, PathBuf) {
    ("window/logMessage".to_owned(), path.to_path_buf())
}

/// Reads finish in any order, and each took its order before it read, so an
/// older read that arrives late says nothing about the file now.
#[tokio::test]
async fn a_late_observation_replaces_no_newer_one() {
    let mut session = Session::new();
    let path = session.root.join(".vlie.toml");
    let orders: Vec<_> = (0..5)
        .map(|_| session.formats.observation_order())
        .collect();
    assert!(orders.is_sorted_by(|a, b| a < b), "{orders:?}");
    for (ignored, order, announced, case) in [
        (false, 1, false, "the table is absent"),
        (true, 0, false, "an older read found it"),
        (true, 2, true, "it appeared"),
        (true, 3, false, "it is still there"),
        (false, 1, false, "an older read missed it"),
        (true, 4, false, "the older read took nothing back"),
    ] {
        session
            .formats
            .observe_daemon(&path, ignored, orders[order]);
        let expected = if announced {
            vec![logged(&path)]
        } else {
            Vec::new()
        };
        assert_eq!(session.sent().await, expected, "{case}");
    }
}

/// One read can be observed twice; the second time repeats no message.
#[tokio::test]
async fn the_same_observation_twice_announces_once() {
    let mut session = Session::new();
    let path = session.root.join(".vlie.toml");
    let order = session.formats.observation_order();
    session.formats.observe_daemon(&path, true, order);
    session.formats.observe_daemon(&path, true, order);
    assert_eq!(session.sent().await, [logged(&path)]);
}

#[tokio::test]
async fn a_table_removed_and_added_again_is_announced_again() {
    let mut session = Session::new();
    let path = session.root.join(".vlie.toml");
    for ignored in [true, false, true] {
        let order = session.formats.observation_order();
        session.formats.observe_daemon(&path, ignored, order);
    }
    assert_eq!(session.sent().await, [logged(&path), logged(&path)]);
}

/// A client shows the message when it can, and the log always has it.
#[tokio::test]
async fn the_clients_capability_decides_whether_the_warning_is_shown() {
    for (capabilities, shown) in [
        (json!({}), false),
        (json!({"window": {"workDoneProgress": true}}), false),
        (json!({"window": {"showMessage": {}}}), true),
    ] {
        let mut session = Session::new();
        let case = capabilities.to_string();
        session.client.filter().set_client(capabilities);
        let path = session.root.join(".vlie.toml");
        let order = session.formats.observation_order();
        session.formats.observe_daemon(&path, true, order);
        let mut expected = vec![logged(&path)];
        if shown {
            expected.push(("window/showMessage".to_owned(), path));
        }
        assert_eq!(session.sent().await, expected, "{case}");
    }
}

/// Each configuration file is its own subject, and the two spellings of one
/// file are one.
#[cfg(unix)]
#[tokio::test]
async fn a_warning_belongs_to_the_physical_file() {
    let mut session = Session::new();
    let outer = session.write("w/.vlie.toml", DAEMON);
    let inner = session.write("w/sub/.vlie.toml", DAEMON);
    let link = session.root.join("link");
    std::os::unix::fs::symlink(session.root.join("w"), &link).unwrap();
    for path in [&outer, &link.join(".vlie.toml"), &inner] {
        let order = session.formats.observation_order();
        session.formats.observe_daemon(path, true, order);
    }
    assert_eq!(session.sent().await, [logged(&outer), logged(&inner)]);
}

/// A configuration that disappeared is announced again when it comes back,
/// and one that stays isn't.
#[tokio::test]
async fn only_a_configuration_that_disappeared_is_forgotten() {
    let mut session = Session::new();
    let kept = session.write("kept/.vlie.toml", DAEMON);
    let gone = session.write("gone/.vlie.toml", DAEMON);
    let observe = |session: &Session| {
        for path in [&kept, &gone] {
            let order = session.formats.observation_order();
            session.formats.observe_daemon(path, true, order);
        }
    };
    observe(&session);
    assert_eq!(session.sent().await, [logged(&kept), logged(&gone)]);
    std::fs::remove_file(&gone).unwrap();
    session.formats.clear_missing();
    assert_eq!(session.sent().await, [], "a removal is no warning");
    session.write("gone/.vlie.toml", DAEMON);
    observe(&session);
    assert_eq!(session.sent().await, [logged(&gone)]);
}

/// A check that finds the file missing reserves its order before it looks, so
/// a reload that took a later order keeps its warning.
#[tokio::test]
async fn a_missing_file_check_takes_back_no_later_observation() {
    let mut session = Session::new();
    let path = session.root.join(".vlie.toml");
    let checked = session.formats.observation_order();
    let reloaded = session.formats.observation_order();
    session.formats.observe_daemon(&path, true, reloaded);
    session.formats.observe_daemon(&path, false, checked);
    let order = session.formats.observation_order();
    session.formats.observe_daemon(&path, true, order);
    assert_eq!(session.sent().await, [logged(&path)]);
}

#[tokio::test]
async fn resolving_a_section_reports_the_daemon_table_of_its_file() {
    let mut session = Session::new();
    let config = session.write(
        ".vlie.toml",
        &format!("[format]\nindent_width = 2\n{DAEMON}"),
    );
    let source = session.write("src/A.java", "");
    for _ in 0..2 {
        let section = session.formats.section_for(&source).unwrap();
        let overrides = section.overrides_for(Language::Java);
        assert_eq!(overrides.indent_width, Some(2));
    }
    assert_eq!(session.sent().await, [logged(&config)]);

    // Its removal is seen by the next resolution, without a file event.
    std::fs::remove_file(&config).unwrap();
    let section = session.formats.section_for(&source).unwrap();
    assert_eq!(section.overrides_for(Language::Java).indent_width, None);
    session.write(".vlie.toml", DAEMON);
    session.formats.section_for(&source).unwrap();
    assert_eq!(session.sent().await, [logged(&config)]);
}

#[tokio::test]
async fn the_nearest_configuration_supplies_the_section() {
    let session = Session::new();
    session.write(".vlie.toml", "[format]\nindent_width = 2\n");
    session.write("sub/.vlie.toml", "[format]\nindent_width = 3\n");
    for (name, width) in [("A.java", 2), ("other/A.java", 2), ("sub/deep/A.java", 3)] {
        let source = session.write(name, "");
        let section = session.formats.section_for(&source).unwrap();
        let overrides = section.overrides_for(Language::Java);
        assert_eq!(overrides.indent_width, Some(width), "{name}");
    }
}

/// A malformed file is an error for a format request, and its daemon table
/// is unknown, which takes an earlier warning back.
#[tokio::test]
async fn a_malformed_configuration_is_an_error_until_it_is_repaired() {
    let mut session = Session::new();
    let config = session.write(".vlie.toml", DAEMON);
    let source = session.write("A.java", "");
    session.formats.section_for(&source).unwrap();
    session.write(".vlie.toml", "[format]\nindent_width = 0\n[daemon]\n");
    assert!(session.formats.section_for(&source).is_err());
    session.write(
        ".vlie.toml",
        &format!("[format]\nindent_width = 16\n{DAEMON}"),
    );
    let section = session.formats.section_for(&source).unwrap();
    assert_eq!(section.overrides_for(Language::Java).indent_width, Some(16));
    assert_eq!(session.sent().await, [logged(&config), logged(&config)]);
}

/// A clone is the same session's set: a background edit repeats no warning.
#[tokio::test]
async fn clones_share_the_announced_warnings() {
    let mut session = Session::new();
    let path = session.root.join(".vlie.toml");
    for formats in [session.formats.clone(), session.formats.clone()] {
        let order = formats.observation_order();
        formats.observe_daemon(&path, true, order);
    }
    assert_eq!(session.sent().await, [logged(&path)]);
}

/// Each language's import settings come from its own table, and a value
/// that no configuration gives is the default (REQ-3313).
#[tokio::test]
async fn an_import_layout_takes_the_settings_of_its_language() {
    let session = Session::new();
    session.write(
        "set/.vlie.toml",
        "[format.java]\nstatic_imports = \"first\"\non_demand_threshold = 5\n\
         static_on_demand_threshold = 3\n\n[format.kotlin]\nalias_imports = \"last\"\n",
    );
    session.write(
        "bad/.vlie.toml",
        "[format.java]\nstatic_imports = \"middle\"\n",
    );
    session.write("none/.vlie.toml", "");
    let default = ImportLayout::new(StaticImports::Last, AliasImports::Sorted);
    let java = ImportLayout::new(StaticImports::First, AliasImports::Sorted)
        .with_thresholds(NonZeroU16::new(5), NonZeroU16::new(3));
    let kotlin = ImportLayout::new(StaticImports::Last, AliasImports::Last);
    for (name, language, expected) in [
        ("set/A.java", Language::Java, java),
        ("set/A.kt", Language::Kotlin, kotlin),
        ("none/A.java", Language::Java, default),
        ("none/A.kt", Language::Kotlin, default),
        ("bad/A.java", Language::Java, default),
    ] {
        let path = session.write(name, "");
        assert_eq!(
            import_layout(&session.formats, &path, language),
            expected,
            "{name}"
        );
    }
}
