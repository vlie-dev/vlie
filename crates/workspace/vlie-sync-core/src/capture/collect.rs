// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading what a sync's compilations wrote, each line checked where it
//! enters.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use super::kit::CaptureKit;
use super::record::{
    CAPTURED_VERSION, CapturedClass, CapturedCompilation, CapturedDiagnostic, CapturedModel,
    load_captured, write_captured,
};
use crate::config::ProjectConfig;

/// The longest message a captured diagnostic keeps.
const MESSAGE_LIMIT: usize = 4096;

/// The longest reason a compilation without its capture keeps.
const REASON_LIMIT: usize = 512;

/// Files and capture records observed during collection and recompilation.
/// The disk adapter opens regular files without following their final link.
pub trait CaptureCollectionSource {
    /// List capture directory entries.
    ///
    /// # Errors
    /// Returns an I/O error when listing the directory fails.
    fn entries(&self, directory: &Path) -> io::Result<Vec<PathBuf>>;
    /// Names of entries held by the kit.
    fn held(&self, kit: &CaptureKit) -> FxHashSet<OsString> {
        self.entries(&kit.dir)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| path.file_name().map(OsString::from))
            .collect()
    }
    /// Open a regular file without following its final link.
    ///
    /// # Errors
    /// Returns an I/O error if the requested file cannot be opened.
    fn open_regular(&self, path: &Path) -> io::Result<Box<dyn Read>>;
    /// Resolve canonical input identity.
    ///
    /// # Errors
    /// Returns an I/O error when the path cannot be resolved.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
    /// Whether the entry itself is a regular file.
    fn is_regular(&self, path: &Path) -> bool;
    /// Remove a capture file.
    ///
    /// # Errors
    /// Returns an I/O error when file removal fails.
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    /// Discard the capture directory.
    fn discard_capture(&self, kit: &CaptureKit);
    /// Read the published capture record.
    fn load_record(&self, root: &Path) -> Option<CapturedModel>;
    /// Publish the capture record.
    ///
    /// # Errors
    /// Returns an I/O error if atomic publication fails.
    fn write_record(&self, root: &Path, model: &CapturedModel) -> io::Result<()>;
}

/// The filesystem and published capture record for a real sync.
pub struct DiskCaptureCollection;

impl CaptureCollectionSource for DiskCaptureCollection {
    fn entries(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        std::fs::read_dir(directory)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect()
    }

    fn held(&self, kit: &CaptureKit) -> FxHashSet<OsString> {
        kit.held()
    }

    fn open_regular(&self, path: &Path) -> io::Result<Box<dyn Read>> {
        Ok(Box::new(vlie_runtime::filesystem::open_read_no_follow(
            path,
        )?))
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        path.canonicalize()
    }

    fn is_regular(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn discard_capture(&self, kit: &CaptureKit) {
        kit.discard();
    }

    fn load_record(&self, root: &Path) -> Option<CapturedModel> {
        load_captured(root)
    }

    fn write_record(&self, root: &Path, model: &CapturedModel) -> io::Result<()> {
        write_captured(root, model)
    }
}

/// Reads the lines the kit's compilations wrote, keeps the ones that pass
/// the checks at the trust boundary, gives each compilation the module whose
/// directory holds its output, or else its reported files, and writes
/// `.vlie/captured.json` when any compilation ran, so a sync that ran no
/// compile keeps the last capture and one that did replaces it. `None` when
/// the last capture stays. The kit's capture directory is removed.
///
/// # Errors
///
/// When the capture directory can't be read or the record can't be written,
/// so that an earlier sync's record may still stand.
pub fn collect(
    root: &Path,
    config: &ProjectConfig,
    kit: &CaptureKit,
) -> io::Result<Option<CapturedModel>> {
    collect_from(&DiskCaptureCollection, root, config, kit)
}

/// Collect through the supplied capture filesystem and publication observations.
///
/// # Errors
/// Returns an error when the capture directory is unreadable or publication fails.
pub fn collect_from(
    source: &dyn CaptureCollectionSource,
    root: &Path,
    config: &ProjectConfig,
    kit: &CaptureKit,
) -> io::Result<Option<CapturedModel>> {
    let read = read_lines(source, root, config, kit);
    source.discard_capture(kit);
    let (compilations, mut off, compiled) = read?;
    if !compiled {
        // No javac ran, as when Maven finds every class up to date. A record
        // of an earlier sync with capture off can't stand for this one, which
        // was asked to capture: it is replaced by one that says nothing was
        // compiled and how to capture.
        if !source
            .load_record(root)
            .is_some_and(|earlier| earlier.disabled)
        {
            return Ok(None);
        }
        off.push(
            "capture was turned back on, but the build compiled nothing, so nothing was \
             captured; change a source file or run a clean build, then sync again"
                .to_string(),
        );
    }
    let model = CapturedModel {
        version: CAPTURED_VERSION,
        synced_at: config.synced_at.clone(),
        compilations,
        off,
        disabled: false,
    };
    source.write_record(root, &model)?;
    Ok(Some(model))
}

/// The compilations the kit's files hold, each distinct reason one ran
/// without its capture, and whether any javac ran.
fn read_lines(
    source: &dyn CaptureCollectionSource,
    root: &Path,
    config: &ProjectConfig,
    kit: &CaptureKit,
) -> io::Result<(Vec<CapturedCompilation>, Vec<String>, bool)> {
    let mut entries = source.entries(&kit.dir)?;
    entries.retain(|path| path.extension().is_some_and(|x| x == "jsonl"));
    entries.sort();
    let compiled = !entries.is_empty();
    let modules = ModuleDirs::of(config, root, source);
    let mut sources = Sources::under(root, source);
    let mut compilations = Vec::new();
    let mut off = Vec::new();
    for path in entries {
        let (compilation, reasons) = read_compilation(source, &path, &mut sources);
        for reason in reasons {
            // One reason holds for every compile of a JDK.
            if !off.contains(&reason) {
                off.push(reason);
            }
        }
        if !compilation.diagnostics.is_empty() || !compilation.generated.is_empty() {
            compilations.push(CapturedCompilation {
                module: modules.module(&compilation),
                ..compilation
            });
        }
    }
    Ok((compilations, off, compiled))
}

/// Removes the captures named in `earlier` of each compilation that ran again
/// since, so a build that is run once more over what it left gives each
/// compilation's diagnostics once. Those it found up to date stay.
pub fn drop_recompiled(kit: &CaptureKit, earlier: &FxHashSet<OsString>) {
    drop_recompiled_from(&DiskCaptureCollection, kit, earlier);
}

/// Reconcile repeated compilations using the supplied capture file observations.
pub fn drop_recompiled_from(
    source: &dyn CaptureCollectionSource,
    kit: &CaptureKit,
    earlier: &FxHashSet<OsString>,
) {
    let output = |name: &OsString| {
        let path = kit.dir.join(name);
        if path.extension().is_none_or(|x| x != "jsonl") {
            return None;
        }
        let mut header = String::new();
        BufReader::new(source.open_regular(&path).ok()?)
            .read_line(&mut header)
            .ok()?;
        let header: serde_json::Value = serde_json::from_str(&header).ok()?;
        if header.get("compilation")?.as_bool() != Some(true) {
            return None;
        }
        header.get("output")?.as_str().map(str::to_owned)
    };
    let held = source.held(kit);
    let again: FxHashSet<String> = held.difference(earlier).filter_map(output).collect();
    for name in earlier {
        if output(name).is_some_and(|output| again.contains(&output))
            && let Err(error) = source.remove_file(&kit.dir.join(name))
        {
            tracing::warn!(%error, "a compilation that ran again is captured twice");
        }
    }
}

/// The compilation the file at `path` holds, and why some or all of it is
/// missing.
fn read_compilation(
    source: &dyn CaptureCollectionSource,
    path: &Path,
    sources: &mut Sources<'_>,
) -> (CapturedCompilation, Vec<String>) {
    let mut compilation = CapturedCompilation::default();
    let mut reasons = Vec::new();
    let mut text = String::new();
    if let Err(error) = source
        .open_regular(path)
        .and_then(|mut file| file.read_to_string(&mut text))
    {
        reasons.push(format!("a compilation's capture couldn't be read: {error}"));
        return (compilation, reasons);
    }
    let mut generated = FxHashSet::default();
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            // A javac that was killed leaves its last line unfinished.
            reasons.push(
                "a compilation's capture ends early, so some of its diagnostics are missing"
                    .to_string(),
            );
            continue;
        };
        let field = |name: &str| value.get(name).and_then(|v| v.as_str());
        if value
            .get("compilation")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            compilation.output = field("output").map(str::to_string);
            compilation.proc = field("proc").map(str::to_string);
            compilation.processors = field("processor")
                .unwrap_or_default()
                .split(',')
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect();
        } else if value.get("disabled").is_some() {
            // The plugin turned itself off; its reason is the class and
            // message of what it caught.
            reasons.push(format!(
                "the capture plugin turned itself off on this javac ({})",
                printable(field("disabled").unwrap_or_default(), REASON_LIMIT)
            ));
        } else if let Some(reason) = field("off") {
            reasons.push(printable(reason, REASON_LIMIT));
        } else if value.get("generated").is_some() {
            if let Some(class) = checked_class(&value, sources)
                && generated.insert((class.name.clone(), class.file.clone()))
            {
                compilation.generated.push(class);
            }
        } else if let Some(diagnostic) = checked(&value, sources) {
            compilation.diagnostics.push(diagnostic);
        }
    }
    (compilation, reasons)
}

/// The first `limit` characters of `text` without its control characters.
fn printable(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}

/// What a diagnostic's position is checked against and recorded with.
#[derive(Clone)]
struct Source {
    /// The file, canonical, inside the project.
    path: String,
    lines: u32,
    /// Its length in UTF-16 code units, which javac counts positions in.
    units: u32,
    hash: String,
}

/// The project's source files that diagnostics name, each read once however
/// many diagnostics it has.
pub struct Sources<'a> {
    source: &'a dyn CaptureCollectionSource,
    /// The project's canonical root; none when it can't be resolved, and then
    /// no file is inside it.
    root: Option<PathBuf>,
    paths: FxHashMap<String, Option<PathBuf>>,
    read: FxHashMap<PathBuf, Option<Source>>,
}

impl<'a> Sources<'a> {
    /// Start a source cache confined to a build root.
    pub fn under(root: &Path, source: &'a dyn CaptureCollectionSource) -> Self {
        Self {
            source,
            root: source.canonicalize(root).ok(),
            paths: FxHashMap::default(),
            read: FxHashMap::default(),
        }
    }

    /// `file`'s canonical path when it lies inside the project.
    fn inside(&self, file: &str) -> Option<PathBuf> {
        let file = self.source.canonicalize(Path::new(file)).ok()?;
        file.starts_with(self.root.as_ref()?).then_some(file)
    }

    /// `file` when it is a readable file inside the project. Its first
    /// observation also supplies diagnostics that name it through other aliases.
    fn get(&mut self, file: &str) -> Option<&Source> {
        if !self.paths.contains_key(file) {
            let path = self.inside(file);
            self.paths.insert(file.to_owned(), path);
        }
        let path = self.paths.get(file)?.as_ref()?;
        self.read
            .entry(path.clone())
            .or_insert_with(|| {
                let mut bytes = Vec::new();
                self.source
                    .open_regular(path)
                    .ok()?
                    .read_to_end(&mut bytes)
                    .ok()?;
                let units = String::from_utf8_lossy(&bytes).encode_utf16().count();
                Some(Source {
                    path: path.to_string_lossy().into_owned(),
                    lines: u32::try_from(line_count(&bytes)).ok()?,
                    units: u32::try_from(units).ok()?,
                    hash: vlie_core::ContentHash::of_bytes(&bytes).to_string(),
                })
            })
            .as_ref()
    }
}

/// How many lines javac counts in `text`: one more than its terminators,
/// each a line feed, a carriage return or both together.
pub fn line_count(text: &[u8]) -> usize {
    let returns = text.iter().filter(|b| **b == b'\r').count();
    let feeds = text.iter().filter(|b| **b == b'\n').count();
    let pairs = text.windows(2).filter(|pair| *pair == b"\r\n").count();
    1 + returns + feeds - pairs
}

/// One captured line as a diagnostic, or `None` when it fails a check at
/// the trust boundary: a key of javac's grammar, a level javac uses, a file
/// inside the project with a position inside its text, and a message of
/// bounded, printable text.
///
/// A diagnostic that names a file but no position in it is left out too.
/// Those are javac's deferred notes, which count what other diagnostics
/// would say, such as `compiler.note.deprecated.filename`.
pub fn checked(value: &serde_json::Value, sources: &mut Sources<'_>) -> Option<CapturedDiagnostic> {
    let text = |name: &str| value.get(name).and_then(|v| v.as_str());
    let number = |name: &str| value.get(name)?.as_u64()?.try_into().ok();
    let key = text("key")?;
    let well_formed = key
        .strip_prefix("compiler.")
        .and_then(|k| k.split_once('.'))
        .is_some_and(|(level, rest)| {
            matches!(level, "err" | "warn" | "note")
                && !rest.is_empty()
                && rest.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_')
                })
        });
    if !well_formed {
        return None;
    }
    let kind = text("kind")?;
    if !matches!(kind, "ERROR" | "WARNING" | "MANDATORY_WARNING" | "NOTE") {
        return None;
    }
    let message: String = text("message")
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .take(MESSAGE_LIMIT)
        .collect();
    let mut diagnostic = CapturedDiagnostic {
        kotlinc: text("compiler") == Some("kotlinc"),
        key: key.to_string(),
        kind: kind.to_string(),
        message,
        processor: text("processor")
            .filter(|p| {
                p.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '.' | '$' | '_'))
            })
            .map(str::to_string),
        ..CapturedDiagnostic::default()
    };
    if let Some(file) = text("file") {
        let source = sources.get(file)?;
        let line: u32 = number("line")?;
        let column: u32 = number("column")?;
        if line == 0 || line > source.lines || column == 0 {
            return None;
        }
        diagnostic.offset = number("offset").filter(|offset| *offset <= source.units);
        diagnostic.file = Some(source.path.clone());
        diagnostic.line = line;
        diagnostic.column = column;
        diagnostic.text_hash = Some(source.hash.clone());
    }
    Some(diagnostic)
}

/// One captured generated class, or `None` when it fails a check at the
/// trust boundary: a binary name, and an existing `.class` file inside the
/// project.
pub fn checked_class(value: &serde_json::Value, sources: &Sources<'_>) -> Option<CapturedClass> {
    let name = value.get("generated")?.as_str()?;
    let valid = !name.is_empty()
        && name.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '$' | '_'))
        });
    if !valid {
        return None;
    }
    let file = sources.inside(value.get("file")?.as_str()?)?;
    if file.extension().is_none_or(|x| x != "class") || !sources.source.is_regular(&file) {
        return None;
    }
    Some(CapturedClass {
        name: name.to_string(),
        file: file.to_string_lossy().into_owned(),
    })
}

/// The directory of each build module, to find the module a path lies in.
pub struct ModuleDirs<'a> {
    root: &'a Path,
    /// The module of each directory, by the path the model gives it and by
    /// its canonical one, which the files of diagnostics have.
    modules: FxHashMap<PathBuf, &'a str>,
    /// The build's module when it has one.
    only: Option<&'a str>,
}

impl<'a> ModuleDirs<'a> {
    /// Index the configured module directories under the build root.
    pub fn of(
        config: &'a ProjectConfig,
        root: &'a Path,
        source: &dyn CaptureCollectionSource,
    ) -> Self {
        let mut modules = FxHashMap::default();
        for module in &config.modules {
            let Some(path) = module.path.as_deref() else {
                continue;
            };
            let dir = root.join(path);
            if let Ok(canonical) = source.canonicalize(&dir) {
                modules.insert(canonical, module.id.as_str());
            }
            modules.insert(dir, module.id.as_str());
        }
        Self {
            root,
            modules,
            only: match config.modules.as_slice() {
                [only] => Some(&only.id),
                _ => None,
            },
        }
    }

    /// The build module whose compilation `compilation` was: the one whose
    /// directory holds its class output. A build that hands javac its class
    /// output through the file manager, as Gradle does, names no `-d`; the
    /// files it reports on and generates then name the module. A build of one
    /// module compiles nothing but that module's code, wherever its output
    /// goes, as the catalog oracle's example whose module is its `src` and
    /// whose output is `out/`.
    pub fn module(&self, compilation: &CapturedCompilation) -> Option<String> {
        let reported = compilation
            .diagnostics
            .iter()
            .filter_map(|diagnostic| diagnostic.file.as_deref());
        let generated = compilation.generated.iter().map(|class| &*class.file);
        compilation
            .output
            .as_deref()
            .into_iter()
            .chain(reported)
            .chain(generated)
            .find_map(|path| self.holding(Path::new(path)))
            .or(self.only)
            .map(str::to_string)
    }

    /// The module whose directory is the closest one above `path`.
    fn holding(&self, path: &Path) -> Option<&'a str> {
        self.root
            .join(path)
            .ancestors()
            .find_map(|dir| self.modules.get(dir).copied())
    }
}
