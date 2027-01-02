// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A repository ships its configuration and its project model, so whatever
//! those files hold is read or refused and never makes a reader panic.

use std::path::Path;

use vlie_project_model::model_file::write_project_config_raw as write_project_config;
use vlie_project_model::{editorconfig_properties, load_project_config, parse};

/// A linear congruential generator, seeded so that a failure repeats.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).expect("31 bits fit") % bound
    }

    /// `text` with a few of its characters changed, dropped or repeated, and
    /// a few of its values replaced by one of another kind.
    fn damaged(&mut self, text: &str) -> String {
        const PIECES: [&str; 18] = [
            "",
            "\"",
            "'",
            "[",
            "]",
            "{",
            "}",
            "=",
            ",",
            "\n",
            "\\",
            "null",
            "true",
            "-1",
            "18446744073709551616",
            "..",
            "\u{feff}",
            "é\u{1F600}",
        ];
        let mut characters: Vec<char> = text.chars().collect();
        for _ in 0..=self.below(4) {
            let from = self.below(characters.len() + 1);
            let to = characters.len().min(from + self.below(12));
            let piece = PIECES[self.below(PIECES.len())];
            let times = if self.below(8) == 0 { 200 } else { 1 };
            characters.splice(from..to, piece.repeat(times).chars());
        }
        characters.into_iter().collect()
    }
}

// The seeds that the `project_files` fuzz target starts from.
const CONFIG: &str = include_str!("../../../../../fuzz/seeds/project_files/vlie.toml");
const EDITOR_CONFIG: &str =
    include_str!("../../../../../fuzz/seeds/project_files/sections.editorconfig");
const MODEL: &str = include_str!("../../../../../fuzz/seeds/project_files/project.json");

#[test]
fn a_damaged_configuration_is_read_or_refused() {
    parse(CONFIG, Path::new(".vlie.toml")).unwrap();
    let mut random = Random(3302);
    for _ in 0..3000 {
        let _ = parse(&random.damaged(CONFIG), Path::new(".vlie.toml"));
    }
}

#[test]
fn a_damaged_editorconfig_never_stops_the_lookup() {
    let mut random = Random(3302);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(".editorconfig");
    std::fs::write(&file, EDITOR_CONFIG).unwrap();
    let read = editorconfig_properties(&dir.path().join("src/main/b1.kt"));
    assert_eq!(read.get("indent_style"), Some("tab"));
    for _ in 0..500 {
        std::fs::write(&file, random.damaged(EDITOR_CONFIG)).unwrap();
        for source in ["src/main/b1.kt", "test/5.java", "é.kts"] {
            let _ = editorconfig_properties(&dir.path().join(source));
        }
    }
}

#[test]
fn a_damaged_project_model_is_read_or_refused() {
    let mut random = Random(1127);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let model = root.join(".vlie/project.json");
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    for version in [1, 2, 3, 4] {
        let text = MODEL.replace("\"version\": 4", &format!("\"version\": {version}"));
        std::fs::write(&model, &text).unwrap();
        let read = load_project_config(root);
        assert!(matches!(read, Ok(Some(_))), "{version}: {read:?}");
        for _ in 0..500 {
            std::fs::write(&model, random.damaged(&text)).unwrap();
            if let Ok(Some(config)) = load_project_config(root) {
                // What was read is a model, so it is written and read again.
                write_project_config(root, &config).unwrap();
                assert!(load_project_config(root).is_ok());
            }
        }
    }
}
