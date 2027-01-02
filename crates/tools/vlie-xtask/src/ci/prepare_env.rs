// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci prepare-env`: what the test jobs share, in layers.
//!
//! One job fills each layer that the cache lacks, and a test job activates the
//! layers its tests read. A layer holds copies of what `mise` installed. A job
//! that cannot restore a requested layer fills it from the same pins. The
//! versions of the compilers and of the Kotlin libraries come from
//! `tests/oracle/reference.toml`, which the recorded verdicts depend on as well.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, bail, ensure};
use clap::{Args, ValueEnum};
use serde::Deserialize;

use vlie_xtask_core::actions::{self, Message};
use vlie_xtask_core::filesystem::{
    OsFiles, ReadFileSystem,
    effects::{EntryKind, FileSystem},
};
use vlie_xtask_core::workspace::workspace_root;

const REFERENCE: &str = "tests/oracle/reference.toml";
pub const GOLD_TOOLCHAINS: &str = "tests/toolchains/gold";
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
pub enum Layer {
    /// The program that runs the unit tests.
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
pub struct Reference {
    pub javac: Javac,
    pub kotlinc: Kotlinc,
    libraries: BTreeMap<String, Library>,
}

#[derive(Debug, Deserialize)]
pub struct Javac {
    pub version: String,
    pub releases: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Kotlinc {
    pub version: String,
    pub stdlib_sha256: String,
}

#[derive(Debug, Deserialize)]
struct Library {
    version: String,
    sha256: String,
}

/// A JAR to download, and the variable that names it to the tests.
#[derive(Debug, PartialEq, Eq)]
pub struct Jar {
    pub file: String,
    pub variable: &'static str,
    pub path: String,
    pub sha256: String,
}

/// What a step of a job needs to run the tests of its layers.
#[derive(Default)]
pub struct Environment {
    /// The variables that point the tests at a layer.
    pub variables: Vec<(String, PathBuf)>,
    /// The folders for the `PATH`.
    pub paths: Vec<PathBuf>,
}

impl Reference {
    /// Reads the compiler pins from the supplied source.
    pub fn read(files: &dyn ReadFileSystem, root: &Path) -> Result<Self> {
        let text = files
            .read_text(&root.join(REFERENCE))
            .with_context(|| format!("reading {REFERENCE}"))?;
        toml::from_str(&text).with_context(|| format!("parsing {REFERENCE}"))
    }

    pub fn jars(&self) -> Result<Vec<Jar>> {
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
    pub fn environment(&self, directory: &Path, layers: &[Layer]) -> Result<Environment> {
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
pub fn feature(version: &str) -> Result<&str> {
    let feature = version.split('.').next().unwrap_or(version);
    ensure!(
        !feature.is_empty() && feature.bytes().all(|b| b.is_ascii_digit()),
        "{version} is no Java version"
    );
    Ok(feature)
}

/// The pin of the JDK whose javac is `version`: `temurin-<version>`, with the
/// build number after a plus sign.
pub fn pin_of<'a>(pins: &'a [String], version: &str) -> Result<&'a str> {
    let expected = format!("temurin-{version}+");
    pins.iter()
        .find(|pin| pin.starts_with(&expected))
        .map(String::as_str)
        .with_context(|| format!("no JDK is pinned for the javac {version} of {REFERENCE}"))
}

/// The versions of `java` in the `mise.toml` of `directory`.
pub fn java_pins(files: &dyn ReadFileSystem, root: &Path, directory: &str) -> Result<Vec<String>> {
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
    let text = files
        .read_text(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    let config: Config =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(match config.tools.java {
        Pins::One(pin) => vec![pin],
        Pins::Several(pins) => pins,
    })
}

pub(crate) fn run(args: &PrepareEnvArgs) -> Result<()> {
    let root = workspace_root()?;
    let mut files = OsFiles;
    let reference = Reference::read(&files, &root)?;
    if args.activate {
        let environment = activate(&files, &reference, &args.directory, &args.layers)?;
        for (name, value) in environment.variables {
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
        &mut files,
        &mut |command| Ok(command.output()?),
        &root,
        &reference,
        *layer,
        &args.directory.join(layer.name()),
    )
}

/// Validates the whole environment before publishing any Actions variables.
pub fn activate(
    files: &dyn ReadFileSystem,
    reference: &Reference,
    directory: &Path,
    layers: &[Layer],
) -> Result<Environment> {
    for layer in layers {
        let path = directory.join(layer.name());
        ensure!(
            files.is_dir(&path),
            "the layer {} is missing from {}",
            layer.name(),
            directory.display()
        );
    }
    let environment = reference.environment(directory, layers)?;
    for (name, value) in &environment.variables {
        let exists = if name == "KOTLIN_STDLIB" || name.ends_with("_JAR") {
            files.file_len(value).is_some_and(|size| size > 0)
        } else {
            files.is_dir(value)
        };
        ensure!(exists, "{} doesn't exist", value.display());
        actions::write_message(
            &Message::Environment {
                name,
                value: &value.to_string_lossy(),
            },
            |_, _| Ok(()),
        )?;
    }
    for path in &environment.paths {
        ensure!(files.is_dir(path), "{} doesn't exist", path.display());
        actions::write_message(&Message::Path(&path.to_string_lossy()), |_, _| Ok(()))?;
    }
    Ok(environment)
}

/// Fills one test-environment layer through filesystem and command ports,
/// replacing any partially restored directory with a fresh layer.
pub fn fill(
    files: &mut dyn FileSystem,
    run: &mut impl FnMut(&mut Command) -> Result<Output>,
    root: &Path,
    reference: &Reference,
    layer: Layer,
    directory: &Path,
) -> Result<()> {
    match files.entry_kind(directory) {
        Ok(EntryKind::Directory) => files
            .remove_tree(directory)
            .with_context(|| format!("removing incomplete layer {}", directory.display()))?,
        Ok(_) => bail!("{} is not a layer directory", directory.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("reading {}", directory.display()));
        }
    }
    files
        .create_dir_all(directory)
        .with_context(|| format!("creating {}", directory.display()))?;
    match layer {
        Layer::Runner => {
            let program = PathBuf::from(mise(run, root, &["which", "cargo-nextest"])?);
            files
                .copy_file(&program, &directory.join("cargo-nextest"))
                .with_context(|| format!("copying {}", program.display()))?;
        }
        Layer::Jdk => {
            let pins = java_pins(files, root, "")?;
            let pin = pin_of(&pins, &reference.javac.version)?;
            copy_jdk(files, run, root, pin, &directory.join("jdk"))?;
            for jar in reference.jars()? {
                download(run, root, &jar, directory)?;
            }
        }
        Layer::Gold => {
            let pins = java_pins(files, root, GOLD_TOOLCHAINS)?;
            for (feature, version) in &reference.javac.releases {
                let pin = pin_of(&pins, version)?;
                copy_jdk(
                    files,
                    run,
                    &root.join(GOLD_TOOLCHAINS),
                    pin,
                    &directory.join(feature),
                )?;
            }
        }
    }
    Ok(())
}

/// Copies the installed JDK `pin` to `to`, with its links and file modes.
fn copy_jdk(
    files: &mut dyn FileSystem,
    run: &mut impl FnMut(&mut Command) -> Result<Output>,
    directory: &Path,
    pin: &str,
    to: &Path,
) -> Result<()> {
    let from = Path::new(&mise(run, directory, &["where", &format!("java@{pin}")])?).join(".");
    files
        .create_dir_all(to)
        .with_context(|| format!("creating {}", to.display()))?;
    let status = run(Command::new("cp").arg("-R").arg(&from).arg(to))
        .context("running cp")?
        .status;
    ensure!(status.success(), "copying {} failed", from.display());
    Ok(())
}

fn mise(
    run: &mut impl FnMut(&mut Command) -> Result<Output>,
    directory: &Path,
    arguments: &[&str],
) -> Result<String> {
    let output =
        run(Command::new("mise").args(arguments).current_dir(directory)).context("running mise")?;
    ensure!(
        output.status.success(),
        "mise {}: {}",
        arguments.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let path = String::from_utf8(output.stdout)?.trim().to_owned();
    ensure!(
        !path.is_empty() && !path.contains(['\n', '\r', '\0']),
        "mise returned no single path"
    );
    Ok(path)
}

fn download(
    run: &mut impl FnMut(&mut Command) -> Result<Output>,
    root: &Path,
    jar: &Jar,
    directory: &Path,
) -> Result<()> {
    let status = run(Command::new(root.join("tools/download.sh"))
        .args([&jar.file, &jar.sha256])
        .arg(directory.join(&jar.file))
        .args(REPOSITORIES.map(|repository| format!("{repository}/{}", jar.path))))
    .context("running tools/download.sh")?
    .status;
    ensure!(status.success(), "downloading {} failed", jar.file);
    Ok(())
}
