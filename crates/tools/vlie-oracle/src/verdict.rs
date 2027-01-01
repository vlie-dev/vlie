// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask verdict` — record the reference compiler's verdict in each
//! diagnostics fixture's `//! verdict:` header line (ADR-0401).
//!
//! javac judges a Java fixture, and the kotlinc that
//! `tests/oracle/reference.toml` pins for its language version judges a
//! Kotlin one (the `kotlin` module).
//!
//! Each fixture is compiled alone (REQ-9427), at the release its `//! release:`
//! line states or the selected javac's own release (REQ-9426), by the JDK whose version
//! `tests/oracle/reference.toml` pins, through `tools/javac-verdict`, which
//! reports each diagnostic with its source's full path, so two embedded files
//! of one name stay apart. The command writes the verdict and type sidecar,
//! moving each `//! at:` position down with the code when needed.
//! Types-layer fixtures without a diagnostic verdict keep that header absent.
//! Attributed types are recorded separately beside the fixture, using the
//! same compiler inputs and a source hash. The command reports each changed
//! verdict and each recorded key no descriptor maps (REQ-9428). Mixed fixtures
//! with an explicit Kotlin module name compile Kotlin before javac runs.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;
use parking_lot::Mutex;
use rayon::prelude::*;
use vlie_core::{KotlinVersion, Language};
use vlie_fixtures::inferred_types::{
    CompilerTypeRow, TYPE_ROW_PREFIX, TYPE_SIDECAR_SUFFIX, TypeCoordinates, TypeSnapshot,
    decode_type_json, fixture_type_hash,
};
use vlie_fixtures::{
    FixtureCompiler, FixtureFile, FixtureHeaderEncoding, FixtureHeaderSplit, ReferencePins,
    Verdict, VerdictDiagnostic, build_modules, carries_javac_verdict, declared_module,
    fixture_header_line, fixture_source_hash, is_kotlin_fixture_option, split_multi_file_fixture,
};
use walkdir::WalkDir;

use crate::oracle::{KeyMap, workspace_root};

mod compact;
mod java;
pub(crate) mod kotlin;

/// The header key this command owns.
const VERDICT_KEY: &str = "verdict";
/// The line that opens a stated edit, which the verdict leaves out, as the
/// harness analyzes only the text before it first.
const AFTER_EDIT: &str = "// ===== after edit";
/// The compiler packages needed for diagnostic arguments, doclint keys,
/// and the attributed-tree type comparison.
pub(crate) const EXPORTS: [&str; 6] = [
    "jdk.compiler/com.sun.tools.javac.util=ALL-UNNAMED",
    "jdk.compiler/com.sun.tools.javac.code=ALL-UNNAMED",
    "jdk.compiler/com.sun.tools.javac.api=ALL-UNNAMED",
    "jdk.compiler/com.sun.tools.javac.tree=ALL-UNNAMED",
    "jdk.compiler/com.sun.tools.javac.resources=ALL-UNNAMED",
    "jdk.javadoc/jdk.javadoc.internal.doclint.resources=ALL-UNNAMED",
];

/// The helper's path under the workspace root.
pub(crate) const HELPER: &str = "tools/javac-verdict/JavacVerdict.java";

#[derive(Args)]
pub struct VerdictArgs {
    /// Fixtures, or directories of fixtures, to record verdicts for.
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    /// The `java` launcher of the reference JDK. Defaults to
    /// `$JAVA_HOME/bin/java`, then `java` on `PATH`.
    #[arg(long)]
    java: Option<PathBuf>,
    /// Report what would change and write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Append the path of each successfully published fixture to this file.
    #[arg(long)]
    completed: Option<PathBuf>,
    /// Convert existing type snapshots to the current compact representation
    /// without invoking either reference compiler.
    #[arg(long, conflicts_with_all = ["java", "completed"])]
    compact_types: bool,
    /// Apply an explicit, reviewed exact-difference manifest during migration.
    #[arg(long, requires = "compact_types")]
    type_notes: Option<PathBuf>,
}

/// What capturing one fixture's verdict did.
enum Outcome {
    Unchanged {
        keys: Vec<String>,
        types: TypeSnapshot,
    },
    Changed {
        /// The fixture's new bytes.
        text: Vec<u8>,
        keys: Vec<String>,
        types: TypeSnapshot,
    },
    /// A fixture no reference compiler judges alone: Java and Kotlin files
    /// with no Kotlin module name to compile them in order.
    Skipped,
}

pub fn run(args: &VerdictArgs) -> Result<()> {
    let root = workspace_root()?;
    let pins = crate::jdk::pins(&root)?;
    if args.compact_types {
        return compact::run(&args.paths, &pins, args.dry_run, args.type_notes.as_deref());
    }
    let java = find_java(args.java.as_deref())?;
    let version = java_version(&java)?;
    if !pins.javac.pins(&version) {
        bail!(
            "{} is version {version}, and tests/oracle/reference.toml does not pin it; pass the reference JDK's java with --java",
            java.display(),
        );
    }
    let helper = root.join(HELPER);
    let scratch = root.join("target/oracle/verdict");
    fs::create_dir_all(&scratch).with_context(|| format!("creating {}", scratch.display()))?;
    let work = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(&scratch)
        .with_context(|| format!("creating a verdict run directory in {}", scratch.display()))?;

    let mut fixtures = Vec::new();
    for path in &args.paths {
        for entry in WalkDir::new(path).sort_by_file_name() {
            let entry = entry.with_context(|| format!("reading {}", path.display()))?;
            let ext = entry.path().extension().and_then(|e| e.to_str());
            if matches!(ext, Some("java" | "kt" | "kts")) {
                fixtures.push(entry.path().to_path_buf());
            }
        }
    }
    if fixtures.is_empty() {
        bail!("no .java, .kt or .kts fixtures under the given paths");
    }

    let kotlin_helper = root.join(kotlin::HELPER);
    let compilers = kotlin::Compilers::new(&java, &kotlin_helper, work.path());
    let java_compilers = java::Compilers::new(&java, &helper, work.path());
    let completed = args
        .completed
        .as_ref()
        .map(|path| {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .with_context(|| format!("opening completion manifest {}", path.display()))
                .map(Mutex::new)
        })
        .transpose()?;
    let tool = Tool {
        java: &java,
        helper: &helper,
        version: &version,
        pins: &pins,
        kotlinc: &compilers,
        javac: &java_compilers,
    };
    fixtures.sort();
    fixtures.dedup();
    let outcomes: Vec<_> = fixtures
        .par_iter()
        .enumerate()
        .map(|(index, fixture)| {
            let dir = work.path().join(index.to_string());
            let shown = fixture.strip_prefix(&root).unwrap_or(fixture);
            let published = capture(fixture, &dir, &tool).and_then(|outcome| {
                let result = match outcome {
                    Outcome::Unchanged { keys, types } => {
                        record_types(fixture, types, args.dry_run)?;
                        Some((false, keys))
                    }
                    Outcome::Changed { text, keys, types } => {
                        println!("changed: {}", shown.display());
                        record_types(fixture, types, args.dry_run)?;
                        if !args.dry_run {
                            vlie_runtime::fs::write_atomic(fixture, |writer| {
                                writer.write_all(&text)
                            })
                            .with_context(|| format!("writing {}", fixture.display()))?;
                        }
                        Some((true, keys))
                    }
                    Outcome::Skipped => None,
                };
                if result.is_some()
                    && !args.dry_run
                    && let Some(manifest) = &completed
                {
                    let mut manifest = manifest.lock();
                    // A single append keeps a complete path together even
                    // when independent recorder invocations share a manifest.
                    manifest.write_all(format!("{}\n", shown.display()).as_bytes())?;
                    manifest.flush()?;
                }
                Ok(result)
            });
            (shown, published)
        })
        .collect();

    let key_map = KeyMap::from_descriptors();
    let (mut unchanged, mut changed, mut skipped) = (0, 0, 0);
    let mut unmapped = BTreeSet::new();
    let mut failures = Vec::new();
    for (shown, outcome) in outcomes {
        match outcome {
            Ok(Some((was_changed, keys))) => {
                changed += usize::from(was_changed);
                unchanged += usize::from(!was_changed);
                unmapped.extend(keys.into_iter().filter(|k| key_map.is_unmapped(k)));
            }
            Ok(None) => skipped += 1,
            Err(error) => failures.push(format!("{}: {error:#}", shown.display())),
        }
    }
    println!(
        "verdict: javac {version}; {changed} changed, {unchanged} unchanged, {skipped} skipped{}",
        if args.dry_run {
            " (dry run, nothing written)"
        } else {
            ""
        }
    );
    if !unmapped.is_empty() {
        println!("keys no descriptor maps ({}):", unmapped.len());
        for key in &unmapped {
            println!("  {key}");
        }
    }
    if !failures.is_empty() {
        drop(compilers);
        drop(java_compilers);
        let preserved = work.keep();
        bail!(
            "{} fixture(s) failed (compiler inputs retained in {}):\n{}",
            failures.len(),
            preserved.display(),
            failures.join("\n")
        );
    }
    Ok(())
}

/// The reference compilers and their helpers.
struct Tool<'a> {
    java: &'a Path,
    helper: &'a Path,
    version: &'a str,
    pins: &'a ReferencePins,
    kotlinc: &'a kotlin::Compilers<'a>,
    javac: &'a java::Compilers<'a>,
}

/// What a fixture's header states about how javac runs on it.
#[derive(Debug, Default, PartialEq, Eq)]
struct CompilerInputs {
    release: Option<u8>,
    /// Compiles at a source level with the JDK's own classes, as an option
    /// javac refuses beside `--release` needs (ADR-0545).
    source: Option<u8>,
    preview: bool,
    /// The javac lint categories `xlint:` turns on.
    xlint: Vec<String>,
    /// javac's options, as the gold harness reads them (ADR-0535).
    options: Vec<String>,
    /// The bundled plugins whose processor the compilation runs.
    processors: Vec<String>,
    /// One build module's options of its own, after the fixture's.
    module_options: Vec<(String, Vec<String>)>,
    kotlin_module_name: Option<String>,
    kotlin_args: Vec<String>,
    language_version: Option<String>,
    api_version: Option<String>,
    /// The kotlinc release that judges the fixture in place of the pinned one.
    kotlin_compiler: Option<String>,
    no_module_source_path: bool,
    no_class_output: bool,
}

impl CompilerInputs {
    fn read(header: &[String]) -> Result<Self> {
        let mut inputs = Self::default();
        let list = |value: &str| -> Vec<String> {
            value
                .split([',', ' '])
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        };
        for (key, value) in header.iter().filter_map(|l| fixture_header_line(l)) {
            match key {
                "release" => set_level(&mut inputs.release, key, value)?,
                "source" => set_level(&mut inputs.source, key, value)?,
                "preview" => set_flag(&mut inputs.preview, key, value, "true")?,
                "xlint" => inputs.xlint.extend(list(value)),
                "options" => {
                    for word in value.split_whitespace() {
                        if is_kotlin_fixture_option(word) {
                            inputs.kotlin_args.push(word.to_string());
                        } else {
                            inputs.options.push(word.to_string());
                        }
                    }
                }
                "language-version" => {
                    let _: vlie_core::KotlinVersion = value.parse()?;
                    if inputs.language_version.replace(value.to_string()).is_some() {
                        bail!("`language-version:` needs one version");
                    }
                }
                "api-version" => {
                    let _: vlie_core::KotlinVersion = value.parse()?;
                    if inputs.api_version.replace(value.to_string()).is_some() {
                        bail!("`api-version:` needs one version");
                    }
                }
                "kotlin-compiler" => {
                    vlie_core::KotlinCompilerVersion::of_release(value)
                        .context("`kotlin-compiler:` needs a kotlinc release")?;
                    if inputs.kotlin_compiler.replace(value.to_string()).is_some() {
                        bail!("`kotlin-compiler:` needs one version");
                    }
                }
                "processors" => inputs.processors.extend(list(value)),
                "module-options" => {
                    let mut words = value.split_whitespace().map(str::to_string);
                    let module = words
                        .next()
                        .context("`module-options:` names a build module")?;
                    inputs.module_options.push((module, words.collect()));
                }
                "kotlin-module-name" => {
                    if value.is_empty()
                        || inputs
                            .kotlin_module_name
                            .replace(value.to_string())
                            .is_some()
                    {
                        bail!("`kotlin-module-name:` needs one nonempty name");
                    }
                }
                "class-output" => set_flag(&mut inputs.no_class_output, key, value, "none")?,
                "module-source-path" => {
                    set_flag(&mut inputs.no_module_source_path, key, value, "none")?;
                }
                _ => {}
            }
        }
        Ok(inputs)
    }
}

/// Reads the one Java level that header line `key` of a fixture states.
fn set_level(level: &mut Option<u8>, key: &str, value: &str) -> Result<()> {
    let stated = value
        .parse()
        .with_context(|| format!("`{key}:` needs a Java level, not {value:?}"))?;
    if level.replace(stated).is_some() {
        bail!("`{key}:` needs one level");
    }
    Ok(())
}

/// Turns on the `flag` that header line `key` states with `on`, its one
/// value, which a header states once.
fn set_flag(flag: &mut bool, key: &str, value: &str, on: &str) -> Result<()> {
    if value != on {
        bail!("`{key}:` takes `{on}` alone, not {value:?}");
    }
    if std::mem::replace(flag, true) {
        bail!("`{key}:` is given more than once");
    }
    Ok(())
}

/// Compiles one fixture and returns its text with the new verdict line.
fn capture(fixture: &Path, dir: &Path, tool: &Tool<'_>) -> Result<Outcome> {
    let language = fixture
        .extension()
        .and_then(|ext| ext.to_str())
        .map_or(Language::Java, Language::from_extension);
    let raw = fs::read(fixture).with_context(|| format!("reading {}", fixture.display()))?;
    // ADR-0546: a fixture's body may hold bytes no UTF-8 decoder reads, which
    // javac compiles as they stand. The header is text (ASCII-compatible or
    // UTF-16); the body's bytes are kept, and the text below reads them
    // lossily only to find markers.
    let split = FixtureHeaderSplit::parse(&raw);
    let mut header_lines = Vec::with_capacity(split.lines.len());
    for (text, _) in &split.lines {
        let Some(text) = text.as_deref() else {
            bail!("the fixture's `//!` header is not valid text");
        };
        header_lines.push(text);
    }
    let raw_body: Option<&[u8]> = (split.encoding != FixtureHeaderEncoding::Ascii
        || std::str::from_utf8(&raw).is_err())
    .then_some(split.body);
    let header_len = header_lines.len();
    // The verdict line stays where it is, and a new one ends the header.
    let is_verdict =
        |line: &str| fixture_header_line(line).is_some_and(|(key, _)| key == VERDICT_KEY);
    let recorded = header_lines.iter().position(|l| is_verdict(l));
    let kept: Vec<&str> = header_lines
        .iter()
        .copied()
        .filter(|l| !is_verdict(l))
        .collect();
    let types_layer = fixture
        .ancestors()
        .any(|dir| dir.ends_with("tests/layers/types"));
    let write_verdict = !types_layer || recorded.is_some();
    let placeholder_index = recorded.unwrap_or(kept.len()).min(kept.len());
    // When the verdict changes the header's length, every position below it
    // moves by the difference.
    let delta = (kept.len() + usize::from(write_verdict)) as isize - header_len as isize;
    let mut header: Vec<String> = kept.iter().map(|l| shift_at(l, delta)).collect();
    let CompilerInputs {
        release,
        source,
        preview,
        xlint,
        mut options,
        processors: processor_ids,
        module_options,
        kotlin_module_name,
        kotlin_args,
        language_version,
        api_version,
        kotlin_compiler,
        no_module_source_path,
        no_class_output,
    } = CompilerInputs::read(&header)?;
    if write_verdict {
        header.insert(placeholder_index, format!("//! {VERDICT_KEY}: pending\n"));
    }
    let body: String = match split.encoding {
        FixtureHeaderEncoding::Ascii => String::from_utf8_lossy(split.body).into_owned(),
        FixtureHeaderEncoding::Utf16 { big_endian, .. } => {
            let units = split.body.as_chunks::<2>().0.iter().map(|&pair| {
                if big_endian {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            });
            char::decode_utf16(units)
                .map(|r| r.unwrap_or('\u{FFFD}'))
                .collect()
        }
    };
    let draft = format!("{}{body}", header.concat());

    let analyzed = match draft
        .match_indices(AFTER_EDIT)
        .find(|(i, _)| *i == 0 || draft.as_bytes()[i - 1] == b'\n')
    {
        Some((start, _)) => &draft[..start],
        None => draft.as_str(),
    };
    let files = split_multi_file_fixture(analyzed, language);
    let java = carries_javac_verdict(&files, kotlin_module_name.is_some());
    if !java && language == Language::Java && !types_layer {
        return Ok(Outcome::Skipped);
    }
    let level = release.or(source).map(vlie_core::JavaVersion);
    let [language, api]: [Option<Result<KotlinVersion, _>>; 2] =
        [&language_version, &api_version].map(|v| v.as_deref().map(str::parse));
    let kotlinc_version = tool.pins.version_for(FixtureCompiler::kotlinc(
        kotlin_compiler.as_deref(),
        language.transpose()?,
        api.transpose()?,
    ));
    if java {
        let pinned = tool.pins.version_for(FixtureCompiler::Javac(level));
        if tool.version != pinned {
            bail!("fixture requires javac {pinned}; pass that JDK's java with --java");
        }
    }
    let kotlin_release = release;
    let release = release.unwrap_or(
        tool.version
            .split('.')
            .next()
            .context("missing javac release")?
            .parse()?,
    );
    // `processors:` runs each named bundled plugin's processor from the
    // archive `reference.toml` pins, as a build with it on the processor
    // path does (ADR-0686).
    if !processor_ids.is_empty() {
        let archives = processor_ids
            .iter()
            .map(|id| {
                let coordinate = tool
                    .pins
                    .processors
                    .coordinate(id, level)
                    .with_context(|| {
                        format!("tests/oracle/reference.toml pins no processor for {id:?}")
                    })?;
                crate::jdk::local_archive(coordinate)
            })
            .collect::<Result<Vec<PathBuf>>>()?;
        let joined = std::env::join_paths(&archives).context("joining the processor path")?;
        options.push("-proc:full".to_string());
        options.push("-processorpath".to_string());
        options.push(joined.to_string_lossy().into_owned());
    }
    let encode_raw_fixture = |header: &[String], body: &[u8]| -> Vec<u8> {
        let mut out = split.encoding.bom().to_vec();
        out.extend(split.encoding.encode_header(&header.concat()));
        out.extend_from_slice(body);
        out
    };
    // The draft's bytes: its header and the fixture's own body bytes.
    let draft_bytes: Vec<u8> = match raw_body {
        Some(body) => {
            if files.len() != 1 || analyzed.len() != draft.len() {
                bail!(
                    "a fixture whose bytes are no UTF-8 holds one file and states no edit, \
                     because its markers are text"
                );
            }
            encode_raw_fixture(&header, body)
        }
        None => draft.clone().into_bytes(),
    };
    // A file under `modulepath/<jar>/` compiles into a JAR on the module
    // path, as the gold harness builds it, and is no source of the
    // fixture's own compilation.
    // A file under `classpath/<jar>/` compiles into a JAR on the class path,
    // and one under `patcharchive/<module>/` into a JAR patched into that
    // module.
    let (jar_files, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
        files.into_iter().partition(FixtureFile::in_archive);
    // A file under `patchmodule/<module>/` is patched into that module, as
    // the gold harness places it (ADR-0547); javac runs in the fixture's
    // root, so the directory is relative to it.
    options.extend(vlie_fixtures::patch_module_args(&files));
    // A file under `sourcepath/` lies on the source path, which javac reads
    // on demand, and is no source javac is given (ADR-0570).
    let (source_path_files, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
        files.into_iter().partition(FixtureFile::on_source_path);

    // A `classfiles/<path>.class` file is a class file put on the class path
    // as its bytes are, as the gold harness puts it.
    let (class_files, files): (Vec<FixtureFile>, Vec<FixtureFile>) = files
        .into_iter()
        .partition(|f| f.class_path_class().is_some());
    let class_dir = dir.join("classfiles");
    let mut embedded_kotlin = false;
    let mut supplied_package_index = false;
    for (path, bytes) in class_files.iter().filter_map(|f| f.class_path_class()) {
        supplied_package_index |= path.ends_with(".kotlin_module");
        embedded_kotlin |= supplied_package_index || vlie_library_index::has_kotlin_metadata(&bytes);
        let target = class_dir.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, bytes)?;
    }
    if embedded_kotlin
        && !supplied_package_index
        && files.iter().any(|file| file.language.is_kotlin())
    {
        tool.kotlinc
            .materialize_package_parts(kotlinc_version, &class_dir)?;
    }
    // A `classpath/<name>.jar` file is a JAR put on the class path as its
    // bytes are, as the gold harness puts it.
    let (prebuilt, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
        files.into_iter().partition(|f| f.prebuilt_jar().is_some());
    let src = dir.join("src");
    let out = dir.join("out");
    // A project file, such as a `lombok.config`, lies beside the sources,
    // where a processor reads it, and is no source javac is given.
    let (project_files, files): (Vec<FixtureFile>, Vec<FixtureFile>) =
        files.into_iter().partition(FixtureFile::is_project_file);
    for file in &project_files {
        let path = src.join(file.name.as_deref().unwrap_or_default());
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, &file.content)?;
    }
    fs::create_dir_all(&out)?;
    let jars = build_module_path(&jar_files, dir, tool)?;
    let mut class_path = build_class_path(&jar_files, dir, tool)?;
    let named_modules: Vec<PathBuf> = vlie_fixtures::class_path_jars(&jar_files)
        .iter()
        .zip(&class_path)
        .filter(|((_, files), _)| files.iter().any(|f| declares_module(f)))
        .map(|(_, jar)| jar.clone())
        .collect();
    for (module, jar) in build_patch_archives(&jar_files, dir, tool)? {
        options.push("--patch-module".to_string());
        options.push(format!("{module}={}", jar.display()));
    }
    for (name, bytes) in prebuilt.iter().filter_map(FixtureFile::prebuilt_jar) {
        let bytes = bytes.with_context(|| format!("{name} spells no hexadecimal bytes"))?;
        embedded_kotlin |= archive_has_kotlin_bytecode(&bytes);
        let jar = dir.join("prebuilt").join(name);
        fs::create_dir_all(dir.join("prebuilt"))?;
        fs::write(&jar, bytes)?;
        class_path.push(jar);
    }
    if !class_files.is_empty() {
        class_path.push(class_dir);
    }
    if java && embedded_kotlin && kotlin_module_name.is_none() {
        // The gold harness includes the pinned Kotlin stdlib alongside the
        // JDK. A Java source using embedded Kotlin bytecode needs the same
        // dependency, even though no Kotlin source is compiled here.
        let home = tool.kotlinc.home(&tool.pins.kotlinc.version)?;
        class_path.push(home.join("lib/kotlin-stdlib.jar"));
    }
    if !source_path_files.is_empty() {
        let source_path = src.join(vlie_fixtures::SOURCE_PATH_DIR);
        for file in &source_path_files {
            let path = src.join(file.name.as_deref().unwrap_or_default());
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, &file.content)?;
        }
        options.push("-sourcepath".to_string());
        options.push(source_path.to_string_lossy().into_owned());
    }
    let fixture_name = fixture
        .file_name()
        .context("a fixture path has a file name")?
        .to_string_lossy()
        .into_owned();
    let mut written = Vec::new();
    for file in &files {
        let name = file.name.clone().unwrap_or_else(|| fixture_name.clone());
        let path = src.join(&name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        match raw_body {
            Some(_) => fs::write(&path, &draft_bytes)?,
            None => fs::write(&path, &file.content)?,
        }
        let path = fs::canonicalize(&path)?;
        written.push((path, file.first_line));
    }
    let mut type_rows = Vec::new();
    let mut capture_notes = BTreeMap::new();
    let mut verdict = if java {
        // `module-source-path: none` compiles every file in javac's
        // single-module mode, as the gold harness then reads the fixture.
        let modular = !no_module_source_path
            && files.iter().any(|f| {
                f.name
                    .as_deref()
                    .is_some_and(|n| n.contains('/') && n.ends_with("/module-info.java"))
            });

        let javac = Javac {
            tool,
            release,
            source,
            preview,
            xlint: &xlint,
            options: &options,
            class_path: &class_path,
            root: &src,
            module_source_path: modular.then_some(src.as_path()),
            no_class_output,
            kotlin_module_name: kotlin_module_name.as_deref(),
            kotlin_args: &kotlin_args,
            language_version: language_version.as_deref(),
            api_version: api_version.as_deref(),
            kotlinc_version,
        };
        let reported = match build_modules(&files) {
            // A fixture that declares its build-module graph compiles one module
            // at a time, each against only the modules it depends on, because
            // that is what keeps a type of an unrelated module out of reach.
            Some(order) => {
                let mut reported = JavacRun::default();
                for (module, deps) in order {
                    let module_out = out.join(module_dir(module));
                    fs::create_dir_all(&module_out)?;
                    let classpath: Vec<PathBuf> =
                        deps.iter().map(|d| out.join(module_dir(d))).collect();
                    let sources: Vec<&Path> = files
                        .iter()
                        .zip(&written)
                        .filter(|(f, _)| f.module_id.as_deref() == Some(module))
                        .map(|(_, (p, _))| p.as_path())
                        .collect();
                    // A build module whose descriptor names a module a dependency
                    // declares too is that module's second source root, such as a
                    // test root with its own `module-info.java`, which a build
                    // compiles patched into the dependency's classes.
                    // A dependency compiled from the module source path holds its
                    // classes in a directory named for the module.
                    let patch = declared_module(&files, module).and_then(|name| {
                        deps.iter()
                            .find(|d| declared_module(&files, d) == Some(name))
                            .map(|d| {
                                let classes = out.join(module_dir(d));
                                let per_module = classes.join(name);
                                (
                                    name,
                                    if per_module.is_dir() {
                                        per_module
                                    } else {
                                        classes
                                    },
                                )
                            })
                    });
                    // A patched compile has no module source path, so each
                    // dependency declaring another module is read from the module
                    // path, where its descriptor's `requires` can name it.
                    let mut module_path: Vec<PathBuf> = match &patch {
                        Some((name, _)) => deps
                            .iter()
                            .filter(|d| declared_module(&files, d).is_some_and(|m| m != *name))
                            .map(|d| out.join(module_dir(d)))
                            .collect(),
                        None => Vec::new(),
                    };
                    module_path.extend(jars.iter().cloned());
                    let patch = patch.as_ref().map(|(name, dir)| (*name, dir.as_path()));
                    let own: &[String] = module_options
                        .iter()
                        .find(|(m, _)| m == module)
                        .map_or(&[], |(_, words)| words.as_slice());
                    reported.extend(javac.run(
                        &module_out,
                        &classpath,
                        &module_path,
                        &sources,
                        patch,
                        own,
                    )?);
                }
                reported
            }
            None => {
                if !module_options.is_empty() {
                    bail!(
                        "`module-options:` needs every file to name its build module and the \
                     modules it depends on, as `// MODULE: :app -> :lib` does"
                    );
                }
                let sources: Vec<&Path> = written.iter().map(|(p, _)| p.as_path()).collect();
                javac.run(&out, &[], &jars, &sources, None, &[])?
            }
        };

        let mut diagnostics = Vec::new();
        type_rows.extend(reported.types);
        if !reported.capture_notes.is_empty() {
            capture_notes.insert("javac".to_string(), reported.capture_notes);
        }
        if !reported.kotlin_capture_notes.is_empty() {
            capture_notes.insert("kotlinc".to_string(), reported.kotlin_capture_notes);
        }
        for line in reported.diagnostics.lines() {
            let cells: Vec<&str> = line.split('\t').collect();
            let [source, row, column, kind, key, fragment, symbol] = cells[..] else {
                bail!("unexpected helper line {line:?}");
            };
            if !matches!(kind, "ERROR" | "WARNING" | "MANDATORY_WARNING") {
                continue;
            }
            let row: usize = row.parse().unwrap_or(0);
            let column: usize = column.parse().unwrap_or(0);
            let first_line = written
                .iter()
                .find(|(p, _)| p.as_os_str() == source)
                .map(|(_, first)| *first);
            let line = match (first_line, row) {
                (Some(first), row) if row > 0 => first + row,
                _ => 0,
            };
            let present = |s: &str| (s != "-").then(|| s.to_string());
            diagnostics.push(VerdictDiagnostic {
                line,
                column,
                key: key.to_string(),
                fragment: present(fragment),
                kind: present(symbol),
            });
        }
        diagnostics.sort();
        let accepts = !diagnostics
            .iter()
            .any(|d| d.key.starts_with("compiler.err."));
        Verdict {
            compiler: "javac".to_string(),
            version: tool.version.to_string(),
            accepts,
            source_hash: fixture_source_hash(&draft_bytes),
            diagnostics,
        }
    } else {
        // javac's `options:` that kotlinc reads too.
        let mut args = kotlin_args;
        args.extend(options.iter().filter(|o| *o == "-nowarn").cloned());
        // The bytecode target of the reference JDK, or the newest one that
        // this kotlinc knows, so a call inlines from any library the fixture
        // compiles with it.
        match kotlin_release {
            Some(release) => args.push(format!("-Xjdk-release={release}")),
            None => args.extend(["-jvm-target".to_string(), kotlin::NEWEST_TARGET.to_string()]),
        }
        if let Some(module) = &kotlin_module_name {
            args.extend(["-module-name".to_string(), module.clone()]);
        }
        if let Some(version) = &language_version {
            args.extend(["-language-version".to_string(), version.clone()]);
        }
        if let Some(version) = &api_version {
            args.extend(["-api-version".to_string(), version.clone()]);
        }
        let compilation = kotlin::Compilation {
            version: kotlinc_version,
            args: &args,
            class_path: &class_path,
            module_path: &named_modules,
            files: &files,
            written: &written,
            out: &out,
        };
        let result = compilation.run(tool)?;
        type_rows.extend(result.types);
        capture_notes.extend(result.capture_notes);
        Verdict {
            compiler: "kotlinc".to_string(),
            version: kotlinc_version.to_string(),
            accepts: result.accepts,
            source_hash: fixture_source_hash(&draft_bytes),
            diagnostics: result.diagnostics,
        }
    };
    if capture_notes.contains_key("kotlinc") && write_verdict {
        // A compiler crash may leave genuine FIR observations but does not
        // establish a new verdict. Keep the existing valid reference verdict.
        let previous = recorded
            .and_then(|index| fixture_header_line(header_lines[index]))
            .context("kotlinc crashed before a reference verdict was available")?;
        let previous = Verdict::parse(previous.1).map_err(anyhow::Error::msg)?;
        if previous.compiler != verdict.compiler
            || previous.version != verdict.version
            || previous.source_hash != verdict.source_hash
        {
            bail!("kotlinc crashed and the prior reference verdict is stale");
        }
        verdict = previous;
    }
    let keys = verdict.diagnostics.iter().map(|d| d.key.clone()).collect();
    if write_verdict {
        header[placeholder_index] = format!("//! {VERDICT_KEY}: {}\n", verdict.render());
    }
    let new_text: Vec<u8> = match raw_body {
        Some(body) => encode_raw_fixture(&header, body),
        None => format!("{}{body}", header.concat()).into_bytes(),
    };
    let mut compilers = BTreeMap::new();
    if files.iter().any(|file| file.language == Language::Java) {
        compilers.insert("javac".to_string(), tool.version.to_string());
    }
    if files.iter().any(|file| file.language.is_kotlin()) {
        compilers.insert("kotlinc".to_string(), kotlinc_version.to_string());
    }
    let mut types = normalize_types(
        type_rows,
        &files,
        &written,
        &fixture_name,
        compilers,
        &new_text,
    )?;
    types.capture_notes = capture_notes;
    if new_text == raw {
        Ok(Outcome::Unchanged { keys, types })
    } else {
        Ok(Outcome::Changed {
            text: new_text,
            keys,
            types,
        })
    }
}

fn archive_has_kotlin_bytecode(bytes: &[u8]) -> bool {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    for index in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(index) else {
            continue;
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        if name.ends_with(".kotlin_module") {
            return true;
        }
        if name.ends_with(".class") {
            let mut class = Vec::new();
            if entry.read_to_end(&mut class).is_ok() && vlie_library_index::has_kotlin_metadata(&class) {
                return true;
            }
        }
    }
    false
}

/// Convert the compiler's paths and UTF-16 offsets to the same named source
/// files and coordinates that the gold harness compares. Only the primary
/// compiled fixture files participate; sourcepath helpers and generated
/// sources supply declarations for attribution.
fn normalize_types(
    rows: Vec<CompilerTypeRow>,
    files: &[FixtureFile],
    written: &[(PathBuf, usize)],
    fixture_name: &str,
    compilers: BTreeMap<String, String>,
    source: &[u8],
) -> Result<TypeSnapshot> {
    let mapped: BTreeMap<_, _> = files
        .iter()
        .zip(written)
        .map(|(file, (path, _))| (path.as_path(), (file, TypeCoordinates::new(&file.content))))
        .collect();
    let mut records = Vec::new();
    for row in rows {
        // Compiler recovery can expose a synthetic tree without a source
        // token. It has no range at which a type can be compared.
        if row.start >= row.end
            || row
                .start_position
                .zip(row.end_position)
                .is_some_and(|(start, end)| start >= end)
        {
            continue;
        }
        let path = PathBuf::from(&row.path);
        let mapped_file = mapped.get(path.as_path()).or_else(|| {
            let canonical = fs::canonicalize(&path).ok()?;
            mapped.get(canonical.as_path())
        });
        if let Some((file, coordinates)) = mapped_file {
            let name = file
                .name
                .clone()
                .unwrap_or_else(|| fixture_name.to_string());
            records.push(
                row.into_record_at(name, coordinates)
                    .map_err(anyhow::Error::msg)?,
            );
        }
    }
    Ok(TypeSnapshot::new(
        compilers,
        fixture_type_hash(source),
        records,
    ))
}

/// Record the compiler observations beside the fixture, carrying forward only
/// known differences that a maintainer has already classified. Renewing a
/// record must not silently accept new differences or forget resolved ones.
fn record_types(fixture: &Path, mut snapshot: TypeSnapshot, dry_run: bool) -> Result<()> {
    let mut name = fixture.as_os_str().to_os_string();
    name.push(TYPE_SIDECAR_SUFFIX);
    let path = PathBuf::from(name);
    let previous = match fs::read(&path) {
        Ok(bytes) => {
            let record = TypeSnapshot::from_compact_json(&bytes)
                .map_err(anyhow::Error::msg)
                .with_context(|| {
                    format!("reading {}; migrate old snapshots with `cargo xtask verdict --compact-types {}`", path.display(), fixture.display())
                })?;
            snapshot.known_differences = record.known_differences;
            Some(bytes)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let bytes = snapshot.to_compact_json().map_err(anyhow::Error::msg)?;
    if previous.as_deref() != Some(&bytes) {
        println!("types changed: {}", path.display());
        if !dry_run {
            vlie_runtime::fs::write_atomic(&path, |writer| writer.write_all(&bytes))
                .with_context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok(())
}

/// Why what the verdict helper printed holds no verdict, or `None` when it
/// holds one.
///
/// javac's compiler interface answers an exception of its own as it answers a
/// rejected compilation: it returns `false`, prints the trace on stderr and
/// adds no error to its diagnostics. So a run that judged no file, or printed
/// a trace through javac, is a verdict only when an error explains it. The
/// helper ends its list with whether javac judged the files, so a list without
/// that line was cut.
pub(crate) fn helper_failure(stdout: &str, stderr: &str) -> Option<String> {
    let mut judged = None;
    let mut rejected = false;
    for line in stdout.lines() {
        let mut cells = line.split('\t').skip(3);
        match (cells.next(), cells.next(), cells.next()) {
            (Some("NOTE"), Some("vlie.verdict.parsed"), files) => judged = files,
            (Some("ERROR"), Some(_), _) => rejected = true,
            _ => {}
        }
    }
    let Some(judged) = judged else {
        return Some("the verdict helper's output ends before its last line".to_string());
    };
    let trace = stderr
        .lines()
        .any(|line| line.starts_with("\tat com.sun.tools.javac."));
    if rejected || (judged != "0" && !trace) {
        return None;
    }
    let reason = stderr.lines().map(str::trim).find(|line| !line.is_empty());
    Some(format!(
        "javac ended without a verdict: {}",
        reason.unwrap_or("it judged no file and reported no error")
    ))
}

/// Attribute the same Java sources and compiler options that the oracle gave
/// javac, without generating classes or perturbing its diagnostic verdict.
pub(crate) fn capture_javac_types(
    java: &Path,
    helper: &Path,
    options: &[OsString],
    sources: &[PathBuf],
) -> Result<Vec<CompilerTypeRow>> {
    let captured = capture_javac_types_at(java, helper, options, sources, None)?;
    for note in &captured.notes {
        eprintln!("{note}");
    }
    Ok(captured.rows)
}

#[derive(Default)]
pub(crate) struct CapturedTypes {
    pub(crate) rows: Vec<CompilerTypeRow>,
    pub(crate) notes: Vec<String>,
}

pub(crate) fn capture_javac_types_at(
    java: &Path,
    helper: &Path,
    options: &[OsString],
    sources: &[PathBuf],
    cwd: Option<&Path>,
) -> Result<CapturedTypes> {
    if sources.is_empty() {
        return Ok(CapturedTypes::default());
    }
    let mut command = Command::new(java);
    for export in EXPORTS {
        command.arg("--add-exports").arg(export);
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let output = command
        .arg(helper)
        .arg("--vlie-types-only")
        .args(options)
        .arg("--")
        .args(sources)
        .output()
        .with_context(|| format!("running javac attribution helper {}", java.display()))?;
    if !output.status.success() {
        bail!(
            "javac type extraction failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let output =
        String::from_utf8(output.stdout).context("javac attribution output is not UTF-8")?;
    parse_javac_types(&output)
}

fn parse_javac_types(output: &str) -> Result<CapturedTypes> {
    if output.lines().last() != Some("VLIE_TYPES_COMPLETE") {
        bail!("javac type extraction returned incomplete output");
    }
    let rows = output
        .lines()
        .filter_map(|line| line.strip_prefix(TYPE_ROW_PREFIX))
        .map(|line| {
            decode_type_json(line.as_bytes())
                .with_context(|| format!("malformed compiler type row {line:?}"))
        })
        .collect::<Result<Vec<_>>>()?;
    let notes = output
        .lines()
        .filter_map(|line| line.strip_prefix("VLIE_TYPES_PARTIAL\t"))
        .map(str::to_string)
        .collect();
    Ok(CapturedTypes { rows, notes })
}

/// Compiles each module path JAR of a fixture, from its `modulepath/<jar>/`
/// files, into `<jar>.jar` under `dir`, with the reference JDK's `javac` and
/// `jar`, and returns the module path entry that holds them: none when the
/// fixture has no such file.
fn build_module_path(files: &[FixtureFile], dir: &Path, tool: &Tool<'_>) -> Result<Vec<PathBuf>> {
    // Each JAR compiles after the fixture JARs it requires, with them on its
    // module path.
    let jars = vlie_fixtures::module_path_jars(files);
    if jars.is_empty() {
        return Ok(Vec::new());
    }
    let bin = tool
        .java
        .parent()
        .context("the java launcher has a directory")?;
    let module_path = dir.join("modulepath");
    fs::create_dir_all(&module_path)?;
    for (name, files) in jars {
        let src = dir.join("modulepath-src").join(name);
        let classes = dir.join("modulepath-classes").join(name);
        fs::create_dir_all(&classes)?;
        let mut sources = Vec::new();
        for file in files {
            let path = src.join(file.module_path_relative().unwrap_or_default());
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, &file.content)?;
            sources.push(path);
        }
        let output = Command::new(bin.join("javac"))
            .arg("--module-path")
            .arg(&module_path)
            .arg("-d")
            .arg(&classes)
            .args(&sources)
            .output()
            .with_context(|| format!("running {}", bin.join("javac").display()))?;
        if !output.status.success() {
            bail!(
                "compiling module path JAR {name} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let output = Command::new(bin.join("jar"))
            .arg("--create")
            .arg("--file")
            .arg(module_path.join(format!("{name}.jar")))
            .arg("-C")
            .arg(&classes)
            .arg(".")
            .output()
            .with_context(|| format!("running {}", bin.join("jar").display()))?;
        if !output.status.success() {
            bail!(
                "packing module path JAR {name} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
    }
    Ok(vec![module_path])
}

/// Whether a file of a class path JAR makes that JAR a named module.
fn declares_module(file: &FixtureFile) -> bool {
    matches!(
        file.class_path_relative(),
        Some("module-info.java" | "module-info.class")
    )
}

/// Compiles each class path JAR of a fixture, from its `classpath/<jar>/`
/// files, into `<jar>.jar` under `dir`, with the reference JDK's `javac` and
/// `jar`, and returns the JARs, as the gold harness builds them.
fn build_class_path(files: &[FixtureFile], dir: &Path, tool: &Tool<'_>) -> Result<Vec<PathBuf>> {
    let bin = tool
        .java
        .parent()
        .context("the java launcher has a directory")?;
    let mut built = Vec::new();
    for (name, files) in vlie_fixtures::class_path_jars(files) {
        let src = dir.join("classpath-src").join(name);
        let classes = dir.join("classpath-classes").join(name);
        let manifest = dir.join("classpath-manifests").join(name);
        let mut has_manifest = false;
        fs::create_dir_all(&classes)?;
        let mut sources = Vec::new();
        for file in files {
            // A file that isn't a Java source, as a service entry, goes into
            // the JAR as it is, a `.class` entry from its hexadecimal bytes,
            // and the JAR's manifest is its own, as the gold harness builds
            // it.
            let relative = file.class_path_relative().unwrap_or_default();
            let resource = !relative.ends_with(".java");
            let bytes = if resource {
                file.class_path_resource()
                    .with_context(|| format!("{relative} spells no hexadecimal bytes"))?
            } else {
                file.content.clone().into_bytes()
            };
            let path = if relative == vlie_fixtures::JAR_MANIFEST {
                has_manifest = true;
                manifest.clone()
            } else if resource {
                classes.join(relative)
            } else {
                src.join(relative)
            };
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, bytes)?;
            if !resource {
                sources.push(path);
            }
        }
        if !sources.is_empty() {
            let output = Command::new(bin.join("javac"))
                .arg("-d")
                .arg(&classes)
                .args(&sources)
                .output()
                .with_context(|| format!("running {}", bin.join("javac").display()))?;
            if !output.status.success() {
                bail!(
                    "compiling class path JAR {name} failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
        }
        let jar = dir.join("classpath").join(format!("{name}.jar"));
        fs::create_dir_all(dir.join("classpath"))?;
        let mut jar_tool = Command::new(bin.join("jar"));
        jar_tool.arg("--create").arg("--file").arg(&jar);
        if has_manifest {
            jar_tool.arg("--manifest").arg(&manifest);
        }
        let output = jar_tool
            .arg("-C")
            .arg(&classes)
            .arg(".")
            .output()
            .with_context(|| format!("running {}", bin.join("jar").display()))?;
        if !output.status.success() {
            bail!(
                "packing class path JAR {name} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        built.push(jar);
    }
    Ok(built)
}

/// Compiles each patch archive of a fixture, from its
/// `patcharchive/<module>/` files, into `<module>.jar` under `dir`, with the
/// reference JDK's `javac` and `jar`, and returns each module with its JAR,
/// as the gold harness builds them.
fn build_patch_archives(
    files: &[FixtureFile],
    dir: &Path,
    tool: &Tool<'_>,
) -> Result<Vec<(String, PathBuf)>> {
    let bin = tool
        .java
        .parent()
        .context("the java launcher has a directory")?;
    let mut built = Vec::new();
    for (module, files) in vlie_fixtures::patch_archives(files) {
        let src = dir.join("patcharchive-src").join(module);
        let classes = dir.join("patcharchive-classes").join(module);
        fs::create_dir_all(&classes)?;
        let mut sources = Vec::new();
        for file in files {
            let path = src.join(file.patch_archive_relative().unwrap_or_default());
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, &file.content)?;
            sources.push(path);
        }
        // The sources compile into the module they patch.
        let mut patch = std::ffi::OsString::from(format!("{module}="));
        patch.push(&src);
        let output = Command::new(bin.join("javac"))
            .arg("--patch-module")
            .arg(patch)
            .arg("-d")
            .arg(&classes)
            .args(&sources)
            .output()
            .with_context(|| format!("running {}", bin.join("javac").display()))?;
        if !output.status.success() {
            bail!(
                "compiling the patch archive of {module} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let jar = dir.join("patcharchive").join(format!("{module}.jar"));
        fs::create_dir_all(dir.join("patcharchive"))?;
        let output = Command::new(bin.join("jar"))
            .arg("--create")
            .arg("--file")
            .arg(&jar)
            .arg("-C")
            .arg(&classes)
            .arg(".")
            .output()
            .with_context(|| format!("running {}", bin.join("jar").display()))?;
        if !output.status.success() {
            bail!(
                "packing the patch archive of {module} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        built.push((module.to_string(), jar));
    }
    Ok(built)
}

/// One module's diagnostics and attributed type rows.
#[derive(Default)]
struct JavacRun {
    diagnostics: String,
    types: Vec<CompilerTypeRow>,
    capture_notes: Vec<String>,
    kotlin_capture_notes: Vec<String>,
}

impl JavacRun {
    fn extend(&mut self, other: Self) {
        self.diagnostics.push_str(&other.diagnostics);
        self.types.extend(other.types);
        self.capture_notes.extend(other.capture_notes);
        self.kotlin_capture_notes.extend(other.kotlin_capture_notes);
    }
}

/// One javac configuration a fixture compiles under.
struct Javac<'a> {
    tool: &'a Tool<'a>,
    release: u8,
    /// The source level that replaces `--release`, compiled with
    /// `-source N -target N`.
    source: Option<u8>,
    preview: bool,
    /// The javac lint categories to turn on, passed as `-Xlint:<categories>`.
    xlint: &'a [String],
    /// The fixture's `options:` words, javac's module options, and the
    /// `--patch-module` its `patchmodule/` files ask for.
    options: &'a [String],
    /// The JARs the fixture's `classpath/` files compile into, on every
    /// compilation's class path.
    class_path: &'a [PathBuf],
    /// The fixture's root, where javac runs, so a relative directory in
    /// `options` reads as the gold harness reads it.
    root: &'a Path,
    module_source_path: Option<&'a Path>,
    no_class_output: bool,
    kotlin_module_name: Option<&'a str>,
    kotlin_args: &'a [String],
    language_version: Option<&'a str>,
    api_version: Option<&'a str>,
    /// The kotlinc that compiles a mixed fixture's Kotlin sources.
    kotlinc_version: &'a str,
}

impl Javac<'_> {
    /// Compiles `sources` into `out` with `classpath` and `module_path`,
    /// returning the helper's report, one diagnostic a line. With `patch`, the
    /// sources compile as a single module patched into the named module's
    /// classes in that directory, as `--patch-module` does, rather than from
    /// the module source path. `own` holds the options of the build module
    /// the sources are of, after the fixture's.
    fn run(
        &self,
        out: &Path,
        classpath: &[PathBuf],
        module_path: &[PathBuf],
        sources: &[&Path],
        patch: Option<(&str, &Path)>,
        own: &[String],
    ) -> Result<JavacRun> {
        let mut types = Vec::new();
        let mut classpath: Vec<PathBuf> =
            classpath.iter().chain(self.class_path).cloned().collect();
        if let Some(module) = self.kotlin_module_name {
            let home = self.tool.kotlinc.home(self.kotlinc_version)?;
            classpath.push(home.join("lib/kotlin-stdlib.jar"));
            if sources
                .iter()
                .any(|p| p.extension().is_some_and(|e| e == "kt"))
            {
                let mut args = vec![
                    "-module-name".into(),
                    module.to_string(),
                    "-d".into(),
                    out.to_string_lossy().into_owned(),
                    "-classpath".into(),
                    std::env::join_paths(&classpath)?
                        .to_string_lossy()
                        .into_owned(),
                ];
                args.extend(self.kotlin_args.iter().cloned());
                if let Some(version) = self.language_version {
                    args.extend(["-language-version".into(), version.to_string()]);
                }
                if let Some(version) = self.api_version {
                    args.extend(["-api-version".to_string(), version.to_string()]);
                }
                args.extend(sources.iter().map(|p| p.to_string_lossy().into_owned()));
                let output = self
                    .tool
                    .kotlinc
                    .compile_with_types(self.kotlinc_version, &args)?;
                types.extend(output.types);
                if let Some(note) = output.capture_note {
                    return Ok(JavacRun {
                        diagnostics: String::new(),
                        types,
                        capture_notes: Vec::new(),
                        kotlin_capture_notes: vec![note],
                    });
                }
                if !output.succeeded {
                    bail!("compiling Kotlin sources failed: {}", output.text.trim());
                }
                classpath.push(out.to_path_buf());
            }
        }
        let java_sources: Vec<_> = sources
            .iter()
            .copied()
            .filter(|p| p.extension().is_none_or(|e| e != "kt"))
            .collect();
        if java_sources.is_empty() {
            return Ok(JavacRun {
                diagnostics: String::new(),
                types,
                capture_notes: Vec::new(),
                kotlin_capture_notes: Vec::new(),
            });
        }
        let mut command = Command::new(self.tool.java);
        for export in EXPORTS {
            command.arg("--add-exports").arg(export);
        }
        command.current_dir(self.root).arg(self.tool.helper).args([
            "-proc:none",
            "-Xmaxerrs",
            "100000",
            "-Xmaxwarns",
            "100000",
        ]);
        match self.source {
            Some(source) => {
                let level = source.to_string();
                command.args(["-source", &level, "-target", &level]);
            }
            None => {
                command.arg("--release").arg(self.release.to_string());
            }
        }
        if !self.no_class_output {
            command.arg("-d").arg(out);
        }
        if self.preview {
            command.arg("--enable-preview");
        }
        // A category that starts with `-` is a javac option of its own, such
        // as `-XDfind=diamond` or `-Xdoclint`, and every other one is an
        // `-Xlint` category.
        let (option_lints, categories): (Vec<&String>, Vec<&String>) =
            self.xlint.iter().partition(|c| c.starts_with('-'));
        if !categories.is_empty() {
            let categories: Vec<&str> = categories.iter().map(|c| c.as_str()).collect();
            command.arg(format!("-Xlint:{}", categories.join(",")));
        }
        let worker_eligible = option_lints.is_empty()
            && self.options.is_empty()
            && own.is_empty()
            && std::env::var_os("CLASSPATH").is_none();
        command.args(option_lints);
        command.args(self.options);
        command.args(own);
        match patch {
            Some((module, classes)) => {
                let mut value = std::ffi::OsString::from(format!("{module}="));
                value.push(classes);
                command.arg("--patch-module").arg(value);
            }
            None => {
                if let Some(path) = self.module_source_path {
                    command.arg("--module-source-path").arg(path);
                }
            }
        }
        let implicit_classpath = classpath.is_empty();
        if !classpath.is_empty() {
            command
                .arg("-classpath")
                .arg(std::env::join_paths(classpath)?);
        }
        if !module_path.is_empty() {
            command
                .arg("--module-path")
                .arg(std::env::join_paths(module_path)?);
        }
        let mut options: Vec<OsString> = command
            .get_args()
            .skip(EXPORTS.len() * 2 + 1)
            .map(OsString::from)
            .collect();
        let java_sources: Vec<PathBuf> = java_sources.into_iter().map(Path::to_path_buf).collect();
        if worker_eligible
            && options.iter().all(|arg| arg.to_str().is_some())
            && java_sources.iter().all(|path| path.to_str().is_some())
        {
            // The one-shot launcher runs in the fixture source directory. Its
            // implicit class path is that directory, never the shared worker's.
            if implicit_classpath {
                options.push("-classpath".into());
                options.push(self.root.as_os_str().to_os_string());
            }
            let (diagnostics, output) = self.tool.javac.capture(&options, &java_sources)?;
            let captured = parse_javac_types(&output)?;
            types.extend(captured.rows);
            return Ok(JavacRun {
                diagnostics,
                types,
                capture_notes: captured.notes,
                kotlin_capture_notes: Vec::new(),
            });
        }
        command.arg("--");
        command.args(&java_sources);
        let output = command
            .output()
            .with_context(|| format!("running {}", self.tool.java.display()))?;
        if !output.status.success() {
            bail!(
                "the javac helper failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let diagnostics = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Some(reason) = helper_failure(&diagnostics, &stderr) {
            bail!(reason);
        }
        let captured = capture_javac_types_at(
            self.tool.java,
            self.tool.helper,
            &options,
            &java_sources,
            Some(self.root),
        )?;
        types.extend(captured.rows);
        Ok(JavacRun {
            diagnostics,
            types,
            capture_notes: captured.notes,
            kotlin_capture_notes: Vec::new(),
        })
    }
}

/// A directory name for build module `id`, which may hold `:` and `/`.
fn module_dir(id: &str) -> String {
    let name: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("module_{name}")
}

/// Moves each position of a `//! at:` line by `delta` lines, because a header
/// line added or removed moves the code below it; any other line is
/// unchanged.
fn shift_at(line: &str, delta: isize) -> String {
    let Some(("at", value)) = fixture_header_line(line) else {
        return line.to_string();
    };
    if delta == 0 {
        return line.to_string();
    }
    let shifted: Vec<String> = value
        .split([',', ' '])
        .filter(|e| !e.trim().is_empty())
        .map(|entry| {
            let entry = entry.trim();
            match entry.split_once('@').and_then(|(code, pos)| {
                let (l, c) = pos.split_once(':')?;
                Some((code, l.parse::<usize>().ok()?, c))
            }) {
                Some((code, l, c)) => format!("{code}@{}:{c}", l.saturating_add_signed(delta)),
                None => entry.to_string(),
            }
        })
        .collect();
    format!("//! at: {}\n", shifted.join(" "))
}

/// The reference JDK's `java` launcher.
fn find_java(given: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = given {
        return Ok(path.to_path_buf());
    }
    if let Some(home) = std::env::var_os("JAVA_HOME") {
        let java = Path::new(&home)
            .join("bin")
            .join(format!("java{}", std::env::consts::EXE_SUFFIX));
        if java.is_file() {
            return Ok(java);
        }
    }
    Ok(PathBuf::from("java"))
}

/// The version `java -version` prints, such as `25.0.5`.
fn java_version(java: &Path) -> Result<String> {
    let output = Command::new(java)
        .arg("-version")
        .output()
        .with_context(|| format!("running {} -version — is a JDK installed?", java.display()))?;
    let text = String::from_utf8_lossy(&output.stderr);
    // The launcher first prints the options `JAVA_TOOL_OPTIONS` gives it, which
    // may hold quotes of their own.
    text.split_once("version \"")
        .and_then(|(_, rest)| rest.split('"').next())
        .map(str::to_string)
        .with_context(|| format!("no version in {:?}", text.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_javac_worker_isolates_each_compilation() {
        let root = workspace_root().unwrap();
        let pins = crate::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let version = java_version(&java).unwrap_or_default();
        if !pins.javac.pins(&version) {
            assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
            return;
        }
        let scratch = tempfile::tempdir().unwrap();
        let helper = root.join(HELPER);
        let workers = java::Compilers::new(&java, &helper, scratch.path());
        for (index, value) in ["1", "\"text\""].into_iter().enumerate() {
            let dir = scratch.path().join(index.to_string());
            fs::create_dir(&dir).unwrap();
            let source = dir.join("Same.java");
            fs::write(
                &source,
                format!("class Same {{ void f() {{ var value = {value}; }} }}"),
            )
            .unwrap();
            let options = vec![
                "-proc:none".into(),
                "-classpath".into(),
                dir.as_os_str().to_os_string(),
            ];
            let (diagnostics, types) = workers
                .capture(&options, std::slice::from_ref(&source))
                .unwrap();
            assert!(diagnostics.contains("vlie.verdict.parsed\t1"));
            let worker_rows = parse_javac_types(&types).unwrap().rows;
            let separate = capture_javac_types(&java, &helper, &options, &[source]).unwrap();
            assert_eq!(worker_rows, separate);
            assert!(!worker_rows.is_empty());
        }
    }

    #[test]
    fn javac_attribution_retains_written_value_contexts() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeRole};

        let root = workspace_root().unwrap();
        let pins = crate::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let version = java_version(&java).unwrap_or_default();
        if !pins.javac.pins(&version) {
            assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Annotations.java");
        let text = r#"@interface A { String[] value(); int number() default 0; }
@A("single") class One {}
@A(value={"first", "second"}, number=1) class Two {
    String joined = "left" + "right";
    int target(int x) { return switch(x) { case 0 -> 2; default -> { yield 3; } }; }
    void standalone(int x) { var n = switch(x) { case 0 -> 4; default -> 5; }; }
    String conditional(boolean b) { return b ? "yes" : "no"; }
    int contexts(boolean check, int index, int[] values) {
        if (check) throw new IllegalStateException();
        int[] array = new int[index];
        return values[index];
    }
}
"#;
        fs::write(&source, text).unwrap();
        let rows =
            capture_javac_types(&java, &root.join(HELPER), &["-proc:none".into()], &[source])
                .unwrap();
        let at = |row: &CompilerTypeRow, written: &str| &text[row.start..row.end] == written;
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected
            && at(row, "\"single\"")
            && matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.String")));
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected
            && at(row, "{\"first\", \"second\"}")
            && matches!(&row.ty.shape, SemanticShape::Array { .. })));
        assert!(!rows.iter().any(|row| row.role == TypeRole::Expression
            && text[row.start..row.end].starts_with("value=")));
        assert!(!rows.iter().any(|row| row.role == TypeRole::Expected
            && matches!(&row.ty.shape, SemanticShape::Function { .. })));
        for written in ["\"left\"", "\"right\"", "\"left\" + \"right\""] {
            assert!(
                rows.iter()
                    .any(|row| row.role == TypeRole::Expression && at(row, written))
            );
        }
        for written in ["2", "3"] {
            assert!(rows.iter().any(|row| row.role == TypeRole::Expected
                && at(row, written)
                && matches!(&row.ty.shape, SemanticShape::Primitive { name } if name == "int")));
        }
        assert!(
            !rows
                .iter()
                .any(|row| row.role == TypeRole::Expected && (at(row, "4") || at(row, "5")))
        );
        for written in ["\"yes\"", "\"no\""] {
            assert!(rows.iter().any(|row| row.role == TypeRole::Expected && at(row, written)
                && matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.String")));
        }
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected
            && at(row, "(check)")
            && matches!(&row.ty.shape, SemanticShape::Primitive { name } if name == "boolean")));
        assert_eq!(
            rows.iter()
                .filter(|row| row.role == TypeRole::Expected
                    && at(row, "index")
                    && matches!(&row.ty.shape, SemanticShape::Primitive { name } if name == "int"))
                .count(),
            2
        );
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected && at(row, "new IllegalStateException()")
            && matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.Throwable")));
    }

    #[test]
    fn concurrent_verdicts_keep_separate_compiler_inputs() {
        let root = workspace_root().unwrap();
        let pins = crate::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let version = java_version(&java).unwrap_or_default();
        if !pins.javac.pins(&version) {
            assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
            return;
        }
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let inputs = dirs.each_ref().map(|dir| dir.path().join("Types.kt"));
        fs::write(&inputs[0], "fun answer() = 42\n").unwrap();
        fs::write(&inputs[1], "fun answer() = \"different\"\n").unwrap();
        std::thread::scope(|scope| {
            let workers = inputs.each_ref().map(|input| {
                let java = java.clone();
                scope.spawn(move || {
                    run(&VerdictArgs {
                        paths: vec![input.clone()],
                        java: Some(java),
                        dry_run: false,
                        completed: None,
                        compact_types: false,
                        type_notes: None,
                    })
                    .unwrap();
                })
            });
            for worker in workers {
                worker.join().unwrap();
            }
        });
        let snapshots = dirs.each_ref().map(|dir| {
            let sidecar = dir.path().join(format!("Types.kt{TYPE_SIDECAR_SUFFIX}"));
            TypeSnapshot::from_compact_json(&fs::read(sidecar).unwrap()).unwrap()
        });
        assert!(
            snapshots
                .iter()
                .all(|snapshot| !snapshot.records.is_empty())
        );
        assert_ne!(snapshots[0].source_hash, snapshots[1].source_hash);
        assert_ne!(snapshots[0].records, snapshots[1].records);
        for (input, snapshot) in inputs.iter().zip(&snapshots) {
            let source = fs::read_to_string(input).unwrap();
            let verdict = Verdict::parse(
                source
                    .lines()
                    .find_map(|line| line.strip_prefix("//! verdict: "))
                    .unwrap(),
            )
            .unwrap();
            assert!(verdict.accepts);
            assert!(verdict.diagnostics.is_empty());
            assert!(snapshot.capture_notes.is_empty());
        }
    }

    #[test]
    fn rejected_kotlin_module_retains_java_and_kotlin_attribution() {
        let root = workspace_root().unwrap();
        let pins = crate::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let version = java_version(&java).unwrap_or_default();
        if !pins.javac.pins(&version) {
            assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("Types.kt");
        fs::write(
            &input,
            "// ===== file: lib/Support.java =====\n\
             // MODULE: lib ->\n\
             package shared;\n\
             public class Support { public static int value() { return 1; } }\n\
             // ===== file: app/Rejected.kt =====\n\
             // MODULE: app -> lib\n\
             fun broken(): String = shared.Support.value()\n",
        )
        .unwrap();
        run(&VerdictArgs {
            paths: vec![input.clone()],
            java: Some(java),
            dry_run: false,
            completed: None,
            compact_types: false,
            type_notes: None,
        })
        .unwrap();

        let source = fs::read_to_string(input).unwrap();
        let verdict = Verdict::parse(
            source
                .lines()
                .find_map(|line| line.strip_prefix("//! verdict: "))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(verdict.compiler, "kotlinc");
        assert!(!verdict.accepts);
        assert!(verdict.diagnostics.iter().any(|diagnostic| {
            diagnostic.key == "RETURN_TYPE_MISMATCH"
                && source
                    .lines()
                    .nth(diagnostic.line - 1)
                    .is_some_and(|line| line.contains("fun broken"))
        }));
        let sidecar = dir.path().join(format!("Types.kt{TYPE_SIDECAR_SUFFIX}"));
        let snapshot = TypeSnapshot::from_compact_json(&fs::read(sidecar).unwrap()).unwrap();
        assert!(snapshot.capture_notes.is_empty());
        assert_eq!(snapshot.compilers["javac"], version);
        assert_eq!(snapshot.compilers["kotlinc"], verdict.version);
        for file in ["lib/Support.java", "app/Rejected.kt"] {
            assert!(
                snapshot
                    .records
                    .iter()
                    .any(|record| record.range.file == file)
            );
        }
    }

    #[test]
    fn attributed_javac_types_include_generic_calls_and_rejected_sources() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeRole};

        let root = workspace_root().unwrap();
        let pins = crate::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let Ok(version) = java_version(&java) else {
            assert!(
                std::env::var_os("CI").is_none(),
                "CI requires the pinned javac"
            );
            return;
        };
        if !pins.javac.pins(&version) {
            assert!(
                std::env::var_os("CI").is_none(),
                "CI requires pinned javac, found {version}"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Attributed.java");
        let content = "class Attributed { static <T> T id(T t) { return t; } \
            void test() { var x = id(\"text\"); int i = x.length(); missing(); } }";
        fs::write(&source, content).unwrap();
        let options: Vec<OsString> = ["-proc:none", "--release", "17"]
            .into_iter()
            .map(OsString::from)
            .collect();
        let rows = capture_javac_types(&java, &root.join(HELPER), &options, &[source]).unwrap();
        let at_call = content.find("id(\"text\")").unwrap();
        let has_string = |shape: &SemanticShape| {
            matches!(shape,
            SemanticShape::Nominal { name, .. } if name == "java.lang.String")
        };
        assert!(
            rows.iter()
                .any(|row| row.role == TypeRole::Declaration && has_string(&row.ty.shape))
        );
        assert!(rows.iter().any(|row| row.role == TypeRole::Signature && row.start == at_call
            && matches!(&row.ty.shape, SemanticShape::Function { result, .. } if has_string(&result.shape))));
        assert!(rows.iter().any(|row| row.role == TypeRole::TypeArguments && row.start == at_call
            && matches!(&row.ty.shape, SemanticShape::Tuple { types } if types.len() == 1 && has_string(&types[0].shape))));
        assert!(rows.iter().any(|row| row.role == TypeRole::Expression
            && row.start == content.find("x.length()").unwrap()
            && matches!(&row.ty.shape, SemanticShape::Primitive { name } if name == "int")));
    }

    #[test]
    fn at_positions_move_down_with_the_code() {
        assert_eq!(
            shift_at("//! at: J00019@3:5, J01001@7:1\n", 1),
            "//! at: J00019@4:5 J01001@8:1\n"
        );
        assert_eq!(shift_at("//! expect: none\n", 1), "//! expect: none\n");
        assert_eq!(shift_at("//! at: J00019@3:5\n", 0), "//! at: J00019@3:5\n");
    }

    /// Every spelling the hash covers reaches javac.
    #[test]
    fn a_spaced_header_line_selects_the_same_javac_inputs() {
        let lines = [
            ("release", "17"),
            ("source", "8"),
            ("preview", "true"),
            ("xlint", "unchecked, rawtypes"),
            (
                "options",
                "-Werror -XXLanguage:+ForbidParenthesizedLhsInAssignments -Wextra",
            ),
            ("language-version", "2.2"),
            ("api-version", "2.0"),
            ("kotlin-compiler", "2.4.20"),
            ("processors", "lombok"),
            ("module-options", ":app -nowarn"),
            ("kotlin-module-name", "core-lib"),
            ("module-source-path", "none"),
            ("class-output", "none"),
        ];
        let read = |spell: fn(&str, &str) -> String| {
            let header: Vec<String> = lines.iter().map(|(k, v)| spell(k, v)).collect();
            CompilerInputs::read(&header).unwrap()
        };
        let expected = CompilerInputs {
            release: Some(17),
            source: Some(8),
            preview: true,
            xlint: vec!["unchecked".into(), "rawtypes".into()],
            options: vec!["-Werror".into()],
            processors: vec!["lombok".into()],
            module_options: vec![(":app".into(), vec!["-nowarn".into()])],
            kotlin_module_name: Some("core-lib".into()),
            kotlin_args: vec![
                "-XXLanguage:+ForbidParenthesizedLhsInAssignments".into(),
                "-Wextra".into(),
            ],
            language_version: Some("2.2".into()),
            api_version: Some("2.0".into()),
            kotlin_compiler: Some("2.4.20".into()),
            no_module_source_path: true,
            no_class_output: true,
        };
        assert_eq!(read(|k, v| format!("//! {k}: {v}\n")), expected);
        assert_eq!(read(|k, v| format!("//!{k}:{v}\n")), expected);
        assert_eq!(read(|k, v| format!("//!  {k} :  {v}\n")), expected);
    }

    /// The gold harness refuses each of these headers, so a verdict recorded
    /// with a default in place of one would judge another program.
    #[test]
    fn a_line_the_gold_harness_refuses_selects_no_compiler_inputs() {
        for lines in [
            &["//! release: 1.8"][..],
            &["//! release:"],
            &["//! source: eight"],
            &["//! preview: false"],
            &["//! release: 17", "//! release: 21"],
            &["//! preview: true", "//! preview: true"],
            &["//! class-output: out"],
            &["//! class-output: none", "//! class-output: none"],
            &["//! module-source-path: src"],
            &[
                "//! module-source-path: none",
                "//! module-source-path: none",
            ],
        ] {
            let header: Vec<String> = lines.iter().map(|l| format!("{l}\n")).collect();
            assert!(CompilerInputs::read(&header).is_err(), "{lines:?}");
        }
    }

    #[test]
    fn a_build_module_declares_the_module_its_descriptor_names() {
        let files = split_multi_file_fixture(
            "// ===== file: m/module-info.java =====\n\
             // MODULE: :main ->\n\
             open module a.b{ exports p; }\n\
             // ===== file: m/p/A.java =====\n\
             // MODULE: :main ->\n\
             package p;\n\
             // ===== file: t/p/T.java =====\n\
             // MODULE: :test -> :main\n\
             package p;\n",
            Language::Java,
        );
        assert_eq!(declared_module(&files, ":main"), Some("a.b"));
        assert_eq!(declared_module(&files, ":test"), None);
    }
}
