// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci prepare-env`: what the test jobs share, in layers.
//!
//! One job fills each layer that the cache lacks, and a test job activates the
//! layers its tests read. A layer holds copies of what `mise` installed, so a
//! test job installs nothing for it. The versions of the compilers and of the
//! Kotlin libraries come from `tests/oracle/reference.toml`, which the recorded
//! verdicts depend on as well.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use clap::{Args, ValueEnum};
use serde::Deserialize;

use vlie_xtask_core::actions;
use vlie_xtask_core::workspace::workspace_root;

const REFERENCE: &str = "tests/oracle/reference.toml";
const GOLD_TOOLCHAINS: &str = "tests/toolchains/gold";
/// Maven Central, and its mirror for when Central limits the runner's address.
const REPOSITORIES: [&str; 2] = [
    "https://repo.maven.apache.org/maven2",
    "https://maven-central.storage-download.googleapis.com/maven2",
];

#[derive(Args)]
pub(crate) struct PrepareEnvArgs {
    /// The layer to fill, or with `--activate` the layers to use.
    #[arg(long = "layer", value_enum, required = true)]
    layers: Vec<Layer>,
    /// The folder of the layers.
    #[arg(long, env = "TEST_ENVIRONMENT")]
    directory: PathBuf,
    /// Point the steps after this one at the layers instead of filling one.
    #[arg(long)]
    activate: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
enum Layer {
    /// The program that runs the archived tests.
    Runner,
    /// The JDK of the reference javac, and the Kotlin libraries.
    Jdk,
    /// The JDKs of the explicit releases that gold fixtures name.
    Gold,
}

impl Layer {
    fn name(self) -> &'static str {
        match self {
            Self::Runner => "runner",
            Self::Jdk => "jdk",
            Self::Gold => "gold",
        }
    }
}

/// The part of `tests/oracle/reference.toml` that names downloads.
#[derive(Debug, Deserialize)]
struct Reference {
    javac: Javac,
    kotlinc: Kotlinc,
    libraries: BTreeMap<String, Library>,
}

#[derive(Debug, Deserialize)]
struct Javac {
    version: String,
    releases: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Kotlinc {
    version: String,
    stdlib_sha256: String,
}

#[derive(Debug, Deserialize)]
struct Library {
    version: String,
    sha256: String,
}

/// A JAR to download, and the variable that names it to the tests.
#[derive(Debug, PartialEq, Eq)]
struct Jar {
    file: String,
    variable: &'static str,
    path: String,
    sha256: String,
}

/// What a step of a job needs to run the tests of its layers.
#[derive(Default)]
struct Environment {
    /// The variables that point the tests at a layer.
    variables: Vec<(String, PathBuf)>,
    /// The folders for the `PATH`.
    paths: Vec<PathBuf>,
}

impl Reference {
    fn load(root: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(root.join(REFERENCE))
            .with_context(|| format!("reading {REFERENCE}"))?;
        toml::from_str(&text).with_context(|| format!("parsing {REFERENCE}"))
    }

    fn jars(&self) -> Result<Vec<Jar>> {
        let jar = |group: &str, name: &str, version: &str, sha256: &str, variable| Jar {
            file: format!("{name}.jar"),
            variable,
            path: format!("{group}/{name}/{version}/{name}-{version}.jar"),
            sha256: sha256.to_owned(),
        };
        let library = |name: &str, variable| {
            let library = self
                .libraries
                .get(name)
                .with_context(|| format!("{REFERENCE} pins no {name}"))?;
            let group = "org/jetbrains/kotlinx";
            anyhow::Ok(jar(
                group,
                name,
                &library.version,
                &library.sha256,
                variable,
            ))
        };
        Ok(vec![
            jar(
                "org/jetbrains/kotlin",
                "kotlin-stdlib",
                &self.kotlinc.version,
                &self.kotlinc.stdlib_sha256,
                "KOTLIN_STDLIB",
            ),
            library("kotlinx-coroutines-core-jvm", "KOTLINX_COROUTINES_JAR")?,
            library(
                "kotlinx-serialization-core-jvm",
                "KOTLINX_SERIALIZATION_JAR",
            )?,
        ])
    }

    /// The environment of tests that read `layers` below `directory`.
    fn environment(&self, directory: &Path, layers: &[Layer]) -> Result<Environment> {
        let mut environment = Environment::default();
        for layer in layers {
            let layer_directory = directory.join(layer.name());
            match layer {
                Layer::Runner => environment.paths.push(layer_directory),
                Layer::Jdk => {
                    let home = layer_directory.join("jdk");
                    environment.paths.push(home.join("bin"));
                    let feature = feature(&self.javac.version)?;
                    environment
                        .variables
                        .push((format!("VLIE_TEST_JDK_{feature}"), home.clone()));
                    environment.variables.push(("JAVA_HOME".to_owned(), home));
                    for jar in self.jars()? {
                        environment
                            .variables
                            .push((jar.variable.to_owned(), layer_directory.join(jar.file)));
                    }
                }
                Layer::Gold => {
                    for feature in self.javac.releases.keys() {
                        environment.variables.push((
                            format!("VLIE_TEST_JDK_{feature}"),
                            layer_directory.join(feature),
                        ));
                    }
                }
            }
        }
        Ok(environment)
    }
}

/// The feature release of the Java version `version`.
fn feature(version: &str) -> Result<&str> {
    let feature = version.split('.').next().unwrap_or(version);
    ensure!(
        !feature.is_empty() && feature.bytes().all(|b| b.is_ascii_digit()),
        "{version} is no Java version"
    );
    Ok(feature)
}

/// The pin of the JDK whose javac is `version`: `temurin-<version>`, with the
/// build number after a plus sign.
fn pin_of<'a>(pins: &'a [String], version: &str) -> Result<&'a str> {
    let expected = format!("temurin-{version}+");
    pins.iter()
        .find(|pin| pin.starts_with(&expected))
        .map(String::as_str)
        .with_context(|| format!("no JDK is pinned for the javac {version} of {REFERENCE}"))
}

/// The versions of `java` in the `mise.toml` of `directory`.
fn java_pins(root: &Path, directory: &str) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Config {
        tools: Tools,
    }
    #[derive(Deserialize)]
    struct Tools {
        java: Pins,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Pins {
        One(String),
        Several(Vec<String>),
    }
    let path = root.join(directory).join("mise.toml");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let config: Config =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(match config.tools.java {
        Pins::One(pin) => vec![pin],
        Pins::Several(pins) => pins,
    })
}

pub(crate) fn run(args: &PrepareEnvArgs) -> Result<()> {
    let root = workspace_root()?;
    let reference = Reference::load(&root)?;
    if args.activate {
        for layer in &args.layers {
            let directory = args.directory.join(layer.name());
            ensure!(
                directory.is_dir(),
                "the layer {} is missing from {}",
                layer.name(),
                args.directory.display()
            );
        }
        let environment = reference.environment(&args.directory, &args.layers)?;
        for (name, value) in environment.variables {
            ensure!(value.exists(), "{} doesn't exist", value.display());
            actions::environment(&name, &value.to_string_lossy())?;
        }
        for path in environment.paths {
            actions::path(&path.to_string_lossy())?;
        }
        return Ok(());
    }
    let [layer] = args.layers.as_slice() else {
        bail!("one layer is filled at a time");
    };
    fill(
        &root,
        &reference,
        *layer,
        &args.directory.join(layer.name()),
    )
}

fn fill(root: &Path, reference: &Reference, layer: Layer, directory: &Path) -> Result<()> {
    std::fs::create_dir_all(directory)
        .with_context(|| format!("creating {}", directory.display()))?;
    match layer {
        Layer::Runner => {
            let program = PathBuf::from(mise(root, &["which", "cargo-nextest"])?);
            std::fs::copy(&program, directory.join("cargo-nextest"))
                .with_context(|| format!("copying {}", program.display()))?;
        }
        Layer::Jdk => {
            let pins = java_pins(root, "")?;
            let pin = pin_of(&pins, &reference.javac.version)?;
            copy_jdk(root, pin, &directory.join("jdk"))?;
            for jar in reference.jars()? {
                download(root, &jar, directory)?;
            }
        }
        Layer::Gold => {
            let pins = java_pins(root, GOLD_TOOLCHAINS)?;
            for (feature, version) in &reference.javac.releases {
                let pin = pin_of(&pins, version)?;
                copy_jdk(&root.join(GOLD_TOOLCHAINS), pin, &directory.join(feature))?;
            }
        }
    }
    Ok(())
}

/// Copies the installed JDK `pin` to `to`, with its links and file modes.
fn copy_jdk(directory: &Path, pin: &str, to: &Path) -> Result<()> {
    let from = Path::new(&mise(directory, &["where", &format!("java@{pin}")])?).join(".");
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    let status = Command::new("cp")
        .arg("-R")
        .arg(&from)
        .arg(to)
        .status()
        .context("running cp")?;
    ensure!(status.success(), "copying {} failed", from.display());
    Ok(())
}

fn mise(directory: &Path, arguments: &[&str]) -> Result<String> {
    let output = Command::new("mise")
        .args(arguments)
        .current_dir(directory)
        .output()
        .context("running mise")?;
    ensure!(
        output.status.success(),
        "mise {}: {}",
        arguments.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn download(root: &Path, jar: &Jar, directory: &Path) -> Result<()> {
    let status = Command::new(root.join("tools/download.sh"))
        .args([&jar.file, &jar.sha256])
        .arg(directory.join(&jar.file))
        .args(REPOSITORIES.map(|repository| format!("{repository}/{}", jar.path)))
        .status()
        .context("running tools/download.sh")?;
    ensure!(status.success(), "downloading {} failed", jar.file);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The harness judges a fixture by the javac that recorded its verdict.
    #[test]
    fn a_jdk_is_pinned_for_every_reference_javac() {
        let root = workspace_root().expect("the workspace");
        let reference = Reference::load(&root).expect("the reference compilers");
        let default = java_pins(&root, "").expect("the root pins");
        pin_of(&default, &reference.javac.version).expect("the default JDK");
        let gold = java_pins(&root, GOLD_TOOLCHAINS).expect("the pins of the gold tests");
        assert_eq!(gold.len(), reference.javac.releases.len());
        for (feature_release, version) in &reference.javac.releases {
            pin_of(&gold, version).expect("the JDK of an explicit release");
            assert_eq!(feature(version).expect("a version"), feature_release);
        }
    }

    #[test]
    fn a_pin_matches_the_whole_version() {
        let pins = ["temurin-26.0.2.1+1", "temurin-25.0.5+8.0.LTS"].map(str::to_owned);
        assert_eq!(pin_of(&pins, "25.0.5").expect("a pin"), pins[1]);
        assert!(pin_of(&pins, "26.0.2").is_err());
        assert!(pin_of(&pins, "27.0.1.1").is_err());
    }

    #[test]
    fn the_reference_names_each_jar_with_its_checksum() {
        let root = workspace_root().expect("the workspace");
        let reference = Reference::load(&root).expect("the reference compilers");
        let jars = reference.jars().expect("the JARs");
        assert_eq!(jars.len(), 3);
        let version = &reference.kotlinc.version;
        assert_eq!(
            jars[0].path,
            format!("org/jetbrains/kotlin/kotlin-stdlib/{version}/kotlin-stdlib-{version}.jar")
        );
        for jar in jars {
            assert_eq!(jar.sha256.len(), 64, "{}", jar.file);
        }
    }

    #[test]
    fn a_job_sees_only_the_layers_it_activates() {
        let root = workspace_root().expect("the workspace");
        let reference = Reference::load(&root).expect("the reference compilers");
        let names = |layers: &[Layer]| -> Vec<String> {
            let environment = reference
                .environment(Path::new("/env"), layers)
                .expect("an environment");
            environment
                .variables
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };
        assert!(names(&[Layer::Runner]).is_empty());
        let jdk = names(&[Layer::Runner, Layer::Jdk]);
        assert!(jdk.contains(&"JAVA_HOME".to_owned()) && jdk.contains(&"KOTLIN_STDLIB".to_owned()));
        assert!(!jdk.contains(&"VLIE_TEST_JDK_25".to_owned()));
        assert_eq!(
            names(&[Layer::Gold]),
            ["VLIE_TEST_JDK_25", "VLIE_TEST_JDK_26"]
        );
        let environment = reference
            .environment(Path::new("/env"), &[Layer::Runner, Layer::Jdk])
            .expect("an environment");
        assert_eq!(
            environment.paths,
            [
                PathBuf::from("/env/runner"),
                PathBuf::from("/env/jdk/jdk/bin")
            ]
        );
    }
}
