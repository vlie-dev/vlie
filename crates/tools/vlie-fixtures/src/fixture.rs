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
                .is_some_and(|n| n.ends_with("module-info.java"))
    })?;
    let mut words = outside_comments(&descriptor.content)
        .flat_map(|code| code.split(|c: char| c.is_whitespace() || c == '{'))
        .filter(|w| !w.is_empty());
    words.find(|w| *w == "module")?;
    words.next()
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
pub const MODULE_PATH_DIR: &str = "modulepath/";

/// The directory whose `.class` files, each written as hexadecimal bytes, a
/// fixture puts on the class path as they are, so it can hold a class file
/// no Java source compiles to, such as one javac rejects as a bad class file.
pub const CLASS_FILES_DIR: &str = "classfiles/";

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
    /// source, such as a `lombok.config` a processor reads (ADR-0687): a
    /// named file whose name doesn't end in `.java`, `.kt` or `.kts`, outside
    /// the class path archives and class files, which have their own forms.
    pub fn is_project_file(&self) -> bool {
        self.name.as_deref().is_some_and(|n| {
            source_language(n).is_none()
                && !n.ends_with(".class")
                && self.module_path_jar().is_none()
                && self.class_path_jar().is_none()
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
    pub fn module_path_jar(&self) -> Option<&str> {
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
    pub fn class_path_jar(&self) -> Option<&str> {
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
    pub fn patched_module(&self) -> Option<&str> {
        let rest = self.name.as_deref()?.strip_prefix(PATCH_MODULE_DIR)?;
        rest.split_once('/').map(|(module, _)| module)
    }

    /// The module whose patch archive this file compiles into: `<module>`
    /// for a file named `patcharchive/<module>/...`, whose classes the
    /// fixture compiles into a JAR and passes to its own compilation as
    /// `--patch-module <module>=<jar>`.
    pub fn patch_archive_module(&self) -> Option<&str> {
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
pub const PATCH_ARCHIVE_DIR: &str = "patcharchive/";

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
pub const PATCH_MODULE_DIR: &str = "patchmodule/";

/// The directory whose files a fixture compiles onto the class path.
pub const CLASS_PATH_DIR: &str = "classpath/";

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
                let words: Vec<&str> = f
                    .content
                    .split(|c: char| c.is_whitespace() || c == ';' || c == '{' || c == '}')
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

#[cfg(test)]
mod tests {
    use super::*;

    /// An explicitly configured Kotlin compilation supplies javac's class path.
    #[test]
    fn mixed_fixtures_need_a_kotlin_module_name_for_a_javac_verdict() {
        let java = "// ===== file: A.java =====\nclass A {}\n";
        let mixed =
            "// ===== file: k/K.kt =====\nclass K\n// ===== file: A.java =====\nclass A {}\n";
        assert!(carries_javac_verdict(
            &split_multi_file_fixture(java, Language::Java),
            false
        ));
        assert!(!carries_javac_verdict(
            &split_multi_file_fixture(mixed, Language::Java),
            false
        ));
        assert!(carries_javac_verdict(
            &split_multi_file_fixture(mixed, Language::Java),
            true
        ));
        assert!(!carries_javac_verdict(
            &split_multi_file_fixture("class K", Language::Kotlin),
            false
        ));
    }

    #[test]
    fn a_comment_names_no_module() {
        let source = "// ===== file: module-info.java =====\n// MODULE: :app\n\
                      // a module line\n/** The module of\n * many. */\n\
                      open /* module b */ module a.b { }\n";
        let files = split_multi_file_fixture(source, Language::Java);
        assert_eq!(declared_module(&files, ":app"), Some("a.b"));
        let source = "// ===== file: module-info.java =====\n// MODULE: :app\n/* module c";
        let files = split_multi_file_fixture(source, Language::Java);
        assert_eq!(declared_module(&files, ":app"), None);
    }

    #[test]
    fn split_single_file_no_markers() {
        let files = split_multi_file_fixture("class Foo {}", Language::Java);
        assert_eq!(files.len(), 1);
        assert!(files[0].name.is_none());
        assert_eq!(files[0].language, Language::Java);
        assert_eq!(files[0].content, "class Foo {}");
    }

    #[test]
    fn split_multi_file_same_language() {
        let src =
            "// ===== file: A.java =====\nclass A {}\n// ===== file: B.java =====\nclass B {}\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name.as_deref(), Some("A.java"));
        assert_eq!(files[0].language, Language::Java);
        assert_eq!(files[1].name.as_deref(), Some("B.java"));
    }

    #[test]
    fn split_multi_file_mixed_language() {
        let src = "// ===== file: Animal.java =====\nclass Animal {}\n// ===== file: Dog.kt =====\nclass Dog\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].language, Language::Java);
        assert_eq!(files[1].language, Language::Kotlin);
    }

    /// A `.kts` file is a Kotlin script, which resolves its own top-level
    /// declarations unlike a `.kt` file, so a fixture's script is analyzed
    /// as one.
    #[test]
    fn split_reads_a_kts_file_as_a_kotlin_script() {
        let src =
            "// ===== file: A.kt =====\nclass A\n// ===== file: build.kts =====\nval a = A()\n";
        let files = split_multi_file_fixture(src, Language::Kotlin);
        assert_eq!(files[0].language, Language::Kotlin);
        assert_eq!(files[1].language, Language::KotlinScript);
    }

    #[test]
    fn a_script_marker_overrides_the_fixture_language() {
        let src = "// ===== file: retry.kts =====\nval retries = 3\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(files[0].language, Language::KotlinScript);
        assert!(!files[0].is_project_file());
        assert!(!carries_javac_verdict(&files, false));
    }

    #[test]
    fn split_reads_a_module_tag_after_the_file_marker() {
        let src = "// ===== file: A.kt =====\n// MODULE: lib\nclass A\n// ===== file: B.kt =====\nclass B\n";
        let files = split_multi_file_fixture(src, Language::Kotlin);
        assert_eq!(files[0].module_id.as_deref(), Some("lib"));
        assert_eq!(files[0].content, "class A\n");
        assert_eq!(files[0].first_line, 2);
        assert_eq!(files[1].module_id, None);
    }

    #[test]
    fn a_header_before_the_first_marker_is_no_file() {
        let src = "//! expect: none\n// ===== file: A.java =====\nclass A {}\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name.as_deref(), Some("A.java"));
        assert_eq!(files[0].first_line, 2);
    }

    #[test]
    #[should_panic(expected = "malformed `// MODULE` marker")]
    fn split_rejects_a_malformed_module_tag() {
        split_multi_file_fixture(
            "// ===== file: A.kt =====\n// MODULE lib\nclass A\n",
            Language::Kotlin,
        );
    }

    /// The analyzed text is the text the compiler gets, so a line ending
    /// after a marker is the one the fixture has.
    #[test]
    fn a_marked_file_keeps_its_line_endings() {
        let source = "//! expect: none\r\n// ===== file: A.java =====\r\n\
                      // MODULE: :a -> :b\r\nclass A {\r\n}\n\
                      // ===== file: B.java =====\nclass B {}\n\r\n";
        let files = split_multi_file_fixture(source, Language::Java);
        let read: Vec<(Option<&str>, &str, usize)> = files
            .iter()
            .map(|file| (file.name.as_deref(), file.content.as_str(), file.first_line))
            .collect();
        assert_eq!(
            read,
            [
                (Some("A.java"), "class A {\r\n}\n", 3),
                (Some("B.java"), "class B {}\n\r\n", 6),
            ]
        );
        assert_eq!(files[0].module_id.as_deref(), Some(":a"));
        assert_eq!(files[0].module_deps, Some(vec![":b".to_owned()]));
    }

    #[test]
    fn hexadecimal_bytes_have_no_sign() {
        assert_eq!(hex_bytes("0a F5\n"), Some(vec![0x0a, 0xf5]));
        for text in ["+5", "0a+5", "-5", "0", "0g"] {
            assert_eq!(hex_bytes(text), None, "{text:?}");
        }
    }

    /// A `classpath/<name>.jar` file is a JAR of its own bytes, never a
    /// project file or a JAR compiled from sources.
    #[test]
    fn a_prebuilt_jar_is_read_from_its_hexadecimal_bytes() {
        let src = "// ===== file: classpath/lib.jar =====\n50 4b\n0506\n\
                   // ===== file: classpath/bad.jar =====\nzz\n\
                   // ===== file: classpath/lib/p/A.java =====\nclass A {}\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(
            files[0].prebuilt_jar(),
            Some(("lib.jar", Some(vec![0x50, 0x4b, 0x05, 0x06])))
        );
        assert!(!files[0].is_project_file());
        assert_eq!(files[0].class_path_jar(), None);
        assert_eq!(files[1].prebuilt_jar(), Some(("bad.jar", None)));
        assert_eq!(files[2].prebuilt_jar(), None);
    }

    #[test]
    fn split_unknown_extension_uses_default() {
        let src = "// ===== file: data.txt =====\nhello\n";
        let files = split_multi_file_fixture(src, Language::Kotlin);
        assert_eq!(files[0].language, Language::Kotlin);
    }

    #[test]
    fn a_comment_declares_no_module() {
        let files = split_multi_file_fixture(
            "// The test root repeats the module name of the main one.\n\
             // ===== file: a/module-info.java =====\n// MODULE: :main ->\n\
             module a.b { exports p; } // the module every test reads\n",
            Language::Java,
        );
        assert_eq!(declared_module(&files, ":main"), Some("a.b"));
        assert_eq!(declared_module(&files, ":test"), None);
    }

    /// A fixture compiles one build module at a time only when every file
    /// names its module and its dependencies and an order exists.
    #[test]
    fn build_modules_come_in_dependency_order_or_not_at_all() {
        let order = |source: &str| {
            let files = split_multi_file_fixture(source, Language::Java);
            build_modules(&files).map(|order| {
                order
                    .into_iter()
                    .map(|(module, _)| module.to_string())
                    .collect::<Vec<_>>()
            })
        };
        let b = "// ===== file: B.java =====\n// MODULE: :b -> :a\nclass B {}\n";
        let a = "// ===== file: A.java =====\n// MODULE: :a ->\nclass A {}\n";
        assert_eq!(
            order(&format!("{b}{a}")),
            Some(vec![":a".to_string(), ":b".to_string()])
        );
        for (case, other) in [
            ("a dependency no file is of", ""),
            (
                "a file of no module",
                "// ===== file: A.java =====\nclass A {}\n",
            ),
            (
                "unstated dependencies",
                "// ===== file: A.java =====\n// MODULE: :a\nclass A {}\n",
            ),
            (
                "a cycle",
                "// ===== file: A.java =====\n// MODULE: :a -> :b\nclass A {}\n",
            ),
        ] {
            assert_eq!(order(&format!("{b}{other}")), None, "{case}");
        }
    }
}
