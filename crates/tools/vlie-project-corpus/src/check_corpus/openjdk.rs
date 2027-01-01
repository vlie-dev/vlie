// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The model of an OpenJDK source tree (ADR-0860). OpenJDK builds with its
//! own make files, not Maven or Gradle, so `vlie sync` can't ask its build,
//! and the harness writes `.vlie/project.json` itself: one module for each
//! unit the JDK build compiles, each compiled on an installed JDK of the
//! tree's own feature version. A module's extra javac options and the sources
//! its build leaves out are read from the tree's make files.

mod jdk;
mod make;
mod settings;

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
pub(crate) fn ensure_model(tree: &Path, feature: u8) -> Result<()> {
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
    let home = std::env::var_os("HOME").context("HOME isn't set, so mise's JDKs can't be found")?;
    let installs = Path::new(&home).join(".local/share/mise/installs/java");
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
pub(crate) enum Os {
    Linux,
    Macos,
}

impl Os {
    fn host() -> Self {
        if cfg!(target_os = "macos") {
            Os::Macos
        } else {
            Os::Linux
        }
    }

    /// The name the tree gives the operating system, in its make files and as
    /// the directory of its own sources.
    fn name(self) -> &'static str {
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
struct Unit {
    name: String,
    roots: Vec<PathBuf>,
    /// Whether the unit is a module of the JDK's own, which its sources patch.
    patched: bool,
    build: BuildSettings,
}

/// The units of the tree at `tree` with Java feature version `feature`, for
/// `os`, keeping only the modules `image` names. JDK 9 laid its sources out
/// by module, which JDK 8 has none of, so the layout follows the version.
fn units(tree: &Path, feature: u8, os: Os, image: &[String]) -> Vec<Unit> {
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
fn model(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "class A {}").unwrap();
    }

    fn strings(paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|p| p.display().to_string()).collect()
    }

    /// A tree from JDK 9 on has one unit per module the JDK image holds,
    /// reading the host's directory, then `unix`, then `share`.
    #[test]
    fn a_modular_tree_has_a_unit_for_each_module_of_the_image() {
        let tree = tempfile::tempdir().unwrap();
        let src = tree.path().join("src");
        write(&src.join("java.base/share/classes/java/lang/Object.java"));
        write(&src.join("java.base/unix/classes/java/io/UnixFileSystem.java"));
        write(&src.join("java.base/linux/classes/sun/nio/ch/EPoll.java"));
        write(&src.join("java.base/windows/classes/java/io/WinNTFileSystem.java"));
        write(&src.join("java.base/macosx/classes/sun/nio/ch/KQueue.java"));
        write(&src.join("java.logging/share/classes/java/util/logging/Logger.java"));
        write(&src.join("jdk.graal.compiler/share/classes/A.java"));
        let image = ["java.base".to_string(), "java.logging".to_string()];

        let linux = units(tree.path(), 25, Os::Linux, &image);

        let names: Vec<&str> = linux.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["java.base", "java.logging"]);
        assert_eq!(
            strings(&linux[0].roots),
            [
                src.join("java.base/linux/classes"),
                src.join("java.base/unix/classes"),
                src.join("java.base/share/classes"),
            ]
            .map(|p| p.display().to_string())
        );
        assert!(linux.iter().all(|u| u.patched));
        let mac = units(tree.path(), 25, Os::Macos, &image);
        assert_eq!(mac[0].roots[0], src.join("java.base/macosx/classes"));
    }

    /// JDK 8 has no modules: its units are the repository's components,
    /// whose classes JDK 8's own classes don't patch.
    #[test]
    fn a_jdk_8_tree_has_a_unit_for_each_component() {
        let tree = tempfile::tempdir().unwrap();
        let root = tree.path();
        write(&root.join("jdk/src/share/classes/java/lang/Object.java"));
        write(&root.join("jdk/src/solaris/classes/java/io/UnixFileSystem.java"));
        write(&root.join("jdk/src/linux/classes/sun/nio/ch/EPoll.java"));
        write(&root.join("corba/src/share/classes/org/omg/CORBA/ORB.java"));
        write(&root.join("jaxp/src/javax/xml/XMLConstants.java"));
        write(&root.join("jaxws/src/share/jaxws_classes/javax/xml/ws/Service.java"));
        write(&root.join("jaxws/src/share/jaf_classes/javax/activation/DataSource.java"));
        write(&root.join("langtools/src/share/classes/com/sun/tools/javac/Main.java"));
        write(&root.join("nashorn/src/jdk/nashorn/api/scripting/JSObject.java"));

        let units = units(root, 8, Os::Linux, &[]);

        let names: Vec<&str> = units.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(
            names,
            ["corba", "jaxp", "jaxws", "jdk", "langtools", "nashorn"]
        );
        let jdk = units.iter().find(|u| u.name == "jdk").unwrap();
        assert_eq!(
            strings(&jdk.roots),
            [
                root.join("jdk/src/linux/classes"),
                root.join("jdk/src/solaris/classes"),
                root.join("jdk/src/share/classes"),
            ]
            .map(|p| p.display().to_string())
        );
        assert!(units.iter().all(|u| !u.patched));
    }

    /// A module compiles its roots patched into the JDK's own copy, without
    /// its `module-info.java` or its documentation's snippet files, each
    /// file once: an operating system's file hides the shared one of the same
    /// path, as the JDK build compiles it.
    #[test]
    fn a_module_is_patched_and_compiles_each_file_once() {
        let tree = tempfile::tempdir().unwrap();
        let src = tree.path().join("src/java.base");
        write(&src.join("share/classes/module-info.java"));
        write(&src.join("share/classes/java/lang/snippet-files/PackageSnippets.java"));
        write(&src.join("share/classes/java/lang/Object.java"));
        write(&src.join("share/classes/java/net/DefaultInterface.java"));
        write(&src.join("unix/classes/java/net/DefaultInterface.java"));
        write(&src.join("linux/classes/java/net/DefaultInterface.java"));
        let image = ["java.base".to_string()];
        let jdk = tree.path().join("jdk-25");

        let units = units(tree.path(), 25, Os::Linux, &image);
        let config = model(&units, tree.path(), 25, &jdk).unwrap();

        let module = &config.modules[0];
        assert_eq!(module.id, "java.base");
        let excludes: Vec<(String, Vec<String>)> = module
            .source_roots
            .iter()
            .map(|r| (r.path.clone(), r.excludes.clone()))
            .collect();
        let skipped = |overridden: &[&str]| -> Vec<String> {
            ["module-info.java", "**/snippet-files/**"]
                .iter()
                .chain(overridden)
                .map(|s| (*s).to_string())
                .collect()
        };
        assert_eq!(
            excludes,
            [
                (src.join("linux/classes"), skipped(&[])),
                (
                    src.join("unix/classes"),
                    skipped(&["java/net/DefaultInterface.java"])
                ),
                (
                    src.join("share/classes"),
                    skipped(&["java/net/DefaultInterface.java"])
                ),
            ]
            .map(|(p, e)| (p.display().to_string(), e))
        );
        let compilation = &module.compilations[0];
        assert_eq!(compilation.java_source, Some(25));
        assert_eq!(compilation.java_home, Some(jdk.display().to_string()));
        let patch = format!(
            "java.base={}:{}:{}",
            src.join("linux/classes").display(),
            src.join("unix/classes").display(),
            src.join("share/classes").display()
        );
        assert_eq!(
            compilation.java_compiler_args,
            Some(vec!["--patch-module".to_string(), patch])
        );
        assert!(config.module_deps_complete());
        assert!(module.module_deps.is_empty());
    }

    /// A JDK 8 component compiles at level 8 on JDK 8, with no option.
    #[test]
    fn a_component_compiles_at_its_level_without_options() {
        let tree = tempfile::tempdir().unwrap();
        write(&tree.path().join("langtools/src/share/classes/A.java"));
        let jdk = tree.path().join("jdk-8");

        let units = units(tree.path(), 8, Os::Linux, &[]);
        let config = model(&units, tree.path(), 8, &jdk).unwrap();

        let compilation = &config.modules[0].compilations[0];
        assert_eq!(compilation.java_source, Some(8));
        assert_eq!(compilation.java_home, Some(jdk.display().to_string()));
        assert_eq!(compilation.java_compiler_args, Some(vec![]));
        assert!(config.modules[0].source_roots[0].excludes.is_empty());
    }

    #[test]
    fn bug_1028_openjdk_exclusions_jdk8_jars_and_vector_preview() {
        let tree = tempfile::tempdir().unwrap();
        write(
            &tree
                .path()
                .join("jdk/src/share/classes/java/lang/Object.java"),
        );
        write(&tree.path().join("langtools/src/share/classes/A.java"));
        let jdk8 = tree.path().join("jdk-8");
        std::fs::create_dir_all(jdk8.join("lib")).unwrap();
        std::fs::create_dir_all(jdk8.join("jre/lib")).unwrap();
        let generated_class_jars = ["lib/jconsole.jar", "lib/dt.jar", "lib/sa-jdi.jar"];
        for jar in ["lib/tools.jar"].into_iter().chain(generated_class_jars) {
            std::fs::write(jdk8.join(jar), b"").unwrap();
        }
        std::fs::write(jdk8.join("jre/lib/jce.jar"), b"").unwrap();

        let units8 = units(tree.path(), 8, Os::Linux, &[]);
        let config8 = model(&units8, tree.path(), 8, &jdk8).unwrap();
        assert_eq!(config8.modules.len(), 2);
        let jdk_mod = &config8.modules[0];
        assert!(
            jdk_mod.source_roots[0]
                .excludes
                .iter()
                .any(|e| e == "com/sun/jmx/snmp/**"),
            "JDK 8 jdk unit must exclude closed-source SNMP packages: {:?}",
            jdk_mod.source_roots[0].excludes
        );
        assert!(
            config8
                .jar_pool
                .iter()
                .any(|j| j.path.ends_with("lib/tools.jar")),
            "JDK 8 model must include lib/tools.jar when present: {:?}",
            config8.jar_pool
        );
        for jar in generated_class_jars {
            let index = config8
                .jar_pool
                .iter()
                .position(|entry| entry.path.ends_with(jar))
                .unwrap_or_else(|| panic!("{jar} is missing from the JDK 8 jar pool"));
            for module in &config8.modules {
                assert!(
                    module.compilations[0]
                        .classpath
                        .contains(&vlie_sync_dispatch::ClasspathItem::Archive { index }),
                    "{jar} is missing from the {} classpath",
                    module.id
                );
            }
        }

        let tree21 = tempfile::tempdir().unwrap();
        write(
            &tree21.path().join(
                "src/jdk.incubator.vector/share/classes/jdk/incubator/vector/ByteVector.java",
            ),
        );
        let units21 = units(
            tree21.path(),
            21,
            Os::Linux,
            &["jdk.incubator.vector".to_string()],
        );
        let config21 = model(&units21, tree21.path(), 21, &tree21.path().join("jdk-21")).unwrap();
        assert!(
            config21.modules[0].compilations[0]
                .java_compiler_args
                .as_deref()
                .is_some_and(|a| a.iter().any(|x| x == "--enable-preview")),
            "JDK 21 jdk.incubator.vector must pass --enable-preview: {:?}",
            config21.modules[0].compilations[0].java_compiler_args
        );
    }

    /// REQ-7077: a tree without a JDK of its version has no model, and an
    /// earlier run's doesn't stand in for one.
    #[test]
    fn a_tree_without_its_jdk_loses_an_earlier_model() {
        let tree = tempfile::tempdir().unwrap();
        let earlier = tree.path().join(".vlie/project.json");
        write(&earlier);
        let error = ensure_model(tree.path(), 99).unwrap_err().to_string();
        assert!(error.contains("JDK 99"), "{error}");
        assert!(!earlier.exists());
    }

    /// REQ-7076: a root that can't be walked is an error, because the files
    /// it hides from later roots are unknown.
    #[test]
    fn a_root_that_cannot_be_read_is_an_error() {
        let tree = tempfile::tempdir().unwrap();
        let root = tree.path().join("src/java.base/share/classes");
        write(&root.join("A.java"));
        let units = units(tree.path(), 25, Os::Linux, &["java.base".to_string()]);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(model(&units, tree.path(), 25, &tree.path().join("jdk")).is_err());
    }
}
