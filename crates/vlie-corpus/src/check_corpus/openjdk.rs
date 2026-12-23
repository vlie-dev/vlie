// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The model of an OpenJDK source tree (ADR-0860). OpenJDK builds with its
//! own make files, not Maven or Gradle, so `vlie sync` can't ask its build,
//! and the harness writes `.vlie/project.json` itself: one module for each
//! unit the JDK build compiles, each compiled on an installed JDK of the
//! tree's own feature version.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// Writes the model of the OpenJDK tree at `tree`, whose Java feature version
/// is `feature`, into its `.vlie/project.json`, compiled on the JDK of that
/// version mise installed. It is written on every run, because it costs one
/// walk of the tree and a model that outlived its JDK would name a home that
/// no longer exists.
pub(crate) fn ensure_model(tree: &Path, feature: u8) -> Result<()> {
    let tree = tree
        .canonicalize()
        .with_context(|| format!("resolving {}", tree.display()))?;
    let home = std::env::var_os("HOME").context("HOME isn't set, so mise's JDKs can't be found")?;
    let installs = Path::new(&home).join(".local/share/mise/installs/java");
    let Some(jdk) = installed_jdk(&installs, feature) else {
        bail!(
            "no JDK {feature} is installed under {}, so the tree has no JDK to compile on",
            installs.display()
        );
    };
    let units = units(&tree, feature, Os::host(), &jdk.modules);
    if units.is_empty() {
        bail!(
            "{} holds no sources of a JDK {feature} tree",
            tree.display()
        );
    }
    let config = model(&units, feature, &jdk.home)?;
    vlie_project::write_project_config(&tree, &config)?;
    println!(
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

    /// The directory of the operating system's own sources in a tree.
    fn dir(self) -> &'static str {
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
                        .map(|r| tree.join(r.replace("{os}", os.dir())))
                        .collect(),
                ),
                patched: false,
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
                [os.dir(), "unix", "share"]
                    .iter()
                    .map(|dir| src.join(module).join(dir).join("classes"))
                    .collect(),
            ),
            patched: true,
        })
        .filter(|u| !u.roots.is_empty())
        .collect()
}

/// The Java files under `root`, as paths relative to it with `/` between
/// their segments, sorted.
fn java_files(root: &Path) -> Vec<String> {
    let mut files: Vec<String> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "java"))
        .filter_map(|e| {
            let relative = e.path().strip_prefix(root).ok()?;
            Some(
                relative
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        })
        .collect();
    files.sort();
    files
}

/// The model of `units`, compiled at `feature` on the JDK at `jdk`. Each
/// unit is a module of its own with no edge to another, because the build
/// compiles each against the JDK's image of the others.
fn model(units: &[Unit], feature: u8, jdk: &Path) -> Result<vlie_project::ProjectConfig> {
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
        .map(|unit| {
            let mut hidden: Vec<String> = Vec::new();
            let roots: Vec<serde_json::Value> = unit
                .roots
                .iter()
                .map(|root| {
                    let files = java_files(root);
                    let mut excludes: Vec<String> = if unit.patched {
                        MODULE_SKIPS.iter().map(|s| (*s).to_string()).collect()
                    } else {
                        Vec::new()
                    };
                    // OpenJDK 11's `CompileJavaModules.gmk` excludes GraalVM's
                    // mx test, JTT, and microbenchmark subprojects from
                    // `jdk.internal.vm.compiler`.
                    if unit.name == "jdk.internal.vm.compiler" {
                        excludes.extend([
                            "*.test/**".to_string(),
                            "*.jtt/**".to_string(),
                            "*.microbenchmarks/**".to_string(),
                            "*.micro.benchmarks/**".to_string(),
                            "*.bench/**".to_string(),
                        ]);
                    }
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
                    excludes.extend(
                        files
                            .iter()
                            .filter(|f| hidden.binary_search(f).is_ok())
                            .cloned(),
                    );
                    hidden.extend(files);
                    hidden.sort();
                    hidden.dedup();
                    serde_json::json!({
                        "path": root.display().to_string(),
                        "kind": "source",
                        "language": "java",
                        "excludes": excludes,
                    })
                })
                .collect();
            let paths: Vec<String> = unit.roots.iter().map(|r| r.display().to_string()).collect();
            let mut args: Vec<String> = if unit.patched {
                vec![
                    "--patch-module".to_string(),
                    format!("{}={}", unit.name, paths.join(":")),
                ]
            } else {
                Vec::new()
            };
            if unit.name == "jdk.incubator.vector" && feature >= 21 {
                args.push("--enable-preview".to_string());
            }
            serde_json::json!({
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
            })
        })
        .collect();
    let config = serde_json::json!({
        "version": vlie_project::sync::PROJECT_CONFIG_VERSION,
        "build_system": "openjdk",
        "jar_pool": jdk8_jars,
        "modules": modules,
        "module_edges_complete": true,
    });
    serde_json::from_value(config).context("the OpenJDK model doesn't fit project.json")
}

/// An installed JDK: its home and the modules its image holds.
#[derive(Debug)]
struct InstalledJdk {
    home: PathBuf,
    modules: Vec<String>,
}

/// The JDK of feature version `feature` installed under `installs`, the
/// first by name among the distinct homes there, which mise links under
/// several version aliases. Its `release` file gives its version, as
/// `JAVA_VERSION="25.0.5.1"` or JDK 8's `"1.8.0_472"`, and the modules its
/// image holds.
fn installed_jdk(installs: &Path, feature: u8) -> Option<InstalledJdk> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(installs)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    let mut seen = std::collections::BTreeSet::new();
    entries.into_iter().find_map(|entry| {
        let home = entry.canonicalize().ok()?;
        if !seen.insert(home.clone()) || !home.join("bin/java").is_file() {
            return None;
        }
        let release = std::fs::read_to_string(home.join("release")).ok()?;
        let value = |key: &str| {
            release.lines().find_map(|line| {
                line.strip_prefix(key)?
                    .strip_prefix("=")
                    .map(|v| v.trim().trim_matches('"').to_string())
            })
        };
        let version = value("JAVA_VERSION")?;
        let version = version.strip_prefix("1.").unwrap_or(&version);
        let found: u8 = version.split(['.', '_']).next()?.parse().ok()?;
        (found == feature).then(|| InstalledJdk {
            home,
            modules: value("MODULES")
                .map(|m| m.split_whitespace().map(str::to_string).collect())
                .unwrap_or_default(),
        })
    })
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
        let config = model(&units, 25, &jdk).unwrap();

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
        let config = model(&units, 8, &jdk).unwrap();

        let compilation = &config.modules[0].compilations[0];
        assert_eq!(compilation.java_source, Some(8));
        assert_eq!(compilation.java_home, Some(jdk.display().to_string()));
        assert_eq!(compilation.java_compiler_args, Some(vec![]));
        assert!(config.modules[0].source_roots[0].excludes.is_empty());
    }

    /// The JDK a tree compiles on is an installed one of its own feature
    /// version, read from the `release` file every JDK carries.
    #[test]
    fn a_tree_compiles_on_an_installed_jdk_of_its_feature_version() {
        let installs = tempfile::tempdir().unwrap();
        for (dir, version) in [
            ("temurin-21", "21.0.13.1"),
            ("temurin-25.0.5.1+2", "25.0.5.1"),
            ("zulu-8", "1.8.0_472"),
        ] {
            let home = installs.path().join(dir);
            std::fs::create_dir_all(home.join("bin")).unwrap();
            std::fs::write(home.join("bin/java"), "").unwrap();
            std::fs::write(
                home.join("release"),
                format!("JAVA_VERSION=\"{version}\"\nMODULES=\"java.base java.logging\"\n"),
            )
            .unwrap();
        }

        let jdk = installed_jdk(installs.path(), 25).unwrap();
        assert_eq!(
            jdk.home,
            installs
                .path()
                .join("temurin-25.0.5.1+2")
                .canonicalize()
                .unwrap()
        );
        assert_eq!(jdk.modules, ["java.base", "java.logging"]);
        assert_eq!(
            installed_jdk(installs.path(), 8).unwrap().home,
            installs.path().join("zulu-8").canonicalize().unwrap()
        );
        assert!(installed_jdk(installs.path(), 11).is_none());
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
        let config8 = model(&units8, 8, &jdk8).unwrap();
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
                        .contains(&vlie_project::ClasspathItem::Archive { index }),
                    "{jar} is missing from the {} classpath",
                    module.id
                );
            }
        }

        let tree11 = tempfile::tempdir().unwrap();
        write(&tree11.path().join(
            "src/jdk.internal.vm.compiler/share/classes/org.graalvm.compiler.core.test/src/T.java",
        ));
        write(
            &tree11.path().join(
                "src/jdk.incubator.vector/share/classes/jdk/incubator/vector/ByteVector.java",
            ),
        );
        let units11 = units(
            tree11.path(),
            11,
            Os::Linux,
            &["jdk.internal.vm.compiler".to_string()],
        );
        let config11 = model(&units11, 11, &tree11.path().join("jdk-11")).unwrap();
        assert!(
            config11.modules[0].source_roots[0]
                .excludes
                .iter()
                .any(|e| e == "*.test/**"),
            "JDK 11 jdk.internal.vm.compiler must exclude *.test/**: {:?}",
            config11.modules[0].source_roots[0].excludes
        );

        let units21 = units(
            tree11.path(),
            21,
            Os::Linux,
            &["jdk.incubator.vector".to_string()],
        );
        let config21 = model(&units21, 21, &tree11.path().join("jdk-21")).unwrap();
        assert!(
            config21.modules[0].compilations[0]
                .java_compiler_args
                .as_deref()
                .is_some_and(|a| a.iter().any(|x| x == "--enable-preview")),
            "JDK 21 jdk.incubator.vector must pass --enable-preview: {:?}",
            config21.modules[0].compilations[0].java_compiler_args
        );
    }
}
