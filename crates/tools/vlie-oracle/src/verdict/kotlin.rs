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
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, bail};
use parking_lot::Mutex;
use vlie_core::Language;
use vlie_fixtures::inferred_types::CompilerTypeRow;
use vlie_fixtures::{FixtureFile, VerdictDiagnostic};

use super::{Tool, module_dir};
use crate::oracle::{Level, parse_kotlinc_line};

/// The helper's path under the workspace root.
pub(crate) const HELPER: &str = "tools/kotlinc-verdict/KotlinVerdict.java";

/// The FIR plugin is compiled with the same compiler that loads it. Its
/// internal APIs are deliberately never linked into the Vlie process.
pub(crate) fn type_plugin(
    java: &Path,
    home: &Path,
    helper: &Path,
    scratch: &Path,
) -> Result<PathBuf> {
    fs::create_dir_all(scratch)?;
    let scratch = fs::canonicalize(scratch)?;
    let classes = scratch.join("classes");
    let archive = scratch.join("vlie-kotlin-types.jar");
    let source = helper.with_file_name("KotlinTypes.kt");
    let version =
        crate::kotlinc::installed_version(home).context("the FIR compiler has no build version")?;
    let mut parts = version.split('.');
    let major = parts
        .next()
        .context("missing Kotlin compiler major version")?
        .parse::<u32>()?;
    let minor = parts
        .next()
        .context("missing Kotlin compiler minor version")?
        .parse::<u32>()?;
    let legacy_checker = (major, minor) < (2, 2);
    let legacy_registrar = (major, minor) < (2, 3);
    let checker = helper.with_file_name(if legacy_checker {
        "KotlinTypesCheckerLegacy.kt"
    } else {
        "KotlinTypesChecker.kt"
    });
    let registrar = helper.with_file_name(if legacy_registrar {
        "KotlinTypesRegistrarLegacy.kt"
    } else {
        "KotlinTypesRegistrar.kt"
    });
    let compiler = home.join("lib/kotlin-compiler.jar");
    let mut child = Command::new(java)
        .arg("-cp")
        .arg(&compiler)
        .arg(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting kotlinc for the FIR type plugin")?;
    let mut words = vec![
        "-classpath".to_string(),
        compiler.to_string_lossy().into_owned(),
        "-jvm-target=17".to_string(),
        "-d".to_string(),
        classes.to_string_lossy().into_owned(),
        source.to_string_lossy().into_owned(),
        checker.to_string_lossy().into_owned(),
        registrar.to_string_lossy().into_owned(),
    ];
    if !legacy_checker {
        words.insert(0, "-Xcontext-parameters".to_string());
    }
    if words.iter().any(|word| word.contains(['\t', '\n'])) {
        bail!("a FIR plugin compiler argument holds a tab or a line break");
    }
    let mut input = child
        .stdin
        .take()
        .context("FIR plugin compiler has no input")?;
    writeln!(input, "{}", words.join("\t"))?;
    drop(input);
    let output = child.wait_with_output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || !text.lines().any(|line| line == "\u{1}OK") {
        bail!(
            "compiling the FIR type plugin failed: {text}{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let services = classes.join("META-INF/services");
    fs::create_dir_all(&services)?;
    fs::write(
        services.join("org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar"),
        "vlie.types.TypesPluginRegistrar\n",
    )?;
    fs::write(
        services.join("org.jetbrains.kotlin.compiler.plugin.CommandLineProcessor"),
        "vlie.types.TypesCommandLineProcessor\n",
    )?;
    let jar = java.with_file_name(if cfg!(windows) { "jar.exe" } else { "jar" });
    let packed = Command::new(&jar)
        .arg("--create")
        .arg("--file")
        .arg(&archive)
        .arg("-C")
        .arg(&classes)
        .arg(".")
        .output()?;
    if !packed.status.success() {
        bail!(
            "packing the FIR type plugin failed: {}",
            String::from_utf8_lossy(&packed.stderr)
        );
    }
    Ok(archive)
}

/// The CLI arguments for requesting resolved FIR type records. The output is
/// distinct for each invocation, including compilations in parallel workers.
pub(crate) fn type_args(plugin: &Path, records: &Path) -> [String; 3] {
    [
        format!("-Xplugin={}", plugin.display()),
        "-P".into(),
        format!("plugin:vlie.types:output={}", records.display()),
    ]
}

/// Decode every compiler row, rejecting a malformed output instead of
/// interpreting the missing attribution as an empty result.
pub(crate) fn read_type_rows(path: &Path) -> Result<Vec<CompilerTypeRow>> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("reading FIR type records {}", path.display()))?;
    text.lines()
        .map(|line| {
            let row = line
                .strip_prefix("VLIE_TYPE\t")
                .context("invalid FIR type record prefix")?;
            vlie_fixtures::inferred_types::decode_type_json(row.as_bytes())
                .context("decoding FIR type record")
        })
        .collect()
}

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
    pub(super) types: Vec<CompilerTypeRow>,
    /// A compiler failure after attribution may leave genuine partial rows.
    pub(super) capture_note: Option<String>,
}

/// The pinned compilers a run uses, and their idle JVMs.
pub(super) struct Compilers<'a> {
    java: &'a Path,
    helper: &'a Path,
    scratch: &'a Path,
    homes: Mutex<BTreeMap<String, PathBuf>>,
    idle: Mutex<BTreeMap<String, Vec<Worker>>>,
    plugins: Mutex<BTreeMap<String, PathBuf>>,
    next_record: AtomicUsize,
}

impl<'a> Compilers<'a> {
    pub(super) fn new(java: &'a Path, helper: &'a Path, scratch: &'a Path) -> Self {
        Self {
            java,
            helper,
            scratch,
            homes: Mutex::default(),
            idle: Mutex::default(),
            plugins: Mutex::default(),
            next_record: AtomicUsize::new(0),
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

    /// Kotlin's compiler finds top-level declarations in a binary library
    /// through its module's package-part index. A loose class-file fixture
    /// can carry the actual Metadata annotations without that index.
    pub(super) fn materialize_package_parts(&self, version: &str, classes: &Path) -> Result<()> {
        let home = self.home(version)?;
        let helper = self.helper.with_file_name("KotlinPackageParts.java");
        let output = Command::new(self.java)
            .arg("-cp")
            .arg(home.join("lib/kotlin-compiler.jar"))
            .arg(&helper)
            .arg(classes)
            .output()
            .with_context(|| format!("indexing embedded Kotlin package parts with {version}"))?;
        if !output.status.success() {
            bail!(
                "indexing embedded Kotlin package parts failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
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
            let (succeeded, capture_note) = match code.trim() {
                "OK" => (true, None),
                "COMPILATION_ERROR" => (false, None),
                "INTERNAL_ERROR" => {
                    // Retain the deepest compiler cause and its first frame.
                    // Do not reuse a JVM after an internal compiler failure.
                    let lines: Vec<_> = text.lines().collect();
                    let cause = lines
                        .iter()
                        .rposition(|line| line.starts_with("Caused by:"))
                        .or_else(|| lines.iter().position(|line| line.starts_with("exception:")));
                    let detail = cause
                        .map(|index| lines[index..lines.len().min(index + 2)].join(" "))
                        .unwrap_or_else(|| text.trim().to_string());
                    (false, Some(format!("kotlinc INTERNAL_ERROR: {detail}")))
                }
                other => bail!("kotlinc exited with {other}: {}", text.trim()),
            };
            if capture_note.is_none() {
                self.idle
                    .lock()
                    .entry(version.to_string())
                    .or_default()
                    .push(worker);
            }
            return Ok(Output {
                succeeded,
                text,
                types: Vec::new(),
                capture_note,
            });
        }
    }

    /// Run the pinned K2 compilation and read its resolved FIR types in the
    /// same pass as diagnostics, including a rejected source file.
    pub(super) fn compile_with_types(&self, version: &str, args: &[String]) -> Result<Output> {
        let plugin = {
            let mut plugins = self.plugins.lock();
            if let Some(plugin) = plugins.get(version) {
                plugin.clone()
            } else {
                let scratch = self.scratch.join("type-plugin").join(version);
                let plugin = type_plugin(self.java, &self.home(version)?, self.helper, &scratch)?;
                plugins.insert(version.to_string(), plugin.clone());
                plugin
            }
        };
        let dir = plugin
            .parent()
            .context("FIR plugin has no parent directory")?;
        let records = dir.join(format!(
            "records-{}",
            self.next_record.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&records, [])?;
        let mut args = args.to_vec();
        args.extend(type_args(&plugin, &records));
        let mut output = self.compile(version, &args)?;
        output.types = read_type_rows(&records)?;
        fs::remove_file(records)?;
        Ok(output)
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

/// A fixture's compiler acceptance, source-positioned diagnostics, and
/// attributed types, including notes about partial attribution.
pub(super) struct CompilationResult {
    /// Whether all compilation units succeeded.
    pub(super) accepts: bool,
    /// Diagnostics at positions in the whole fixture.
    pub(super) diagnostics: Vec<VerdictDiagnostic>,
    /// Attributed types from the Kotlin and Java sources.
    pub(super) types: Vec<CompilerTypeRow>,
    /// Partial attribution failures grouped by compiler.
    pub(super) capture_notes: BTreeMap<String, Vec<String>>,
}

impl Compilation<'_> {
    /// Whether kotlinc accepts the fixture, and what it reports, at positions
    /// in the whole fixture.
    pub(super) fn run(&self, tool: &Tool<'_>) -> Result<CompilationResult> {
        let mut diagnostics = Vec::new();
        let mut types = Vec::new();
        let mut notes = BTreeMap::new();
        let mut accepts = true;
        match units(self.files) {
            Some(units) => {
                for unit in units {
                    accepts &=
                        self.compile(tool, &unit, &mut diagnostics, &mut types, &mut notes)?;
                    if notes.contains_key("kotlinc") {
                        break;
                    }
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
                accepts &= self.compile(tool, &unit, &mut diagnostics, &mut types, &mut notes)?;
            }
        }
        diagnostics.sort();
        Ok(CompilationResult {
            accepts,
            diagnostics,
            types,
            capture_notes: notes,
        })
    }

    /// Compiles one unit, adds what kotlinc reports, and returns whether it
    /// reports no error.
    fn compile(
        &self,
        tool: &Tool<'_>,
        unit: &Unit,
        diagnostics: &mut Vec<VerdictDiagnostic>,
        types: &mut Vec<CompilerTypeRow>,
        notes: &mut BTreeMap<String, Vec<String>>,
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
            let output = tool.kotlinc.compile_with_types(self.version, &args)?;
            types.extend(output.types);
            if let Some(note) = output.capture_note {
                notes.entry("kotlinc".to_string()).or_default().push(note);
                return Ok(false);
            }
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
        if !java.is_empty() {
            let home = tool.kotlinc.home(self.version)?;
            class_path.push(home.join("lib/kotlin-stdlib.jar"));
            class_path.push(out.clone());
            let mut options = vec![
                OsString::from("-proc:none"),
                OsString::from("-classpath"),
                joined(&class_path)?.into(),
            ];
            if let Some(release) = self
                .args
                .iter()
                .find_map(|arg| arg.strip_prefix("-Xjdk-release="))
            {
                options.extend([OsString::from("--release"), OsString::from(release)]);
            }
            let sources: Vec<_> = java.iter().map(PathBuf::from).collect();
            let captured =
                super::capture_javac_types_at(tool.java, tool.helper, &options, &sources, None)?;
            types.extend(captured.rows);
            if !captured.notes.is_empty() {
                notes
                    .entry("javac".to_string())
                    .or_default()
                    .extend(captured.notes);
            }
            if !succeeded || unit.out == "." {
                return Ok(succeeded);
            }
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
    use vlie_fixtures::split_multi_file_fixture;

    use super::*;

    #[test]
    fn missing_package_part_index_is_materialized_from_embedded_metadata() {
        let root = crate::oracle::workspace_root().unwrap();
        let pins = crate::jdk::pins(&root).unwrap();
        let java = super::super::find_java(None).unwrap();
        let helper = root.join(HELPER);
        let scratch = tempfile::tempdir().unwrap();
        let compilers = Compilers::new(&java, &helper, scratch.path());
        let version = &pins.kotlinc.version;
        let sources = [
            ("Single.kt", "package embedded\nfun answer() = \"text\"\n"),
            (
                "First.kt",
                "@file:JvmName(\"Api\")\n@file:JvmMultifileClass\npackage embedded\nfun one() = 1\n",
            ),
            (
                "Second.kt",
                "@file:JvmName(\"Api\")\n@file:JvmMultifileClass\npackage embedded\nfun two() = 2\n",
            ),
        ];
        let classes = scratch.path().join("classes");
        let mut args = vec!["-d".into(), classes.to_string_lossy().into_owned()];
        for (name, source) in sources {
            let path = scratch.path().join(name);
            fs::write(&path, source).unwrap();
            args.push(path.to_string_lossy().into_owned());
        }
        assert!(compilers.compile(version, &args).unwrap().succeeded);
        let metadata = classes.join("META-INF");
        for entry in fs::read_dir(&metadata).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "kotlin_module") {
                fs::remove_file(path).unwrap();
            }
        }
        let single = classes.join("embedded/SingleKt.class");
        let original = fs::read(&single).unwrap();
        let consumer = scratch.path().join("Consumer.kt");
        fs::write(
            &consumer,
            "import embedded.answer\nimport embedded.one\nimport embedded.two\nfun use() = answer().length + one() + two()\n",
        )
        .unwrap();
        let args = vec![
            "-d".into(),
            scratch.path().join("out").to_string_lossy().into_owned(),
            "-classpath".into(),
            classes.to_string_lossy().into_owned(),
            consumer.to_string_lossy().into_owned(),
        ];
        assert!(!compilers.compile(version, &args).unwrap().succeeded);
        compilers
            .materialize_package_parts(version, &classes)
            .unwrap();
        assert_eq!(fs::read(single).unwrap(), original);
        let output = compilers.compile(version, &args).unwrap();
        assert!(output.succeeded, "{}", output.text);
    }

    #[test]
    fn compiler_crash_preserves_partial_capture_and_retires_worker() {
        let root = crate::oracle::workspace_root().unwrap();
        let pins = crate::jdk::pins(&root).unwrap();
        let java = super::super::find_java(None).unwrap();
        let helper = root.join(HELPER);
        let scratch = tempfile::tempdir().unwrap();
        let compilers = Compilers::new(&java, &helper, scratch.path());
        let version = &pins.kotlinc.version;
        let malformed = scratch.path().join("Broken.kt");
        fs::write(&malformed, "fun f() { when (val y: Any) { else -> 1 } }\n").unwrap();
        let args = vec![
            "-d".into(),
            scratch
                .path()
                .join("broken-out")
                .to_string_lossy()
                .into_owned(),
            malformed.to_string_lossy().into_owned(),
        ];
        let rejected = compilers.compile_with_types(version, &args).unwrap();
        assert!(!rejected.succeeded);
        if version == "2.5.0" {
            assert!(
                rejected
                    .capture_note
                    .as_deref()
                    .is_some_and(|note| note.contains("FirJavaWhenExhaustivenessWarningChecker"))
            );
            assert!(compilers.idle.lock().get(version).is_none_or(Vec::is_empty));
        }
        let healthy = scratch.path().join("Healthy.kt");
        fs::write(&healthy, "fun f() = 1\n").unwrap();
        let args = vec![
            "-d".into(),
            scratch
                .path()
                .join("healthy-out")
                .to_string_lossy()
                .into_owned(),
            healthy.to_string_lossy().into_owned(),
        ];
        let accepted = compilers.compile_with_types(version, &args).unwrap();
        assert!(accepted.succeeded && accepted.capture_note.is_none());
        assert!(!accepted.types.is_empty());
    }

    #[test]
    fn fir_type_plugin_reads_attributed_rejected_file() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeNullability, TypeRole};

        let root = crate::oracle::workspace_root().expect("workspace root");
        let pins = crate::jdk::pins(&root).expect("reference pins");
        let java = super::super::find_java(None).expect("reference java");
        let helper = root.join(HELPER);
        let scratch = tempfile::tempdir().expect("compiler probe directory");
        let compilers = Compilers::new(&java, &helper, scratch.path());
        let source = r#"fun <T> id(t: T): T = t
fun example(x: Any?): String {
    println("😀")
    val a = id("text")
    if (x is String) return id(x).substring(1)
    return a
}
val getterText: String get() = "getter"
fun runBlock(block: () -> Unit) {}
fun commentRange() { runBlock { println("body") // trailing comment
} }
fun assignments() { var value: String = "initial"; value = "rhs" }
fun rejected() { val mismatch: Int = "text" }
"#;
        let input = scratch.path().join("Types.kt");
        fs::write(&input, source).expect("write source");
        let version = &pins.kotlinc.version;
        let home = compilers.home(version).expect("reference kotlinc");
        let plugin = type_plugin(&java, &home, &helper, &scratch.path().join("plugin"))
            .expect("compile reference FIR plugin");
        let records = scratch.path().join("records");
        fs::write(&records, []).expect("prepare records");
        let mut args = vec![
            "-d".to_string(),
            scratch.path().join("out").to_string_lossy().into_owned(),
            input.to_string_lossy().into_owned(),
        ];
        args.extend(type_args(&plugin, &records));
        let output = compilers
            .compile(version, &args)
            .expect("compile rejected source");
        assert!(
            !output.succeeded,
            "the fixture deliberately has a type mismatch"
        );
        let rows = read_type_rows(&records).expect("read attributed types");
        let offset = |byte: usize| source[..byte].encode_utf16().count();
        let string = |row: &CompilerTypeRow| {
            matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.String")
                && row.ty.nullability == TypeNullability::NotNull
        };
        let id_call = source.find("id(\"text\")").expect("generic call");
        let local = source.find("val a").expect("inferred local") + 4;
        let getter = source.find("\"getter\"").expect("property getter result");
        let rhs = source.find("\"rhs\"").expect("assignment right-hand side");
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Expected
                && row.start == offset(rhs)
                && row.end == offset(rhs + "\"rhs\"".len())
                && string(row)),
            "assignment inherits expected type from attributed left-hand side"
        );
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Expected
                && row.start == offset(getter)
                && row.end == offset(getter + "\"getter\"".len())
                && string(row)),
            "getter inherits its property's expected type"
        );
        let body = source.find("println(\"body\")").expect("lambda body");
        let body_end = body + "println(\"body\")".len();
        assert!(rows.iter().any(|row| row.role == TypeRole::Expression
            && row.start == offset(body)
            && row.end == offset(body_end)));
        assert!(
            !rows.iter().any(|row| row.role == TypeRole::Expression
                && row.start == offset(body)
                && row.end > offset(body_end)),
            "a lambda body range excludes its trailing comment"
        );
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Declaration
                && row.start == offset(local)
                && row.end == offset(local + 1)
                && string(row)),
            "inferred declaration: {rows:?}"
        );
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Expression
                && row.start == offset(id_call)
                && string(row)),
            "generic call return"
        );
        assert!(
            rows.iter().any(|row| row.role == TypeRole::TypeArguments
                && row.start == offset(id_call)
                && matches!(&row.ty.shape, SemanticShape::Tuple { types } if types.len() == 1)),
            "inferred type arguments"
        );
        assert!(rows.iter().any(|row| row.role == TypeRole::Signature
            && row.start == offset(id_call) && matches!(&row.ty.shape, SemanticShape::Function { result, .. }
                if matches!(&result.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.String"))), "substituted signature");
        let smart = source.find("id(x)").expect("smart cast use") + 3;
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Expression
                && row.start == offset(smart)
                && row.end == offset(smart + 1)
                && string(row)),
            "post-smart-cast expression"
        );
        let mismatch = source.rfind("\"text\"").expect("mismatched expression");
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected
            && row.start == offset(mismatch) && matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.Int")), "expected type on rejected expression");
    }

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
