// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The model of an OpenJDK source tree (ADR-0860). OpenJDK builds with its
//! own make files, not Maven or Gradle, so `vlie sync` can't ask its build,
//! and the harness writes `.vlie/project.json` itself: one module for each
//! unit the JDK build compiles, each compiled on an installed JDK of the
//! tree's own feature version. A module's extra javac options and the sources
//! its build leaves out are read from the tree's make files.

pub mod jdk;
mod make;
pub mod settings;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use jdk::installed_jdk;
pub(crate) use settings::make_files;
use settings::{BuildSettings, read_build_settings};

/// Writes the model of the OpenJDK tree at `tree`, whose Java feature version
/// is `feature`, into its `.vlie/project.json`, compiled on the JDK of that
/// version mise installed. It is written on every run, because it costs one
/// walk of the tree and a model that outlived its JDK would name a home that
/// no longer exists. The earlier model goes first, so a failure leaves the
/// tree without one.
pub fn ensure_model(tree: &Path, feature: u8) -> Result<()> {
    let home = std::env::var_os("HOME").context("HOME isn't set, so mise's JDKs can't be found")?;
    let installs = Path::new(&home).join(".local/share/mise/installs/java");
    let tree = tree
        .canonicalize()
        .with_context(|| format!("resolving {}", tree.display()))?;
    let earlier = tree.join(".vlie/project.json");
    match std::fs::remove_file(&earlier) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(e).with_context(|| format!("removing {}", earlier.display()));
        }
        _ => {}
    }
    let Some(jdk) = installed_jdk(&installs, feature) else {
        bail!(
            "no JDK {feature} is installed under {}, so the tree has no JDK to compile on",
            installs.display()
        );
    };
    let mut units = units(&tree, feature, Os::host(), &jdk.modules);
    if units.is_empty() {
        bail!(
            "{} holds no sources of a JDK {feature} tree",
            tree.display()
        );
    }
    read_build_settings(&mut units, &tree, feature, Os::host())?;
    let config = model(&units, &tree, feature, &jdk.home)?;
    vlie_sync_dispatch::write_project_config(&tree, &config)?;
    let _ = writeln!(
        std::io::stdout(),
        "Modeled {}: {} unit(s) on {}",
        tree.display(),
        units.len(),
        jdk.home.display()
    );
    Ok(())
}

/// The operating system whose sources a model compiles: the host's, because
/// the JDK the model compiles on was built for it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    Macos,
}

impl Os {
    pub fn host() -> Self {
        if cfg!(target_os = "macos") {
            Os::Macos
        } else {
            Os::Linux
        }
    }

    /// The name the tree gives the operating system, in its make files and as
    /// the directory of its own sources.
    pub fn name(self) -> &'static str {
        match self {
            Os::Linux => "linux",
            Os::Macos => "macosx",
        }
    }
}

/// The directories relative to the repository root that an OpenJDK tree of
/// feature version `feature` compiles from: `src` from Java 9 on, and
/// `<component>/src` in Java 8. The rest is no unit's sources: jtreg's tests,
/// which jtreg compiles one by one and many of which are meant to fail, and
/// the build's own tools.
pub(crate) fn source_dirs(feature: u8) -> Vec<String> {
    if feature >= 9 {
        return vec!["src".to_string()];
    }
    COMPONENTS
        .iter()
        .map(|(name, _)| format!("{name}/src"))
        .collect()
}

/// The files no module of a tree from JDK 9 on compiles under any of its
/// roots: the descriptor, which would make javac compile the module from
/// source alone and lose the classes the build generates into the JDK's
/// image, and the examples the documentation's snippets read.
const MODULE_SKIPS: [&str; 2] = ["module-info.java", "**/snippet-files/**"];

/// JDK 8's components, each with its roots relative to the tree, its
/// operating system's own first, written `{os}`, then the shared Unix one,
/// `solaris` in JDK 8's layout.
const COMPONENTS: &[(&str, &[&str])] = &[
    ("corba", &["corba/src/share/classes"]),
    ("jaxp", &["jaxp/src"]),
    (
        "jaxws",
        &[
            "jaxws/src/share/jaxws_classes",
            "jaxws/src/share/jaf_classes",
        ],
    ),
    (
        "jdk",
        &[
            "jdk/src/{os}/classes",
            "jdk/src/solaris/classes",
            "jdk/src/share/classes",
        ],
    ),
    ("langtools", &["langtools/src/share/classes"]),
    ("nashorn", &["nashorn/src"]),
];

/// One compilation the JDK build runs. A file in an earlier root hides the
/// file of the same relative path in a later one.
#[derive(Debug, PartialEq, Eq)]
pub struct Unit {
    pub name: String,
    pub roots: Vec<PathBuf>,
    /// Whether the unit is a module of the JDK's own, which its sources patch.
    pub patched: bool,
    build: BuildSettings,
}

/// The units of the tree at `tree` with Java feature version `feature`, for
/// `os`, keeping only the modules `image` names. JDK 9 laid its sources out
/// by module, which JDK 8 has none of, so the layout follows the version.
pub fn units(tree: &Path, feature: u8, os: Os, image: &[String]) -> Vec<Unit> {
    let existing = |paths: Vec<PathBuf>| -> Vec<PathBuf> {
        paths.into_iter().filter(|p| p.is_dir()).collect()
    };
    if feature < 9 {
        return COMPONENTS
            .iter()
            .map(|(name, roots)| Unit {
                name: (*name).to_string(),
                roots: existing(
                    roots
                        .iter()
                        .map(|r| tree.join(r.replace("{os}", os.name())))
                        .collect(),
                ),
                patched: false,
                build: BuildSettings::default(),
            })
            .filter(|u| !u.roots.is_empty())
            .collect();
    }
    let src = tree.join("src");
    let mut modules: Vec<&String> = image.iter().filter(|m| src.join(m).is_dir()).collect();
    modules.sort();
    modules
        .into_iter()
        .map(|module| Unit {
            name: module.clone(),
            roots: existing(
                [os.name(), "unix", "share"]
                    .iter()
                    .map(|dir| src.join(module).join(dir).join("classes"))
                    .collect(),
            ),
            patched: true,
            build: BuildSettings::default(),
        })
        .filter(|u| !u.roots.is_empty())
        .collect()
}

/// The Java files under `root`, as paths relative to it with `/` between
/// their segments, sorted.
fn java_files(root: &Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(root) {
        let entry = entry.with_context(|| format!("listing {}", root.display()))?;
        if !entry.file_type().is_file() || entry.path().extension().is_none_or(|x| x != "java") {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(root)
            .with_context(|| format!("{} isn't under its root", entry.path().display()))?;
        let segments: Vec<_> = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect();
        files.push(segments.join("/"));
    }
    files.sort();
    Ok(files)
}

/// The model of `units`, compiled at `feature` on the JDK at `jdk`. Each
/// unit is a module of its own with no edge to another, because the build
/// compiles each against the JDK's image of the others.
pub fn model(
    units: &[Unit],
    tree: &Path,
    feature: u8,
    jdk: &Path,
) -> Result<vlie_sync_dispatch::ProjectConfig> {
    // JDK 8 ships tool, generated, and extension classes outside `rt.jar`.
    let jdk8_jars: Vec<serde_json::Value> = if feature < 9 {
        [
            "lib/tools.jar",
            "lib/jconsole.jar",
            "lib/dt.jar",
            "lib/sa-jdi.jar",
            "jre/lib/jce.jar",
            "jre/lib/jsse.jar",
            "jre/lib/charsets.jar",
        ]
        .iter()
        .map(|rel| jdk.join(rel))
        .filter(|p| p.is_file())
        .map(|p| {
            let id = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "jdk8".to_string());
            serde_json::json!({
                "id": format!("openjdk:{id}:{feature}"),
                "group": "openjdk",
                "artifact": id,
                "version": feature.to_string(),
                "path": p.display().to_string(),
                "scope": "compile",
            })
        })
        .collect()
    } else {
        Vec::new()
    };
    let jdk8_dep_refs: Vec<serde_json::Value> = (0..jdk8_jars.len())
        .map(|index| serde_json::json!({ "ref": index, "scope": "compile" }))
        .collect();
    let jdk8_classpath: Vec<serde_json::Value> = (0..jdk8_jars.len())
        .map(|index| serde_json::json!({ "ref": index }))
        .collect();

    let modules: Vec<serde_json::Value> = units
        .iter()
        .map(|unit| -> Result<serde_json::Value> {
            let mut hidden: Vec<String> = Vec::new();
            let roots: Vec<serde_json::Value> = unit
                .roots
                .iter()
                .map(|root| -> Result<serde_json::Value> {
                    let files = java_files(root)?;
                    let mut excludes: Vec<String> = if unit.patched {
                        MODULE_SKIPS.iter().map(|s| (*s).to_string()).collect()
                    } else {
                        Vec::new()
                    };
                    excludes.extend(unit.build.root_excludes(tree, root));
                    // OpenJDK 8's `CompileJavaClasses.gmk` excludes the
                    // closed-source SNMP and Ductus packages when closed
                    // sources are absent, as well as Solaris-only NIO classes
                    // on non-Solaris builds.
                    if feature < 9 && unit.name == "jdk" {
                        excludes.extend([
                            "com/sun/jmx/snmp/**".to_string(),
                            "sun/management/snmp/**".to_string(),
                            "sun/dc/**".to_string(),
                            "sun/nio/fs/Solaris*.java".to_string(),
                        ]);
                    }
                    // A file the build leaves out hides no later one.
                    let files: Vec<String> = files
                        .into_iter()
                        .filter(|f| !vlie_sync_dispatch::sync::excluded_by(&excludes, Path::new(f)))
                        .collect();
                    excludes.extend(
                        files
                            .iter()
                            .filter(|f| hidden.binary_search(f).is_ok())
                            .cloned(),
                    );
                    hidden.extend(files);
                    hidden.sort();
                    hidden.dedup();
                    Ok(serde_json::json!({
                        "path": root.display().to_string(),
                        "kind": "source",
                        "language": "java",
                        "excludes": excludes,
                    }))
                })
                .collect::<Result<_>>()?;
            let paths: Vec<String> = unit.roots.iter().map(|r| r.display().to_string()).collect();
            let mut args: Vec<String> = if unit.patched {
                vec![
                    "--patch-module".to_string(),
                    format!("{}={}", unit.name, paths.join(":")),
                ]
            } else {
                Vec::new()
            };
            args.extend(unit.build.args.iter().cloned());
            // No make file says so: the build's javac lets the JDK's own
            // modules use preview APIs.
            if unit.name == "jdk.incubator.vector"
                && feature >= 21
                && !args.iter().any(|a| a == "--enable-preview")
            {
                args.push("--enable-preview".to_string());
            }
            Ok(serde_json::json!({
                "id": unit.name,
                "source_roots": roots,
                "dependency_refs": jdk8_dep_refs,
                "compilations": [{
                    "name": "main",
                    "source_roots": paths,
                    "scopes": [],
                    "java_source": feature,
                    "java_compiler_args": args,
                    "java_home": jdk.display().to_string(),
                    "classpath": jdk8_classpath,
                }],
            }))
        })
        .collect::<Result<_>>()?;
    let config = serde_json::json!({
        "version": vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION,
        "build_system": "openjdk",
        "jar_pool": jdk8_jars,
        "modules": modules,
        "module_edges_complete": true,
    });
    serde_json::from_value(config).context("the OpenJDK model doesn't fit project.json")
}
