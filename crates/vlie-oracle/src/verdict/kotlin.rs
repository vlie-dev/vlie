// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! kotlinc's verdict on a Kotlin fixture.
//!
//! The compiler reads every Kotlin and Java source of the fixture, one build
//! module at a time where the fixture declares its module graph, and each
//! error and warning it names at a source position is recorded under its
//! diagnostic name. The compilers run in JVMs that stay up between fixtures,
//! through `tools/kotlinc-verdict`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use anyhow::{Context, Result, bail};
use parking_lot::Mutex;
use vlie_common::{FixtureFile, Language, VerdictDiagnostic};

use super::{Tool, module_dir};
use crate::oracle::{Level, parse_kotlinc_line};

/// The helper's path under the workspace root.
pub(super) const HELPER: &str = "tools/kotlinc-verdict/KotlinVerdict.java";

/// The `-jvm-target` the helper replaces with the release of the JDK it runs
/// on, or the newest one before it that the compiler knows.
pub(super) const NEWEST_TARGET: &str = "newest";

/// The errors of the compiler's own arguments, which say nothing about the
/// fixture.
const SETUP_ERRORS: [&str; 2] = [
    "error: [COMPILER_ARGUMENTS_ERROR]",
    "error: [UNSUPPORTED_LANGUAGE_VERSION]",
];

/// The identifiers of the compiler plugins a distribution holds that fixtures
/// configure, with their JARs.
const BUNDLED_PLUGINS: [(&str, &str); 2] = [
    (
        "org.jetbrains.kotlin.assignment",
        "assignment-compiler-plugin.jar",
    ),
    (
        "org.jetbrains.kotlin.samWithReceiver",
        "sam-with-receiver-compiler-plugin.jar",
    ),
];

/// One JVM running the helper with one compiler.
struct Worker {
    child: Child,
    requests: ChildStdin,
    answers: BufReader<ChildStdout>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // The process holds nothing a clean exit would save.
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// What one compilation printed.
pub(super) struct Output {
    pub(super) succeeded: bool,
    pub(super) text: String,
}

/// The pinned compilers a run uses, and their idle JVMs.
pub(super) struct Compilers<'a> {
    java: &'a Path,
    helper: &'a Path,
    homes: Mutex<BTreeMap<String, PathBuf>>,
    idle: Mutex<BTreeMap<String, Vec<Worker>>>,
}

impl<'a> Compilers<'a> {
    pub(super) fn new(java: &'a Path, helper: &'a Path) -> Self {
        Self {
            java,
            helper,
            homes: Mutex::default(),
            idle: Mutex::default(),
        }
    }

    /// The installation of kotlinc `version`. The lock is held while it is
    /// obtained, so a missing compiler is downloaded once.
    pub(super) fn home(&self, version: &str) -> Result<PathBuf> {
        let mut homes = self.homes.lock();
        if let Some(home) = homes.get(version) {
            return Ok(home.clone());
        }
        let home = crate::kotlinc::reference_kotlinc(version)?;
        homes.insert(version.to_string(), home.clone());
        Ok(home)
    }

    fn start(&self, home: &Path) -> Result<Worker> {
        let mut child = Command::new(self.java)
            .arg("-Xmx1g")
            .arg("-cp")
            .arg(home.join("lib/kotlin-compiler.jar"))
            .arg(self.helper)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("running {}", self.java.display()))?;
        let requests = child.stdin.take().context("the helper has no input")?;
        let answers = child.stdout.take().context("the helper has no output")?;
        Ok(Worker {
            child,
            requests,
            answers: BufReader::new(answers),
        })
    }

    /// Runs kotlinc `version` with `args`, naming each diagnostic.
    pub(super) fn compile(&self, version: &str, args: &[String]) -> Result<Output> {
        let home = self.home(version)?;
        let idle = self.idle.lock().get_mut(version).and_then(Vec::pop);
        let mut worker = match idle {
            Some(worker) => worker,
            None => self.start(&home)?,
        };
        let mut request = vec![
            "-Xrender-internal-diagnostic-names".to_string(),
            "-kotlin-home".to_string(),
            home.to_string_lossy().into_owned(),
        ];
        request.extend(plugin_args(&home, args));
        request.extend_from_slice(args);
        if request.iter().any(|word| word.contains(['\t', '\n'])) {
            bail!("a compiler argument holds a tab or a line break");
        }
        writeln!(worker.requests, "{}", request.join("\t")).context("asking the helper")?;
        let mut text = String::new();
        loop {
            let mut line = String::new();
            if worker.answers.read_line(&mut line)? == 0 {
                bail!("the kotlinc helper stopped: {}", text.trim());
            }
            let Some(code) = line.strip_prefix('\u{1}') else {
                text.push_str(&line);
                continue;
            };
            let succeeded = match code.trim() {
                "OK" => true,
                "COMPILATION_ERROR" => false,
                other => bail!("kotlinc exited with {other}: {}", text.trim()),
            };
            self.idle
                .lock()
                .entry(version.to_string())
                .or_default()
                .push(worker);
            return Ok(Output { succeeded, text });
        }
    }
}

/// One fixture's Kotlin compilation.
pub(super) struct Compilation<'a> {
    /// The kotlinc version that judges the fixture.
    pub(super) version: &'a str,
    /// The arguments every module of the fixture compiles with.
    pub(super) args: &'a [String],
    /// The JARs and class directories the fixture's archives give.
    pub(super) class_path: &'a [PathBuf],
    /// The JARs of `class_path` that are named modules. kotlinc reads what a
    /// `module-info.class` declares, as its annotations, from the module path
    /// alone.
    pub(super) module_path: &'a [PathBuf],
    /// The fixture's source files.
    pub(super) files: &'a [FixtureFile],
    /// Where each of `files` was written, with the fixture line it starts on.
    pub(super) written: &'a [(PathBuf, usize)],
    pub(super) out: &'a Path,
}

impl Compilation<'_> {
    /// Whether kotlinc accepts the fixture, and what it reports, at positions
    /// in the whole fixture.
    pub(super) fn run(&self, tool: &Tool<'_>) -> Result<(bool, Vec<VerdictDiagnostic>)> {
        let mut diagnostics = Vec::new();
        let mut accepts = true;
        match units(self.files) {
            Some(units) => {
                for unit in units {
                    accepts &= self.compile(tool, &unit, &mut diagnostics)?;
                }
            }
            None => {
                let unit = Unit {
                    out: ".".to_string(),
                    deps: Vec::new(),
                    friends: Vec::new(),
                    fragments: Vec::new(),
                    files: (0..self.files.len()).collect(),
                };
                accepts &= self.compile(tool, &unit, &mut diagnostics)?;
            }
        }
        diagnostics.sort();
        Ok((accepts, diagnostics))
    }

    /// Compiles one unit, adds what kotlinc reports, and returns whether it
    /// reports no error.
    fn compile(
        &self,
        tool: &Tool<'_>,
        unit: &Unit,
        diagnostics: &mut Vec<VerdictDiagnostic>,
    ) -> Result<bool> {
        let out = self.out.join(&unit.out);
        fs::create_dir_all(&out)?;
        let sources: Vec<(&FixtureFile, &str)> = unit
            .files
            .iter()
            .filter_map(|&index| {
                let (path, _) = self.written.get(index)?;
                Some((self.files.get(index)?, path.to_str()?))
            })
            .collect();
        let java: Vec<String> = sources
            .iter()
            .filter(|(file, _)| file.language == Language::Java)
            .map(|(_, path)| (*path).to_string())
            .collect();
        let kotlin: Vec<(&FixtureFile, &str)> = sources
            .iter()
            .copied()
            .filter(|(file, _)| file.language.is_kotlin())
            .collect();
        let outputs = |names: &[String]| -> Vec<PathBuf> {
            names.iter().map(|name| self.out.join(name)).collect()
        };
        let friends = outputs(&unit.friends);
        let mut class_path = self.class_path.to_vec();
        class_path.extend(outputs(&unit.deps));
        class_path.extend(friends.iter().cloned());
        let mut succeeded = true;
        if !kotlin.is_empty() {
            let mut args = self.args.to_vec();
            args.extend(["-d".to_string(), out.to_string_lossy().into_owned()]);
            if !class_path.is_empty() {
                args.extend(["-classpath".to_string(), joined(&class_path)?]);
            }
            if !self.module_path.is_empty() {
                args.push(format!("-Xmodule-path={}", joined(self.module_path)?));
            }
            if !friends.is_empty() {
                let paths: Vec<_> = friends.iter().map(|p| p.to_string_lossy()).collect();
                args.push(format!("-Xfriend-paths={}", paths.join(",")));
            }
            if !unit.fragments.is_empty() {
                let names: Vec<&str> = unit.fragments.iter().map(|f| f.name.as_str()).collect();
                args.push("-Xmulti-platform".to_string());
                args.push(format!("-Xfragments={}", names.join(",")));
                for fragment in &unit.fragments {
                    for refined in &fragment.refines {
                        args.push(format!("-Xfragment-refines={}:{refined}", fragment.name));
                    }
                }
                for (file, path) in &kotlin {
                    if let Some(module) = &file.module_id {
                        args.push(format!("-Xfragment-sources={module}:{path}"));
                    }
                }
            }
            args.extend(kotlin.iter().map(|(_, path)| (*path).to_string()));
            args.extend(java.iter().map(|path| java_source_root(path)));
            let output = tool.kotlinc.compile(self.version, &args)?;
            let mut errors = false;
            for line in output.text.lines() {
                if SETUP_ERRORS.iter().any(|error| line.starts_with(error)) {
                    bail!("kotlinc refused its arguments: {}", output.text.trim());
                }
                // An error of the compilation as a whole names no position.
                errors |= line.starts_with("error: [");
                let Some(found) = parse_kotlinc_line(line) else {
                    continue;
                };
                // kotlinc names a file below its working directory, the
                // helper's and this process's, by a relative path.
                let Ok(path) = fs::canonicalize(&found.file) else {
                    continue;
                };
                let Some((_, first_line)) = self.written.iter().find(|(p, _)| *p == path) else {
                    continue;
                };
                errors |= found.level == Level::Error;
                diagnostics.push(VerdictDiagnostic {
                    line: first_line + found.line as usize,
                    column: found.column as usize,
                    key: found.key,
                    fragment: None,
                    kind: None,
                });
            }
            // A failure no diagnostic explains is one of setup, which says
            // nothing about the fixture.
            if !output.succeeded && !errors {
                bail!("kotlinc failed: {}", output.text.trim());
            }
            succeeded = output.succeeded;
        }
        // A unit that depends on this one reads its Java classes too, which
        // kotlinc leaves to javac.
        if succeeded && !java.is_empty() && unit.out != "." {
            let home = tool.kotlinc.home(self.version)?;
            class_path.push(home.join("lib/kotlin-stdlib.jar"));
            class_path.push(out.clone());
            let javac = tool
                .java
                .parent()
                .context("the java launcher has a directory")?
                .join("javac");
            let output = Command::new(&javac)
                .arg("-d")
                .arg(&out)
                .arg("-classpath")
                .arg(joined(&class_path)?)
                .args(&java)
                .output()
                .with_context(|| format!("running {}", javac.display()))?;
            if !output.status.success() {
                bail!(
                    "compiling a module's Java sources failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
        }
        Ok(succeeded)
    }
}

/// Whether `text` holds only blank lines and line comments.
fn holds_no_code(text: &str) -> bool {
    text.lines()
        .map(str::trim_start)
        .all(|line| line.is_empty() || line.starts_with("//"))
}

/// The arguments that load the compiler plugins the options in `args`
/// configure. A build tool loads a plugin beside its options, which a
/// fixture's header states alone.
fn plugin_args(home: &Path, args: &[String]) -> Vec<String> {
    BUNDLED_PLUGINS
        .iter()
        .filter(|(id, _)| {
            let option = format!("plugin:{id}:");
            args.iter()
                .map(|arg| arg.strip_prefix("-P=").unwrap_or(arg))
                .any(|arg| arg.starts_with(&option))
        })
        .map(|(_, jar)| format!("-Xplugin={}", home.join("lib").join(jar).display()))
        .collect()
}

/// What names the Java source at `path` to kotlinc: its directory for a
/// `module-info.java`, whose annotations kotlinc reads from a source root
/// alone, and `path` for any other.
fn java_source_root(path: &str) -> String {
    path.strip_suffix("/module-info.java")
        .unwrap_or(path)
        .to_string()
}

/// `paths` as one class path argument.
fn joined(paths: &[PathBuf]) -> Result<String> {
    Ok(std::env::join_paths(paths)?.to_string_lossy().into_owned())
}

/// The modules one kotlinc run compiles: a build module, or the fragments of
/// a multiplatform compilation, which `refines:` edges join.
#[derive(Debug, PartialEq, Eq)]
struct Unit {
    /// The unit's output directory below the fixture's.
    out: String,
    /// The output directories of the units it depends on.
    deps: Vec<String>,
    /// The output directories of the units whose internals it sees.
    friends: Vec<String>,
    /// The fragments of a multiplatform compilation; empty otherwise.
    fragments: Vec<Fragment>,
    /// The indices of the unit's files in the fixture.
    files: Vec<usize>,
}

/// One fragment of a multiplatform compilation.
#[derive(Debug, PartialEq, Eq)]
struct Fragment {
    name: String,
    refines: Vec<String>,
}

/// The fixture's compilation units in dependency order, when every file with
/// code names its module and there are several. A module that states no edges
/// depends on nothing, as a library of the others does. `None` compiles every
/// file together, as a fixture with no module graph reads.
fn units(files: &[FixtureFile]) -> Option<Vec<Unit>> {
    let mut edges: BTreeMap<&str, &[String]> = BTreeMap::new();
    for file in files {
        let Some(module) = file.module_id.as_deref() else {
            // Comments before the first file marker belong to no module.
            if holds_no_code(&file.content) {
                continue;
            }
            return None;
        };
        let deps = edges.entry(module).or_default();
        if let Some(stated) = file.module_deps.as_deref() {
            *deps = stated;
        }
    }
    if edges.len() < 2 {
        return None;
    }
    // The unit of each module: modules `refines:` edges join share one, named
    // for the first of them in name order.
    let mut unit_of: BTreeMap<&str, &str> = edges.keys().map(|&m| (m, m)).collect();
    for (&module, deps) in &edges {
        for refined in deps.iter().filter_map(|d| d.strip_prefix("refines:")) {
            let (&own, &other) = (unit_of.get(module)?, unit_of.get(refined)?);
            let (keep, replace) = (own.min(other), own.max(other));
            for unit in unit_of.values_mut() {
                if *unit == replace {
                    *unit = keep;
                }
            }
        }
    }
    let names: BTreeSet<&str> = unit_of.values().copied().collect();
    let mut pending = Vec::new();
    for name in names {
        let members: Vec<&str> = unit_of
            .iter()
            .filter(|(_, unit)| **unit == name)
            .map(|(&module, _)| module)
            .collect();
        let mut unit = Unit {
            out: module_dir(name),
            deps: Vec::new(),
            friends: Vec::new(),
            fragments: Vec::new(),
            files: (0..files.len())
                .filter(|&i| {
                    files
                        .get(i)
                        .and_then(|f| f.module_id.as_deref())
                        .is_some_and(|m| members.contains(&m))
                })
                .collect(),
        };
        let mut multiplatform = members.len() > 1;
        for &member in &members {
            let mut fragment = Fragment {
                name: member.to_string(),
                refines: Vec::new(),
            };
            for dep in edges.get(member)?.iter() {
                if let Some(refined) = dep.strip_prefix("refines:") {
                    fragment.refines.push(refined.to_string());
                    multiplatform = true;
                    continue;
                }
                let (list, target) = match dep.strip_prefix("friend:") {
                    Some(target) => (&mut unit.friends, target),
                    None => (&mut unit.deps, dep.as_str()),
                };
                let &other = unit_of.get(target)?;
                if other != name {
                    list.push(module_dir(other));
                }
            }
            unit.fragments.push(fragment);
        }
        if !multiplatform {
            unit.fragments.clear();
        }
        pending.push(unit);
    }
    let mut ordered: Vec<Unit> = Vec::new();
    while !pending.is_empty() {
        let next = pending.iter().position(|unit| {
            unit.deps
                .iter()
                .chain(&unit.friends)
                .all(|dep| ordered.iter().any(|done| done.out == *dep))
        })?;
        ordered.push(pending.remove(next));
    }
    Some(ordered)
}

#[cfg(test)]
mod tests {
    use vlie_common::split_multi_file_fixture;

    use super::*;

    fn units_of(source: &str) -> Vec<Unit> {
        units(&split_multi_file_fixture(source, Language::Kotlin)).unwrap()
    }

    #[test]
    fn a_dependency_compiles_before_the_module_that_reads_it() {
        let units = units_of(
            "// ===== file: app/A.kt =====\n// MODULE: app -> lib\nclass A\n\
             // ===== file: lib/B.kt =====\n// MODULE: lib ->\nclass B\n\
             // ===== file: test/T.kt =====\n// MODULE: test -> friend:app\nclass T\n",
        );
        let order: Vec<&str> = units.iter().map(|u| u.out.as_str()).collect();
        assert_eq!(order, ["module_lib", "module_app", "module_test"]);
        assert_eq!(units[1].deps, ["module_lib"]);
        assert_eq!(units[2].friends, ["module_app"]);
        assert!(units.iter().all(|u| u.fragments.is_empty()));
    }

    #[test]
    fn comments_before_the_first_marker_leave_the_module_graph_whole() {
        let units = units_of(
            "// A header comment.\n\
             // ===== file: app/A.kt =====\n// MODULE: app -> lib\nclass A\n\
             // ===== file: lib/B.kt =====\n// MODULE: lib\nclass B\n",
        );
        let order: Vec<&str> = units.iter().map(|u| u.out.as_str()).collect();
        assert_eq!(order, ["module_lib", "module_app"]);
    }

    #[test]
    fn modules_without_edges_compile_apart() {
        let units = units_of(
            "// ===== file: A.kt =====\n// MODULE: :a\nclass A\n\
             // ===== file: B.kt =====\n// MODULE: :b\nclass A\n",
        );
        assert_eq!(units.len(), 2);
        assert!(units.iter().all(|u| u.deps.is_empty()));
    }

    #[test]
    fn the_files_of_one_module_compile_together() {
        let files = split_multi_file_fixture(
            "// ===== file: A.kt =====\n// MODULE: a ->\nclass A\n\
             // ===== file: B.kt =====\n// MODULE: a\nclass B\n",
            Language::Kotlin,
        );
        assert_eq!(units(&files), None);
    }

    #[test]
    fn a_module_declaration_names_its_source_root() {
        assert_eq!(java_source_root("/src/module-info.java"), "/src");
        assert_eq!(java_source_root("/src/a/A.java"), "/src/a/A.java");
    }

    #[test]
    fn an_option_of_a_bundled_plugin_loads_it() {
        let home = Path::new("kotlinc");
        let args = [
            "-P".to_string(),
            "plugin:org.jetbrains.kotlin.assignment:annotation=a.Marker".to_string(),
        ];
        assert_eq!(
            plugin_args(home, &args),
            ["-Xplugin=kotlinc/lib/assignment-compiler-plugin.jar"]
        );
        let joined = "-P=plugin:org.jetbrains.kotlin.samWithReceiver:annotation=a.Marker";
        assert_eq!(
            plugin_args(home, &[joined.to_string()]),
            ["-Xplugin=kotlinc/lib/sam-with-receiver-compiler-plugin.jar"]
        );
        assert!(plugin_args(home, &["-nowarn".to_string()]).is_empty());
    }

    #[test]
    fn modules_a_refines_edge_joins_are_fragments_of_one_compilation() {
        let units = units_of(
            "// ===== file: c/C.kt =====\n// MODULE: common ->\nexpect class C\n\
             // ===== file: j/J.kt =====\n// MODULE: jvm -> refines:common\nactual class C\n",
        );
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].files, [0, 1]);
        let refines: Vec<_> = units[0]
            .fragments
            .iter()
            .map(|f| (f.name.as_str(), f.refines.len()))
            .collect();
        assert_eq!(refines, [("common", 0), ("jvm", 1)]);
    }
}
