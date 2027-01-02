// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_extension_starlark::{Manifest, ManifestError, Stability, manifest::Enable};

const PLUGIN: &str = r#"
[extension]
id = "sample"
version = "1.2.3"
api = "=2.0.0"
kinds = ["plugin"]
[plugin]
entry = "dir/entry.star"
[enable]
always = true
"#;

const SCRIPT: &str = r#"
[extension]
id = "sample"
version = "1.2.3"
api = "=2.0.0"
kinds = ["script"]
[script]
entry = "entry.star"
name = "read"
description = "Read the class."
"#;

#[test]
fn manifest_checks_names_at_ascii_length_boundary() {
    for id in ["a", "a-0_b", &"a".repeat(64)] {
        let manifest = Manifest::parse(&PLUGIN.replace("sample", id)).unwrap();
        assert_eq!(manifest.id.as_str(), id);
        assert_eq!(manifest.version, semver::Version::new(1, 2, 3));
    }
    for id in ["", "A", "é", "a.b", "a b", &"a".repeat(65)] {
        assert_eq!(
            Manifest::parse(&PLUGIN.replace("sample", id)),
            Err(ManifestError::Id(id.into()))
        );
    }
    for name in ["", "Read", &"r".repeat(65)] {
        assert_eq!(
            Manifest::parse(&SCRIPT.replace("name = \"read\"", &format!("name = \"{name}\""))),
            Err(ManifestError::ScriptName(name.into()))
        );
    }
    let name = "r".repeat(64);
    let manifest =
        Manifest::parse(&SCRIPT.replace("name = \"read\"", &format!("name = \"{name}\""))).unwrap();
    assert_eq!(manifest.script.unwrap().name.as_str(), name);
}

#[test]
fn manifest_checks_config_file_names_and_import_word_limits() {
    for name in ["x", "settings.conf", &"x".repeat(64)] {
        let manifest = PLUGIN.replace("[enable]", &format!("config = [\"{name}\"]\n[enable]"));
        assert_eq!(
            Manifest::parse(&manifest).unwrap().plugin.unwrap().config,
            [name]
        );
    }
    for (spelling, decoded) in [
        ("", ""),
        (".", "."),
        ("..", ".."),
        ("a/b", "a/b"),
        ("a\\\\b", "a\\b"),
        ("a:b", "a:b"),
        ("a\\u0000b", "a\0b"),
        (&"a".repeat(65), &"a".repeat(65)),
    ] {
        let manifest = PLUGIN.replace(
            "[enable]",
            &format!("config = [\"ok\", \"{spelling}\"]\n[enable]"),
        );
        assert_eq!(
            Manifest::parse(&manifest),
            Err(ManifestError::Config(decoded.into()))
        );
    }
    for word in ["a", "import", "importé", &"a".repeat(32)] {
        let manifest = PLUGIN.replace("[enable]", &format!("config_import = \"{word}\"\n[enable]"));
        assert_eq!(
            Manifest::parse(&manifest)
                .unwrap()
                .plugin
                .unwrap()
                .config_import
                .unwrap()
                .as_str(),
            word
        );
    }
    for word in ["", "import file", "import1", "import_", &"a".repeat(33)] {
        let manifest = PLUGIN.replace("[enable]", &format!("config_import = \"{word}\"\n[enable]"));
        assert_eq!(
            Manifest::parse(&manifest),
            Err(ManifestError::ConfigImport(word.into()))
        );
    }
}

#[test]
fn manifest_requires_relative_star_entries() {
    for entry in ["x.star", "one/two.star", "one/.hidden.star"] {
        let manifest = PLUGIN.replace("dir/entry.star", entry);
        assert_eq!(
            Manifest::parse(&manifest).unwrap().plugin.unwrap().entry,
            entry
        );
    }
    for (spelling, decoded) in [
        ("x.txt", "x.txt"),
        ("/x.star", "/x.star"),
        ("a//x.star", "a//x.star"),
        ("./x.star", "./x.star"),
        ("a/../x.star", "a/../x.star"),
        ("c:x.star", "c:x.star"),
        ("a\\\\x.star", "a\\x.star"),
        ("a\\u0000.star", "a\0.star"),
    ] {
        assert_eq!(
            Manifest::parse(&PLUGIN.replace("dir/entry.star", spelling)),
            Err(ManifestError::Entry(decoded.into()))
        );
    }
}

#[test]
fn manifest_checks_activation_and_library_coordinates_independently() {
    let always = Manifest::parse(PLUGIN).unwrap().plugin.unwrap();
    assert_eq!(always.enable, Enable::Always);
    assert_eq!(always.processor(), None);
    assert!(always.library.is_none());

    let processor = PLUGIN.replace(
        "always = true",
        "processor = \"p.Outer$Inner\"\nlibrary = \"p:artifact\"",
    );
    let plugin = Manifest::parse(&processor).unwrap().plugin.unwrap();
    assert_eq!(plugin.processor(), Some("p.Outer$Inner"));
    let library = plugin.library.unwrap();
    assert_eq!(library.coordinate, "p:artifact");
    assert_eq!(library.versions, semver::VersionReq::STAR);
    let versioned = processor + "\nlibrary_versions = \"^2.1\"\n";
    let range = Manifest::parse(&versioned)
        .unwrap()
        .plugin
        .unwrap()
        .library
        .unwrap()
        .versions;
    assert!(range.matches(&semver::Version::new(2, 2, 0)));
    assert!(!range.matches(&semver::Version::new(3, 0, 0)));

    for enable in [
        "",
        "always = false",
        "always = true\nprocessor = \"p.P\"",
        "processor = \"\"",
        "processor = \"p..P\"",
        "processor = \"p/P\"",
    ] {
        assert_eq!(
            Manifest::parse(&PLUGIN.replace("always = true", enable)),
            Err(ManifestError::Enable)
        );
    }
    for coordinate in ["", "group", ":artifact", "group:", "group:artifact:extra"] {
        let text = format!("{PLUGIN}library = \"{coordinate}\"\n");
        assert_eq!(
            Manifest::parse(&text),
            Err(ManifestError::Library(coordinate.into()))
        );
    }
    let text = format!("{PLUGIN}library = \"p:a\"\nlibrary_versions = \"bad\"\n");
    assert!(
        matches!(Manifest::parse(&text), Err(ManifestError::Version { key: "library_versions", value, .. }) if value == "bad")
    );
}

#[test]
fn manifest_checks_required_and_stray_tables() {
    for (text, kind, table) in [
        (PLUGIN.replace("[plugin]\nentry = \"dir/entry.star\"", ""), "plugin", "plugin"),
        (PLUGIN.replace("[enable]\nalways = true", ""), "plugin", "enable"),
        (SCRIPT.replace("[script]\nentry = \"entry.star\"\nname = \"read\"\ndescription = \"Read the class.\"", ""), "script", "script"),
        (SCRIPT.replace("[\"script\"]", "[\"script\", \"transform\"]"), "transform", "transform"),
    ] {
        assert_eq!(Manifest::parse(&text), Err(ManifestError::MissingTable { kind, table }));
    }
    let stray_enable = format!("{SCRIPT}[enable]\nalways = true\n");
    assert_eq!(
        Manifest::parse(&stray_enable),
        Err(ManifestError::StrayKey {
            kind: "plugin",
            key: "enable"
        })
    );
    let stray_transform =
        format!("{SCRIPT}[transform]\nentry = \"x.star\"\nname = \"x\"\ndescription = \"X\"\n");
    assert_eq!(
        Manifest::parse(&stray_transform),
        Err(ManifestError::StrayKey {
            kind: "transform",
            key: "transform"
        })
    );
    assert!(
        matches!(Manifest::parse(&PLUGIN.replace("[\"plugin\"]", "[]")), Err(ManifestError::Kinds(kinds)) if kinds.is_empty())
    );
}

#[test]
fn manifest_version_and_script_stability_errors_are_typed() {
    for key in ["version", "api"] {
        let text = if key == "version" {
            PLUGIN.replace("1.2.3", "bad")
        } else {
            PLUGIN.replace("=2.0.0", "bad")
        };
        assert!(
            matches!(Manifest::parse(&text), Err(ManifestError::Version { key: found, value, .. }) if found == key && value == "bad")
        );
    }
    assert_eq!(
        Manifest::parse(SCRIPT).unwrap().script_stability(),
        Stability::Stable
    );
    let text = |range| SCRIPT.replace("[script]", &format!("script_api = \"{range}\"\n[script]"));
    assert_eq!(
        Manifest::parse(&text("=0.1.0")).unwrap().script_stability(),
        Stability::Experimental
    );
    assert_eq!(Stability::Stable.as_str(), "stable");
    assert_eq!(Stability::Experimental.as_str(), "experimental");
    assert!(Stability::Stable < Stability::Experimental);
    assert!(matches!(
        Manifest::parse(&text(">=0.2")),
        Err(ManifestError::ScriptApi { .. })
    ));
    assert!(matches!(
        Manifest::parse(&text("invalid")),
        Err(ManifestError::Version {
            key: "script_api",
            ..
        })
    ));
    assert!(matches!(
        Manifest::parse(&SCRIPT.replace("Read the class.", " ")),
        Err(ManifestError::ScriptDescription)
    ));
}

#[test]
fn manifest_rejects_unknown_fields_at_each_table_depth() {
    for (text, table) in [
        (PLUGIN, "extension"),
        (PLUGIN, "plugin"),
        (PLUGIN, "enable"),
        (SCRIPT, "script"),
    ] {
        let text = text.replace(&format!("[{table}]"), &format!("[{table}]\nunknown = 17"));
        assert!(
            matches!(Manifest::parse(&text), Err(ManifestError::Toml(message)) if message.contains("unknown"))
        );
    }
    let text = format!(
        "{SCRIPT}[script.args.count]\ntype = \"int\"\ndescription = \"Count.\"\nextra = true\n"
    );
    assert!(
        matches!(Manifest::parse(&text), Err(ManifestError::Toml(message)) if message.contains("extra"))
    );
}

#[test]
fn generated_manifest_ids_round_trip_and_reject_single_character_mutations() {
    // Cover the complete ASCII identifier alphabet in every position and
    // check the length boundary separately from character validation.
    let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789-_";
    for len in 1..=64 {
        let id: String = (0..len)
            .map(|pos| char::from(alphabet[(pos + len) % alphabet.len()]))
            .collect();
        let parsed = Manifest::parse(&PLUGIN.replace("sample", &id)).unwrap();
        assert_eq!(parsed.id.as_str(), id);
        assert_eq!(parsed.plugin.unwrap().entry, "dir/entry.star");
        for (index, bad) in [(0, 'A'), (len / 2, '.'), (len - 1, ' ')] {
            let mut mutated = id.clone();
            mutated.replace_range(index..=index, &bad.to_string());
            assert_eq!(
                Manifest::parse(&PLUGIN.replace("sample", &mutated)),
                Err(ManifestError::Id(mutated))
            );
        }
    }
}

#[test]
fn config_name_and_import_limits_count_utf8_bytes() {
    let manifest = |name: &str, word: &str| {
        PLUGIN.replace(
            "[enable]",
            &format!("config = [\"{name}\"]\nconfig_import = \"{word}\"\n[enable]"),
        )
    };
    let name = "é".repeat(32);
    let word = "é".repeat(16);
    let parsed = Manifest::parse(&manifest(&name, &word))
        .unwrap()
        .plugin
        .unwrap();
    assert_eq!(parsed.config, [name.as_str()]);
    assert_eq!(parsed.config_import.as_deref(), Some(word.as_str()));
    let name_past = format!("{name}x");
    let word_past = format!("{word}x");
    assert_eq!(
        Manifest::parse(&manifest(&name_past, &word)),
        Err(ManifestError::Config(name_past))
    );
    assert_eq!(
        Manifest::parse(&manifest(&name, &word_past)),
        Err(ManifestError::ConfigImport(word_past))
    );
}

#[test]
fn script_manifest_rejects_each_argument_declaration_with_a_typed_error() {
    use vlie_extension_starlark::args::{ArgDeclError, ArgTypeError};

    let valid = format!(
        "{SCRIPT}[script.args.count]\ntype = \"int\"\ndefault = 2\ndescription = \"Count.\"\n"
    );
    let parsed = Manifest::parse(&valid).unwrap().script.unwrap();
    assert_eq!(parsed.args.args()[0].name(), "count");
    assert_eq!(
        parsed.args.args()[0].default_value(),
        Some(&vlie_extension_starlark::args::ArgValue::Int(2))
    );
    assert!(
        matches!(Manifest::parse(&valid.replace("type = \"int\"", "type = \"float\"")), Err(ManifestError::Arg(ArgDeclError::Type { name, reason: ArgTypeError::Unknown(value) })) if name == "count" && value == "float")
    );
    assert!(
        matches!(Manifest::parse(&valid.replace("[script.args.count]", "[script.args.\"not valid\"]")), Err(ManifestError::Arg(ArgDeclError::Name(name))) if name == "not valid")
    );
    assert!(
        matches!(Manifest::parse(&valid.replace("default = 2", "default = \"two\"")), Err(ManifestError::Arg(ArgDeclError::Default { name, .. })) if name == "count")
    );
    assert!(
        matches!(Manifest::parse(&valid.replace("Count.", " ")), Err(ManifestError::Arg(ArgDeclError::Description(name))) if name == "count")
    );
}
