// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Splitting a test fixture into the files it embeds.
//!
//! The gold harness, the corpus checks and the verdict command all read the
//! same fixtures, so they split them with this one function, and a file's
//! position in the fixture means the same line to each of them.

use vlie_core::Language;

/// A file extracted from a multi-file gold test fixture.
///
/// Fixtures embed multiple files using `// ===== file: <name> =====` markers.
/// The language is inferred from the marker's file extension (`.java` → Java,
/// `.kt` → Kotlin, `.kts` → Kotlin script). Unmarked single-file content uses
/// the caller-supplied `default_lang`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixtureFile {
    /// Logical filename from the marker, or `None` for single-file fixtures.
    pub name: Option<String>,
    /// Programming language, detected from the marker extension or the caller default.
    pub language: Language,
    /// File content (the marker line itself is excluded).
    pub content: String,
    /// The build module the file belongs to, from a `// MODULE: <id>` line
    /// right after its file marker, or `None` when the file has none.
    pub module_id: Option<String>,
    /// The modules the file's module depends on, from a `// MODULE: <id> ->
    /// <dep>, <dep>` line, or `None` when the marker states no edges. An
    /// empty list declares a module with no dependencies, which sees no other
    /// module's types; a module whose edges are unstated sees every module's.
    pub module_deps: Option<Vec<String>>,
    /// The zero-based fixture line on which `content` starts, so a position in
    /// the file maps back to the line a reader sees in the whole fixture.
    pub first_line: usize,
}

/// Whether a fixture carries a recorded javac verdict (REQ-9423): all-Java
/// fixtures and mixed fixtures ending in Java with an explicit Kotlin module
/// name, whose Kotlin sources compile before javac runs.
pub fn carries_javac_verdict(files: &[FixtureFile], kotlin_module_named: bool) -> bool {
    files.iter().all(|f| f.language == Language::Java)
        || (kotlin_module_named
            && files.last().is_some_and(|f| f.language == Language::Java)
            && files
                .iter()
                .all(|f| matches!(f.language, Language::Java | Language::Kotlin)))
}

/// The fixture's build modules in dependency order, each with the modules it
/// depends on, when every file names a module and states its dependencies.
/// `None` when the fixture declares no graph, or only part of one, because a
/// module whose edges are unstated sees every other module and so compiles
/// with them in one pass.
pub fn build_modules(files: &[FixtureFile]) -> Option<Vec<(&str, Vec<&str>)>> {
    let mut modules: Vec<(&str, Vec<&str>)> = Vec::new();
    for file in files {
        let id = file.module_id.as_deref()?;
        let deps = file.module_deps.as_ref()?;
        if !modules.iter().any(|(m, _)| *m == id) {
            modules.push((id, deps.iter().map(String::as_str).collect()));
        }
    }
    let mut order: Vec<(&str, Vec<&str>)> = Vec::new();
    while !modules.is_empty() {
        let ready = modules
            .iter()
            .position(|(_, deps)| deps.iter().all(|d| order.iter().any(|(m, _)| m == d)))?;
        order.push(modules.remove(ready));
    }
    Some(order)
}

/// The name of the module that build module `id`'s `module-info.java`
/// declares, the dotted name after its `module` keyword. A comment, such as
/// the fixture's own at the top of its first file, names none.
pub fn declared_module<'a>(files: &'a [FixtureFile], id: &str) -> Option<&'a str> {
    let descriptor = files.iter().find(|f| {
        f.module_id.as_deref() == Some(id)
            && f.name
                .as_deref()
                .is_some_and(vlie_core::is_java_module_info_path)
    })?;
    let mut words = outside_comments(&descriptor.content)
        .flat_map(|code| code.split(|c: char| c.is_whitespace() || c == '{'))
        .filter(|w| !w.is_empty());
    let mut prev: Option<&str> = None;
    while let Some(word) = words.next() {
        // Skip `import module <name>;` directives before the module declaration.
        if word == "module" && prev != Some("import") {
            return words.next();
        }
        prev = Some(word);
    }
    None
}

/// The text of a module descriptor between its comments, which holds no
/// literal a comment could seem to open in.
fn outside_comments(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let current = rest?;
        let line = current.find("//");
        let block = current.find("/*");
        let Some(start) = line.into_iter().chain(block).min() else {
            return rest.take();
        };
        let (code, comment) = current.split_at(start);
        let close = if line == Some(start) { "\n" } else { "*/" };
        rest = comment[2..].split_once(close).map(|(_, after)| after);
        Some(code)
    })
}

/// The directory whose files a fixture compiles onto the module path.
const MODULE_PATH_DIR: &str = "modulepath/";

/// The directory whose `.class` files, each written as hexadecimal bytes, a
/// fixture puts on the class path as they are, so it can hold a class file
/// no Java source compiles to, such as one javac rejects as a bad class file.
const CLASS_FILES_DIR: &str = "classfiles/";

/// The directory a fixture's source path is: javac reads a file under it on
/// demand and compiles none of them as given (ADR-0570).
pub const SOURCE_PATH_DIR: &str = "sourcepath/";

impl FixtureFile {
    /// A class file the fixture puts on the class path: the path below
    /// `classfiles/`, such as `p/Test.class`, and the bytes its content
    /// spells as hexadecimal pairs, whitespace between them ignored. A Kotlin
    /// module file, such as `META-INF/lib.kotlin_module`, is one too: kotlinc
    /// finds a library's top-level declarations through it. `None` for any
    /// other file, or one whose content isn't hexadecimal pairs.
    pub fn class_path_class(&self) -> Option<(&str, Vec<u8>)> {
        let path = self.name.as_deref()?.strip_prefix(CLASS_FILES_DIR)?;
        if !path.ends_with(".class") && !path.ends_with(".kotlin_module") {
            return None;
        }
        Some((path, hex_bytes(&self.content)?))
    }

    /// A JAR the fixture puts on the class path as its bytes are: the file
    /// name of a `classpath/<name>.jar` file, with the bytes its content
    /// spells as hexadecimal pairs, or `None` for content that spells none.
    /// It holds what no source compiles into, such as an entry whose data no
    /// reader can decompress. `None` for any other file.
    pub fn prebuilt_jar(&self) -> Option<(&str, Option<Vec<u8>>)> {
        let name = self.name.as_deref()?.strip_prefix(CLASS_PATH_DIR)?;
        if name.contains('/') || !name.ends_with(".jar") {
            return None;
        }
        Some((name, hex_bytes(&self.content)))
    }

    /// The bytes a class path JAR holds for this file when it is no Java
    /// source of the JAR: a `.class` entry's hexadecimal pairs, as a
    /// `classfiles/` file spells them, so the JAR can hold a class file no
    /// source compiles to, such as a multi-release entry for a release the
    /// reference javac can't target, and any other file's text as it is.
    /// `None` for a Java source, a file of no class path JAR, or a `.class`
    /// entry whose content isn't hexadecimal pairs.
    pub fn class_path_resource(&self) -> Option<Vec<u8>> {
        let relative = self.class_path_relative()?;
        if relative.ends_with(".java") {
            None
        } else if relative.ends_with(".class") || relative.ends_with(".kotlin_module") {
            hex_bytes(&self.content)
        } else {
            Some(self.content.clone().into_bytes())
        }
    }

    /// Whether this file is a project file beside the sources rather than a
    /// source, such as a `lombok.config` a processor reads: a named file whose
    /// name doesn't end in `.java`, `.kt`, `.kts`, `.class`, or
    /// `.kotlin_module`, outside the fixture's archives and prebuilt JARs.
    pub fn is_project_file(&self) -> bool {
        self.name.as_deref().is_some_and(|n| {
            source_language(n).is_none()
                && !n.ends_with(".class")
                && !n.ends_with(".kotlin_module")
                && !self.in_archive()
                && self.prebuilt_jar().is_none()
        })
    }

    /// Whether this file lies on the fixture's source path, named
    /// `sourcepath/...`.
    pub fn on_source_path(&self) -> bool {
        self.name
            .as_deref()
            .is_some_and(|n| n.starts_with(SOURCE_PATH_DIR))
    }

    /// The JAR on the module path this file compiles into: `<jar>` for a
    /// file named `modulepath/<jar>/...`, or `None` for a source of the
    /// fixture's own compilation. A JAR whose files hold
    /// `modulepath/<jar>/module-info.java` is an explicit module, and any
    /// other an automatic module named after the JAR.
    fn module_path_jar(&self) -> Option<&str> {
        let rest = self.name.as_deref()?.strip_prefix(MODULE_PATH_DIR)?;
        rest.split_once('/').map(|(jar, _)| jar)
    }

    /// The file's path within its module path JAR's sources, with the
    /// `modulepath/<jar>/` prefix removed.
    pub fn module_path_relative(&self) -> Option<&str> {
        let rest = self.name.as_deref()?.strip_prefix(MODULE_PATH_DIR)?;
        rest.split_once('/').map(|(_, path)| path)
    }

    /// The JAR on the class path this file compiles into: `<jar>` for a file
    /// named `classpath/<jar>/...`, whose classes javac puts in the unnamed
    /// module.
    fn class_path_jar(&self) -> Option<&str> {
        let rest = self.name.as_deref()?.strip_prefix(CLASS_PATH_DIR)?;
        rest.split_once('/').map(|(jar, _)| jar)
    }

    /// The file's path within its class path JAR's sources, with the
    /// `classpath/<jar>/` prefix removed.
    pub fn class_path_relative(&self) -> Option<&str> {
        let rest = self.name.as_deref()?.strip_prefix(CLASS_PATH_DIR)?;
        rest.split_once('/').map(|(_, path)| path)
    }

    /// The module this file is patched into: `<module>` for a file named
    /// `patchmodule/<module>/...`, which the fixture compiles with
    /// `--patch-module <module>=patchmodule/<module>`, as javac's example
    /// driver does (ADR-0547).
    fn patched_module(&self) -> Option<&str> {
        let rest = self.name.as_deref()?.strip_prefix(PATCH_MODULE_DIR)?;
        rest.split_once('/').map(|(module, _)| module)
    }

    /// The module whose patch archive this file compiles into: `<module>`
    /// for a file named `patcharchive/<module>/...`, whose classes the
    /// fixture compiles into a JAR and passes to its own compilation as
    /// `--patch-module <module>=<jar>`.
    fn patch_archive_module(&self) -> Option<&str> {
        let rest = self.name.as_deref()?.strip_prefix(PATCH_ARCHIVE_DIR)?;
        rest.split_once('/').map(|(module, _)| module)
    }

    /// The file's path within its patch archive's sources, with the
    /// `patcharchive/<module>/` prefix removed.
    pub fn patch_archive_relative(&self) -> Option<&str> {
        let rest = self.name.as_deref()?.strip_prefix(PATCH_ARCHIVE_DIR)?;
        rest.split_once('/').map(|(_, path)| path)
    }

    /// Whether the file compiles into an archive the fixture's compilation
    /// reads, on its module path, its class path or as a patch, and so is
    /// no source of that compilation.
    pub fn in_archive(&self) -> bool {
        self.module_path_jar().is_some()
            || self.class_path_jar().is_some()
            || self.patch_archive_module().is_some()
    }
}

/// The directory whose `<module>/` directories a fixture compiles into
/// archives it patches into the module each names.
const PATCH_ARCHIVE_DIR: &str = "patcharchive/";

/// A fixture's patch archives with their files, in module name order.
pub fn patch_archives(files: &[FixtureFile]) -> Vec<(&str, Vec<&FixtureFile>)> {
    let mut archives: std::collections::BTreeMap<&str, Vec<&FixtureFile>> = Default::default();
    for file in files {
        if let Some(module) = file.patch_archive_module() {
            archives.entry(module).or_default().push(file);
        }
    }
    archives.into_iter().collect()
}

/// The directory whose `<module>/` directories a fixture patches into the
/// module each names.
const PATCH_MODULE_DIR: &str = "patchmodule/";

/// The directory whose files a fixture compiles onto the class path.
const CLASS_PATH_DIR: &str = "classpath/";

/// A class path JAR's manifest among its files: `jar --manifest` takes a
/// `classpath/<jar>/META-INF/MANIFEST.MF` file as the JAR's manifest, so a
/// fixture's JAR can declare `Multi-Release: true` (JEP 238).
pub const JAR_MANIFEST: &str = "META-INF/MANIFEST.MF";

/// The bytes `text` spells as hexadecimal pairs, whitespace between them
/// ignored, or `None` when it spells none.
fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .map(|c| u8::try_from(c.to_digit(16)?).ok())
        .collect::<Option<_>>()?;
    let (pairs, rest) = digits.as_chunks::<2>();
    rest.is_empty()
        .then(|| pairs.iter().map(|[high, low]| (high << 4) | low).collect())
}

/// A fixture's class path JARs with their files, in JAR name order.
pub fn class_path_jars(files: &[FixtureFile]) -> Vec<(&str, Vec<&FixtureFile>)> {
    let mut jars: std::collections::BTreeMap<&str, Vec<&FixtureFile>> = Default::default();
    for file in files {
        if let Some(jar) = file.class_path_jar() {
            jars.entry(jar).or_default().push(file);
        }
    }
    jars.into_iter().collect()
}

/// The `--patch-module` arguments a fixture's `patchmodule/<module>/` files
/// ask for, one per module in name order, each directory relative to the
/// fixture's root.
pub fn patch_module_args(files: &[FixtureFile]) -> Vec<String> {
    let modules: std::collections::BTreeSet<&str> = files
        .iter()
        .filter_map(FixtureFile::patched_module)
        .collect();
    modules
        .into_iter()
        .flat_map(|m| {
            [
                "--patch-module".to_string(),
                format!("{m}={PATCH_MODULE_DIR}{m}"),
            ]
        })
        .collect()
}

/// A fixture's module path JARs with their files, each after every JAR of
/// the fixture its `module-info.java` requires, so each compiles with the
/// ones before it on its module path; a JAR in a `requires` cycle keeps its
/// name order.
pub fn module_path_jars(files: &[FixtureFile]) -> Vec<(&str, Vec<&FixtureFile>)> {
    let mut jars: std::collections::BTreeMap<&str, Vec<&FixtureFile>> = Default::default();
    for file in files {
        if let Some(jar) = file.module_path_jar() {
            jars.entry(jar).or_default().push(file);
        }
    }
    // The fixture JARs a JAR's descriptor names after `requires`.
    let requires = |jar_files: &[&FixtureFile]| -> Vec<String> {
        jar_files
            .iter()
            .filter(|f| f.module_path_relative() == Some("module-info.java"))
            .flat_map(|f| {
                let words: Vec<&str> = outside_comments(&f.content)
                    .flat_map(|code| {
                        code.split(|c: char| c.is_whitespace() || c == ';' || c == '{' || c == '}')
                    })
                    .filter(|w| !w.is_empty())
                    .collect();
                words
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| **w == "requires")
                    .filter_map(|(i, _)| {
                        words[i + 1..]
                            .iter()
                            .find(|w| !matches!(**w, "transitive" | "static"))
                            .map(|w| w.to_string())
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let mut ordered: Vec<(&str, Vec<&FixtureFile>)> = Vec::new();
    while !jars.is_empty() {
        let ready = jars
            .iter()
            .find(|(_, jar_files)| {
                requires(jar_files)
                    .iter()
                    .all(|r| !jars.contains_key(r.as_str()))
            })
            .map(|(name, _)| *name)
            .or_else(|| jars.keys().next().copied());
        let Some(name) = ready else {
            break;
        };
        if let Some(jar_files) = jars.remove(name) {
            ordered.push((name, jar_files));
        }
    }
    ordered
}

/// Split a gold test fixture on `// ===== file: <name> =====` markers.
///
/// Returns one [`FixtureFile`] per embedded file in document order. A fixture
/// with no markers is returned as a single entry using `default_lang`. The
/// language for each embedded file is detected from the marker's filename
/// extension (`.java`, `.kt`, or `.kts`). An unrecognized extension falls
/// back to `default_lang`. A `// MODULE: <id>` line directly after a file
/// marker tags that file's build module and is not part of its content. Text
/// before the first marker that holds only `//!` header lines and blank lines
/// is the fixture's header, not a file, and is dropped. A file keeps the line
/// endings the fixture gives it, and its last line ends in one.
///
/// # Panics
///
/// Panics on a line right after a file marker that starts with `// MODULE`
/// but isn't `// MODULE: <id>` with a non-empty id, because a malformed tag
/// read as source would leave the file with no module and no error.
pub fn split_multi_file_fixture(source: &str, default_lang: Language) -> Vec<FixtureFile> {
    const MARKER_PREFIX: &str = "// ===== file: ";
    const MARKER_SUFFIX: &str = " =====";
    const MODULE_MARKER_PREFIX: &str = "// MODULE: ";

    if !source.contains(MARKER_PREFIX) {
        return vec![FixtureFile {
            name: None,
            language: default_lang,
            content: source.to_string(),
            module_id: None,
            module_deps: None,
            first_line: 0,
        }];
    }

    let mut files: Vec<FixtureFile> = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_lang = default_lang;
    let mut current_module_id: Option<String> = None;
    let mut current_module_deps: Option<Vec<String>> = None;
    let mut current_content = String::new();
    let mut current_first_line = 0;
    // True right after a file marker, the one place a module tag is read.
    let mut at_file_start = false;

    for (line_index, whole) in source.split_inclusive('\n').enumerate() {
        let line = match whole.strip_suffix('\n') {
            Some(line) => line.strip_suffix('\r').unwrap_or(line),
            None => whole,
        };
        if let Some(name) = line
            .strip_prefix(MARKER_PREFIX)
            .and_then(|rest| rest.strip_suffix(MARKER_SUFFIX))
        {
            if current_name.is_some() || !is_header_only(&current_content) {
                files.push(FixtureFile {
                    name: current_name.take(),
                    language: current_lang,
                    content: std::mem::take(&mut current_content),
                    module_id: current_module_id.take(),
                    module_deps: current_module_deps.take(),
                    first_line: current_first_line,
                });
            } else {
                current_content.clear();
            }
            current_lang = source_language(name).unwrap_or(default_lang);
            current_name = Some(name.to_string());
            current_first_line = line_index + 1;
            at_file_start = true;
            continue;
        }
        if at_file_start {
            at_file_start = false;
            if let Some(marker) = line.strip_prefix(MODULE_MARKER_PREFIX) {
                let (module_id, deps) = match marker.split_once("->") {
                    Some((id, deps)) => (
                        id.trim(),
                        Some(
                            deps.split(',')
                                .map(str::trim)
                                .filter(|d| !d.is_empty())
                                .map(str::to_string)
                                .collect(),
                        ),
                    ),
                    None => (marker.trim(), None),
                };
                assert!(
                    !module_id.is_empty(),
                    "malformed `// MODULE:` marker (empty module id) for file {current_name:?}: {line:?}"
                );
                current_module_id = Some(module_id.to_string());
                current_module_deps = deps;
                current_first_line = line_index + 1;
                continue;
            }
            assert!(
                !line.starts_with("// MODULE"),
                "malformed `// MODULE` marker for file {current_name:?}: {line:?} \
                 (expected exactly {MODULE_MARKER_PREFIX:?} followed by a non-empty id)"
            );
        }
        current_content.push_str(whole);
        if !whole.ends_with('\n') {
            current_content.push('\n');
        }
    }
    files.push(FixtureFile {
        name: current_name,
        language: current_lang,
        content: current_content,
        module_id: current_module_id,
        module_deps: current_module_deps,
        first_line: current_first_line,
    });
    files
}

/// Whether text before the first file marker is only the fixture's `//!`
/// header, which belongs to no embedded file.
fn is_header_only(text: &str) -> bool {
    text.lines()
        .all(|line| line.trim().is_empty() || line.starts_with("//!"))
}

fn source_language(name: &str) -> Option<Language> {
    let (_, extension) = name.rsplit_once('.')?;
    let language = Language::from_extension(extension);
    match language {
        Language::Java | Language::Kotlin | Language::KotlinScript => Some(language),
        _ => None,
    }
}
