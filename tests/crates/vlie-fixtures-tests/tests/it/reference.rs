// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `ReferencePins`, `CompilerPins`, `ProcessorPins`,
//! `FixtureCompiler`, and `ReferencePinsError` (`reference.rs`).

use std::error::Error as _;
use std::path::Path;

use vlie_core::{JavaVersion, KotlinVersion};
use vlie_fixtures::{
    FixtureCompiler, ReferencePins, ReferencePinsError, Verdict, fixture_source_hash,
};

const REFERENCE_PINS: &str = "tests/oracle/reference.toml";

const PINS: &str = "\
[javac]
version = \"25.0.5\"
[javac.releases]
26 = \"26.0.2.1\"

[kotlinc]
version = \"2.5.0\"
[kotlinc.releases]
\"2.0\" = \"2.4.21\"
";

fn verdict(compiler: &str, version: &str, source: &[u8]) -> Verdict {
    Verdict {
        compiler: compiler.into(),
        version: version.into(),
        accepts: true,
        source_hash: fixture_source_hash(source),
        diagnostics: Vec::new(),
    }
}

#[test]
fn reference_pins_load_reads_valid_file_and_reports_read_and_parse_errors() {
    assert_eq!(REFERENCE_PINS, "tests/oracle/reference.toml");

    // Missing root returns `Read` naming the pin file and carrying an io::Error source.
    let err = ReferencePins::load(Path::new("/no/such/vlie/root")).unwrap_err();
    assert!(matches!(err, ReferencePinsError::Read { .. }));
    assert!(err.to_string().contains(REFERENCE_PINS));
    assert!(err.source().is_some());

    // Malformed TOML returns `Parse` naming the pin file and carrying a toml error source.
    let dir = tempfile::tempdir().unwrap();
    let pin_path = dir.path().join(REFERENCE_PINS);
    std::fs::create_dir_all(pin_path.parent().unwrap()).unwrap();
    std::fs::write(&pin_path, "[javac\nnot valid toml").unwrap();
    let err = ReferencePins::load(dir.path()).unwrap_err();
    assert!(matches!(err, ReferencePinsError::Parse { .. }));
    assert!(err.to_string().contains(REFERENCE_PINS));
    assert!(err.source().is_some());

    // Valid TOML loads cleanly.
    std::fs::write(&pin_path, PINS).unwrap();
    let loaded = ReferencePins::load(dir.path()).unwrap();
    assert_eq!(loaded.javac.version, "25.0.5");
    assert_eq!(loaded.kotlinc.version, "2.5.0");
}

#[test]
fn reference_pins_parse_requires_both_compilers_and_defaults_optional_sections() {
    let minimal = "[javac]\nversion = \"27\"\n[kotlinc]\nversion = \"2.5\"\n";
    let pins = ReferencePins::parse(minimal).unwrap();
    assert_eq!(pins.javac.version, "27");
    assert!(pins.javac.releases.is_empty());
    assert_eq!(pins.kotlinc.version, "2.5");
    assert!(pins.kotlinc.releases.is_empty());
    assert_eq!(pins.processors.coordinate("lombok", None), None);

    for invalid in [
        "",
        "[javac]\nversion = \"27\"\n",
        "[kotlinc]\nversion = \"2.5\"\n",
        "[javac]\n[kotlinc]\nversion = \"2.5\"\n",
    ] {
        assert!(
            ReferencePins::parse(invalid).is_err(),
            "accepted {invalid:?}"
        );
    }
}

#[test]
fn compiler_pins_pins_matches_default_and_override_versions_only() {
    let pins = ReferencePins::parse(PINS).unwrap();
    assert!(pins.javac.pins("25.0.5"));
    assert!(pins.javac.pins("26.0.2.1"));
    assert!(!pins.javac.pins("25.0.4"));
    assert!(!pins.javac.pins("26"));

    assert!(pins.kotlinc.pins("2.5.0"));
    assert!(pins.kotlinc.pins("2.4.21"));
    assert!(!pins.kotlinc.pins("2.0"));
    assert!(!pins.kotlinc.pins("2.4.20"));
}

#[test]
fn fixture_compiler_kotlinc_selects_explicit_release_or_minimum_language_and_api_version() {
    let v20 = KotlinVersion::new(2, 0);
    let v23 = KotlinVersion::new(2, 3);

    assert_eq!(
        FixtureCompiler::kotlinc(Some("2.4.20"), Some(v23), Some(v20)),
        FixtureCompiler::KotlincRelease("2.4.20")
    );
    assert_eq!(
        FixtureCompiler::kotlinc(None, Some(v23), Some(v20)),
        FixtureCompiler::Kotlinc(Some(v20))
    );
    assert_eq!(
        FixtureCompiler::kotlinc(None, Some(v20), Some(v23)),
        FixtureCompiler::Kotlinc(Some(v20))
    );
    assert_eq!(
        FixtureCompiler::kotlinc(None, None, Some(v20)),
        FixtureCompiler::Kotlinc(Some(v20))
    );
    assert_eq!(
        FixtureCompiler::kotlinc(None, Some(v23), None),
        FixtureCompiler::Kotlinc(Some(v23))
    );
    assert_eq!(
        FixtureCompiler::kotlinc(None, None, None),
        FixtureCompiler::Kotlinc(None)
    );

    assert_eq!(FixtureCompiler::Javac(None).name(), "javac");
    assert_eq!(
        FixtureCompiler::Javac(Some(JavaVersion(21))).name(),
        "javac"
    );
    assert_eq!(FixtureCompiler::Kotlinc(None).name(), "kotlinc");
    assert_eq!(FixtureCompiler::KotlincRelease("2.4.20").name(), "kotlinc");
}

#[test]
fn version_for_selects_release_override_or_default_for_each_compiler_variant() {
    let pins = ReferencePins::parse(PINS).unwrap();
    let kotlinc = |minor| FixtureCompiler::Kotlinc(Some(KotlinVersion::new(2, minor)));
    assert_eq!(pins.version_for(kotlinc(0)), "2.4.21");
    assert_eq!(pins.version_for(kotlinc(1)), "2.5.0");
    assert_eq!(pins.version_for(FixtureCompiler::Kotlinc(None)), "2.5.0");

    let [old, new] = [0, 3].map(|minor| Some(KotlinVersion::new(2, minor)));
    for (language, api, version) in [
        (new, old, "2.4.21"),
        (None, old, "2.4.21"),
        (new, None, "2.5.0"),
        (None, None, "2.5.0"),
    ] {
        let compiler = FixtureCompiler::kotlinc(None, language, api);
        assert_eq!(pins.version_for(compiler), version);
        let stated = FixtureCompiler::kotlinc(Some("2.4.20"), language, api);
        assert_eq!(pins.version_for(stated), "2.4.20");
    }

    assert_eq!(
        pins.version_for(FixtureCompiler::Javac(Some(JavaVersion(26)))),
        "26.0.2.1"
    );
    assert_eq!(
        pins.version_for(FixtureCompiler::Javac(Some(JavaVersion(21)))),
        "25.0.5"
    );
    assert_eq!(pins.version_for(FixtureCompiler::Javac(None)), "25.0.5");
}

#[test]
fn processor_pins_release_override_replaces_only_its_declared_level_and_id() {
    let pins = ReferencePins::parse(&format!(
        "{PINS}[processors]\nlombok = \"g:lombok:2\"\nother = \"g:other:1\"\n\
         [processors.releases.25]\nlombok = \"g:lombok:1\"\n\
         [processors.releases.21]\nonly21 = \"g:only21:1\"\n"
    ))
    .unwrap();
    let at = |id, level: Option<u8>| pins.processors.coordinate(id, level.map(JavaVersion));
    assert_eq!(at("lombok", None), Some("g:lombok:2"));
    assert_eq!(at("lombok", Some(26)), Some("g:lombok:2"));
    assert_eq!(at("lombok", Some(25)), Some("g:lombok:1"));
    assert_eq!(at("other", Some(25)), Some("g:other:1"));
    assert_eq!(at("only21", Some(21)), Some("g:only21:1"));
    assert_eq!(at("only21", None), None);
    assert_eq!(at("only21", Some(25)), None);
    assert_eq!(at("missing", Some(25)), None);
}

#[test]
fn stale_verdict_checks_compiler_name_version_and_source_hash_in_order() {
    let pins = ReferencePins::parse(PINS).unwrap();
    let at_2_0 = FixtureCompiler::Kotlinc(Some(KotlinVersion::new(2, 0)));
    let source = b"class A\n";
    let stale = |v: &Verdict| pins.stale_verdict(at_2_0, v, source);

    assert_eq!(stale(&verdict("kotlinc", "2.4.21", source)), None);
    assert_eq!(
        stale(&verdict("kotlinc", "2.5.0", source)).as_deref(),
        Some("the verdict was captured with kotlinc 2.5.0, and the reference is kotlinc 2.4.21")
    );
    assert_eq!(
        stale(&verdict("javac", "2.4.21", source)).as_deref(),
        Some("the verdict was captured with javac 2.4.21, and the reference is kotlinc 2.4.21")
    );
    let wrong_hash = stale(&verdict("kotlinc", "2.4.21", b"class B\n")).unwrap();
    assert!(wrong_hash.contains("other source text"), "{wrong_hash}");
    assert!(
        wrong_hash.contains(&fixture_source_hash(source)),
        "{wrong_hash}"
    );

    // Explicit `KotlincRelease` pins against the stated release.
    let stated = FixtureCompiler::KotlincRelease("2.4.20");
    assert_eq!(
        pins.stale_verdict(stated, &verdict("kotlinc", "2.4.20", source), source),
        None
    );
    assert!(
        pins.stale_verdict(stated, &verdict("kotlinc", "2.5.0", source), source)
            .is_some()
    );
    assert!(
        pins.stale_verdict(stated, &verdict("javac", "2.4.20", source), source)
            .is_some()
    );

    // Javac default and release override.
    let javac_26 = FixtureCompiler::Javac(Some(JavaVersion(26)));
    assert_eq!(
        pins.stale_verdict(javac_26, &verdict("javac", "26.0.2.1", source), source),
        None
    );
    assert!(
        pins.stale_verdict(javac_26, &verdict("javac", "25.0.5", source), source)
            .is_some()
    );
}

#[test]
fn reference_pins_load_parses_comments_processors_and_multiple_releases() {
    let dir = tempfile::tempdir().unwrap();
    let pin_path = dir.path().join(REFERENCE_PINS);
    std::fs::create_dir_all(pin_path.parent().unwrap()).unwrap();
    let full_toml = "\
# Workspace reference pins
[javac]
version = \"27.0.1.1\"

[javac.releases]
8 = \"25.0.5\"
11 = \"25.0.5\"
17 = \"26.0.2.1\"

[kotlinc]
version = \"2.5.0\"

[kotlinc.releases]
\"2.0\" = \"2.4.21\"
\"2.1\" = \"2.4.22\"

[processors]
lombok = \"org.projectlombok:lombok:1.18.38\"
immutables = \"org.immutables:value:2.10.1\"

[processors.releases.8]
lombok = \"org.projectlombok:lombok:1.18.30\"

[processors.releases.17]
immutables = \"org.immutables:value:2.10.0\"
";
    std::fs::write(&pin_path, full_toml).unwrap();
    let pins = ReferencePins::load(dir.path()).unwrap();

    for (level, expected) in [
        (None, "27.0.1.1"),
        (Some(8), "25.0.5"),
        (Some(11), "25.0.5"),
        (Some(17), "26.0.2.1"),
        (Some(21), "27.0.1.1"),
        (Some(25), "27.0.1.1"),
    ] {
        let compiler = FixtureCompiler::Javac(level.map(JavaVersion));
        assert_eq!(pins.version_for(compiler), expected, "java level {level:?}");
        assert!(pins.javac.pins(expected), "expected {expected} pinned");
    }

    for (minor, expected) in [
        (None, "2.5.0"),
        (Some(0), "2.4.21"),
        (Some(1), "2.4.22"),
        (Some(2), "2.5.0"),
        (Some(5), "2.5.0"),
    ] {
        let compiler = FixtureCompiler::Kotlinc(minor.map(|m| KotlinVersion::new(2, m)));
        assert_eq!(
            pins.version_for(compiler),
            expected,
            "kotlin minor {minor:?}"
        );
        assert!(pins.kotlinc.pins(expected), "expected {expected} pinned");
    }

    assert_eq!(
        pins.processors.coordinate("lombok", Some(JavaVersion(8))),
        Some("org.projectlombok:lombok:1.18.30")
    );
    assert_eq!(
        pins.processors.coordinate("lombok", Some(JavaVersion(17))),
        Some("org.projectlombok:lombok:1.18.38")
    );
    assert_eq!(
        pins.processors
            .coordinate("immutables", Some(JavaVersion(17))),
        Some("org.immutables:value:2.10.0")
    );
    assert_eq!(
        pins.processors
            .coordinate("immutables", Some(JavaVersion(8))),
        Some("org.immutables:value:2.10.1")
    );
    assert_eq!(
        pins.processors.coordinate("immutables", None),
        Some("org.immutables:value:2.10.1")
    );
}

#[test]
fn reference_pins_load_rejects_directory_as_pin_file() {
    let dir = tempfile::tempdir().unwrap();
    let pin_path = dir.path().join(REFERENCE_PINS);
    std::fs::create_dir_all(&pin_path).unwrap();
    let err = ReferencePins::load(dir.path()).unwrap_err();
    assert!(matches!(err, ReferencePinsError::Read { .. }));
    assert!(err.to_string().contains(REFERENCE_PINS));
}
