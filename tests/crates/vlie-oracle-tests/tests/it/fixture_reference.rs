// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::Path;
    use vlie_core::{JavaVersion, KotlinVersion};
    use vlie_fixtures::{
        FixtureCompiler, ReferencePins, ReferencePinsError, Verdict, fixture_source_hash,
    };

    const PINS: &str = "[javac]\nversion = \"25.0.5\"\n[javac.releases]\n26 = \"26.0.2.1\"\n\
                        [kotlinc]\nversion = \"2.5.0\"\n[kotlinc.releases]\n\"2.0\" = \"2.4.21\"\n";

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
    fn a_missing_pin_file_is_named() {
        let error = ReferencePins::load(Path::new("no-such-root")).unwrap_err();
        assert!(matches!(error, ReferencePinsError::Read { .. }));
        assert!(error.to_string().contains("reference.toml"));
    }

    #[test]
    fn the_level_selects_the_pinned_version() {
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
        let javac = FixtureCompiler::Javac(Some(JavaVersion(26)));
        assert_eq!(pins.version_for(javac), "26.0.2.1");
        assert_eq!(pins.version_for(FixtureCompiler::Javac(None)), "25.0.5");
    }

    #[test]
    fn a_release_replaces_the_processor_of_its_level_only() {
        let pins = ReferencePins::parse(&format!(
            "{PINS}[processors]\nlombok = \"g:lombok:2\"\nother = \"g:other:1\"\n\
             [processors.releases.25]\nlombok = \"g:lombok:1\"\n"
        ))
        .unwrap();
        let at = |id, level: Option<u8>| pins.processors.coordinate(id, level.map(JavaVersion));
        assert_eq!(at("lombok", None), Some("g:lombok:2"));
        assert_eq!(at("lombok", Some(26)), Some("g:lombok:2"));
        assert_eq!(at("lombok", Some(25)), Some("g:lombok:1"));
        assert_eq!(at("other", Some(25)), Some("g:other:1"));
        assert_eq!(at("missing", Some(25)), None);
    }

    #[test]
    fn a_verdict_of_another_compiler_than_the_level_gives_is_stale() {
        let pins = ReferencePins::parse(PINS).unwrap();
        let at_2_0 = FixtureCompiler::Kotlinc(Some(KotlinVersion::new(2, 0)));
        let source = b"class A\n";
        let stale = |v: &Verdict| pins.stale_verdict(at_2_0, v, source);
        assert_eq!(stale(&verdict("kotlinc", "2.4.21", source)), None);
        assert_eq!(
            stale(&verdict("kotlinc", "2.5.0", source)).as_deref(),
            Some(
                "the verdict was captured with kotlinc 2.5.0, and the reference is kotlinc 2.4.21"
            )
        );
        assert!(stale(&verdict("javac", "2.4.21", source)).is_some());
        assert!(stale(&verdict("kotlinc", "2.4.21", b"class B\n")).is_some());

        let stated = FixtureCompiler::KotlincRelease("2.4.20");
        let stale = |v: &Verdict| pins.stale_verdict(stated, v, source);
        assert_eq!(stale(&verdict("kotlinc", "2.4.20", source)), None);
        assert!(stale(&verdict("kotlinc", "2.5.0", source)).is_some());
        assert!(stale(&verdict("javac", "2.4.20", source)).is_some());
    }
}
