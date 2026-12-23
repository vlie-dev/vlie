// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The capture of the diagnostics the build's own javac reports while
//! `vlie sync` runs its compile (ADR-0592).
//!
//! The sync builds the javac plugin `tools/vlie-capture/VlieCapture.java`
//! with the JDK it finds into Vlie's cache, and runs the build's compile with
//! the plugin on javac's processor or class path: Maven through the plugin's
//! own `main` as the forked compiler's executable, Gradle through its init
//! script. Each compilation writes lines of JSON into the sync's capture
//! directory; [`collect`] reads them, checks each line where it enters, and
//! writes `.vlie/captured.json` beside the project model.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::config::ProjectConfig;

/// The plugin's source, built with the build's JDK on first use.
const PLUGIN_SOURCE: &str = include_str!("../../../../tools/vlie-capture/VlieCapture.java");

/// The packages of `jdk.compiler` the plugin reads, which the JVM running
/// javac exports to it.
pub const EXPORTS: &[&str] = &[
    "jdk.compiler/com.sun.tools.javac.api=ALL-UNNAMED",
    "jdk.compiler/com.sun.tools.javac.util=ALL-UNNAMED",
    "jdk.compiler/com.sun.tools.javac.processing=ALL-UNNAMED",
];

/// The file beside `project.json` that holds the captured diagnostics.
pub const CAPTURED_FILE: &str = "captured.json";

/// The version of [`CapturedModel`]'s format.
pub const CAPTURED_VERSION: u32 = 1;

/// A built plugin and the directory one sync's compilations write into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureKit {
    /// The class directory holding the plugin and its service entry.
    pub home: PathBuf,
    /// The script a forked compile runs as its javac.
    pub wrapper: PathBuf,
    /// Where this sync's compilations write their lines.
    pub dir: PathBuf,
    /// The JDK the plugin was built with and the wrapper runs.
    pub jdk: PathBuf,
}

impl CaptureKit {
    /// Builds the plugin and its wrapper with the JDK at `java_home` into
    /// Vlie's cache, once per plugin source, wrapper and JDK, and makes a
    /// fresh capture directory. `None` when the JDK can't build it, and the
    /// sync then runs uncaptured.
    ///
    /// Every process with the same JDK shares the cache entry, so a sync
    /// builds it in a staging directory of its own and renames that into
    /// place whole: another sync sees either no entry or a complete one, and
    /// never rewrites a wrapper a running compile may be executing.
    pub fn prepare(java_home: &Path) -> Option<CaptureKit> {
        let dir = std::env::temp_dir().join(format!(
            "vlie-capture-{}-{}",
            std::process::id(),
            unique_suffix()
        ));
        let kit = Self::cached(java_home, dir)?;
        std::fs::create_dir_all(&kit.dir).ok()?;
        Some(kit)
    }

    /// The kit for `java_home` that writes where this one does, for a build
    /// that runs on another JDK.
    pub(super) fn for_jdk(&self, java_home: &Path) -> Option<CaptureKit> {
        Self::cached(java_home, self.dir.clone())
    }

    /// Records why some of this sync's compilations run uncaptured.
    pub(super) fn record_off(&self, reason: &str) {
        let line = serde_json::json!({ "off": reason }).to_string();
        let file = self.dir.join(format!("off-{}.jsonl", unique_suffix()));
        if let Err(error) = std::fs::write(file, line) {
            tracing::warn!(%error, %reason, "could not record why the capture was off");
        }
    }

    fn cached(java_home: &Path, dir: PathBuf) -> Option<CaptureKit> {
        let fingerprint = xxhash_rust::xxh3::xxh3_64(
            format!(
                "{PLUGIN_SOURCE}\0{SHELL_WRAPPER}\0{BATCH_WRAPPER}\0{}",
                java_home.display()
            )
            .as_bytes(),
        );
        let parent = dirs::cache_dir()?.join("vlie").join("capture");
        let cache = parent.join(format!("{fingerprint:016x}"));
        let home = cache.join("classes");
        let wrapper = cache.join(WRAPPER);
        if !wrapper.exists() {
            let staging = parent.join(format!(
                "{fingerprint:016x}.{}-{}",
                std::process::id(),
                unique_suffix()
            ));
            let built = build_kit(&staging, java_home, &home);
            let placed = built.is_some() && std::fs::rename(&staging, &cache).is_ok();
            if !placed {
                let _ = std::fs::remove_dir_all(&staging);
            }
            // A sync that lost the race to another uses the winner's entry.
            if !wrapper.exists() {
                return None;
            }
        }
        Some(CaptureKit {
            home,
            wrapper,
            dir,
            jdk: java_home.to_path_buf(),
        })
    }

    /// The arguments that make Maven's compiler plugin run javac forked
    /// through the plugin's `main`.
    pub fn maven_args(&self) -> Vec<String> {
        vec![
            "-Dmaven.compiler.fork=true".to_string(),
            format!("-Dmaven.compiler.executable={}", self.wrapper.display()),
        ]
    }

    /// Adds the environment a captured compile reads to `command`.
    pub fn apply(&self, command: &mut Command) {
        command
            .env("VLIE_CAPTURE_DIR", &self.dir)
            .env("VLIE_CAPTURE_HOME", &self.home);
    }
}

/// The name of the script a forked compile runs as its javac: a POSIX shell
/// script, or a batch file on Windows, where Maven's compiler plugin runs
/// the executable through `cmd.exe`.
const WRAPPER: &str = if cfg!(windows) { "javac.cmd" } else { "javac" };

/// A suffix no other directory this process names at the same time shares.
fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

/// Builds the plugin with the JDK at `java_home` into `staging/classes`,
/// with its service entry, and writes the wrapper beside it, naming `home`,
/// where the classes sit once `staging` is renamed into place.
fn build_kit(staging: &Path, java_home: &Path, home: &Path) -> Option<()> {
    let classes = staging.join("classes");
    std::fs::create_dir_all(&classes).ok()?;
    let source = staging.join("VlieCapture.java");
    std::fs::write(&source, PLUGIN_SOURCE).ok()?;
    let mut javac = Command::new(java_home.join("bin").join("javac"));
    for export in EXPORTS {
        javac.arg("--add-exports").arg(export);
    }
    let built = javac
        .args(["-source", "17", "-target", "17", "-nowarn", "-d"])
        .arg(&classes)
        .arg(&source)
        .output()
        .ok()?;
    if !built.status.success() {
        return None;
    }
    let services = classes.join("META-INF").join("services");
    std::fs::create_dir_all(&services).ok()?;
    std::fs::write(services.join("com.sun.source.util.Plugin"), "VlieCapture\n").ok()?;
    write_wrapper(&staging.join(WRAPPER), java_home, home)
}

/// Writes the script a forked compile runs as its javac: the JDK's `java`
/// with the exports the plugin reads and each `-J` option the build gave
/// javac, running the plugin's `main` with the arguments the build gave it.
fn write_wrapper(wrapper: &Path, java_home: &Path, home: &Path) -> Option<()> {
    let java = java_home.join("bin").join("java");
    let template = if cfg!(windows) {
        BATCH_WRAPPER
    } else {
        SHELL_WRAPPER
    };
    std::fs::write(wrapper, wrapper_text(template, &java, home)).ok()?;
    make_executable(wrapper)
}

/// `template` with the JDK's `java`, the plugin's class directory and the
/// exports it reads filled in.
fn wrapper_text(template: &str, java: &Path, home: &Path) -> String {
    let exports: String = EXPORTS
        .iter()
        .map(|e| format!(" --add-exports {e}"))
        .collect();
    template
        .replace("@HOME@", &home.display().to_string())
        .replace("@JAVA@", &java.display().to_string())
        .replace("@EXPORTS@", &exports)
}

/// The batch file a forked compile runs as its javac on Windows. `cmd.exe`
/// splits a batch file's arguments on `=`, `,` and `;` as well as on
/// spaces, so the batch file reads none of them: it hands `%*` on whole to
/// the plugin's `main`, and `-Dvlie.capture.relaunch=true` makes `main`
/// start one more JVM with the `-J` options among them, which `java` parsed
/// as javac would.
const BATCH_WRAPPER: &str = "@echo off\r\n\
\"@JAVA@\"@EXPORTS@ -Dvlie.capture.relaunch=true -Dvlie.capture.home=\"@HOME@\" -Dvlie.capture.dir=\"%VLIE_CAPTURE_DIR%\" -cp \"@HOME@\" VlieCapture %*\r\n\
exit /b %ERRORLEVEL%\r\n";

/// The POSIX shell script a forked compile runs as its javac. Every `-J`
/// option of the command line becomes one argument of `java` whole, through
/// the positional list and never a word-split variable, and `set -f` keeps
/// a `*` from expanding. An argument file's `-J` options are not read,
/// because javac rejects a `-J` in an argument file. The list then rotates
/// so the options lead and the build's arguments follow the plugin's class.
const SHELL_WRAPPER: &str = r#"#!/bin/sh
set -f
n=$#
for a in "$@"; do
  case "$a" in
    -J*) set -- "$@" "${a#-J}" ;;
  esac
done
set -- "$@" "-Dvlie.capture.home=@HOME@" "-Dvlie.capture.dir=$VLIE_CAPTURE_DIR" -cp "@HOME@" VlieCapture
i=0
while [ "$i" -lt "$n" ]; do
  a="$1"; shift; set -- "$@" "$a"; i=$((i + 1))
done
exec "@JAVA@"@EXPORTS@ "$@"
"#;

#[cfg(unix)]
fn make_executable(path: &Path) -> Option<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).ok()
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Option<()> {
    Some(())
}

/// The diagnostics one sync captured, by compilation, as
/// `.vlie/captured.json` holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedModel {
    pub version: u32,
    /// The sync that captured them, the model's `synced_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<String>,
    #[serde(default)]
    pub compilations: Vec<CapturedCompilation>,
    /// Why the capture was off for some or all of the sync's compilations:
    /// the plugin couldn't be built, or it turned itself off on a javac
    /// whose internals it doesn't know. Empty when every compilation was
    /// captured.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    /// Whether the sync was asked to capture nothing, so that no diagnostic
    /// is absent for lack of a capture that failed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub disabled: bool,
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

impl CapturedModel {
    /// A line for the sync's report when the capture was off anywhere, so a
    /// sync that captured nothing says so instead of looking clean.
    pub fn report(&self) -> Option<String> {
        if self.off.is_empty() {
            return None;
        }
        let mut reasons = self.off.clone();
        reasons.dedup();
        Some(format!(
            "the build's javac diagnostics were not captured: {}",
            reasons.join("; ")
        ))
    }

    /// The record of a sync that was asked to capture nothing: no
    /// diagnostic, and no failure to report. It replaces the record of an
    /// earlier sync, whose diagnostics the code may have outgrown.
    pub fn disabled(synced_at: Option<String>) -> CapturedModel {
        CapturedModel {
            version: CAPTURED_VERSION,
            synced_at,
            compilations: Vec::new(),
            off: Vec::new(),
            disabled: true,
        }
    }

    /// The record of a sync that compiled with no capture, because the
    /// plugin couldn't be built.
    pub fn without_plugin(synced_at: Option<String>, reason: String) -> CapturedModel {
        CapturedModel {
            version: CAPTURED_VERSION,
            synced_at,
            compilations: Vec::new(),
            off: vec![reason],
            disabled: false,
        }
    }
}

/// One compilation the build's javac ran and what it reported.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedCompilation {
    /// The build module whose compilation it was, by its model id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// The class output directory, `-d`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The `-proc:` mode, `none`, `only` or `full`, when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proc: Option<String>,
    /// The processors `-processor` names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub processors: Vec<String>,
    #[serde(default)]
    pub diagnostics: Vec<CapturedDiagnostic>,
    /// The class files the compilation's processors generated, which javac
    /// reads as roots of its next round (ADR-0605).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated: Vec<CapturedClass>,
}

/// One class file a processor generated through its `Filer`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedClass {
    /// The class's binary name.
    pub name: String,
    /// The class file, absolute, inside the project.
    pub file: String,
}

/// One diagnostic the build's javac reported.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedDiagnostic {
    /// Kotlin compiler reports have no javac annotation processor.
    #[serde(default)]
    pub kotlinc: bool,
    /// javac's key, as `compiler.err.proc.messager`.
    pub key: String,
    /// `ERROR`, `WARNING`, `MANDATORY_WARNING` or `NOTE`.
    pub kind: String,
    /// The file, absolute, with its one-based line and column; none for a
    /// diagnostic of the compilation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub line: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub column: u32,
    /// javac's position, an index into the file's UTF-16 code units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    /// The hash of the file's text when the sync read it, in hexadecimal
    /// (`vlie_common::ContentHash`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_hash: Option<String>,
    pub message: String,
    /// The processor whose call reported it, by binary name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processor: Option<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The longest message a captured diagnostic keeps.
const MESSAGE_LIMIT: usize = 4096;

/// Reads the lines the kit's compilations wrote, keeps the ones that pass
/// the checks of [`checked`], gives each compilation the module whose
/// directory holds its output, or else its reported files, and writes
/// `.vlie/captured.json` when any compilation ran, so a sync that ran no
/// compile keeps the last capture and one that did replaces it.
pub fn collect(root: &Path, config: &ProjectConfig, kit: &CaptureKit) -> Option<CapturedModel> {
    let mut model = CapturedModel {
        version: CAPTURED_VERSION,
        synced_at: config.synced_at.clone(),
        compilations: Vec::new(),
        off: Vec::new(),
        disabled: false,
    };
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&kit.dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    entries.sort();
    let compiled = !entries.is_empty();
    for path in entries {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut compilation = CapturedCompilation::default();
        for line in text.lines() {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if value.get("compilation").is_some() {
                let field =
                    |name: &str| value.get(name).and_then(|v| v.as_str()).map(str::to_string);
                compilation.output = field("output");
                compilation.proc = field("proc");
                compilation.processors = field("processor")
                    .map(|p| {
                        p.split(',')
                            .filter(|n| !n.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
            } else if let Some(reason) = value.get("disabled") {
                // The plugin turned itself off; its reason is the class and
                // message of what it caught, kept short and printable.
                let reason: String = reason
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(512)
                    .collect();
                model.off.push(format!(
                    "the capture plugin turned itself off on this javac ({reason})"
                ));
            } else if let Some(reason) = value.get("off").and_then(|v| v.as_str()) {
                model.off.push(reason.to_string());
            } else if value.get("generated").is_some() {
                if let Some(class) = checked_class(&value, root)
                    && !compilation.generated.contains(&class)
                {
                    compilation.generated.push(class);
                }
            } else if let Some(diagnostic) = checked(&value, root) {
                compilation.diagnostics.push(diagnostic);
            }
        }
        compilation.module = compilation_module(config, root, &compilation);
        if !compilation.diagnostics.is_empty() || !compilation.generated.is_empty() {
            model.compilations.push(compilation);
        }
    }
    let _ = std::fs::remove_dir_all(&kit.dir);
    if !compiled {
        return None;
    }
    write_captured(root, &model)?;
    Some(model)
}

/// Writes `model` as the project's `.vlie/captured.json`.
pub fn write_captured(root: &Path, model: &CapturedModel) -> Option<()> {
    let dir = root.join(".vlie");
    std::fs::create_dir_all(&dir).ok()?;
    let text = serde_json::to_string_pretty(model).ok()?;
    std::fs::write(dir.join(CAPTURED_FILE), text).ok()
}

/// One captured line as a diagnostic, or `None` when it fails a check at
/// the trust boundary: a key of javac's grammar, a level javac uses, a file
/// inside the project with a position inside its text, and a message of
/// bounded, printable text.
pub fn checked(value: &serde_json::Value, root: &Path) -> Option<CapturedDiagnostic> {
    let text = |name: &str| value.get(name).and_then(|v| v.as_str());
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
        let path = Path::new(file);
        let canonical = path.canonicalize().ok()?;
        let root = root.canonicalize().ok()?;
        if !canonical.starts_with(&root) {
            return None;
        }
        let source = std::fs::read(&canonical).ok()?;
        let line = value.get("line").and_then(|v| v.as_u64())? as u32;
        let column = value.get("column").and_then(|v| v.as_u64())? as u32;
        let lines = source.split(|b| *b == b'\n').count() as u32;
        if line == 0 || line > lines || column == 0 {
            return None;
        }
        let units = String::from_utf8_lossy(&source).encode_utf16().count() as u64;
        diagnostic.offset = value
            .get("offset")
            .and_then(|v| v.as_u64())
            .filter(|offset| *offset <= units)
            .map(|offset| offset as u32);
        diagnostic.file = Some(canonical.to_string_lossy().into_owned());
        diagnostic.line = line;
        diagnostic.column = column;
        diagnostic.text_hash = Some(vlie_common::ContentHash::of_bytes(&source).to_string());
    }
    Some(diagnostic)
}

/// One captured generated class, or `None` when it fails a check at the
/// trust boundary: a binary name, and an existing `.class` file inside the
/// project.
fn checked_class(value: &serde_json::Value, root: &Path) -> Option<CapturedClass> {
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
    let file = Path::new(value.get("file")?.as_str()?)
        .canonicalize()
        .ok()?;
    let root = root.canonicalize().ok()?;
    if !file.starts_with(&root) || file.extension().is_none_or(|x| x != "class") || !file.is_file()
    {
        return None;
    }
    Some(CapturedClass {
        name: name.to_string(),
        file: file.to_string_lossy().into_owned(),
    })
}

/// The build module of `config` whose compilation `compilation` was: the one
/// whose directory holds its class output. A build that hands javac its
/// class output through the file manager, as Gradle does, names no `-d`; the
/// files it reports on and generates then name the module. A build of one
/// module compiles nothing but that module's code, wherever its output goes,
/// as the catalog oracle's example whose module is its `src` and whose output
/// is `out/`.
fn compilation_module(
    config: &ProjectConfig,
    root: &Path,
    compilation: &CapturedCompilation,
) -> Option<String> {
    compilation
        .output
        .as_deref()
        .and_then(|output| module_of(config, root, Path::new(output)))
        .or_else(|| {
            compilation
                .diagnostics
                .iter()
                .filter_map(|d| d.file.as_deref())
                .find_map(|file| module_of(config, root, Path::new(file)))
        })
        .or_else(|| {
            compilation
                .generated
                .iter()
                .find_map(|class| module_of(config, root, Path::new(&class.file)))
        })
        .or_else(|| match config.modules.as_slice() {
            [only] => Some(only.id.clone()),
            _ => None,
        })
}

/// The module of `config` whose directory is the longest prefix of the
/// compilation's output directory.
fn module_of(config: &ProjectConfig, root: &Path, output: &Path) -> Option<String> {
    let output = if output.is_absolute() {
        output.to_path_buf()
    } else {
        root.join(output)
    };
    config
        .modules
        .iter()
        .filter_map(|m| {
            let dir = PathBuf::from(m.path.as_deref()?);
            let dir = if dir.is_absolute() {
                dir
            } else {
                root.join(dir)
            };
            output
                .starts_with(&dir)
                .then_some((dir.components().count(), m.id.clone()))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, id)| id)
}

/// The captured diagnostics of the project at `root`, when its last sync
/// wrote any and the file reads as the current format.
pub fn load_captured(root: &Path) -> Option<CapturedModel> {
    let text = std::fs::read_to_string(root.join(".vlie").join(CAPTURED_FILE)).ok()?;
    let model: CapturedModel = serde_json::from_str(&text).ok()?;
    (model.version == CAPTURED_VERSION).then_some(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each `-J` option of the command line reaches `java` as one argument
    /// ahead of the plugin's class, a spaced one with its spaces kept, and
    /// no `*` expands; an argument file's `-J`, which javac rejects, is left
    /// to javac, and the build's arguments follow the class unchanged.
    #[cfg(unix)]
    #[test]
    fn the_shell_wrapper_passes_each_jvm_option_whole() {
        let dir = tempfile::tempdir().unwrap();
        let java_home = dir.path().join("jdk");
        std::fs::create_dir_all(java_home.join("bin")).unwrap();
        let java = java_home.join("bin/java");
        std::fs::write(
            &java,
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done\n",
        )
        .unwrap();
        make_executable(&java).unwrap();
        // A file a `*` would expand to, were it expanded.
        std::fs::write(dir.path().join("glob-bait"), "").unwrap();
        let argfile = dir.path().join("args");
        std::fs::write(
            &argfile,
            "-d out\n\"-J-Dspaced=a b\" -J-Dstar=*\nSrc.java\n",
        )
        .unwrap();
        let wrapper = dir.path().join("javac");
        write_wrapper(&wrapper, &java_home, Path::new("/capture home")).unwrap();
        let output = Command::new(&wrapper)
            .current_dir(dir.path())
            .env("VLIE_CAPTURE_DIR", "/cap")
            .arg("-J-Xmx1g")
            .arg("-J-Dspaced=a b")
            .arg("-J-Dfile.encoding=UTF-8")
            .arg("*")
            .arg(format!("@{}", argfile.display()))
            .output()
            .unwrap();
        let args: Vec<String> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let class = args.iter().position(|a| a == "VlieCapture").unwrap();
        let jvm = &args[..class];
        assert!(jvm.contains(&"-Xmx1g".to_string()));
        assert!(jvm.contains(&"-Dspaced=a b".to_string()));
        assert!(jvm.contains(&"-Dfile.encoding=UTF-8".to_string()));
        assert!(!jvm.iter().any(|a| a.starts_with("-Dstar")));
        assert!(jvm.contains(&"-Dvlie.capture.dir=/cap".to_string()));
        assert!(jvm.contains(&"/capture home".to_string()));
        assert_eq!(
            &args[class + 1..],
            [
                "-J-Xmx1g",
                "-J-Dspaced=a b",
                "-J-Dfile.encoding=UTF-8",
                "*",
                &format!("@{}", argfile.display())
            ]
        );
    }

    /// The Windows wrapper splits none of its arguments, because `cmd.exe`
    /// would split `-J-Dfile.encoding=UTF-8` at its `=`: it hands them on
    /// whole and asks the plugin's `main` to start the JVM their `-J`
    /// options configure.
    #[test]
    fn the_batch_wrapper_hands_its_arguments_on_whole() {
        let text = wrapper_text(
            BATCH_WRAPPER,
            Path::new(r"C:\jdk\bin\java"),
            Path::new(r"C:\cache\classes"),
        );
        assert!(!text.contains("for %%"), "{text}");
        assert!(!text.contains("shift"), "{text}");
        assert_eq!(text.matches("%*").count(), 1, "{text}");
        assert!(
            text.contains("-Dvlie.capture.relaunch=true")
                && text.contains(r#"-cp "C:\cache\classes" VlieCapture %*"#),
            "{text}"
        );
    }

    /// A second sync with the same JDK reuses the cached kit and leaves its
    /// wrapper as the first one wrote it, so a compile running it never
    /// reads a file being rewritten.
    #[test]
    fn a_cached_kit_is_never_rewritten() {
        let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let first = CaptureKit::prepare(&java_home).expect("the capture plugin didn't build");
        let written = std::fs::metadata(&first.wrapper)
            .and_then(|m| m.modified())
            .unwrap();
        let second = CaptureKit::prepare(&java_home).expect("the cached kit wasn't found");
        assert_eq!(first.wrapper, second.wrapper);
        assert_eq!(
            std::fs::metadata(&second.wrapper)
                .and_then(|m| m.modified())
                .unwrap(),
            written
        );
        let _ = std::fs::remove_dir_all(&first.dir);
        let _ = std::fs::remove_dir_all(&second.dir);
    }

    /// The plugin turns itself off on a javac whose internals it can't
    /// reach, here one started without the exports it reads, and the sync's
    /// capture then says the capture was off instead of holding nothing.
    #[test]
    fn a_plugin_that_turns_itself_off_is_reported() {
        let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let kit = CaptureKit::prepare(&java_home).expect("the capture plugin didn't build");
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
        let model = collect(&root, &config, &kit).expect("no capture written");
        let report = model.report().expect("the capture reads as on");
        assert!(report.contains("turned itself off"), "{report}");
        assert_eq!(load_captured(&root).and_then(|m| m.report()), Some(report));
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
            r#"{"version": 2, "modules": [{"id": ":example", "path": "/p/src", "source_roots": []}]}"#,
        )
        .unwrap();
        assert_eq!(
            compilation_module(&one, root, &compilation).as_deref(),
            Some(":example")
        );
        let two: ProjectConfig = serde_json::from_str(
            r#"{"version": 2, "modules": [{"id": ":a", "path": "/p/a", "source_roots": []}, {"id": ":b", "path": "/p/b", "source_roots": []}]}"#,
        )
        .unwrap();
        assert_eq!(compilation_module(&two, root, &compilation), None);
    }

    #[test]
    fn a_generated_class_outside_the_project_or_badly_named_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let class = root.join("out").join("p").join("Gen.class");
        std::fs::create_dir_all(class.parent().unwrap()).unwrap();
        std::fs::write(&class, [0xCA, 0xFE, 0xBA, 0xBE]).unwrap();
        let line = |name: &str, file: &Path| serde_json::json!({"generated": name, "file": file.to_string_lossy()});
        let kept = checked_class(&line("p.Gen", &class), &root).unwrap();
        assert_eq!(kept.name, "p.Gen");
        assert!(checked_class(&line("p.Gen;rm", &class), &root).is_none());
        assert!(checked_class(&line("p.Gen", Path::new("/etc/hosts")), &root).is_none());
        assert!(checked_class(&line("p.Gen", &root.join("A.java")), &root).is_none());
    }

    #[test]
    fn a_line_outside_the_project_or_of_a_foreign_key_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = root.join("A.java");
        std::fs::write(&file, "class A {}\n").unwrap();
        let line = |key: &str, file: &str, line: u32| {
            serde_json::json!({
                "key": key, "kind": "ERROR", "file": file, "line": line, "column": 1,
                "message": "Error!\u{7}", "processor": "p.Proc"
            })
        };
        let kept = checked(
            &line("compiler.err.proc.messager", &file.to_string_lossy(), 1),
            root,
        )
        .unwrap();
        assert_eq!(kept.message, "Error!");
        assert_eq!(kept.processor.as_deref(), Some("p.Proc"));
        assert_eq!(
            kept.text_hash,
            Some(vlie_common::ContentHash::of("class A {}\n").to_string())
        );
        assert!(checked(&line("compiler.err.proc.messager", "/etc/hosts", 1), root).is_none());
        assert!(checked(&line("rm -rf", &file.to_string_lossy(), 1), root).is_none());
        assert!(
            checked(
                &line("compiler.err.proc.messager", &file.to_string_lossy(), 9),
                root
            )
            .is_none()
        );
        let compilation_level = serde_json::json!({
            "key": "compiler.warn.proc.unclosed.type.files", "kind": "WARNING", "message": "[A]"
        });
        assert!(checked(&compilation_level, root).unwrap().file.is_none());
    }

    /// REQ-6951: a record of a sync with capture off says so and reports no
    /// failure; one whose plugin didn't build reports why, and neither
    /// records a diagnostic.
    #[test]
    fn a_disabled_capture_is_not_a_failed_one() {
        let disabled = CapturedModel::disabled(Some("t".into()));
        assert!(disabled.disabled && disabled.off.is_empty());
        assert_eq!(disabled.report(), None);
        let text = serde_json::to_string(&disabled).unwrap();
        assert_eq!(
            serde_json::from_str::<CapturedModel>(&text).unwrap(),
            disabled
        );
        let failed = CapturedModel::without_plugin(None, "no JDK".into());
        assert!(!failed.disabled);
        assert!(failed.report().is_some_and(|r| r.contains("no JDK")));
        assert!(!serde_json::to_string(&failed).unwrap().contains("disabled"));
    }
}
