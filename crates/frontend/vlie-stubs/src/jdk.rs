// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JDK access: detect the JDK installation and read classes from it.
//!
//! Supports:
//! - JDK 9+: `lib/modules`, in jimage format 1.0 or 1.1 (ADR-0792)
//! - JDK 8: `jre/lib/rt.jar` or `lib/rt.jar`

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use vlie_runtime::jdk::{
    home_candidates, java_home_on_path, program_files, system_install_roots, unix_install_roots,
};

use crate::jar::JarReader;
use crate::jimage::{JImage, JImageError};

/// A detected JDK source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JdkSource {
    /// JDK 9+ runtime image (`$JAVA_HOME/lib/modules`).
    JImage { path: PathBuf },
    /// JDK 8 runtime JAR (`$JAVA_HOME/jre/lib/rt.jar` or similar).
    RtJar { path: PathBuf },
    /// No JDK detected.
    Unknown,
}

impl JdkSource {
    /// Return the path to the JDK source file.
    pub fn path(&self) -> Option<&Path> {
        match self {
            JdkSource::JImage { path } | JdkSource::RtJar { path } => Some(path),
            JdkSource::Unknown => None,
        }
    }

    /// Return `true` if a JDK was detected.
    pub fn is_known(&self) -> bool {
        !matches!(self, JdkSource::Unknown)
    }
}

/// Detect the JDK installation from the environment (REQ-8623).
///
/// Checks `$JAVA_HOME` first, then the JDK macOS's `/usr/libexec/java_home`
/// names, then the common install directories, and last the `java`
/// launcher on `PATH`. An editor started from the macOS Dock has no
/// `JAVA_HOME`, and macOS keeps each JDK one level down, at
/// `<name>.jdk/Contents/Home`, so a directory of JDKs is searched for the
/// newest one it holds (BUG-0853). Windows installers put JDKs under
/// `Program Files\Java` and one directory per vendor beside it. No step
/// starts a JVM.
pub fn detect_jdk() -> JdkSource {
    detect_jdk_with_runner(&vlie_core::OsProcessRunner)
}

/// Detect the JDK installation from the environment using `runner` for any
/// platform helper process such as macOS's `/usr/libexec/java_home`.
pub fn detect_jdk_with_runner(runner: &dyn vlie_core::ProcessRunner) -> JdkSource {
    with_host_search(|search| search.detect(|| java_home_macos(runner)).0)
}

/// Inspect the default analysis platform using filesystem discovery only.
pub fn inspect_jdk() -> (JdkSource, Option<&'static str>) {
    with_host_search(|search| search.inspect())
}

fn with_host_search<T>(inspect: impl FnOnce(JdkSearch<'_>) -> T) -> T {
    let program_files = program_files();
    let unix_roots = unix_install_roots();
    inspect(JdkSearch {
        java_home: std::env::var_os("JAVA_HOME").map(PathBuf::from),
        unix_roots: &unix_roots,
        program_files: &program_files,
        path: std::env::var_os("PATH"),
    })
}

/// Filesystem inputs to analysis JDK discovery.
#[derive(Default)]
pub struct JdkSearch<'a> {
    /// Explicit JDK home.
    pub java_home: Option<PathBuf>,
    /// Unix installation directories.
    pub unix_roots: &'a [PathBuf],
    /// Windows Program Files directories.
    pub program_files: &'a [PathBuf],
    /// The launcher search path.
    pub path: Option<std::ffi::OsString>,
}

impl JdkSearch<'_> {
    /// Find a runtime image and identify the discovery step that selected it.
    pub fn inspect(&self) -> (JdkSource, Option<&'static str>) {
        self.detect(|| None)
    }

    fn detect(
        &self,
        platform_home: impl FnOnce() -> Option<PathBuf>,
    ) -> (JdkSource, Option<&'static str>) {
        if let Some(source) = self.java_home.as_deref().and_then(detect_from_home) {
            return (source, Some("JAVA_HOME"));
        }

        if let Some(source) = platform_home().as_deref().and_then(detect_from_home) {
            return (source, Some("macOS java_home"));
        }

        for root in system_install_roots(self.unix_roots, self.program_files) {
            if let Some(source) = detect_in(&root) {
                return (source, Some("system installation"));
            }
        }

        self.path
            .as_deref()
            .and_then(java_home_on_path)
            .and_then(|home| detect_from_home(&home))
            .map_or((JdkSource::Unknown, None), |source| (source, Some("PATH")))
    }
}

/// The platform classes of the JDK installed at `home`, as a build's
/// toolchain names it (REQ-9985).
pub fn jdk_at(home: &Path) -> JdkSource {
    detect_from_home(home).unwrap_or(JdkSource::Unknown)
}

/// Companion JDK 8 boot classpath JARs residing beside `rt.jar` (`jce.jar`,
/// `jsse.jar`, `charsets.jar`, `resources.jar`), which JDK 8 places on its
/// bootstrap classpath alongside `rt.jar`.
pub fn jdk_boot_companion_jars(platform_path: &Path) -> Vec<PathBuf> {
    if platform_path.file_name().and_then(|n| n.to_str()) != Some("rt.jar") {
        return Vec::new();
    }
    let Some(lib_dir) = platform_path.parent() else {
        return Vec::new();
    };
    ["jce.jar", "jsse.jar", "charsets.jar", "resources.jar"]
        .into_iter()
        .map(|name| lib_dir.join(name))
        .filter(|path| path.is_file())
        .collect()
}

/// The home of the JDK macOS's `/usr/libexec/java_home` selects, when the
/// tool exists and names one, invoked via `runner`.
pub fn java_home_macos(runner: &dyn vlie_core::ProcessRunner) -> Option<PathBuf> {
    let tool = Path::new("/usr/libexec/java_home");
    if !tool.is_file() {
        return None;
    }
    java_home_macos_at(tool, runner)
}

fn java_home_macos_at(tool: &Path, runner: &dyn vlie_core::ProcessRunner) -> Option<PathBuf> {
    let output = runner.output(&vlie_core::ProcessRequest::new(tool)).ok()?;
    if !output.success {
        return None;
    }
    let home = String::from_utf8(output.stdout).ok()?;
    let home = home.trim();
    (!home.is_empty()).then(|| PathBuf::from(home))
}

/// The JDK at `path`: `path` itself when it's a JDK home, or else the newest
/// JDK of the directory of JDKs it is, each at `<name>` or, on macOS, at
/// `<name>/Contents/Home`.
fn detect_in(path: &Path) -> Option<JdkSource> {
    if let Some(source) = detect_from_home(path) {
        return Some(source);
    }
    let mut found: Vec<(Vec<u32>, JdkSource)> = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let source = home_candidates(&dir)
                .iter()
                .find_map(|home| detect_from_home(home))?;
            Some((version_of(&entry.file_name().to_string_lossy()), source))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.pop().map(|(_, source)| source)
}

/// The version numbers a JDK directory's name carries, in order, so
/// `temurin-25.jdk` sorts after `jdk-21.0.2.jdk`.
fn version_of(name: &str) -> Vec<u32> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
        .collect()
}

fn detect_from_home(home: &Path) -> Option<JdkSource> {
    // JDK 9+ check
    let modules = home.join("lib").join("modules");
    if modules.is_file() {
        return Some(JdkSource::JImage { path: modules });
    }

    // JDK 8 check: jre/lib/rt.jar
    let rt_jar = home.join("jre").join("lib").join("rt.jar");
    if rt_jar.is_file() {
        return Some(JdkSource::RtJar { path: rt_jar });
    }

    // JDK 8 check: lib/rt.jar
    let rt_jar_alt = home.join("lib").join("rt.jar");
    if rt_jar_alt.is_file() {
        return Some(JdkSource::RtJar { path: rt_jar_alt });
    }

    None
}

/// Read the raw bytes of a class from the JDK source.
///
/// `class_path` should be in the format `java/lang/String.class` for JDK 8,
/// or `/java.base/java/lang/String.class` for JDK 9+ jimage.
pub fn read_jdk_class(source: &JdkSource, class_path: &str) -> Result<Vec<u8>, JdkError> {
    match source {
        JdkSource::JImage { path } => read_from_jimage(path, class_path),
        JdkSource::RtJar { path } => read_from_rt_jar(path, class_path),
        JdkSource::Unknown => Err(JdkError::NoJdk),
    }
}

fn read_from_jimage(image_path: &Path, class_path: &str) -> Result<Vec<u8>, JdkError> {
    Ok(JImage::open(image_path)?.read(class_path)?)
}

/// Whether Vlie can read the platform `source` names: a runtime image's
/// index, or an `rt.jar`'s central directory (REQ-9471).
pub fn check_jdk_readable(source: &JdkSource) -> Result<(), JdkError> {
    match source {
        JdkSource::JImage { path } => JImage::open(path).map(drop).map_err(JdkError::from),
        JdkSource::RtJar { path } => {
            let file = File::open(path)?;
            JarReader::from_reader(BufReader::new(file))
                .map(drop)
                .map_err(JdkError::JarRead)
        }
        JdkSource::Unknown => Err(JdkError::NoJdk),
    }
}

fn read_from_rt_jar(jar_path: &Path, class_path: &str) -> Result<Vec<u8>, JdkError> {
    let file = File::open(jar_path).map_err(JdkError::Io)?;
    let reader = BufReader::new(file);
    let mut jar = JarReader::from_reader(reader).map_err(JdkError::JarRead)?;
    jar.read_class_bytes(class_path).map_err(JdkError::JarRead)
}

/// List all class names in the JDK source.
pub fn list_jdk_classes(source: &JdkSource) -> Result<Vec<String>, JdkError> {
    match source {
        JdkSource::JImage { path } => {
            list_jimage_entries(path).map(|v| v.into_iter().map(|(fqn, _)| fqn).collect())
        }
        JdkSource::RtJar { path } => list_rt_jar_classes(path),
        JdkSource::Unknown => Err(JdkError::NoJdk),
    }
}

/// Returns `(fqn, internal_path)` pairs for all non-anonymous classes in a JDK source.
///
/// For jimage, `internal_path` is the full resource name as returned by the jimage
/// library (e.g. `"/java.base/java/lang/Object.class"`), suitable for passing
/// directly to `read_jdk_class`.
/// For rt.jar, `internal_path` is the standard JAR entry path
/// (e.g. `"java/lang/Object.class"`).
pub fn list_jdk_entries(source: &JdkSource) -> Result<Vec<(String, String)>, JdkError> {
    match source {
        JdkSource::JImage { path } => list_jimage_entries(path),
        JdkSource::RtJar { path } => list_rt_jar_entries(path),
        JdkSource::Unknown => Err(JdkError::NoJdk),
    }
}

fn list_jimage_entries(image_path: &Path) -> Result<Vec<(String, String)>, JdkError> {
    let image = JImage::open(image_path)?;
    Ok(jimage_entries(&image))
}

/// The classes in the already opened runtime image.
pub(crate) fn jimage_entries(image: &JImage) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for full in image.names() {
        if full.ends_with(".class") {
            // full is e.g. "/java.base/java/lang/Object.class".
            // Strip the leading "/" + module component to get the class path,
            // then derive the FQN.
            let without_slash = full.trim_start_matches('/');
            // without_slash: "java.base/java/lang/Object.class"
            // split on first '/': module="java.base", class_path="java/lang/Object.class"
            if let Some((_, class_path_slash)) = without_slash.split_once('/') {
                let class_path_slash = class_path_slash.trim_end_matches(".class");
                // Anonymous/local classes (`Outer$1`, `Outer$1Local`) have a
                // digit immediately after the last '$' and carry no source
                // name a Java file could ever reference — skip them. A named
                // nested/inner class (`Outer$Inner`) keeps its '$' separator so
                // `resolve_nested_type`'s binary-name lookup (`pkg.Outer$Inner`)
                // finds it; dropping all '$'-classes here left every JDK nested
                // type (`Map.Entry`, `AbstractMap.SimpleEntry`, …) unresolved.
                if class_path_slash
                    .rsplit('$')
                    .next()
                    .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit()))
                {
                    continue;
                }
                let fqn = class_path_slash.replace('/', ".");
                // internal_path is the full original name; read_jdk_class uses it as-is
                // when it starts with '/', which it does.
                entries.push((fqn, full.to_string()));
            }
        }
    }

    entries
}

fn list_rt_jar_entries(jar_path: &Path) -> Result<Vec<(String, String)>, JdkError> {
    let file = File::open(jar_path).map_err(JdkError::Io)?;
    let reader = BufReader::new(file);
    let mut jar = JarReader::from_reader(reader).map_err(JdkError::JarRead)?;
    let names = jar.class_names().map_err(JdkError::JarRead)?;
    Ok(names
        .into_iter()
        .map(|fqn| {
            let path = format!("{}.class", fqn.replace('.', "/"));
            (fqn, path)
        })
        .collect())
}

fn list_rt_jar_classes(jar_path: &Path) -> Result<Vec<String>, JdkError> {
    let file = File::open(jar_path).map_err(JdkError::Io)?;
    let reader = BufReader::new(file);
    let mut jar = JarReader::from_reader(reader).map_err(JdkError::JarRead)?;
    jar.class_names().map_err(JdkError::JarRead)
}

/// The detected JDK runtime-image entry, resolved once per process.
/// Its key is the same content digest used by the workspace classpath scan.
pub fn jdk_jar_entry() -> Option<&'static vlie_salsa::JarEntry> {
    static JDK: std::sync::OnceLock<Option<vlie_salsa::JarEntry>> = std::sync::OnceLock::new();
    JDK.get_or_init(|| {
        let jdk = detect_jdk();
        let path = jdk.path()?;
        Some(vlie_salsa::JarEntry::new(
            path.to_path_buf(),
            archive_version_fingerprint(path),
        ))
    })
    .as_ref()
}

/// The content identity of a JDK runtime image or archive, shared with the
/// classpath scan. Returns the unknown identity when hashing fails.
pub fn archive_version_fingerprint(path: &Path) -> [u8; 16] {
    vlie_runtime::hash_classpath_entry_cached(path)
        .map_or([0; 16], |hash| *hash.as_bytes())
}

/// Error type for JDK access failures.
#[derive(Debug, thiserror::Error)]
pub enum JdkError {
    #[error("no JDK detected")]
    NoJdk,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JAR read error: {0}")]
    JarRead(crate::jar::JarReadError),
    /// A runtime image, or a class in it, couldn't be read.
    #[error("the JDK's runtime image can't be read")]
    JImage(#[from] JImageError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_version_fingerprint_reads_content_even_with_restored_mtime() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules");
        std::fs::write(&path, b"one!").unwrap();
        let modified = path.metadata().unwrap().modified().unwrap();
        let first = archive_version_fingerprint(&path);
        std::fs::write(&path, b"two!").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_ne!(first, archive_version_fingerprint(&path));
        assert_eq!(
            archive_version_fingerprint(&path),
            *vlie_core::ContentHash::of_bytes(b"two!").as_bytes()
        );
    }

    /// BUG-0853: a directory of JDKs, as macOS lays them out at
    /// `<name>.jdk/Contents/Home` and Linux at `/usr/lib/jvm/<name>`, gives
    /// its newest JDK.
    #[test]
    fn a_directory_of_jdks_gives_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let modules = |home: PathBuf| {
            std::fs::create_dir_all(home.join("lib")).unwrap();
            std::fs::write(home.join("lib/modules"), b"").unwrap();
            home.join("lib/modules")
        };
        modules(dir.path().join("jdk-21.0.2.jdk/Contents/Home"));
        let newest = modules(dir.path().join("temurin-25.jdk/Contents/Home"));
        modules(dir.path().join("java-17-openjdk"));
        assert_eq!(
            detect_in(dir.path()),
            Some(JdkSource::JImage { path: newest })
        );
        let home = dir.path().join("java-17-openjdk");
        assert_eq!(
            detect_in(&home),
            Some(JdkSource::JImage {
                path: home.join("lib/modules")
            })
        );
        assert_eq!(detect_in(&dir.path().join("missing")), None);
    }

    fn jdk_home(home: &Path) {
        std::fs::create_dir_all(home.join("lib")).unwrap();
        std::fs::write(home.join("lib/modules"), b"").unwrap();
    }

    /// REQ-8623: the `java` launcher on `PATH` names its JDK's home, through
    /// the links a package manager puts between the two, without running it.
    #[cfg(unix)]
    #[test]
    fn the_java_launcher_on_path_names_its_jdk() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("jdk-21");
        jdk_home(&home);
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin/java"), b"").unwrap();
        let shims = dir.path().join("shims");
        std::fs::create_dir(&shims).unwrap();
        std::os::unix::fs::symlink(home.join("bin/java"), shims.join("java")).unwrap();

        let path = std::env::join_paths([dir.path().join("empty"), shims]).unwrap();
        let found = java_home_on_path(&path).unwrap();
        assert_eq!(found, home.canonicalize().unwrap());
        assert!(matches!(
            detect_from_home(&found),
            Some(JdkSource::JImage { .. })
        ));
        assert_eq!(java_home_on_path(std::ffi::OsStr::new("")), None);
    }

    /// A launcher outside a `bin` directory names no JDK home.
    #[test]
    fn a_launcher_outside_a_bin_directory_has_no_home() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("java"), b"").unwrap();
        assert_eq!(java_home_on_path(dir.path().as_os_str()), None);
    }

    fn detect_with(search: &JdkSearch<'_>) -> JdkSource {
        search.inspect().0
    }

    /// An environment with no JDK candidates.
    fn bare<'a>() -> JdkSearch<'a> {
        JdkSearch {
            java_home: None,
            unix_roots: &[],
            program_files: &[],
            path: None,
        }
    }

    /// REQ-8623: each vendor directory a Windows installer uses, under the
    /// value of any of the `Program Files` variables, gives its newest JDK.
    #[test]
    fn a_program_files_directory_gives_each_vendors_newest_jdk() {
        for vendor in [
            "Java",
            "Eclipse Adoptium",
            "Microsoft",
            "Zulu",
            "Amazon Corretto",
            "BellSoft",
            "Semeru",
        ] {
            let program_files = tempfile::tempdir().unwrap();
            let root = program_files.path().join(vendor);
            jdk_home(&root.join("jdk-17.0.9.9-hotspot"));
            let newest = root.join("jdk-21.0.2.13-hotspot");
            jdk_home(&newest);
            let roots = [
                PathBuf::from("/nonexistent"),
                program_files.path().to_owned(),
            ];
            let found = detect_with(&JdkSearch {
                program_files: &roots,
                ..bare()
            });
            assert_eq!(
                found,
                JdkSource::JImage {
                    path: newest.join("lib/modules")
                },
                "{vendor}"
            );
        }
    }

    /// REQ-8623: `JAVA_HOME` wins over the install directories, which win
    /// over `PATH`, and a JDK reachable only through `PATH` is found last.
    #[cfg(unix)]
    #[test]
    fn detection_searches_the_environment_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let on_path = dir.path().join("on-path");
        jdk_home(&on_path);
        std::fs::create_dir_all(on_path.join("bin")).unwrap();
        std::fs::write(on_path.join("bin/java"), b"").unwrap();
        let path = std::env::join_paths([on_path.join("bin")]).unwrap();
        let on_path_modules = JdkSource::JImage {
            path: on_path.canonicalize().unwrap().join("lib/modules"),
        };
        assert_eq!(
            detect_with(&JdkSearch {
                path: Some(path.clone()),
                ..bare()
            }),
            on_path_modules
        );

        let installed = dir.path().join("installed");
        jdk_home(&installed.join("jdk-21"));
        let roots = [installed.clone()];
        let from_roots = JdkSource::JImage {
            path: installed.join("jdk-21/lib/modules"),
        };
        assert_eq!(
            detect_with(&JdkSearch {
                unix_roots: &roots,
                path: Some(path.clone()),
                ..bare()
            }),
            from_roots
        );

        let home = dir.path().join("home");
        jdk_home(&home);
        assert_eq!(
            detect_with(&JdkSearch {
                java_home: Some(home.clone()),
                unix_roots: &roots,
                path: Some(path),
                ..bare()
            }),
            JdkSource::JImage {
                path: home.join("lib/modules")
            }
        );
        assert_eq!(detect_with(&bare()), JdkSource::Unknown);
    }

    #[test]
    fn jdk_source_is_known() {
        assert!(
            JdkSource::JImage {
                path: PathBuf::from("/fake"),
            }
            .is_known()
        );
        assert!(
            JdkSource::RtJar {
                path: PathBuf::from("/fake"),
            }
            .is_known()
        );
        assert!(!JdkSource::Unknown.is_known());
    }

    #[test]
    fn jdk_source_path() {
        let p = PathBuf::from("/usr/lib/jvm/java/lib/modules");
        let source = JdkSource::JImage { path: p.clone() };
        assert_eq!(source.path(), Some(p.as_path()));
    }

    #[test]
    fn java_home_macos_at_reads_runner_output() {
        struct FakeRunner(vlie_core::ProcessOutput);
        impl vlie_core::ProcessRunner for FakeRunner {
            fn output(
                &self,
                _request: &vlie_core::ProcessRequest,
            ) -> std::io::Result<vlie_core::ProcessOutput> {
                Ok(self.0.clone())
            }
        }
        let ok_runner = FakeRunner(vlie_core::ProcessOutput {
            success: true,
            code: Some(0),
            stdout: b"/Library/Java/JavaVirtualMachines/jdk-21.jdk/Contents/Home\n".to_vec(),
            stderr: Vec::new(),
        });
        assert_eq!(
            java_home_macos_at(Path::new("/usr/libexec/java_home"), &ok_runner),
            Some(PathBuf::from(
                "/Library/Java/JavaVirtualMachines/jdk-21.jdk/Contents/Home"
            ))
        );
        let fail_runner = FakeRunner(vlie_core::ProcessOutput {
            success: false,
            code: Some(1),
            stdout: b"/ignored\n".to_vec(),
            stderr: Vec::new(),
        });
        assert_eq!(
            java_home_macos_at(Path::new("/usr/libexec/java_home"), &fail_runner),
            None
        );
    }

    #[test]
    fn jdk_unknown_path_is_none() {
        assert_eq!(JdkSource::Unknown.path(), None);
    }

    /// A named nested JDK type (`java.util.Map$Entry`) must be indexed so
    /// `import java.util.Map.Entry;` resolves — regression test for the jimage
    /// listing that used to skip every class containing '$', discarding named
    /// nested types along with true anonymous/local classes. Skips locally,
    /// and fails on CI, when no JDK is found.
    #[test]
    fn list_jdk_entries_includes_named_nested_types() {
        let jdk = detect_jdk();
        if vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", jdk.is_known()) {
            return;
        }
        let entries = list_jdk_entries(&jdk).expect("list JDK entries");
        let fqns: rustc_hash::FxHashSet<&str> =
            entries.iter().map(|(fqn, _)| fqn.as_str()).collect();
        assert!(
            fqns.contains("java.util.Map$Entry"),
            "expected java.util.Map$Entry to be indexed"
        );
        assert!(
            !fqns.iter().any(|fqn| fqn
                .rsplit('$')
                .next()
                .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit()))),
            "anonymous/local classes (digit after the last '$') should still be excluded"
        );
    }
}
