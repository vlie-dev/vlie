// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reference compilers `tests/oracle/reference.toml` pins, and whether a
//! fixture's recorded verdict still comes from them.
//!
//! The verdict tool, the oracle and the diagnostics harness read the pins
//! through this module, so they agree on the compiler of each fixture.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{Verdict, fixture_source_hash};
use vlie_core::{JavaVersion, KotlinVersion};

/// The pin file, below the workspace root.
pub const REFERENCE_PINS: &str = "tests/oracle/reference.toml";

/// Why the pins of a workspace can't be read.
#[derive(Debug, thiserror::Error)]
pub enum ReferencePinsError {
    /// The pin file can't be read.
    #[error("cannot read {}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The pin file holds no valid pins.
    #[error("cannot parse {}", path.display())]
    Parse {
        path: PathBuf,
        source: Box<toml::de::Error>,
    },
}

/// The content of `tests/oracle/reference.toml`.
#[derive(Clone, Debug, Deserialize)]
pub struct ReferencePins {
    /// The reference javac, by target release.
    pub javac: CompilerPins,
    /// The reference kotlinc, by language version.
    pub kotlinc: CompilerPins,
    /// The processors of the bundled processor plugins.
    #[serde(default)]
    pub processors: ProcessorPins,
}

/// Each bundled processor plugin's processor, by extension id, as the Maven
/// coordinate `group:artifact:version` of its archive.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ProcessorPins {
    #[serde(flatten)]
    default: BTreeMap<String, String>,
    /// The processors an explicit target release replaces, as an older javac
    /// runs the processor its verdicts were recorded with.
    #[serde(default)]
    releases: BTreeMap<String, BTreeMap<String, String>>,
}

impl ProcessorPins {
    /// The coordinate that extension `id` pins for a fixture at the explicit
    /// target `level`, if the fixture states one.
    pub fn coordinate(&self, id: &str, level: Option<JavaVersion>) -> Option<&str> {
        level
            .and_then(|level| self.releases.get(&level.0.to_string())?.get(id))
            .or_else(|| self.default.get(id))
            .map(String::as_str)
    }
}

/// One compiler's default version and the levels that take another one.
#[derive(Clone, Debug, Deserialize)]
pub struct CompilerPins {
    /// The default version, the newest stable release.
    pub version: String,
    /// The version of each level the default doesn't serve, by the level as a
    /// fixture header spells it, such as `26` or `2.0`.
    #[serde(default)]
    pub releases: BTreeMap<String, String>,
}

impl CompilerPins {
    fn version_for(&self, level: Option<String>) -> &str {
        level
            .and_then(|level| self.releases.get(&level))
            .unwrap_or(&self.version)
    }

    /// Whether some level is pinned to `version`.
    pub fn pins(&self, version: &str) -> bool {
        self.version == version || self.releases.values().any(|pin| pin == version)
    }
}

/// The compiler a fixture's verdict comes from, with the level its header
/// states.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FixtureCompiler<'a> {
    /// javac at the `release:` or `source:` level.
    Javac(Option<JavaVersion>),
    /// kotlinc at the `language-version:` level, or at the older
    /// `api-version:`, as [`FixtureCompiler::kotlinc`] gives it.
    Kotlinc(Option<KotlinVersion>),
    /// The kotlinc release that `kotlin-compiler:` names.
    KotlincRelease(&'a str),
}

impl<'a> FixtureCompiler<'a> {
    /// The kotlinc of a fixture that states this `kotlin-compiler:` release
    /// or, without one, these `language-version:` and `api-version:` levels.
    /// A release refuses an API version it no longer supports as it does a
    /// language version, so the older level selects it.
    pub fn kotlinc(
        release: Option<&'a str>,
        language: Option<KotlinVersion>,
        api: Option<KotlinVersion>,
    ) -> Self {
        release.map_or_else(
            || Self::Kotlinc(language.into_iter().chain(api).min()),
            Self::KotlincRelease,
        )
    }

    /// The compiler's name, as a verdict records it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Javac(_) => "javac",
            Self::Kotlinc(_) | Self::KotlincRelease(_) => "kotlinc",
        }
    }
}

impl ReferencePins {
    /// Reads the pins of the workspace at `root`.
    ///
    /// # Errors
    ///
    /// Returns an error that names the pin file when it can't be read or
    /// holds no valid pins.
    pub fn load(root: &Path) -> Result<Self, ReferencePinsError> {
        let path = root.join(REFERENCE_PINS);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) => return Err(ReferencePinsError::Read { path, source }),
        };
        Self::parse(&text).map_err(|source| ReferencePinsError::Parse {
            path,
            source: Box::new(source),
        })
    }

    /// Parses the text of the pin file.
    ///
    /// # Errors
    ///
    /// Returns an error when `text` isn't TOML or misses a compiler's pins.
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    /// The version that gives `compiler`'s verdicts.
    pub fn version_for<'a>(&'a self, compiler: FixtureCompiler<'a>) -> &'a str {
        match compiler {
            FixtureCompiler::Javac(level) => self
                .javac
                .version_for(level.map(|level| level.0.to_string())),
            FixtureCompiler::Kotlinc(level) => self
                .kotlinc
                .version_for(level.map(|level| level.to_string())),
            FixtureCompiler::KotlincRelease(release) => release,
        }
    }

    /// Why `verdict` can't be trusted for the fixture whose bytes are
    /// `source`, if it can't: it names another compiler or version than the
    /// pins give for `compiler`, or it was captured on other source text.
    pub fn stale_verdict(
        &self,
        compiler: FixtureCompiler<'_>,
        verdict: &Verdict,
        source: &[u8],
    ) -> Option<String> {
        let reference = self.version_for(compiler);
        if verdict.compiler != compiler.name() || verdict.version != reference {
            return Some(format!(
                "the verdict was captured with {} {}, and the reference is {} {reference}",
                verdict.compiler,
                verdict.version,
                compiler.name()
            ));
        }
        let hash = fixture_source_hash(source);
        (verdict.source_hash != hash).then(|| {
            format!(
                "the verdict was captured on other source text (h={}, now h={hash})",
                verdict.source_hash
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
