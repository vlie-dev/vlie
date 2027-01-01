// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Config types and IO for the resolved project model.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

fn default_scope() -> String {
    "compile".into()
}

fn default_true() -> bool {
    true
}

/// Deserialized from .vlie/project.json. Raw config layer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub version: u32,
    /// Level of information recorded by the sync that produced this model.
    #[serde(default)]
    pub model_features: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_system: Option<String>,
    pub modules: Vec<ModuleConfig>,
    /// Every distinct dependency, referenced by index from
    /// [`ModuleConfig::dependency_refs`].
    ///
    /// In a large multi-project build the modules' classpaths overlap almost
    /// entirely — elasticsearch produced 44,189 dependency entries naming 709
    /// distinct jars, the same absolute paths written 62 times over. Pooling
    /// them keeps the model proportional to the *dependencies* rather than to
    /// modules times dependencies.
    ///
    /// Empty for a model written before this existed; those carry their jars
    /// inline in [`ModuleConfig::dependencies`] instead, and both are read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jar_pool: Vec<DependencyConfig>,
    /// The modules whose bodies are analyzed and whose diagnostics are
    /// reported, as module ids or `*` glob patterns (REQ-9907). Empty means
    /// every module. Modules outside it are still indexed, so names resolve
    /// into them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub working_set: Vec<String>,
    /// Whether the sync recorded every module edge, so each module sees
    /// only the modules its `module_deps` name (ADR-0387). `None`, in a model
    /// written before a sync stated it, falls back to the build system: the
    /// Gradle sync and the oracle always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_edges_complete: Option<bool>,
    /// The builds the Gradle build includes with `includeBuild`, as paths
    /// relative to its root, which sync merges as nested builds (REQ-9762).
    /// Keep these paths so freshness checks hash the same files after reload,
    /// even when the settings script computes a build path (REQ-0678).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub included_builds: Vec<String>,
    /// What keeps the model from being complete, so a measurement over it can
    /// name the builds (REQ-7067): a nested build that failed and keeps the
    /// outer model, the root build at path `.` when its model was salvaged
    /// from a run that failed or was interrupted (REQ-8698), and a Gradle
    /// build, successful or not, whose dependencies did not all resolve
    /// (REQ-8661).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_builds: Vec<FailedBuild>,
    /// xxHash3 digests of the build files read by the last sync, keyed by
    /// workspace-relative `/`-separated path (or canonical path for files
    /// outside the workspace). `None` for models without recorded hashes,
    /// which are stale until a sync writes them (REQ-0678).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_files: Option<BTreeMap<String, String>>,
}

/// A build whose part of the model is incomplete: where it is, relative to
/// the root, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedBuild {
    /// The build's directory, relative to the root, `.` for the root build.
    pub path: String,
    /// For a failed build, the first lines of the error its build tool gave.
    /// For unresolved Gradle dependencies, one `module <path>:` line per
    /// module naming each of them, after the tool's lines when the run also
    /// failed.
    pub error: String,
    /// The build itself succeeded and `error` only lists the dependencies it
    /// could not resolve.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unresolved_only: bool,
    /// The downloads the build tool couldn't make for this build.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<crate::download::DownloadFailure>,
}

impl ProjectConfig {
    /// Keep a build's source paths independent of its checkout location.
    pub fn relativize_sources(&mut self, root: &Path) {
        let resolved_root = crate::trust::resolved_path(root);
        for module in &mut self.modules {
            let paths = module.source_roots.iter_mut().map(|r| &mut r.path).chain(
                module
                    .compilations
                    .iter_mut()
                    .flat_map(|c| &mut c.source_roots),
            );
            for path in paths {
                if path.is_empty() {
                    path.push('.');
                    continue;
                }
                let candidate = Path::new(path);
                let relative = candidate
                    .strip_prefix(root)
                    .ok()
                    .map(Path::to_path_buf)
                    .or_else(|| {
                        if !candidate.is_absolute() {
                            return None;
                        }
                        let stripped = crate::trust::strip_verbatim_prefix(candidate);
                        if let Ok(relative) = stripped.strip_prefix(&resolved_root) {
                            return Some(relative.to_path_buf());
                        }
                        crate::trust::resolved_path(&stripped)
                            .strip_prefix(&resolved_root)
                            .ok()
                            .map(Path::to_path_buf)
                    });
                if let Some(relative) = relative {
                    *path = if relative.as_os_str().is_empty() {
                        ".".into()
                    } else {
                        relative
                            .to_string_lossy()
                            .replace(std::path::MAIN_SEPARATOR, "/")
                    };
                }
            }
        }
    }

    /// Every field that holds a filesystem path of the build as a synced
    /// model spells it, absolute. Source roots are not among them: a model
    /// keeps those relative to its root already.
    pub fn path_fields_mut(&mut self) -> Vec<&mut String> {
        let mut paths = Vec::new();
        let mut dependencies: Vec<&mut DependencyConfig> = self.jar_pool.iter_mut().collect();
        for module in &mut self.modules {
            dependencies.extend(&mut module.dependencies);
            for compilation in &mut module.compilations {
                paths.extend(&mut compilation.java_home);
                paths.extend(&mut compilation.java_output);
                paths.extend(compilation.other_outputs.iter_mut().map(|o| &mut o.path));
            }
        }
        for dependency in dependencies {
            paths.push(&mut dependency.path);
            paths.extend(&mut dependency.source_path);
        }
        paths
    }

    /// Whether module `id` is in the working set.
    pub fn in_working_set(&self, id: &str) -> bool {
        self.working_set.is_empty() || self.working_set.iter().any(|p| glob_matches(p, id))
    }

    /// Whether every build of the project synced in full: no nested build
    /// failed, the root build's model wasn't salvaged from a failed or
    /// interrupted run, no Gradle/Maven dependency was left unresolved, and
    /// no compilation lacks its classpath or generated sources, so the model
    /// may be reported as synced and stored as a complete template (REQ-8661,
    /// REQ-8698).
    pub fn is_complete(&self) -> bool {
        self.failed_builds.is_empty()
            && self.modules.iter().all(|m| {
                m.unresolved_dependencies.is_empty()
                    && !m.exported_classpath_incomplete
                    && m.compilations
                        .iter()
                        .all(|c| !c.classpath_incomplete && !c.generated_sources_incomplete)
            })
    }

    /// What keeps the model from being complete, for the user: each failed
    /// build, or build with unresolved dependencies or incomplete compilations,
    /// and its lines (REQ-8661, REQ-8698). `None` for a complete model.
    pub fn incomplete_report(&self) -> Option<String> {
        let mut report = String::new();
        for failed in &self.failed_builds {
            let what = if failed.unresolved_only {
                "left dependencies unresolved"
            } else {
                "failed"
            };
            report.extend(["\n  the build in ", &failed.path, " ", what, ":"]);
            let downloads = crate::download::listed(&failed.downloads);
            for line in failed.error.lines().chain(downloads.lines()) {
                report.extend(["\n    ", line]);
            }
        }
        if report.is_empty() {
            for module in &self.modules {
                if !module.unresolved_dependencies.is_empty() {
                    report.extend(["\n  module ", &module.id, " has unresolved dependencies"]);
                }
                for compilation in &module.compilations {
                    if compilation.generated_sources_incomplete {
                        report.extend([
                            "\n  compilation ",
                            &module.id,
                            ":",
                            &compilation.name,
                            " is missing generated sources",
                        ]);
                    } else if compilation.classpath_incomplete {
                        report.extend([
                            "\n  compilation ",
                            &module.id,
                            ":",
                            &compilation.name,
                            " has an incomplete classpath",
                        ]);
                    }
                }
            }
        }
        (!report.is_empty()).then(|| report.split_off(1))
    }

    /// Whether the model was written in a schema newer than this reader's
    /// [`PROJECT_CONFIG_VERSION`], so the fields it doesn't know were
    /// ignored (REQ-1127).
    pub fn from_newer_schema(&self) -> bool {
        self.version > PROJECT_CONFIG_VERSION
    }
}

/// Whether `text` matches `pattern`, where `*` matches any run of characters,
/// including none, and every other character matches itself.
fn glob_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    wildcard_matches(&pattern, &text, |p| *p == '*', |p, c| p == c)
}

/// Whether the whole of `text` matches `pattern`, where an element `is_run`
/// accepts stands for any run of elements, including none, and any other
/// one takes a single element that `matches` it.
///
/// A mismatch only makes the last run take one more element, because a match
/// of what stands before that run never has to move. The match so takes at
/// most `pattern.len() * text.len()` steps and no recursion, whatever the
/// pattern a build file or a hand-edited model holds.
fn wildcard_matches<P, T>(
    pattern: &[P],
    text: &[T],
    is_run: impl Fn(&P) -> bool,
    matches: impl Fn(&P, &T) -> bool,
) -> bool {
    let (mut at_pattern, mut at_text) = (0, 0);
    // Where the pattern goes on after the last run, and the first element
    // that run doesn't take.
    let mut last_run: Option<(usize, usize)> = None;
    while let Some(element) = text.get(at_text) {
        match pattern.get(at_pattern) {
            Some(part) if is_run(part) => {
                at_pattern += 1;
                last_run = Some((at_pattern, at_text));
            }
            Some(part) if matches(part, element) => {
                at_pattern += 1;
                at_text += 1;
            }
            _ => {
                let Some((after_run, taken)) = last_run else {
                    return false;
                };
                last_run = Some((after_run, taken + 1));
                at_pattern = after_run;
                at_text = taken + 1;
            }
        }
    }
    pattern.iter().skip(at_pattern).all(is_run)
}

#[cfg(test)]
mod working_set_tests {
    use super::*;

    #[test]
    fn a_glob_matches_module_ids() {
        assert!(glob_matches(":core:*", ":core:api"));
        assert!(glob_matches("*api", ":core:api"));
        assert!(glob_matches(":core", ":core"));
        assert!(!glob_matches(":core", ":core:api"));
        assert!(!glob_matches(":web:*", ":core:api"));
        assert!(glob_matches("*", ""));
    }

    /// A pattern with many runs that almost matches ends at once: a build
    /// file or a hand-edited model can hold any pattern.
    #[test]
    fn a_pattern_with_many_runs_ends_at_once() {
        let started = std::time::Instant::now();
        let stars = "*a".repeat(40) + "b";
        let text = "a".repeat(200);
        assert!(!glob_matches(&stars, &text));
        assert!(!excluded_by(std::slice::from_ref(&stars), Path::new(&text)));
        let deep = "**/a/".repeat(40) + "b";
        let path: PathBuf = std::iter::repeat_n("a", 200).collect();
        assert!(!excluded_by(std::slice::from_ref(&deep), &path));
        assert!(excluded_by(&[deep], &path.join("b")));
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }

    /// REQ-9903: a run gives back what it took too much of, within one
    /// segment and across directories.
    #[test]
    fn a_run_takes_as_much_as_the_rest_of_the_pattern_leaves() {
        let matches =
            |pattern: &str, path: &str| excluded_by(&[pattern.to_owned()], Path::new(path));
        assert!(matches("**/gen/**/A?.java", "gen/x/gen/y/z/AB.java"));
        assert!(matches("**/gen/A.java", "gen/gen/A.java"));
        assert!(matches("a/**", "a"));
        assert!(matches("*Test*.java", "MyTestTests.java"));
        assert!(!matches("**/gen/A.java", "gen/x/A.java"));
        assert!(!matches("A?.java", "A.java"));
        assert!(!matches("a/*/b", "a/b"));
        assert!(!matches("a/b", "a/b/c"));
    }
}

impl ProjectConfig {
    /// Whether each module's [`ModuleConfig::module_deps`] names every module
    /// it is compiled against, so its type lookups can see only those
    /// modules (ADR-0387): what the sync states in
    /// [`Self::module_edges_complete`], or for a model that states nothing,
    /// whether it came from the Gradle sync or the oracle, which record every
    /// edge.
    pub fn module_deps_complete(&self) -> bool {
        self.module_edges_complete.unwrap_or(matches!(
            self.build_system.as_deref(),
            Some("gradle" | "bazel" | "oracle")
        ))
    }

    /// The build file that states `module`'s compiler options, under
    /// `workspace_root`: a Maven module's `pom.xml`, a Gradle project's
    /// `build.gradle.kts` or `build.gradle`, or `.vlie/project.json` where
    /// the module has no build file of its own (ADR-0545).
    pub fn descriptor_of(&self, workspace_root: &Path, module: &ModuleConfig) -> PathBuf {
        let path = Path::new(module.path.as_deref().unwrap_or(""));
        let dir = workspace_root.join(path.strip_prefix(".").unwrap_or(path));
        Self::module_descriptor(&dir, self.build_system.as_deref())
            .unwrap_or_else(|| workspace_root.join(".vlie/project.json"))
    }

    fn module_descriptor(root: &Path, build_system: Option<&str>) -> Option<PathBuf> {
        let candidates: &[&str] = match build_system {
            Some("gradle") => &["build.gradle.kts", "build.gradle"],
            Some("maven") => &["pom.xml"],
            Some("bazel") => &["BUILD.bazel", "BUILD"],
            _ => &[],
        };
        candidates
            .iter()
            .map(|name| root.join(name))
            .find(|path| vlie_runtime::filesystem::workspace_file_exists(path))
    }

    /// The existing descriptor for a build root, honoring its known build system.
    /// A Gradle root may use its settings when it has no build script of its own.
    pub fn build_descriptor(root: &Path, build_system: Option<&str>) -> Option<PathBuf> {
        if build_system.is_none() {
            return Self::build_descriptor(root, Some("gradle"))
                .or_else(|| Self::build_descriptor(root, Some("maven")))
                .or_else(|| Self::build_descriptor(root, Some("bazel")));
        }
        Self::module_descriptor(root, build_system).or_else(|| match build_system {
            Some("gradle") => ["settings.gradle.kts", "settings.gradle"]
                .iter()
                .map(|name| root.join(name))
                .find(|path| vlie_runtime::filesystem::workspace_file_exists(path)),
            Some("bazel") => crate::detector::bazel_workspace_marker(root),
            _ => None,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModuleConfig {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub source_roots: Vec<SourceRootConfig>,
    /// Dependencies carried inline. Written by older syncs and by backends
    /// with no pool; new Gradle models use [`Self::dependency_refs`].
    #[serde(default)]
    pub dependencies: Vec<DependencyConfig>,
    /// Indices into [`ProjectConfig::jar_pool`], with the scope this module
    /// uses each at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependency_refs: Vec<DependencyRef>,
    #[serde(default)]
    pub module_deps: Vec<ModuleDepConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compiler: Option<CompilerConfig>,
    /// The compilations the build runs for this module (ADR-0437). Empty
    /// when the sync names none; [`ModuleConfig::effective_compilations`]
    /// then derives `main` and `test` from the source roots and the
    /// dependency scopes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compilations: Vec<CompilationConfig>,
    /// Where javac's module system places the module's Java sources, when
    /// the build compiles them with a module source path or patches them
    /// into a module. `None` for javac's usual layout: one module whose
    /// `module-info.java`, if any, sits at a source root, or the unnamed
    /// module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_module: Option<JavaModulePlacement>,
    /// The JPMS module name declared for this module's artifact by a build
    /// plugin (such as `io.github.dmlloyd.module-info`,
    /// `moditect-maven-plugin`, or a manifest `Automatic-Module-Name`), when
    /// the module's compiled sources contain no `module-info.java` (REQ-6964).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_java_module: Option<String>,
    /// The group and artifact the build publishes this module under, which
    /// another build names it by in a dependency. `None` where the sync
    /// reads none, as from a model written before syncs recorded them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinates: Option<ModuleCoordinates>,
    /// Consumer-visible compile classpath exported by this module in Gradle's
    /// `Usage.JAVA_API` (`apiElements` / `jvmApiElements`) order (`REQ-9759`,
    /// `REQ-9995`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exported_classpath: Vec<ClasspathItem>,
    /// Whether resolving this module's consumer-visible API variant failed or
    /// dropped unresolved artifacts, so nested consumers wired to it must keep
    /// their compilations marked incomplete (`REQ-8661`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exported_classpath_incomplete: bool,
    /// Dependency coordinates that could not be resolved for this module
    /// during sync (`REQ-8661`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unresolved_dependencies: Vec<String>,
}

/// The Maven-style coordinates a module is published under: a Maven
/// module's `groupId` and `artifactId`, a Gradle project's `group` and its
/// artifact name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleCoordinates {
    /// The group, empty where the build declares none, as a Gradle project
    /// without a `group` has.
    #[serde(default)]
    pub group: String,
    /// The artifact name.
    pub artifact: String,
}

impl ModuleCoordinates {
    /// The group, or `None` where the build declares none.
    pub fn known_group(&self) -> Option<&str> {
        Some(self.group.as_str()).filter(|g| !g.is_empty())
    }
}

/// How a build compiles a module's Java sources into the module system, as
/// javac's `--module-source-path` and `--patch-module` options state it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum JavaModulePlacement {
    /// Each source root is the directory of module `name` on a module
    /// source path, which every module so placed shares: javac compiles
    /// them together, in its multi-module mode.
    SourcePath { name: String },
    /// The sources are patched into module `name`, so each belongs to it.
    Patch { name: String },
}

/// A compilation in another module whose Kotlin internal declarations are visible.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilationReference {
    /// Producing module identifier.
    pub module: String,
    /// Compilation name within the producing module.
    pub compilation: String,
}

/// One compilation of a module: the source roots compiled together, the
/// dependency scopes its classpath takes, and the compilations of the same
/// module whose output it compiles against.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilationConfig {
    /// The compilation's name within its module, such as `main`, `test` or
    /// a Kotlin multiplatform target's `jvmMain`.
    pub name: String,
    /// The source root paths it compiles, as [`SourceRootConfig::path`]
    /// spells them.
    pub source_roots: Vec<String>,
    /// The dependency scopes on its classpath, as
    /// [`DependencyConfig::scope`] and [`DependencyRef::scope`] spell them.
    pub scopes: Vec<String>,
    /// The names of the same module's compilations it depends on, as `test`
    /// depends on `main`. These are source visibility edges, which may be
    /// mutual for mixed-language compilations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// The ABI and platform library set of this compilation.
    #[serde(default)]
    pub target_platform: vlie_core::TargetPlatform,
    /// Local compilation names whose internal declarations this compilation may use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub friend_compilations: Vec<String>,
    /// Module-qualified friends, such as Bazel associates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub friend_module_compilations: Vec<CompilationReference>,
    /// Direct source sets refined by this compilation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kmp_depends_on: Vec<String>,
    /// The variants the build resolved each Kotlin Multiplatform library to
    /// for this platform compilation, keyed by the library's
    /// `group:module`, as Gradle names them, such as
    /// `jvmApiElements-published`. A metadata compilation this one compiles
    /// reads, of the library's composite metadata archive, the source sets
    /// those variants include. Experimental interlibrary resolution omits
    /// fallback common metadata variants, as the plugin does. `None` when
    /// the sync records none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kmp_variants: Option<BTreeMap<String, Vec<String>>>,
    /// The consuming Kotlin Gradle plugin's metadata visibility rule for
    /// this shared source set. An absent field uses the all-platform rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kmp_metadata_visibility: Option<vlie_core::KmpMetadataVisibility>,
    /// Whether this source set is the default source set of a Kotlin
    /// target's compilation, the one the compilation is named after, as
    /// `jvmMain` is of the jvm target's `main` compilation. A shared source
    /// set reads, of a library's composite metadata, what the compilations
    /// whose default source sets refine it see; a source set a compilation
    /// only includes, such as `androidMain` beside `androidDebug`, is no
    /// compilation of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kmp_default_source_set: bool,
    /// Complete task arguments, including plugin options. Absent inherits the module's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kotlin_compiler_args: Option<Vec<String>>,
    /// The `--release` its compile task passes, where the sync reads one
    /// per compilation; with neither this nor [`Self::java_source`], the
    /// module's [`CompilerConfig`] decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_release: Option<u8>,
    /// The source level its compile task passes without a `--release`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_source: Option<u8>,
    /// The arguments its compile task passes to javac, where the sync reads
    /// them per compilation; `None` means the module's
    /// [`CompilerConfig::java_compiler_args`] apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_compiler_args: Option<Vec<String>>,
    /// Whether its Gradle `JavaCompile` task sets `options.fork` and a
    /// `forkOptions.executable`, so it runs javac's command line, which
    /// takes class name operands among its arguments. The Maven sync decides
    /// its operands from the compiler plugin's `<fork>` itself and leaves
    /// this unset.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub java_compiler_command_line: bool,
    /// The home of the JDK whose javac the build compiles it with, where the
    /// build picks one by a toolchain, such as Gradle's `javaCompiler` or the
    /// Maven compiler plugin's `jdkToolchain` (REQ-9985). `None` means the
    /// JDK the build runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_home: Option<String>,
    /// The class output directory (`-d`) the build's javac writes for this
    /// compilation, as Maven and Gradle report it, after any step of the build
    /// that rewrites the classes. `None` when the build passes no output
    /// directory or in older models that did not record it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_output: Option<String>,
    /// The class directories compilers other than javac write for it, such
    /// as kotlinc's or ajc's, which its Java code and its dependents read as
    /// classes (REQ-9991).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_outputs: Vec<CompilerOutput>,
    /// Its classpath in the order the build passes it to javac: pooled
    /// archives and the compilations of this or another module (REQ-9995).
    /// Empty when the sync doesn't record the order; the scopes and the
    /// module edges then give the classpath, in the model's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classpath: Vec<ClasspathItem>,
    /// The files under its source roots its compiler compiles, where the
    /// build selects them for this compilation alone, as a Maven compiler
    /// execution's `<includes>` and `<excludes>` do. It replaces the
    /// [`SourceRootConfig::excludes`] of every root it compiles. `None`
    /// leaves each root's own excludes in force.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_filter: Option<SourceFilter>,
    /// Whether sync could not supply the full classpath for this compilation
    /// (unresolved dependencies, missing KMP metadata resolution, or a failed
    /// nested build fallback), so workspace bootstrap suppresses
    /// unresolved-symbol diagnostics on this compilation's views without
    /// suppressing complete sibling compilations.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub classpath_incomplete: bool,
    /// Whether one or more source generators feeding this compilation failed,
    /// could not be planned or created, or skipped a missing native codegen
    /// plugin. Because this compilation's own generated declarations are
    /// absent, workspace bootstrap marks this compilation and any compilation
    /// that transitively depends on it classpath-incomplete, while unrelated
    /// compilations remain complete.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generated_sources_incomplete: bool,
}

/// The files under a source root that a compilation compiles, as Ant-style
/// patterns relative to the root.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFilter {
    /// Patterns a file must match to be compiled; empty selects every file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub includes: Vec<String>,
    /// Patterns of files that are not compiled, whatever `includes` selects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<String>,
}

impl SourceFilter {
    /// A filter that skips the files `excludes` matches.
    pub fn excluding(excludes: &[String]) -> Self {
        Self {
            includes: Vec::new(),
            excludes: excludes.to_vec(),
        }
    }

    /// Whether it selects every file.
    pub fn is_empty(&self) -> bool {
        self.includes.is_empty() && self.excludes.is_empty()
    }

    /// Whether the build compiles `relative`, a path under the root.
    pub fn admits(&self, relative: &Path) -> bool {
        (self.includes.is_empty() || excluded_by(&self.includes, relative))
            && !excluded_by(&self.excludes, relative)
    }
}

impl CompilationConfig {
    /// The files under `root` that this compilation compiles: its own
    /// [`source_filter`](Self::source_filter) where it has one, else what the
    /// root's [`excludes`](SourceRootConfig::excludes) leave.
    pub fn filter_for(&self, root: &SourceRootConfig) -> SourceFilter {
        self.source_filter
            .clone()
            .unwrap_or_else(|| SourceFilter::excluding(&root.excludes))
    }

    /// Whether it compiles a module's tests: Maven's and a derived model's
    /// `test`, a Gradle or Kotlin source set named `test` or `<target>Test`,
    /// or any compilation whose classpath takes the `test` scope.
    pub fn compiles_tests(&self) -> bool {
        self.name == "test"
            || self.name.ends_with("Test")
            || self.scopes.iter().any(|scope| scope == TEST_SCOPE)
    }
}

/// A class directory a compiler other than javac writes for a compilation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompilerOutput {
    /// The compiler, such as `kotlinc`, `ajc` or `groovyc`.
    pub compiler: String,
    /// The directory, absolute.
    pub path: String,
}

impl CompilerOutput {
    /// Whether Vlie analyzes the sources this compiler compiles, so a reader
    /// takes their declarations from source and not from this directory:
    /// javac's and kotlinc's, and kapt's Java stubs of Kotlin classes.
    pub fn analyzed_from_source(&self) -> bool {
        matches!(self.compiler.as_str(), "javac" | "kotlinc" | "kapt")
    }
}

/// One entry of a compilation's ordered classpath (REQ-9995).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ClasspathItem {
    /// An archive or class directory of [`ProjectConfig::jar_pool`], by
    /// index.
    Archive {
        /// The archive's index in the pool.
        #[serde(rename = "ref")]
        index: usize,
    },
    /// The output of a compilation of a module, this one or another: its
    /// classes, and the [`CompilationConfig::other_outputs`] of it.
    Compilation {
        /// The module's id.
        module: String,
        /// The compilation's name within the module.
        compilation: String,
    },
}

/// The dependency scope a sync writes for a test source set's dependencies.
const TEST_SCOPE: &str = "test";

/// The source root kind a sync writes for a test source set.
const TEST_ROOT_KIND: &str = "test";

impl ModuleConfig {
    /// The module's compilations: the ones the sync names, or else `main`,
    /// compiling every non-test source root against every dependency scope
    /// but `test`, and `test`, compiling the test roots against every scope
    /// and depending on `main`.
    ///
    /// A derived compilation with no source root is left out, so a module
    /// with no tests has `main` alone.
    pub fn effective_compilations(&self) -> Vec<CompilationConfig> {
        if !self.compilations.is_empty() {
            return self.compilations.clone();
        }
        let scopes = self.dependency_scopes();
        let roots = |test: bool| -> Vec<String> {
            self.source_roots
                .iter()
                .filter(|r| r.language.is_some() && (r.kind == TEST_ROOT_KIND) == test)
                .map(|r| r.path.clone())
                .collect()
        };
        let main = CompilationConfig {
            name: "main".into(),
            source_roots: roots(false),
            scopes: scopes
                .iter()
                .filter(|s| s.as_str() != TEST_SCOPE)
                .cloned()
                .collect(),
            ..CompilationConfig::default()
        };
        let read_main = if main.source_roots.is_empty() {
            Vec::new()
        } else {
            vec![main.name.clone()]
        };
        let test = CompilationConfig {
            name: "test".into(),
            source_roots: roots(true),
            scopes,
            depends_on: read_main.clone(),
            friend_compilations: read_main,
            ..CompilationConfig::default()
        };
        [main, test]
            .into_iter()
            .filter(|c| !c.source_roots.is_empty())
            .collect()
    }

    /// Every dependency scope the module's dependencies use, each once, in
    /// first-use order.
    fn dependency_scopes(&self) -> Vec<String> {
        let mut scopes: Vec<String> = Vec::new();
        let used = self
            .dependencies
            .iter()
            .map(|d| d.scope.as_str())
            .chain(self.dependency_refs.iter().map(|r| r.scope.as_str()))
            .chain(self.module_deps.iter().map(|d| d.scope.as_str()));
        for scope in used {
            if !scopes.iter().any(|s| s == scope) {
                scopes.push(scope.to_string());
            }
        }
        scopes
    }

    /// The home of the JDK whose platform classes `compilation` compiles
    /// against, where that isn't the JDK Vlie runs with: its toolchain's,
    /// when it compiles without `--release`, because `--release` reads the
    /// release's API from the compiling javac's `ct.sym` whatever that JDK
    /// is (REQ-9985).
    pub fn platform_home<'a>(&'a self, compilation: &'a CompilationConfig) -> Option<&'a str> {
        self.release_of(compilation)
            .is_none()
            .then_some(compilation.java_home.as_deref())
            .flatten()
    }

    /// The `--release` `compilation` compiles with: its own, or the
    /// module's where it states no level of its own. javac then reads the
    /// platform classes of that release from `ct.sym` (ADR-0645).
    pub fn release_of(&self, compilation: &CompilationConfig) -> Option<u8> {
        if compilation.java_release.is_some() || compilation.java_source.is_some() {
            return compilation.java_release;
        }
        self.compiler.as_ref().and_then(|c| c.java_release)
    }

    /// The `-source` level `compilation` compiles at: its own, or the
    /// module's where it states none.
    pub fn source_of(&self, compilation: &CompilationConfig) -> Option<u8> {
        compilation
            .java_source
            .or_else(|| self.compiler.as_ref().and_then(|c| c.java_source))
    }

    /// The class directories of compilers whose sources Vlie doesn't
    /// analyze, such as ajc's, that `compilation` reads (REQ-9993): its own,
    /// and those of each compilation on its classpath, which its ordered
    /// [`classpath`](CompilationConfig::classpath) names or else its
    /// `depends_on` and the module edges its scopes take.
    pub fn unanalyzed_outputs(
        &self,
        config: &ProjectConfig,
        compilation: &CompilationConfig,
    ) -> Vec<PathBuf> {
        // Fast path: almost no compilation declares non-analyzed other outputs;
        // avoid building a producer map across all modules on every call.
        let any_unanalyzed = config.modules.iter().any(|m| {
            m.compilations
                .iter()
                .any(|c| c.other_outputs.iter().any(|o| !o.analyzed_from_source()))
        });
        if !any_unanalyzed
            && compilation
                .other_outputs
                .iter()
                .all(|o| o.analyzed_from_source())
        {
            return Vec::new();
        }
        let producers: FxHashMap<(&str, &str), &CompilationConfig> = config
            .modules
            .iter()
            .flat_map(|module| {
                module
                    .compilations
                    .iter()
                    .filter(|c| c.other_outputs.iter().any(|o| !o.analyzed_from_source()))
                    .map(move |c| ((module.id.as_str(), c.name.as_str()), c))
            })
            .collect();
        let mut read: Vec<&CompilationConfig> = vec![compilation];
        if compilation.classpath.is_empty() {
            read.extend(
                compilation
                    .depends_on
                    .iter()
                    .filter_map(|name| producers.get(&(self.id.as_str(), name.as_str())).copied()),
            );
            read.extend(
                self.module_deps
                    .iter()
                    .filter(|d| compilation.scopes.contains(&d.scope))
                    .filter_map(|d| {
                        let name = d.compilation.as_deref().unwrap_or("main");
                        producers.get(&(d.id.as_str(), name)).copied()
                    }),
            );
        } else {
            read.extend(compilation.classpath.iter().filter_map(|item| {
                match item {
                    ClasspathItem::Compilation {
                        module,
                        compilation,
                    } => producers
                        .get(&(module.as_str(), compilation.as_str()))
                        .copied(),
                    ClasspathItem::Archive { .. } => None,
                }
            }));
        }
        let mut out: Vec<PathBuf> = Vec::new();
        let mut seen: FxHashSet<PathBuf> = FxHashSet::default();
        for output in read.into_iter().flat_map(|c| &c.other_outputs) {
            if !output.analyzed_from_source() {
                let path = PathBuf::from(&output.path);
                if seen.insert(path.clone()) {
                    out.push(path);
                }
            }
        }
        out
    }

    /// The dependency records a compilation's classpath takes, each path once:
    /// the archives of its ordered [`classpath`](CompilationConfig::classpath)
    /// in that order where the sync recorded one, and otherwise each inline or
    /// pooled dependency whose scope the compilation lists.
    pub fn compilation_dependencies<'a>(
        &'a self,
        config: &'a ProjectConfig,
        compilation: &'a CompilationConfig,
    ) -> Vec<&'a DependencyConfig> {
        if !compilation.classpath.is_empty() {
            let mut seen: FxHashSet<&str> = FxHashSet::default();
            return compilation
                .classpath
                .iter()
                .filter_map(|item| match item {
                    ClasspathItem::Archive { index } => config.jar_pool.get(*index),
                    ClasspathItem::Compilation { .. } => None,
                })
                .filter(|dep| seen.insert(dep.path.as_str()))
                .collect();
        }
        self.dependencies_in_scopes(config, |scope| {
            compilation.scopes.iter().any(|s| s == scope)
        })
    }

    /// The paths of the dependency archives a compilation's classpath
    /// takes, each once: the archives of its ordered
    /// [`classpath`](CompilationConfig::classpath) in that order where the
    /// sync recorded one, and otherwise each inline or pooled dependency
    /// whose scope the compilation lists.
    pub fn compilation_archives(
        &self,
        config: &ProjectConfig,
        compilation: &CompilationConfig,
    ) -> Vec<PathBuf> {
        self.compilation_dependencies(config, compilation)
            .into_iter()
            .map(|dep| PathBuf::from(&dep.path))
            .collect()
    }

    /// The paths of every dependency archive the module names, whichever
    /// scope names it, each once: what javac's classpath for one of its
    /// compilations may leave out.
    pub fn module_archives(&self, config: &ProjectConfig) -> Vec<PathBuf> {
        self.dependencies_in_scopes(config, |_| true)
            .into_iter()
            .map(|dep| PathBuf::from(&dep.path))
            .collect()
    }

    fn dependencies_in_scopes<'a>(
        &'a self,
        config: &'a ProjectConfig,
        takes: impl Fn(&str) -> bool,
    ) -> Vec<&'a DependencyConfig> {
        let pooled = self
            .dependency_refs
            .iter()
            .filter(|r| takes(&r.scope))
            .filter_map(|r| config.jar_pool.get(r.index));
        let mut seen: FxHashSet<&str> = FxHashSet::default();
        self.dependencies
            .iter()
            .filter(|d| takes(&d.scope))
            .chain(pooled)
            .filter(|dep| seen.insert(dep.path.as_str()))
            .collect()
    }
}

impl DependencyConfig {
    /// Resolved Maven identity. Local files have no coordinates.
    pub fn maven_coordinates(&self) -> Option<String> {
        [&self.group, &self.artifact, &self.version]
            .iter()
            .all(|s| !s.is_empty() && s.as_str() != "unknown")
            .then(|| format!("{}:{}:{}", self.group, self.artifact, self.version))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceRootConfig {
    pub path: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default)]
    pub generated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_prefix: Option<String>,
    /// Ant-style patterns, relative to the root, of files under it that the
    /// build's compiler skips, such as `module-info.java` or `**/gwt/**`
    /// (REQ-9903).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<String>,
}

impl SourceRootConfig {
    /// Whether the build skips `relative`, a path under this root, because
    /// one of [`excludes`](Self::excludes) matches it.
    pub fn excludes_path(&self, relative: &Path) -> bool {
        excluded_by(&self.excludes, relative)
    }
}

/// Whether one of a source root's `excludes` patterns matches `relative`, a
/// path under that root (REQ-9903).
pub fn excluded_by(excludes: &[String], relative: &Path) -> bool {
    if excludes.is_empty() {
        return false;
    }
    let segments: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    excludes
        .iter()
        .any(|pattern| ant_pattern_matches(pattern, &segments))
}

/// Whether the Ant-style `pattern` matches the path `segments`: `**` stands
/// for any number of directories, `*` for any run of characters within one
/// segment and `?` for one character, and a pattern ending in `/` matches
/// everything under that directory, as Maven's and Gradle's source filters
/// read their patterns.
fn ant_pattern_matches(pattern: &str, segments: &[String]) -> bool {
    let mut pattern = pattern.trim().replace('\\', "/");
    if pattern.ends_with('/') {
        pattern.push_str("**");
    }
    let parts: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
    wildcard_matches(
        &parts,
        segments,
        |part| *part == "**",
        |part, segment| segment_matches(part, segment),
    )
}

/// Whether one pattern segment, with `*` and `?`, matches one path segment.
fn segment_matches(part: &str, segment: &str) -> bool {
    let part: Vec<char> = part.chars().collect();
    let segment: Vec<char> = segment.chars().collect();
    wildcard_matches(&part, &segment, |p| *p == '*', |p, c| *p == '?' || p == c)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DependencyConfig {
    pub id: String,
    pub group: String,
    pub artifact: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classifier: Option<String>,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default = "default_true")]
    pub direct: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModuleDepConfig {
    pub id: String,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default)]
    pub exported: bool,
    /// The compilation of the dependency whose output is on this module's
    /// classpath, such as `testFixtures`; `None` means its `main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compilation: Option<String>,
}

/// One module's use of a pooled dependency.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DependencyRef {
    /// Index into [`ProjectConfig::jar_pool`].
    #[serde(rename = "ref")]
    pub index: usize,
    #[serde(default = "default_scope")]
    pub scope: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompilerConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_release: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_source: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_target: Option<u8>,
    /// The version of the Kotlin compiler that builds the module, with its
    /// patch number, such as `2.4.20`: the Kotlin Gradle or Maven plugin's,
    /// or the one a Gradle build sets in place of its plugin's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kotlin_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kotlin_api_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kotlin_language_version: Option<String>,
    /// Compiler plugins activated by the build without explicit jar paths.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kotlin_plugin_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotation_processors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub java_compiler_args: Vec<String>,
    /// Whether the module's Java compile runs javac's command line, as
    /// [`CompilationConfig::java_compiler_command_line`] says of one
    /// compilation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub java_compiler_command_line: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kotlin_compiler_args: Vec<String>,
}

/// The `project.json` schema a sync writes. Version 2 keeps a `--release`
/// level in `java_release` and a `-source` one in `java_source`; version 1
/// wrote either into `java_release`; version 3 added Kotlin Multiplatform
/// compilation metadata; version 4 records each compilation's class output
/// directory (`-d`) in [`CompilationConfig::java_output`].
///
/// A new version only adds fields and never changes what an existing field
/// means, so a reader of an older version loads a newer file by ignoring the
/// fields it doesn't know (REQ-1127).
pub const PROJECT_CONFIG_VERSION: u32 = 4;

/// The information recorded by the current sync. Bump when sync starts
/// recording a new field, and extend the feature inventory test.
pub const MODEL_FEATURES: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_scope_and_true() {
        assert_eq!(default_scope(), "compile");
        assert!(default_true());
    }
}
