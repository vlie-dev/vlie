// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JARs a fixture's `modulepath/<jar>/` files compile into (SPC-0790).
//!
//! A fixture file named `modulepath/<jar>/...` is no source of the fixture's
//! own compilation: `cargo xtask verdict` compiles each JAR's files with
//! javac into `<jar>.jar` and puts it on the module path, and the harness
//! builds the same JAR with the detected JDK's `javac` and `jar` and puts it
//! on the classpath, which Vlie reads as the module path. A JAR whose files
//! hold `modulepath/<jar>/module-info.java` is an explicit module, and any
//! other an automatic module named after the JAR. A file named
//! `classpath/<jar>/...` compiles the same way into a JAR on the class path
//! alone, whose classes javac puts in the unnamed module, and a file named
//! `patcharchive/<module>/...` into a JAR the fixture's compilation patches
//! into `<module>` with `--patch-module <module>=<jar>`.
//!
//! A `classfiles/<path>.class` file and a `classpath/<name>.jar` file are
//! binary inputs, written byte for byte from their hexadecimal content and
//! compiled by no one.
//!
//! Each JAR is built once per content and JDK into the system temporary
//! directory, under a name their hash decides, so two runs of one fixture
//! share it, and a changed fixture or another JDK gets a JAR, and a stub cache
//! entry, of its own.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use vlie_core::ContentHash;
use vlie_fixtures::FixtureFile;

/// The JARs `files` compile into, each with its content's fingerprint, in
/// JAR name order. Fails when the JDK has no `javac` or `jar`, or when
/// either fails.
pub fn build_jars(files: &[FixtureFile]) -> Result<Vec<vlie_salsa::JarEntry>, String> {
    build_jars_with_jdk(files, None)
}

/// Compile module-path fixtures with the selected JDK, if any.
pub(super) fn build_jars_with_jdk(
    files: &[FixtureFile],
    selected: Option<&Path>,
) -> Result<Vec<vlie_salsa::JarEntry>, String> {
    // Each JAR compiles after the fixture JARs it requires, with them on its
    // module path, as the verdict command compiles them.
    let jars = vlie_fixtures::module_path_jars(files);
    if jars.is_empty() {
        return Ok(Vec::new());
    }
    let home = selected
        .map(Path::to_path_buf)
        .or_else(jdk_home)
        .ok_or("no JDK found to compile the fixture's module path JARs")?;
    let mut built: Vec<vlie_salsa::JarEntry> = Vec::new();
    for (name, files) in jars {
        let entry = build_jar(&home, Role::ModulePath, name, &files, &built)?;
        built.push(entry);
    }
    Ok(built)
}

/// Whether `file` is a class file or a Kotlin module file the fixture puts on
/// the class path as its bytes are, which no source of the fixture compiles.
pub(super) fn is_class_file(file: &FixtureFile) -> bool {
    file.name.as_deref().is_some_and(|name| {
        name.starts_with("classfiles/")
            && (name.ends_with(".class") || name.ends_with(".kotlin_module"))
    })
}

/// The class directory the class files `files` form, kept in one directory
/// per content under the system temporary directory, or `None` when there is
/// none. Each call checks every class file and writes the missing or
/// differing ones. Fails on a file whose content isn't hexadecimal pairs.
pub(super) fn class_directory(
    files: &[FixtureFile],
) -> Result<Option<vlie_salsa::JarEntry>, String> {
    if files.is_empty() {
        return Ok(None);
    }
    let classes = files
        .iter()
        .map(|file| {
            file.class_path_class().ok_or_else(|| {
                let name = file.name.as_deref().unwrap_or_default();
                format!("{name} spells no hexadecimal bytes")
            })
        })
        .collect::<Result<Vec<(&str, Vec<u8>)>, String>>()?;
    let mut content = Vec::new();
    for (path, bytes) in &classes {
        content.extend_from_slice(path.as_bytes());
        content.push(0);
        content.extend_from_slice(&bytes.len().to_le_bytes());
        content.extend_from_slice(bytes);
    }
    let hash = ContentHash::of_bytes(&content);
    let root = std::env::temp_dir().join("vlie-gold-class-path");
    let dir = root.join(hash.to_string());
    if !dir.is_dir() {
        // Stage into a unique sibling directory and move it into place
        // atomically so concurrent trials of one fixture never read a
        // truncated `.class` file while another thread is writing it.
        static STAGES: AtomicU64 = AtomicU64::new(0);
        let staging = root.join(format!(
            "tmp-{}-{}-{}",
            hash,
            std::process::id(),
            STAGES.fetch_add(1, Ordering::Relaxed)
        ));
        for (path, bytes) in &classes {
            let target = staging.join(path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
        }
        if let Err(err) = std::fs::rename(&staging, &dir) {
            let _ = std::fs::remove_dir_all(&staging);
            if !dir.is_dir() {
                return Err(err.to_string());
            }
        }
    }
    // A directory an earlier run left may have lost files, as a temporary
    // directory cleaner removes them, so each class file is checked and
    // written again when it is missing or differs.
    for (path, bytes) in &classes {
        repair_class_file(&dir.join(path), bytes).map_err(|e| e.to_string())?;
    }
    Ok(Some(vlie_salsa::JarEntry::new(dir, *hash.as_bytes())))
}

/// The JARs a fixture's `classpath/<name>.jar` files spell byte by byte,
/// each kept in one directory per content under the system temporary
/// directory. Each call writes a JAR that is missing or differs. Fails on a
/// file whose content isn't hexadecimal pairs.
pub(super) fn prebuilt_jars(files: &[FixtureFile]) -> Result<Vec<vlie_salsa::JarEntry>, String> {
    files
        .iter()
        .filter_map(FixtureFile::prebuilt_jar)
        .map(|(name, bytes)| {
            let bytes = bytes.ok_or_else(|| format!("{name} spells no hexadecimal bytes"))?;
            let hash = ContentHash::of_bytes(&bytes);
            let jar = std::env::temp_dir()
                .join("vlie-gold-class-path")
                .join(hash.to_string())
                .join(name);
            repair_class_file(&jar, &bytes).map_err(|e| e.to_string())?;
            Ok(vlie_salsa::JarEntry::new(jar, *hash.as_bytes()))
        })
        .collect()
}

/// Makes the file at `target` hold `bytes`, writing it only when it doesn't,
/// through a unique sibling moved into place so a concurrent reader never
/// sees a truncated file.
fn repair_class_file(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(target).is_ok_and(|held| held == bytes) {
        return Ok(());
    }
    static REPAIRS: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(format!(
        ".repair-{}-{}",
        std::process::id(),
        REPAIRS.fetch_add(1, Ordering::Relaxed)
    ));
    let staged = target.with_file_name(name);
    std::fs::write(&staged, bytes)?;
    std::fs::rename(&staged, target).inspect_err(|_| {
        let _ = std::fs::remove_file(&staged);
    })
}

/// The JARs a fixture's `classpath/<jar>/` files compile into, in JAR name
/// order, built by the selected JDK, if any. The harness puts them on the
/// classpath and leaves them off the module path, as the verdict command puts
/// them on javac's class path.
pub(super) fn build_class_path_jars_with_jdk(
    files: &[FixtureFile],
    selected: Option<&Path>,
) -> Result<Vec<vlie_salsa::JarEntry>, String> {
    let jars = vlie_fixtures::class_path_jars(files);
    if jars.is_empty() {
        return Ok(Vec::new());
    }
    let home = selected
        .map(Path::to_path_buf)
        .or_else(jdk_home)
        .ok_or("no JDK found to compile the fixture's class path JARs")?;
    jars.into_iter()
        .map(|(name, files)| build_jar(&home, Role::ClassPath, name, &files, &[]))
        .collect()
}

/// The JARs a fixture's `patcharchive/<module>/` files compile into, each
/// with the module it patches, in module name order, built by the selected
/// JDK, if any. The harness passes each to the fixture's compilation as
/// `--patch-module <module>=<jar>`, as the verdict command passes it to javac.
pub(super) fn build_patch_archives_with_jdk(
    files: &[FixtureFile],
    selected: Option<&Path>,
) -> Result<Vec<(String, vlie_salsa::JarEntry)>, String> {
    let archives = vlie_fixtures::patch_archives(files);
    if archives.is_empty() {
        return Ok(Vec::new());
    }
    let home = selected
        .map(Path::to_path_buf)
        .or_else(jdk_home)
        .ok_or("no JDK found to compile the fixture's patch archives")?;
    archives
        .into_iter()
        .map(|(module, files)| {
            let entry = build_jar(&home, Role::PatchArchive, module, &files, &[])?;
            Ok((module.to_string(), entry))
        })
        .collect()
}

/// Which path a fixture JAR goes on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Role {
    ModulePath,
    ClassPath,
    /// A JAR named after the module its classes are patched into.
    PatchArchive,
}

impl Role {
    /// A file's path within the JAR's sources.
    fn relative(self, file: &FixtureFile) -> Option<&str> {
        match self {
            Role::ModulePath => file.module_path_relative(),
            Role::ClassPath => file.class_path_relative(),
            Role::PatchArchive => file.patch_archive_relative(),
        }
    }
}

/// The detected JDK's home, the directory above its `lib/modules` image.
pub(super) fn jdk_home() -> Option<PathBuf> {
    let jdk = vlie_binary_archives::detect_jdk();
    let image = jdk.path()?;
    Some(image.parent()?.parent()?.to_path_buf())
}

/// The fingerprint of everything `<name>.jar` is built from: the JDK, since
/// its javac decides the class file version, the JARs it compiles against and
/// its files. The JDK is told apart by its home and by its `release` file,
/// which an upgrade in place rewrites.
fn jar_hash(
    home: &Path,
    role: Role,
    name: &str,
    files: &[&FixtureFile],
    module_path: &[vlie_salsa::JarEntry],
) -> ContentHash {
    let release = std::fs::read_to_string(home.join("release")).unwrap_or_default();
    let mut content = format!("{role:?}\0{name}\0{}\0{release}", home.display());
    for jar in module_path {
        content.push('\0');
        content.push_str(&jar.path.to_string_lossy());
    }
    for file in files {
        content.push('\0');
        content.push_str(file.name.as_deref().unwrap_or_default());
        content.push('\0');
        content.push_str(&file.content);
    }
    ContentHash::of(&content)
}

/// Builds `<name>.jar` from `files`, or reuses the one an earlier run built
/// with the same JDK from the same content.
fn build_jar(
    home: &Path,
    role: Role,
    name: &str,
    files: &[&FixtureFile],
    module_path: &[vlie_salsa::JarEntry],
) -> Result<vlie_salsa::JarEntry, String> {
    let hash = jar_hash(home, role, name, files, module_path);
    let dir = std::env::temp_dir()
        .join("vlie-gold-module-path")
        .join(hash.to_string());
    let jar = dir.join(format!("{name}.jar"));
    if !jar.is_file() {
        // Each build works in a directory of its own and moves the finished
        // JAR into place, so concurrent runs of one fixture never see half
        // a JAR.
        static BUILDS: AtomicU64 = AtomicU64::new(0);
        let work = dir.join(format!(
            "build-{}-{}",
            std::process::id(),
            BUILDS.fetch_add(1, Ordering::Relaxed)
        ));
        let src = work.join("src");
        let classes = work.join("classes");
        let manifest = work.join("MANIFEST.MF");
        let mut has_manifest = false;
        let mut sources = Vec::new();
        for file in files {
            // A file that isn't a Java source, as a service entry, goes into
            // the JAR as it is, as the verdict command puts it there. A class
            // path JAR's `.class` entry is written from its hexadecimal
            // bytes, and its manifest is the JAR's.
            let relative = role.relative(file).unwrap_or_default();
            let resource = !relative.ends_with(".java");
            let bytes = match role {
                Role::ClassPath if resource => file
                    .class_path_resource()
                    .ok_or_else(|| format!("{relative} spells no hexadecimal bytes"))?,
                _ => file.content.clone().into_bytes(),
            };
            let path = if role == Role::ClassPath && relative == vlie_fixtures::JAR_MANIFEST {
                has_manifest = true;
                manifest.clone()
            } else if resource {
                classes.join(relative)
            } else {
                src.join(relative)
            };
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
            if !resource {
                sources.push(path);
            }
        }
        std::fs::create_dir_all(&classes).map_err(|e| e.to_string())?;
        if !sources.is_empty() {
            let mut javac = Command::new(home.join("bin/javac"));
            if !module_path.is_empty() {
                let paths = std::env::join_paths(module_path.iter().map(|jar| &jar.path))
                    .map_err(|e| e.to_string())?;
                javac.arg("--module-path").arg(paths);
            }
            if role == Role::PatchArchive {
                // Patch sources compile into the module their JAR is named after.
                let mut patch = std::ffi::OsString::from(format!("{name}="));
                patch.push(&src);
                javac.arg("--patch-module").arg(patch);
            }
            run(javac.arg("-d").arg(&classes).args(&sources))?;
        }
        let built = work.join(format!("{name}.jar"));
        let mut jar_tool = Command::new(home.join("bin/jar"));
        jar_tool.arg("--create").arg("--file").arg(&built);
        if has_manifest {
            jar_tool.arg("--manifest").arg(&manifest);
        }
        run(jar_tool.arg("-C").arg(&classes).arg("."))?;
        std::fs::rename(&built, &jar).map_err(|e| e.to_string())?;
        std::fs::remove_dir_all(&work).ok();
    }
    Ok(vlie_salsa::JarEntry::new(jar, *hash.as_bytes()))
}

/// Runs `command`, failing with its output when it fails.
fn run(command: &mut Command) -> Result<(), String> {
    let output = command.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{command:?} failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jar_built_by_another_jdk_is_not_reused() {
        let root = std::env::temp_dir().join(format!("vlie-gold-jdk-key-{}", std::process::id()));
        let (home, other) = (root.join("a"), root.join("b"));
        for dir in [&home, &other] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("release"), "JAVA_VERSION=\"25\"\n").unwrap();
        }
        let key = |home: &Path| jar_hash(home, Role::ClassPath, "lib", &[], &[]).to_string();
        let first = key(&home);
        assert_eq!(key(&home), first);
        assert_ne!(key(&other), first);
        std::fs::write(home.join("release"), "JAVA_VERSION=\"27\"\n").unwrap();
        assert_ne!(key(&home), first);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn prebuilt_jar(content: &str) -> Vec<FixtureFile> {
        vlie_fixtures::split_multi_file_fixture(
            &format!("// ===== file: classpath/prebuilt.jar =====\n{content}"),
            vlie_core::Language::Java,
        )
    }

    #[test]
    fn a_prebuilt_jar_that_spells_no_bytes_is_rejected() {
        for content in ["not hexadecimal\n", "504\n"] {
            let error = prebuilt_jars(&prebuilt_jar(content)).unwrap_err();
            assert_eq!(error, "prebuilt.jar spells no hexadecimal bytes");
        }
    }

    #[test]
    fn a_prebuilt_jar_is_written_and_repaired() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let payload = [b"PK\x03\x04".as_slice(), &nanos.to_le_bytes()].concat();
        let hex: String = payload.iter().map(|b| format!("{b:02x}")).collect();
        let files = prebuilt_jar(&hex);
        let jar = prebuilt_jars(&files).unwrap().remove(0).path;
        assert_eq!(std::fs::read(&jar).unwrap(), payload);
        std::fs::write(&jar, b"truncated").unwrap();
        prebuilt_jars(&files).unwrap();
        assert_eq!(std::fs::read(&jar).unwrap(), payload);
        std::fs::remove_dir_all(jar.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_reused_class_directory_that_lost_its_files_is_repaired() {
        let payload = b"\xca\xfe\xba\xbe\x00\x00\x00\x45repaired-class-dir-test";
        let hex: String = payload.iter().map(|b| format!("{b:02x}")).collect();
        let unique = format!(
            "classfiles/Repair_{}.class",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let files = vec![FixtureFile {
            name: Some(unique.clone()),
            language: vlie_core::Language::Java,
            content: hex,
            module_id: None,
            module_deps: None,
            first_line: 0,
        }];
        let rel = unique.strip_prefix("classfiles/").unwrap();
        let first = class_directory(&files).unwrap().unwrap();
        let class_file = first.path.join(rel);
        std::fs::remove_file(&class_file).unwrap();
        let second = class_directory(&files).unwrap().unwrap();
        assert_eq!(second.path, first.path);
        assert_eq!(std::fs::read(&class_file).unwrap(), payload);
        std::fs::write(&class_file, b"stale").unwrap();
        class_directory(&files).unwrap().unwrap();
        assert_eq!(std::fs::read(&class_file).unwrap(), payload);
        let _ = std::fs::remove_dir_all(first.path);
    }

    #[test]
    fn concurrent_class_directory_publishes_complete_files() {
        let payload = b"\xca\xfe\xba\xbe\x00\x00\x00\x45concurrent-class-dir-test";
        let hex: String = payload.iter().map(|b| format!("{b:02x}")).collect();
        let unique = format!(
            "classfiles/p/Test_{}.class",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let files = vec![FixtureFile {
            name: Some(unique.clone()),
            language: vlie_core::Language::Java,
            content: hex,
            module_id: None,
            module_deps: None,
            first_line: 0,
        }];
        let expected_rel = unique.strip_prefix("classfiles/").unwrap().to_string();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let files = files.clone();
                let expected_rel = expected_rel.clone();
                std::thread::spawn(move || {
                    let entry = class_directory(&files).unwrap().unwrap();
                    let read = std::fs::read(entry.path.join(&expected_rel)).unwrap();
                    assert_eq!(read, payload);
                    entry.path
                })
            })
            .collect();
        let mut dir = None;
        for handle in handles {
            dir = Some(handle.join().unwrap());
        }
        if let Some(dir) = dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
