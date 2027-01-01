// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The capture plugin, built with the JDK that compiles, and the launcher a
//! forked compile runs as its javac.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rustc_hash::FxHashSet;
use vlie_core::ProcessRunner as _;

use crate::options::SyncOptions;
use crate::{jdk, tool};

/// The plugin's source, built with the build's JDK on first use.
const PLUGIN_SOURCE: &str = include_str!("../../../../../tools/vlie-capture/VlieCapture.java");

/// The plugin's diagnostic handler for the javac before JDK 26, whose
/// `Log.DiagnosticHandler` leaves the lint options to its callers.
const HANDLER_BEFORE_26: &str =
    include_str!("../../../../../tools/vlie-capture/report/VlieCaptureHandler.java");

/// The plugin's diagnostic handler for the javac of JDK 26 and later.
const HANDLER_FROM_26: &str =
    include_str!("../../../../../tools/vlie-capture/report-ready/VlieCaptureHandler.java");

/// The first JDK whose javac the plugin's source compiles with and runs in.
const OLDEST_JDK: u32 = 17;

/// How long one JDK may take to compile the plugin, a single source file: a
/// loaded machine takes seconds, so a javac still running then hangs. The
/// sync's own timeout applies when it is shorter.
pub const BUILD_LIMIT: Duration = Duration::from_secs(120);

/// The packages of `jdk.compiler` the plugin reads, which the JVM running
/// javac exports to it.
pub const EXPORTS: &[&str] = &[
    "jdk.compiler/com.sun.tools.javac.api=ALL-UNNAMED",
    "jdk.compiler/com.sun.tools.javac.util=ALL-UNNAMED",
    "jdk.compiler/com.sun.tools.javac.processing=ALL-UNNAMED",
];

/// The environment variable that names the capture directory to a build.
const DIR_VARIABLE: &str = "VLIE_CAPTURE_DIR";

/// Why no capture plugin could be built with a JDK, so what that JDK
/// compiles runs uncaptured.
#[derive(Debug, thiserror::Error)]
pub enum KitError {
    /// The JDK is older than any whose javac the plugin runs in.
    #[error(
        "javac diagnostics are captured on JDK {OLDEST_JDK} or later, and the JDK at {} is \
         version {version}",
        home.display()
    )]
    TooOld {
        /// The JDK's home.
        home: PathBuf,
        /// Its feature version.
        version: u32,
    },
    /// Nothing says which javac the JDK holds, so not which plugin fits it.
    #[error(
        "the version of the JDK at {} isn't known, as its `release` file names none",
        home.display()
    )]
    UnknownVersion {
        /// The JDK's home.
        home: PathBuf,
    },
    /// The JDK's javac didn't compile the plugin.
    #[error("the capture plugin didn't build with the JDK at {}: {detail}", home.display())]
    NotBuilt {
        /// The JDK's home.
        home: PathBuf,
        /// What javac or starting it reported.
        detail: String,
    },
    /// Vlie's cache or the capture directory couldn't be written.
    #[error("the capture plugin couldn't be stored in {}: {source}", path.display())]
    NotStored {
        /// The directory that was written.
        path: PathBuf,
        /// What writing it gave.
        source: std::io::Error,
    },
    /// This user has no cache directory to keep the plugin in.
    #[error("no user cache directory was found to keep the capture plugin in; set HOME")]
    NoCache,
    /// The sync was canceled while the plugin was built.
    #[error("the sync was cancelled")]
    Cancelled,
}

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
    /// fresh capture directory only this user can read. `options` give the
    /// cancellation and an upper limit to the build's time.
    ///
    /// Every process with the same JDK shares the cache entry, so a sync
    /// builds it in a staging directory of its own and renames that into
    /// place whole: another sync sees either no entry or a complete one, and
    /// never rewrites a wrapper a running compile may be executing.
    ///
    /// # Errors
    ///
    /// Why the JDK gives no plugin; the sync then runs uncaptured.
    pub fn prepare(java_home: &Path, options: &SyncOptions) -> Result<CaptureKit, KitError> {
        let dir = std::env::temp_dir().join(format!("vlie-capture-{}", unique_name()));
        let kit = Self::cached(&cache()?, java_home, dir, options)?;
        kit.create().map_err(|source| kit.not_opened(source))?;
        Ok(kit)
    }

    /// The kit for `java_home` that writes where this one does, for a compile
    /// that runs on another JDK: this one when they are the same.
    ///
    /// # Errors
    ///
    /// Why the JDK gives no plugin; what it compiles then runs uncaptured.
    pub fn for_jdk(&self, java_home: &Path, options: &SyncOptions) -> Result<CaptureKit, KitError> {
        if jdk::same_directory(java_home, &self.jdk) {
            return Ok(self.clone());
        }
        Self::cached(&cache()?, java_home, self.dir.clone(), options)
    }

    /// Makes the capture directory again when an earlier attempt removed it.
    ///
    /// # Errors
    ///
    /// [`KitError::NotStored`] when it can't be made, or when what is there
    /// isn't a directory that this user alone can read.
    pub fn open(&self) -> Result<(), KitError> {
        match self.create() {
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if self.is_private()? {
                    return Ok(());
                }
                Err(self.not_opened(error))
            }
            made => made.map_err(|source| self.not_opened(source)),
        }
    }

    /// Makes the capture directory, which must not exist.
    fn create(&self) -> std::io::Result<()> {
        // A compiler's messages quote the code they are about.
        #[cfg(unix)]
        let made = std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
            .create(&self.dir);
        #[cfg(not(unix))]
        let made = std::fs::create_dir(&self.dir);
        made
    }

    /// Whether the capture directory is a directory itself, not a link to
    /// one, and closed to other users. The temporary directory is open to
    /// them, so another user could have put it there.
    fn is_private(&self) -> Result<bool, KitError> {
        let found = std::fs::symlink_metadata(&self.dir).map_err(|e| self.not_opened(e))?;
        #[cfg(unix)]
        let closed = std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o077 == 0;
        #[cfg(not(unix))]
        let closed = true;
        Ok(found.is_dir() && closed)
    }

    fn not_opened(&self, source: std::io::Error) -> KitError {
        KitError::NotStored {
            path: self.dir.clone(),
            source,
        }
    }

    /// The names in the capture directory, which a later attempt of the same
    /// build doesn't replace.
    pub fn held(&self) -> FxHashSet<OsString> {
        std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .collect()
    }

    /// Removes what the capture directory got since it held `before`, for a
    /// run that compiles everything again.
    pub fn rewind(&self, before: &FxHashSet<OsString>) {
        for name in self.held().difference(before) {
            let path = self.dir.join(name);
            let removed = match std::fs::symlink_metadata(&path) {
                Ok(found) if found.is_dir() => std::fs::remove_dir_all(&path),
                _ => std::fs::remove_file(&path),
            };
            if let Err(error) = removed {
                tracing::warn!(%error, path = %path.display(), "an earlier capture was left");
            }
        }
    }

    /// Removes the capture directory with what the compilations wrote.
    pub fn discard(&self) {
        if let Err(error) = std::fs::remove_dir_all(&self.dir)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            let dir = self.dir.display();
            tracing::warn!(%error, %dir, "a capture directory was left behind");
        }
    }

    /// Records why some of this sync's compilations run uncaptured.
    pub fn record_off(&self, reason: &str) {
        let line = serde_json::json!({ "off": reason }).to_string();
        let file = self.dir.join(format!("off-{}.jsonl", unique_name()));
        if let Err(error) = std::fs::write(file, line) {
            tracing::warn!(%error, %reason, "could not record why the capture was off");
        }
    }

    /// The options of a JVM that runs javac with the plugin, each one
    /// argument.
    pub fn jvm_args(&self) -> Vec<String> {
        EXPORTS
            .iter()
            .map(|export| format!("--add-exports={export}"))
            .chain([format!("-Dvlie.capture.dir={}", self.dir.display())])
            .collect()
    }

    /// The kit of `java_home` under `parent`, built when it isn't there. The
    /// entry's name covers the JDK's `release` file, so a JDK upgraded in
    /// place, whose javac may refuse the plugin the one before it built, gets
    /// a plugin of its own.
    pub fn cached(
        parent: &Path,
        java_home: &Path,
        dir: PathBuf,
        options: &SyncOptions,
    ) -> Result<CaptureKit, KitError> {
        let Some(version) = vlie_runtime::jdk_feature_version(java_home) else {
            return Err(KitError::UnknownVersion {
                home: java_home.to_path_buf(),
            });
        };
        if version < OLDEST_JDK {
            return Err(KitError::TooOld {
                home: java_home.to_path_buf(),
                version,
            });
        }
        let release = std::fs::read_to_string(java_home.join("release")).unwrap_or_default();
        let handler = if version < 26 {
            HANDLER_BEFORE_26
        } else {
            HANDLER_FROM_26
        };
        let fingerprint = xxhash_rust::xxh3::xxh3_64(
            format!(
                "{PLUGIN_SOURCE}\0{handler}\0{SHELL_WRAPPER}\0{BATCH_WRAPPER}\0{}\0{release}",
                java_home.display()
            )
            .as_bytes(),
        );
        let cache = parent.join(format!("{fingerprint:016x}"));
        let home = cache.join("classes");
        let wrapper = cache.join(WRAPPER);
        if !wrapper.exists() {
            let staging = parent.join(format!("{fingerprint:016x}.{}", unique_name()));
            let built = build_kit(&staging, java_home, handler, &home, options).and_then(|()| {
                std::fs::rename(&staging, &cache).map_err(|source| KitError::NotStored {
                    path: cache.clone(),
                    source,
                })
            });
            if let Err(error) = built {
                // What is left of the staging directory is never read.
                let _ = std::fs::remove_dir_all(&staging);
                // A sync that lost the race to another uses the winner's entry.
                if !wrapper.exists() {
                    return Err(error);
                }
            }
        }
        Ok(CaptureKit {
            home,
            wrapper,
            dir,
            jdk: java_home.to_path_buf(),
        })
    }

    /// The arguments that make Maven's compiler plugin run javac forked
    /// through a launcher bound to this sync's capture directory. The
    /// launcher carries that directory even if a persistent build JVM
    /// supplies a different environment to its child processes.
    pub fn maven_args(&self) -> Option<Vec<String>> {
        let launcher_dir = self.dir.join(format!("maven-{}", unique_name()));
        std::fs::create_dir(&launcher_dir).ok()?;
        let launcher = launcher_dir.join(WRAPPER);
        let directory = (SCRIPT.quote)(self.dir.to_str()?);
        let java = self.jdk.join("bin").join("java");
        std::fs::write(&launcher, SCRIPT.text(&java, &self.home, &directory)).ok()?;
        make_executable(&launcher).ok()?;
        Some(vec![
            "-Dmaven.compiler.fork=true".to_string(),
            format!("-Dmaven.compiler.executable={}", launcher.display()),
        ])
    }

    /// Adds the environment a captured compile reads to `command`.
    pub fn apply(&self, command: &mut Command) {
        command.env(DIR_VARIABLE, &self.dir);
    }

    /// Gives `command` the environment of `kit`, or takes a capture
    /// directory that this process inherited away from it when it runs
    /// uncaptured.
    pub fn apply_or_clear(kit: Option<&Self>, command: &mut Command) {
        match kit {
            Some(kit) => kit.apply(command),
            None => {
                command.env_remove(DIR_VARIABLE);
            }
        }
    }
}

/// Where Vlie keeps the plugins it built.
fn cache() -> Result<PathBuf, KitError> {
    dirs::cache_dir()
        .map(|cache| cache.join("vlie").join("capture"))
        .ok_or(KitError::NoCache)
}

/// The name of the script a forked compile runs as its javac: a POSIX shell
/// script, or a batch file on Windows, where Maven's compiler plugin runs
/// the executable through `cmd.exe`.
const WRAPPER: &str = if cfg!(windows) { "javac.cmd" } else { "javac" };

/// A name no other file or directory of this or another process has. The
/// clock alone repeats within one tick, so a counter tells this process's
/// names apart; it tells a process from an earlier one with its id.
pub fn unique_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!(
        "{}-{nanos}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Builds the plugin, with `handler` as the source of its diagnostic
/// handler, with the JDK at `java_home` into `staging/classes`,
/// with its service entry, and writes the wrapper beside it, naming `home`,
/// where the classes sit once `staging` is renamed into place.
fn build_kit(
    staging: &Path,
    java_home: &Path,
    handler: &str,
    home: &Path,
    options: &SyncOptions,
) -> Result<(), KitError> {
    let not_stored = |source| KitError::NotStored {
        path: staging.to_path_buf(),
        source,
    };
    let not_built = |detail| KitError::NotBuilt {
        home: java_home.to_path_buf(),
        detail,
    };
    let classes = staging.join("classes");
    std::fs::create_dir_all(&classes).map_err(not_stored)?;
    let sources = [
        (staging.join("VlieCapture.java"), PLUGIN_SOURCE),
        (staging.join("VlieCaptureHandler.java"), handler),
    ];
    for (path, text) in &sources {
        std::fs::write(path, text).map_err(not_stored)?;
    }
    let mut request = vlie_core::ProcessRequest::new(java_home.join("bin").join("javac"));
    for export in EXPORTS {
        request = request.arg("--add-exports").arg(export);
    }
    request = request
        .arg("-source")
        .arg("17")
        .arg("-target")
        .arg("17")
        .arg("-nowarn")
        .arg("-d")
        .arg(&classes);
    for (path, _) in &sources {
        request = request.arg(path);
    }
    let limit = BUILD_LIMIT.min(options.timeout);
    let runner = tool::TimedProcessRunner::with_limit(options, limit);
    let built = match runner.output(&request) {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
            return Err(not_built(format!(
                "its javac was still running after {} s",
                limit.as_secs()
            )));
        }
        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {
            return Err(KitError::Cancelled);
        }
        Err(error) => return Err(not_built(error.to_string())),
    };
    if !built.success {
        let report = String::from_utf8_lossy(&built.stderr);
        let first = report.lines().map(str::trim).find(|line| !line.is_empty());
        let fallback = match built.code {
            Some(code) => format!("exit status: {code}"),
            None => "terminated by signal".to_owned(),
        };
        return Err(not_built(first.map_or(fallback, str::to_string)));
    }
    let services = classes.join("META-INF").join("services");
    std::fs::create_dir_all(&services).map_err(not_stored)?;
    std::fs::write(services.join("com.sun.source.util.Plugin"), "VlieCapture\n")
        .map_err(not_stored)?;
    write_wrapper(&staging.join(WRAPPER), java_home, home).map_err(not_stored)
}

/// Writes the script a forked compile runs as its javac: the JDK's `java`
/// with the exports the plugin reads and each `-J` option the build gave
/// javac, running the plugin's `main` with the arguments the build gave it.
pub fn write_wrapper(wrapper: &Path, java_home: &Path, home: &Path) -> std::io::Result<()> {
    let java = java_home.join("bin").join("java");
    std::fs::write(wrapper, SCRIPT.text(&java, home, SCRIPT.inherited))?;
    make_executable(wrapper)
}

/// How one platform writes the script a forked compile runs as its javac.
pub struct Script {
    template: &'static str,
    /// Text as part of a double-quoted word, in which nothing is expanded.
    quote: fn(&str) -> String,
    /// The capture directory the environment names.
    inherited: &'static str,
}

impl Script {
    /// The script with the JDK's `java`, the plugin's class directory and the
    /// exports it reads filled in, along with `directory`, the quoted capture
    /// directory or the expression that gives it.
    /// Render the wrapper for its Java executable and plugin directories.
    pub fn text(&self, java: &Path, home: &Path, directory: &str) -> String {
        let exports: String = EXPORTS
            .iter()
            .map(|e| format!(" --add-exports {e}"))
            .collect();
        fill(
            self.template,
            &[
                ("@HOME@", &(self.quote)(&home.display().to_string())),
                ("@JAVA@", &(self.quote)(&java.display().to_string())),
                ("@EXPORTS@", &exports),
                ("@DIR@", directory),
            ],
        )
    }
}

const SHELL: Script = Script {
    template: SHELL_WRAPPER,
    quote: |text| {
        let mut quoted = String::with_capacity(text.len());
        for c in text.chars() {
            if matches!(c, '\\' | '"' | '$' | '`') {
                quoted.push('\\');
            }
            quoted.push(c);
        }
        quoted
    },
    inherited: "$VLIE_CAPTURE_DIR",
};

/// The Windows command interpreter wrapper template.
pub const BATCH: Script = Script {
    template: BATCH_WRAPPER,
    quote: |text| text.replace('%', "%%"),
    inherited: "%VLIE_CAPTURE_DIR%",
};

/// This platform's script.
const SCRIPT: Script = if cfg!(windows) { BATCH } else { SHELL };

/// `template` with each of `fields` put in for its name. A value that holds
/// a field's name, as a directory can, stays as it is.
fn fill(template: &str, fields: &[(&str, &str)]) -> String {
    let mut text = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find('@') {
        text.push_str(&rest[..at]);
        rest = &rest[at..];
        let field = fields.iter().find(|(name, _)| rest.starts_with(name));
        let (name, value) = field.copied().unwrap_or(("@", "@"));
        text.push_str(value);
        rest = &rest[name.len()..];
    }
    text.push_str(rest);
    text
}

/// The batch file a forked compile runs as its javac on Windows. `cmd.exe`
/// splits a batch file's arguments on `=`, `,` and `;` as well as on
/// spaces, so the batch file reads none of them: it hands `%*` on whole to
/// the plugin's `main`, and `-Dvlie.capture.relaunch=true` makes `main`
/// start one more JVM with the `-J` options among them, which `java` parsed
/// as javac would.
const BATCH_WRAPPER: &str = "@echo off\r\nsetlocal DisableDelayedExpansion\r\n\
\"@JAVA@\"@EXPORTS@ -Dvlie.capture.relaunch=true -Dvlie.capture.home=\"@HOME@\" -Dvlie.capture.dir=\"@DIR@\" -cp \"@HOME@\" VlieCapture %*\r\n\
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
set -- "$@" "-Dvlie.capture.home=@HOME@" "-Dvlie.capture.dir=@DIR@" -cp "@HOME@" VlieCapture
i=0
while [ "$i" -lt "$n" ]; do
  a="$1"; shift; set -- "$@" "$a"; i=$((i + 1))
done
exec "@JAVA@"@EXPORTS@ "$@"
"#;

#[cfg(unix)]
fn make_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

