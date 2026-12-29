// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading what a sync's compilations wrote, each line checked where it
//! enters.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use super::kit::CaptureKit;
use super::record::{
    CAPTURED_VERSION, CapturedClass, CapturedCompilation, CapturedDiagnostic, CapturedModel,
    load_captured, write_captured,
};
use crate::sync::config::ProjectConfig;

/// The longest message a captured diagnostic keeps.
const MESSAGE_LIMIT: usize = 4096;

/// The longest reason a compilation without its capture keeps.
const REASON_LIMIT: usize = 512;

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
    let read = read_lines(root, config, kit);
    kit.discard();
    let (compilations, mut off, compiled) = read?;
    if !compiled {
        // No javac ran, as when Maven finds every class up to date. A record
        // of an earlier sync with capture off can't stand for this one, which
        // was asked to capture: it is replaced by one that says nothing was
        // compiled and how to capture.
        if !load_captured(root).is_some_and(|earlier| earlier.disabled) {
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
    write_captured(root, &model)?;
    Ok(Some(model))
}

/// The compilations the kit's files hold, each distinct reason one ran
/// without its capture, and whether any javac ran.
fn read_lines(
    root: &Path,
    config: &ProjectConfig,
    kit: &CaptureKit,
) -> io::Result<(Vec<CapturedCompilation>, Vec<String>, bool)> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&kit.dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|x| x == "jsonl") {
            entries.push(path);
        }
    }
    entries.sort();
    let compiled = !entries.is_empty();
    let modules = ModuleDirs::of(config, root);
    let mut sources = Sources::under(root);
    let mut compilations = Vec::new();
    let mut off = Vec::new();
    for path in entries {
        let (compilation, reasons) = read_compilation(&path, &mut sources);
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
pub(in crate::sync) fn drop_recompiled(kit: &CaptureKit, earlier: &FxHashSet<OsString>) {
    let output = |name: &OsString| {
        let path = kit.dir.join(name);
        if path.extension().is_none_or(|x| x != "jsonl") {
            return None;
        }
        let mut header = String::new();
        BufReader::new(File::open(path).ok()?)
            .read_line(&mut header)
            .ok()?;
        let header: serde_json::Value = serde_json::from_str(&header).ok()?;
        header.get("output")?.as_str().map(str::to_owned)
    };
    let held = kit.held();
    let again: FxHashSet<String> = held.difference(earlier).filter_map(output).collect();
    for name in earlier {
        if output(name).is_some_and(|output| again.contains(&output))
            && let Err(error) = std::fs::remove_file(kit.dir.join(name))
        {
            tracing::warn!(%error, "a compilation that ran again is captured twice");
        }
    }
}

/// The compilation the file at `path` holds, and why some or all of it is
/// missing.
fn read_compilation(path: &Path, sources: &mut Sources) -> (CapturedCompilation, Vec<String>) {
    let mut compilation = CapturedCompilation::default();
    let mut reasons = Vec::new();
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            reasons.push(format!("a compilation's capture couldn't be read: {error}"));
            return (compilation, reasons);
        }
    };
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
        if value.get("compilation").is_some() {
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
struct Sources {
    /// The project's canonical root; none when it can't be resolved, and then
    /// no file is inside it.
    root: Option<PathBuf>,
    read: FxHashMap<String, Option<Source>>,
}

impl Sources {
    fn under(root: &Path) -> Self {
        Self {
            root: root.canonicalize().ok(),
            read: FxHashMap::default(),
        }
    }

    /// `file`'s canonical path when it lies inside the project.
    fn inside(&self, file: &str) -> Option<PathBuf> {
        let file = Path::new(file).canonicalize().ok()?;
        file.starts_with(self.root.as_ref()?).then_some(file)
    }

    /// `file` when it is a readable file inside the project.
    fn get(&mut self, file: &str) -> Option<&Source> {
        if !self.read.contains_key(file) {
            let source = self.inside(file).and_then(|path| {
                let bytes = std::fs::read(&path).ok()?;
                let units = String::from_utf8_lossy(&bytes).encode_utf16().count();
                Some(Source {
                    path: path.to_string_lossy().into_owned(),
                    lines: u32::try_from(line_count(&bytes)).ok()?,
                    units: u32::try_from(units).ok()?,
                    hash: vlie_common::ContentHash::of_bytes(&bytes).to_string(),
                })
            });
            self.read.insert(file.to_string(), source);
        }
        self.read.get(file)?.as_ref()
    }
}

/// How many lines javac counts in `text`: one more than its terminators,
/// each a line feed, a carriage return or both together.
fn line_count(text: &[u8]) -> usize {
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
fn checked(value: &serde_json::Value, sources: &mut Sources) -> Option<CapturedDiagnostic> {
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
fn checked_class(value: &serde_json::Value, sources: &Sources) -> Option<CapturedClass> {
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
    if file.extension().is_none_or(|x| x != "class") || !file.is_file() {
        return None;
    }
    Some(CapturedClass {
        name: name.to_string(),
        file: file.to_string_lossy().into_owned(),
    })
}

/// The directory of each build module, to find the module a path lies in.
struct ModuleDirs<'a> {
    root: &'a Path,
    /// The module of each directory, by the path the model gives it and by
    /// its canonical one, which the files of diagnostics have.
    modules: FxHashMap<PathBuf, &'a str>,
    /// The build's module when it has one.
    only: Option<&'a str>,
}

impl<'a> ModuleDirs<'a> {
    fn of(config: &'a ProjectConfig, root: &'a Path) -> Self {
        let mut modules = FxHashMap::default();
        for module in &config.modules {
            let Some(path) = module.path.as_deref() else {
                continue;
            };
            let dir = root.join(path);
            if let Ok(canonical) = dir.canonicalize() {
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
    fn module(&self, compilation: &CapturedCompilation) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    use crate::sync::options::SyncOptions;

    /// The plugin turns itself off on a javac whose internals it can't
    /// reach, here one started without the exports it reads, and the sync's
    /// capture then says the capture was off instead of holding nothing.
    #[test]
    fn a_plugin_that_turns_itself_off_is_reported() {
        let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let options = SyncOptions::new(PathBuf::new());
        let kit = CaptureKit::prepare(&java_home, &options).expect("the plugin didn't build");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let source = root.join("A.java");
        std::fs::write(&source, "class A {}\n").unwrap();
        // javac's own launcher, with the plugin on the class path and no
        // `--add-exports`: the plugin's first touch of javac's internals
        // fails to link.
        let mut javac = Command::new(java_home.join("bin").join("javac"));
        kit.apply(&mut javac);
        let output = javac
            .arg("-proc:none")
            .arg("-cp")
            .arg(&kit.home)
            .arg("-d")
            .arg(root.join("out"))
            .arg(&source)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let config: ProjectConfig =
            serde_json::from_str(r#"{"version": 1, "modules": []}"#).unwrap();
        let model = collect(&root, &config, &kit)
            .expect("the capture is readable")
            .expect("no capture written");
        let report = model.report().expect("the capture reads as on");
        assert!(report.contains("turned itself off"), "{report}");
        assert_eq!(load_captured(&root).and_then(|m| m.report()), Some(report));
    }

    /// Maven runs `compile` once more after a failed goal: what it compiles
    /// again replaces the earlier capture, and what it finds up to date keeps
    /// the only one it has.
    #[test]
    fn a_compilation_that_ran_again_is_kept_once() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: tmp.path().to_path_buf(),
            jdk: PathBuf::new(),
        };
        let capture = |name: &str, output: serde_json::Value| {
            let header = serde_json::json!({"compilation": true, "output": output});
            std::fs::write(tmp.path().join(name), format!("{header}\n")).unwrap();
        };
        capture("a1.jsonl", "/p/a/classes".into());
        capture("b1.jsonl", "/p/b/classes".into());
        capture("c1.jsonl", serde_json::Value::Null);
        std::fs::write(tmp.path().join("off-1.jsonl"), "{\"off\": \"why\"}\n").unwrap();
        let earlier = kit.held();
        capture("b2.jsonl", "/p/b/classes".into());
        capture("c2.jsonl", serde_json::Value::Null);
        drop_recompiled(&kit, &earlier);
        let mut kept: Vec<_> = kit.held().into_iter().collect();
        kept.sort();
        assert_eq!(
            kept,
            [
                "a1.jsonl",
                "b2.jsonl",
                "c1.jsonl",
                "c2.jsonl",
                "off-1.jsonl"
            ]
        );
    }

    /// ADR-0545: a compilation whose output lies under no module's
    /// directory belongs to the build's only module, and to none when the
    /// build has several.
    #[test]
    fn a_compilation_outside_every_module_belongs_to_the_only_one() {
        let root = Path::new("/p");
        let compilation = CapturedCompilation {
            output: Some("/p/out/classes".into()),
            ..CapturedCompilation::default()
        };
        let one: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [
                {"id": ":example", "path": "/p/src", "source_roots": []}]}"#,
        )
        .unwrap();
        assert_eq!(
            ModuleDirs::of(&one, root).module(&compilation).as_deref(),
            Some(":example")
        );
        let two: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [
                {"id": ":a", "path": "/p/a", "source_roots": []},
                {"id": ":b", "path": "/p/b", "source_roots": []}]}"#,
        )
        .unwrap();
        assert_eq!(ModuleDirs::of(&two, root).module(&compilation), None);
    }

    #[test]
    fn a_generated_class_outside_the_project_or_badly_named_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let class = root.join("out").join("p").join("Gen.class");
        std::fs::create_dir_all(class.parent().unwrap()).unwrap();
        std::fs::write(&class, [0xCA, 0xFE, 0xBA, 0xBE]).unwrap();
        let line = |name: &str, file: &Path| serde_json::json!({"generated": name, "file": file.to_string_lossy()});
        let sources = Sources::under(&root);
        let kept = checked_class(&line("p.Gen", &class), &sources).unwrap();
        assert_eq!(kept.name, "p.Gen");
        assert!(checked_class(&line("p.Gen;rm", &class), &sources).is_none());
        assert!(checked_class(&line("p.Gen", Path::new("/etc/hosts")), &sources).is_none());
        assert!(checked_class(&line("p.Gen", &root.join("A.java")), &sources).is_none());
    }

    #[test]
    fn a_line_outside_the_project_or_of_a_foreign_key_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join("A.java");
        std::fs::write(&file, "class A {}\n").unwrap();
        let mut sources = Sources::under(root);
        let line = |key: &str, file: &str, line: u32| {
            serde_json::json!({
                "key": key, "kind": "ERROR", "file": file, "line": line, "column": 1,
                "message": "Error!\u{7}", "processor": "p.Proc"
            })
        };
        let kept = checked(
            &line("compiler.err.proc.messager", &file.to_string_lossy(), 1),
            &mut sources,
        )
        .unwrap();
        assert_eq!(kept.message, "Error!");
        assert_eq!(kept.processor.as_deref(), Some("p.Proc"));
        assert_eq!(
            kept.text_hash,
            Some(vlie_common::ContentHash::of("class A {}\n").to_string())
        );
        let outside = line("compiler.err.proc.messager", "/etc/hosts", 1);
        assert!(checked(&outside, &mut sources).is_none());
        assert!(checked(&line("rm -rf", &file.to_string_lossy(), 1), &mut sources).is_none());
        assert!(
            checked(
                &line("compiler.err.proc.messager", &file.to_string_lossy(), 9),
                &mut sources
            )
            .is_none()
        );
        let compilation_level = serde_json::json!({
            "key": "compiler.warn.proc.unclosed.type.files", "kind": "WARNING", "message": "[A]"
        });
        assert!(
            checked(&compilation_level, &mut sources)
                .unwrap()
                .file
                .is_none()
        );
    }

    /// A kit that writes into `dir`, whose plugin no test runs.
    fn kit(dir: &Path) -> CaptureKit {
        std::fs::create_dir_all(dir).unwrap();
        CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: dir.to_path_buf(),
            jdk: PathBuf::new(),
        }
    }

    fn no_modules() -> ProjectConfig {
        serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap()
    }

    /// A line or column past the largest one a record holds is out of the
    /// text, not the small number its lower bits spell.
    #[test]
    fn a_position_too_large_for_the_record_is_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("A.java");
        std::fs::write(&file, "class A {}\n").unwrap();
        let mut sources = Sources::under(tmp.path());
        let mut position = |line: u64, column: u64, offset: u64| {
            checked(
                &serde_json::json!({
                    "key": "compiler.err.x", "kind": "ERROR", "message": "m",
                    "file": file, "line": line, "column": column, "offset": offset,
                }),
                &mut sources,
            )
        };
        let wraps_to_one = (1 << 32) + 1;
        assert!(position(1, 1, 0).is_some());
        assert_eq!(position(wraps_to_one, 1, 0), None);
        assert_eq!(position(1, wraps_to_one, 0), None);
        assert_eq!(position(1, 1, wraps_to_one).unwrap().offset, None);
    }

    /// javac ends a line at a line feed, a carriage return or both together,
    /// so a file of old line ends keeps the diagnostics of its later lines.
    #[test]
    fn lines_are_counted_as_javac_counts_them() {
        assert_eq!(line_count(b""), 1);
        assert_eq!(line_count(b"a\nb\n"), 3);
        assert_eq!(line_count(b"a\r\nb\r\n"), 3);
        assert_eq!(line_count(b"a\rb\r"), 3);
    }

    /// A source is read once however many diagnostics name it: a file that
    /// changes meanwhile gives all of them the text the first one saw.
    #[test]
    fn a_source_is_read_once_for_all_its_diagnostics() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("A.java");
        std::fs::write(&file, "one\n").unwrap();
        let name = file.to_string_lossy();
        let mut sources = Sources::under(tmp.path());
        let hash = sources.get(&name).unwrap().hash.clone();
        std::fs::write(&file, "two\n").unwrap();
        assert_eq!(sources.get(&name).unwrap().hash, hash);
    }

    /// Every compile of a JDK gives the same reason, which the report names
    /// once, and a capture that breaks off or can't be read is named too.
    #[test]
    fn reasons_are_reported_once_and_lost_lines_never_silently() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = kit(&tmp.path().join("capture"));
        let write = |name: &str, text: &[u8]| std::fs::write(kit.dir.join(name), text).unwrap();
        write("a.jsonl", b"{\"off\":\"old JDK\"}\n");
        write("b.jsonl", b"{\"disabled\":\"Oops\"}\n");
        write("c.jsonl", b"{\"off\":\"old JDK\"}\n");
        write("d.jsonl", b"{\"compilation\":true}\n{\"key\":\"compi");
        write("e.jsonl", b"\xff\n");
        write("jdk-1.answer", b"not a compilation");
        let model = collect(tmp.path(), &no_modules(), &kit).unwrap().unwrap();
        let [old, disabled, early, unreadable] = model.off.as_slice() else {
            panic!("{:?}", model.off);
        };
        assert_eq!(old, "old JDK");
        assert!(disabled.contains("turned itself off"), "{disabled}");
        assert!(early.contains("ends early"), "{early}");
        assert!(unreadable.contains("couldn't be read"), "{unreadable}");
        assert!(!kit.dir.exists());
    }

    /// A record that can't be written is an error, because the earlier sync's
    /// diagnostics would otherwise read as this one's.
    #[test]
    fn an_unwritable_record_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = kit(&tmp.path().join("capture"));
        std::fs::write(kit.dir.join("a.jsonl"), "{\"off\":\"x\"}\n").unwrap();
        std::fs::write(tmp.path().join(".vlie"), "a file, not a directory").unwrap();
        assert!(collect(tmp.path(), &no_modules(), &kit).is_err());
        assert!(!kit.dir.exists());
    }

    /// A compilation belongs to the innermost module above its files, also
    /// when the model names the module through a link.
    #[cfg(unix)]
    #[test]
    fn a_compilation_belongs_to_the_innermost_module() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().canonicalize().unwrap().join("real");
        std::fs::create_dir_all(real.join("a/b/src")).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let config: ProjectConfig = serde_json::from_str(
            r#"{"version": 4, "modules": [
                {"id": ":a", "path": "a", "source_roots": []},
                {"id": ":a:b", "path": "a/b", "source_roots": []}
            ]}"#,
        )
        .unwrap();
        let of = |file: PathBuf| {
            ModuleDirs::of(&config, &link).module(&CapturedCompilation {
                generated: vec![CapturedClass {
                    name: "G".into(),
                    file: file.to_string_lossy().into_owned(),
                }],
                ..CapturedCompilation::default()
            })
        };
        assert_eq!(of(real.join("a/b/src/G.class")).as_deref(), Some(":a:b"));
        assert_eq!(of(real.join("a/G.class")).as_deref(), Some(":a"));
        assert_eq!(of(real.join("G.class")), None);
    }
}
