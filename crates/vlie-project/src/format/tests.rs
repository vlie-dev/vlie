// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the `[format]` settings.

use super::editorconfig::section_regex;
use super::*;
use crate::config::{InvalidSetting, parse};

fn section(toml: &str) -> FormatSection {
    parse(toml, Path::new(".vlie.toml")).unwrap().format
}

fn error(toml: &str) -> String {
    match parse(toml, Path::new(".vlie.toml")) {
        Err(ConfigError::Invalid {
            setting: InvalidSetting::Format(e),
            ..
        }) => e.to_string(),
        other => panic!("expected a format error, got {other:?}"),
    }
}

fn matches(header: &str, relative: &str) -> bool {
    section_regex(header).is_some_and(|re| re.is_match(relative))
}

#[test]
fn omitted_tables_resolve_to_the_defaults() {
    assert_eq!(section(""), FormatSection::default());
    let dir = tempfile::tempdir().unwrap();
    let settings = FormatSection::default().resolve(
        Language::Java,
        &dir.path().join("A.java"),
        FormatOverrides::default(),
    );
    assert_eq!(settings, FormatSettings::default());
}

#[test]
fn language_tables_inherit_and_override_the_shared_table() {
    let s = section(
        "[format]\nindent_width = 2\nline_width = 100\n[format.kotlin]\nindent_width = 3\n",
    );
    let java = s.overrides_for(Language::Java);
    assert_eq!((java.indent_width, java.line_width), (Some(2), Some(100)));
    for language in [Language::Kotlin, Language::KotlinScript] {
        let kotlin = s.overrides_for(language);
        assert_eq!(
            (kotlin.indent_width, kotlin.line_width),
            (Some(3), Some(100))
        );
    }
}

#[test]
fn import_settings_resolve_per_language_and_default_to_the_established_order() {
    let dir = tempfile::tempdir().unwrap();
    let resolve = |config: &FormatSection, language, file: &str| {
        config.resolve(language, &dir.path().join(file), FormatOverrides::default())
    };
    let none = FormatSection::default();
    let java = resolve(&none, Language::Java, "A.java");
    assert_eq!(
        (java.static_imports, java.alias_imports),
        (StaticImports::Last, AliasImports::Sorted)
    );
    let config = section(
        "[format]\nstatic_imports = \"first\"\n[format.java]\nstatic_imports = \"last\"\n\
         [format.kotlin]\nalias_imports = \"last\"\n",
    );
    assert_eq!(
        resolve(&config, Language::Java, "A.java").static_imports,
        StaticImports::Last
    );
    for (language, file) in [
        (Language::Kotlin, "A.kt"),
        (Language::KotlinScript, "b.kts"),
    ] {
        let kotlin = resolve(&config, language, file);
        assert_eq!(kotlin.alias_imports, AliasImports::Last);
        assert_eq!(kotlin.static_imports, StaticImports::First);
    }
}

#[test]
fn rejects_bad_import_settings_naming_the_table_and_key() {
    let cases = [
        (
            "[format]\nstatic_imports = \"top\"",
            "[format].static_imports",
        ),
        (
            "[format.java]\nstatic_imports = 1",
            "[format.java].static_imports",
        ),
        (
            "[format.kotlin]\nalias_imports = \"end\"",
            "[format.kotlin].alias_imports",
        ),
        (
            "[format.java]\nalias_imports = \"last\"",
            "[format.java].alias_imports",
        ),
        (
            "[format.kotlin]\nstatic_imports = \"first\"",
            "[format.kotlin].static_imports",
        ),
    ];
    for (toml, expected) in cases {
        let message = error(toml);
        assert!(message.contains(expected), "{toml}: {message}");
    }
}

#[test]
fn rejects_invalid_values_and_shared_only_keys() {
    assert!(error("[format]\nindent_style = \"tabs\"").contains("[format].indent_style"));
    assert!(error("[format.java]\nindent_width = 0").contains("[format.java].indent_width"));
    assert!(error("[format.kotlin]\nline_width = 9000").contains("[format.kotlin].line_width"));
    assert!(error("[format.kotlin]\nuse_editorconfig = false").contains("use_editorconfig"));
}

/// A value of the wrong type names its table and key.
#[test]
fn rejects_wrong_types_naming_the_table_and_key() {
    let cases = [
        ("[format]\nindent_style = 2", "[format].indent_style"),
        ("[format]\nindent_width = \"four\"", "[format].indent_width"),
        ("[format]\nline_width = true", "[format].line_width"),
        (
            "[format]\nuse_editorconfig = \"no\"",
            "[format].use_editorconfig",
        ),
        (
            "[format.java]\nindent_style = 1",
            "[format.java].indent_style",
        ),
        (
            "[format.java]\nindent_width = 2.5",
            "[format.java].indent_width",
        ),
        (
            "[format.kotlin]\nindent_width = \"four\"",
            "[format.kotlin].indent_width",
        ),
        (
            "[format.kotlin]\nline_width = [1]",
            "[format.kotlin].line_width",
        ),
        ("[format]\njava = 2", "[format].java"),
        ("[format]\nkotlin = \"x\"", "[format].kotlin"),
        ("format = 3", ".vlie.toml.format"),
    ];
    for (toml, expected) in cases {
        let message = error(toml);
        assert!(message.contains(expected), "{toml}: {message}");
    }
}

#[test]
fn editorconfig_sections_and_precedence() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join(".editorconfig"),
        "root = true\n[*]\nindent_style = tab\ntab_width = 8\nmax_line_length = 90\n\
         [*.{kt,kts}]\nindent_style = space\nindent_size = 2\n",
    )
    .unwrap();
    fs::write(
        root.join("src/.editorconfig"),
        "[*.kts]\nindent_size = 3\n[*.java]\nindent_size = unset\n",
    )
    .unwrap();
    let java = editorconfig_overrides(&root.join("src/A.java"));
    assert_eq!(java.indent_style, Some(IndentStyle::Tabs));
    // `unset` removes `indent_size`, so tab indentation uses `tab_width`.
    assert_eq!(java.indent_width, Some(8));
    assert_eq!(java.line_width, Some(90));
    assert_eq!(
        editorconfig_overrides(&root.join("src/B.kt")).indent_width,
        Some(2)
    );
    assert_eq!(
        editorconfig_overrides(&root.join("src/build.kts")).indent_width,
        Some(3)
    );
}

/// `unset` removes an inherited value instead of storing it.
#[test]
fn unset_removes_an_inherited_property() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".editorconfig"),
        "root = true\n[*]\nmax_line_length = 90\n[*.java]\nmax_line_length = unset\n",
    )
    .unwrap();
    assert_eq!(
        editorconfig_overrides(&dir.path().join("A.java")).line_width,
        None
    );
    assert_eq!(
        editorconfig_overrides(&dir.path().join("A.kt")).line_width,
        Some(90)
    );
}

/// EditorConfig's `**` matches any string, `/` included, wherever it sits.
#[test]
fn glob_translation_follows_editorconfig_semantics() {
    assert!(matches("src/**.java", "src/D.java"));
    assert!(matches("src/**.java", "src/a/b/C.java"));
    assert!(!matches("src/**.java", "lib/C.java"));
    assert!(matches("**/a/**.java", "src/a/b/C.java"));
    assert!(matches("*.java", "src/a/C.java"));
    assert!(matches("*", "x/y.kt"));
    assert!(matches("src/*.java", "src/C.java"));
    assert!(!matches("src/*.java", "src/a/C.java"));
    assert!(matches("/src/*.java", "src/C.java"));
    assert!(!matches("/A.java", "src/A.java"));
    assert!(matches("*.{java,kt}", "a/B.kt"));
    assert!(!matches("*.{java,kt}", "a/B.kts"));
    assert!(matches("file{1..3}.kt", "file2.kt"));
    assert!(!matches("file{1..3}.kt", "file4.kt"));
    assert!(matches("{one}.kt", "{one}.kt"));
    assert!(matches("[ab].kt", "a.kt"));
    assert!(!matches("[!ab].kt", "a.kt"));
    assert!(matches("?.kt", "z.kt"));
    assert!(!matches("?.kt", "zz.kt"));
}

#[test]
fn vlie_toml_beats_editorconfig_which_beats_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".editorconfig"),
        "root = true\n[*]\nindent_size = 2\nmax_line_length = 80\n",
    )
    .unwrap();
    let path = dir.path().join("A.java");
    let editor = FormatOverrides {
        indent_style: Some(IndentStyle::Tabs),
        indent_width: Some(8),
        line_width: None,
        ..FormatOverrides::default()
    };
    let plain = FormatSection::default().resolve(Language::Java, &path, editor);
    assert_eq!(
        (plain.indent_style, plain.indent_width, plain.line_width),
        (IndentStyle::Tabs, 2, 80)
    );
    let config = section("[format]\nindent_width = 6\n[format.java]\nline_width = 100\n");
    let resolved = config.resolve(Language::Java, &path, editor);
    assert_eq!((resolved.indent_width, resolved.line_width), (6, 100));
    let opted_out = section("[format]\nuse_editorconfig = false\n");
    let resolved = opted_out.resolve(Language::Java, &path, editor);
    assert_eq!((resolved.indent_width, resolved.line_width), (8, 120));
}

#[test]
fn a_root_editorconfig_stops_the_search() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("a")).unwrap();
    fs::write(root.join(".editorconfig"), "[*]\nindent_size = 2\n").unwrap();
    fs::write(
        root.join("a/.editorconfig"),
        "root = true\n[*]\nmax_line_length = 90\n",
    )
    .unwrap();
    let found = editorconfig_overrides(&root.join("a/A.java"));
    assert_eq!((found.indent_width, found.line_width), (None, Some(90)));
}

/// A `..` operand names the sibling project's files, so that project's
/// `.vlie.toml` and `.editorconfig` apply, not the current directory's.
#[test]
fn normalize_path_removes_parent_components() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert_eq!(
        normalize_path(&root.join("proj/../other/./A.java")),
        root.join("other/A.java")
    );
    fs::create_dir_all(root.join("proj")).unwrap();
    fs::create_dir_all(root.join("other")).unwrap();
    fs::write(root.join("proj/.editorconfig"), "[*]\nindent_size = 2\n").unwrap();
    let found = editorconfig_overrides(&root.join("proj/../other/A.java"));
    assert_eq!(found.indent_width, None);
}

/// REQ-3313: the on-demand thresholds are Java settings with a positive
/// count.
#[test]
fn on_demand_thresholds_parse_and_reject() {
    let config = section(
        "[format]\non_demand_threshold = 5\n[format.java]\nstatic_on_demand_threshold = 3\n",
    );
    let java = config.resolve(
        Language::Java,
        Path::new("A.java"),
        FormatOverrides::default(),
    );
    assert_eq!(java.on_demand_threshold.map(NonZeroU16::get), Some(5));
    assert_eq!(
        java.static_on_demand_threshold.map(NonZeroU16::get),
        Some(3)
    );
    for key in ["on_demand_threshold", "static_on_demand_threshold"] {
        for bad in ["0", "1000", "\"5\"", "-1"] {
            let table: toml::Table = toml::from_str(&format!("{key} = {bad}")).unwrap();
            assert!(
                matches!(
                    parse_section(Some(&toml::Value::Table(table))),
                    Err(FormatConfigError::InvalidValue { .. })
                ),
                "{key} = {bad}"
            );
        }
    }
    for key in ["on_demand_threshold", "static_on_demand_threshold"] {
        let table: toml::Table = toml::from_str(&format!("[kotlin]\n{key} = 5")).unwrap();
        assert!(matches!(
            parse_section(Some(&toml::Value::Table(table))),
            Err(FormatConfigError::OtherLanguageKey { .. })
        ));
    }
}

#[test]
fn daemon_keys_in_format_config_warn_once_per_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join(".vlie.toml"),
        "[daemon]\nenabled = false\n[format]\nindent_width = 2",
    )
    .unwrap();
    let configs = FormatConfigs::default();
    for path in ["A.java", "B.kt"] {
        configs.section_for(&root.join(path)).unwrap();
    }
    let warnings = configs.daemon_warnings();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains(config::WORKSPACE_DAEMON_WARNING));
    fs::write(root.join(".vlie.toml"), "[format]\nindent_width = 3").unwrap();
    configs.section_for(&root.join("A.java")).unwrap();
    assert!(configs.daemon_warnings().is_empty());
}

/// The cache serves the nearest `.vlie.toml` of each file and reads an
/// edited one again.
#[test]
fn format_configs_resolve_the_nearest_config_and_notice_edits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("pkg")).unwrap();
    fs::write(root.join(".vlie.toml"), "[format]\nindent_width = 3\n").unwrap();
    fs::write(root.join("pkg/.vlie.toml"), "[format]\nindent_width = 2\n").unwrap();
    let configs = FormatConfigs::default();
    let width = |path: &str| {
        configs
            .resolve(Language::Java, &root.join(path), FormatOverrides::default())
            .unwrap()
            .indent_width
    };
    assert_eq!((width("A.java"), width("pkg/B.java")), (3, 2));
    fs::write(root.join("pkg/.vlie.toml"), "[format]\nindent_width = 5\n").unwrap();
    assert_eq!(width("pkg/B.java"), 5);
    fs::write(root.join("pkg/.vlie.toml"), "[format]\nindent_width = 99\n").unwrap();
    assert!(
        configs
            .resolve(
                Language::Java,
                &root.join("pkg/B.java"),
                FormatOverrides::default()
            )
            .is_err()
    );
}

/// One explicit configuration applies to every file, including paths whose
/// project configuration is malformed.
#[test]
fn format_configs_explicit_file_replaces_discovery() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("nested")).unwrap();
    fs::write(root.join(".vlie.toml"), "schema_version = 999\n").unwrap();
    fs::write(
        root.join("nested/.vlie.toml"),
        "[format]\nindent_width = 2\n",
    )
    .unwrap();
    let explicit = root.join("explicit.toml");
    fs::write(&explicit, "[format]\nindent_width = 5\n").unwrap();
    let configs = FormatConfigs::new(Some(&explicit)).unwrap();
    for (language, path) in [
        (Language::Java, "A.java"),
        (Language::Kotlin, "nested/K.kt"),
    ] {
        let settings = configs
            .resolve(language, &root.join(path), FormatOverrides::default())
            .unwrap();
        assert_eq!(settings.indent_width, 5);
    }
    assert!(FormatConfigs::new(Some(&root.join("missing.toml"))).is_err());
}
