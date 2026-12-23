// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Splitting a test fixture into the files it embeds.
//!
//! The gold harness, the corpus checks and the verdict command all read the
//! same fixtures, so they split them with this one function, and a file's
//! position in the fixture means the same line to each of them.

use crate::{ContentHash, Language};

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

/// Whether a fixture split into `files` carries a recorded javac verdict
/// (REQ-9423): only when every file it embeds is Java. javac can't compile a
/// Kotlin file, and Kotlin conformance is postponed, so a fixture with one
/// records no verdict, and the verdict command and the gold harness both read
/// that from here (ADR-0772). An empty list carries one, since it embeds no
/// Kotlin, though no split returns one.
pub fn carries_javac_verdict(files: &[FixtureFile]) -> bool {
    files.iter().all(|f| f.language == Language::Java)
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
    /// spells as hexadecimal pairs, whitespace between them ignored. `None`
    /// for any other file, or one whose content isn't hexadecimal pairs.
    pub fn class_path_class(&self) -> Option<(&str, Vec<u8>)> {
        let path = self.name.as_deref()?.strip_prefix(CLASS_FILES_DIR)?;
        if !path.ends_with(".class") {
            return None;
        }
        Some((path, hex_bytes(&self.content)?))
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
        } else if relative.ends_with(".class") {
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
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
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
/// is the fixture's header, not a file, and is dropped.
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

    for (line_index, line) in source.lines().enumerate() {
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
        current_content.push_str(line);
        current_content.push('\n');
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

/// A reference compiler's recorded verdict on one fixture, the value of its
/// `//! verdict:` header line (ADR-0401).
///
/// The line reads `<compiler> <version> accept|reject h=<hash>` followed by
/// one entry per diagnostic, `<key>[(<fragment>,<kind>)]@<line>:<column>`,
/// where the position is one-based in the whole fixture and `-` stands for an
/// absent fragment or kind:
///
/// ```text
/// //! verdict: javac 25.0.5 reject h=0123456789abcdef compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@1:30
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The compiler, such as `javac`.
    pub compiler: String,
    /// The compiler's version, such as `25.0.5`.
    pub version: String,
    /// Whether the compiler reported no error.
    pub accepts: bool,
    /// [`fixture_source_hash`] of the fixture the verdict was captured on.
    pub source_hash: String,
    /// Each error and default-on warning the compiler reported, in position
    /// order.
    pub diagnostics: Vec<VerdictDiagnostic>,
}

/// One diagnostic of a recorded verdict.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VerdictDiagnostic {
    /// The one-based fixture line.
    pub line: usize,
    /// The one-based column, as the compiler counts it.
    pub column: usize,
    /// The full compiler key, such as `compiler.err.prob.found.req`.
    pub key: String,
    /// The first message fragment among the arguments, such as
    /// `compiler.misc.inconvertible.types`.
    pub fragment: Option<String>,
    /// The symbol kind of the first argument, such as `kindname.variable`.
    pub kind: Option<String>,
}

impl Verdict {
    /// The header value this verdict is written as, after `//! verdict: `.
    pub fn render(&self) -> String {
        let mut out = format!(
            "{} {} {} h={}",
            self.compiler,
            self.version,
            if self.accepts { "accept" } else { "reject" },
            self.source_hash
        );
        for d in &self.diagnostics {
            out.push(' ');
            out.push_str(&d.key);
            if d.fragment.is_some() || d.kind.is_some() {
                out.push_str(&format!(
                    "({},{})",
                    d.fragment.as_deref().unwrap_or("-"),
                    d.kind.as_deref().unwrap_or("-")
                ));
            }
            out.push_str(&format!("@{}:{}", d.line, d.column));
        }
        out
    }

    /// Parses a header value written by [`Verdict::render`].
    pub fn parse(value: &str) -> Result<Self, String> {
        let mut words = value.split_whitespace();
        let mut next = |what: &str| {
            words
                .next()
                .map(str::to_string)
                .ok_or_else(|| format!("a verdict needs {what}, found {value:?}"))
        };
        let compiler = next("a compiler")?;
        let version = next("a version")?;
        let accepts = match next("`accept` or `reject`")?.as_str() {
            "accept" => true,
            "reject" => false,
            other => return Err(format!("expected `accept` or `reject`, found {other:?}")),
        };
        let source_hash = next("a source hash")?
            .strip_prefix("h=")
            .map(str::to_string)
            .ok_or_else(|| format!("a verdict's fourth word is `h=<hash>`, in {value:?}"))?;
        let mut diagnostics = Vec::new();
        for entry in words {
            diagnostics.push(parse_entry(entry)?);
        }
        Ok(Verdict {
            compiler,
            version,
            accepts,
            source_hash,
            diagnostics,
        })
    }
}

fn parse_entry(entry: &str) -> Result<VerdictDiagnostic, String> {
    let malformed =
        || format!("expected `<key>[(<fragment>,<kind>)]@<line>:<column>`, found {entry:?}");
    let (head, position) = entry.rsplit_once('@').ok_or_else(malformed)?;
    let (line, column) = position.split_once(':').ok_or_else(malformed)?;
    let line = line.parse().map_err(|_| malformed())?;
    let column = column.parse().map_err(|_| malformed())?;
    let (key, fragment, kind) = match head.split_once('(') {
        None => (head.to_string(), None, None),
        Some((key, rest)) => {
            let inner = rest.strip_suffix(')').ok_or_else(malformed)?;
            let (fragment, kind) = inner.split_once(',').ok_or_else(malformed)?;
            let present = |s: &str| (s != "-").then(|| s.to_string());
            (key.to_string(), present(fragment), present(kind))
        }
    };
    Ok(VerdictDiagnostic {
        line,
        column,
        key,
        fragment,
        kind,
    })
}

/// The header keys whose lines change how the reference compiler runs on a
/// fixture, so a verdict captured before one of them changed is stale.
const VERDICT_INPUT_KEYS: [&str; 8] = [
    "release",
    "source",
    "preview",
    "xlint",
    "options",
    "module-options",
    "module-source-path",
    "processors",
];

/// The hash a verdict records of the fixture it was captured on: the first 8
/// bytes, in hex, of the xxh3-128 hash of the header lines that change how
/// the compiler runs (`release:`, `source:`, `preview:`, `xlint:`, `options:`,
/// `module-options:`, `module-source-path:` and `processors:`), in order, followed by the text after the leading
/// run of `//!` header lines. Rewriting any other header line, such as the
/// verdict itself, leaves it unchanged; a fixture with no input line hashes
/// its body alone.
///
/// It hashes the fixture's bytes, so a fixture whose body is no UTF-8, such
/// as one holding a byte its encoding can't map, gets a hash of its own for
/// each byte (ADR-0546); for UTF-8 the bytes are the text's.
pub fn fixture_source_hash(source: &[u8]) -> String {
    let mut hashed: Vec<u8> = Vec::new();
    let mut body_start = 0;
    for line in source
        .split_inclusive(|&b| b == b'\n')
        .take_while(|line| line.starts_with(b"//!"))
    {
        body_start += line.len();
        let is_input = std::str::from_utf8(line)
            .ok()
            .and_then(|line| line.strip_prefix("//!"))
            .and_then(|rest| rest.split_once(':'))
            .is_some_and(|(key, _)| VERDICT_INPUT_KEYS.contains(&key.trim()));
        if is_input {
            hashed.extend_from_slice(line);
        }
    }
    hashed.extend_from_slice(&source[body_start..]);
    ContentHash::of_bytes(&hashed).as_bytes()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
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

    /// A fixture carries a javac verdict when all its files are Java, and
    /// none once it embeds a Kotlin file (ADR-0772).
    #[test]
    fn only_an_all_java_fixture_carries_a_javac_verdict() {
        let java = "// ===== file: A.java =====\nclass A {}\n";
        let mixed =
            "// ===== file: k/K.kt =====\nclass K\n// ===== file: A.java =====\nclass A {}\n";
        assert!(carries_javac_verdict(&split_multi_file_fixture(
            java,
            Language::Java
        )));
        assert!(!carries_javac_verdict(&split_multi_file_fixture(
            mixed,
            Language::Java
        )));
        assert!(!carries_javac_verdict(&split_multi_file_fixture(
            "class K",
            Language::Kotlin
        )));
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
        assert!(!carries_javac_verdict(&files));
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

    #[test]
    fn a_verdict_renders_and_parses_back() {
        let verdict = Verdict {
            compiler: "javac".into(),
            version: "25.0.5".into(),
            accepts: false,
            source_hash: "0123456789abcdef".into(),
            diagnostics: vec![
                VerdictDiagnostic {
                    line: 1,
                    column: 30,
                    key: "compiler.err.prob.found.req".into(),
                    fragment: Some("compiler.misc.inconvertible.types".into()),
                    kind: None,
                },
                VerdictDiagnostic {
                    line: 3,
                    column: 5,
                    key: "compiler.warn.possible.loss.of.precision".into(),
                    fragment: None,
                    kind: None,
                },
            ],
        };
        let line = verdict.render();
        assert_eq!(
            line,
            "javac 25.0.5 reject h=0123456789abcdef compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@1:30 compiler.warn.possible.loss.of.precision@3:5"
        );
        assert_eq!(Verdict::parse(&line), Ok(verdict));
    }

    #[test]
    fn malformed_verdicts_are_rejected() {
        for value in [
            "javac",
            "javac 25.0.5 maybe h=00",
            "javac 25.0.5 accept 00",
            "javac 25.0.5 reject h=00 compiler.err.x",
            "javac 25.0.5 reject h=00 compiler.err.x(a)@1:2",
        ] {
            assert!(Verdict::parse(value).is_err(), "{value:?}");
        }
    }

    #[test]
    fn the_source_hash_ignores_the_header() {
        let body = "class A {}\n";
        assert_eq!(
            fixture_source_hash(body.as_bytes()),
            fixture_source_hash(format!("//! verdict: javac 25 accept h=00\n{body}").as_bytes())
        );
        assert_ne!(
            fixture_source_hash(body.as_bytes()),
            fixture_source_hash(b"class B {}\n")
        );
    }

    /// ADR-0546: two bodies that differ in one byte no encoding maps, which
    /// decode to the same text, hash apart.
    #[test]
    fn the_source_hash_covers_bytes_that_are_no_utf8() {
        assert_ne!(
            fixture_source_hash(b"//! options: -encoding UTF-8\nclass A { // \xff\n}\n"),
            fixture_source_hash(b"//! options: -encoding UTF-8\nclass A { // \xfe\n}\n")
        );
    }

    #[test]
    fn the_source_hash_covers_the_compiler_input_header_lines() {
        let body = "class A {}\n";
        for input in [
            "//! release: 8\n",
            "//! preview: true\n",
            "//! xlint: all\n",
            "//! options: --add-modules m\n",
            "//! module-source-path: none\n",
            "//! source: 8\n",
            "//! processors: lombok\n",
            "//! module-options: :app -nowarn\n",
        ] {
            assert_ne!(
                fixture_source_hash(body.as_bytes()),
                fixture_source_hash(format!("{input}{body}").as_bytes()),
                "{input:?}"
            );
            assert_eq!(
                fixture_source_hash(format!("{input}{body}").as_bytes()),
                fixture_source_hash(
                    format!("//! expect: none\n{input}//! tests: J1\n{body}").as_bytes()
                ),
                "{input:?}"
            );
            assert_eq!(
                fixture_source_hash(format!("{input}{body}").as_bytes()),
                fixture_source_hash(format!("{input}//! from: A.java\n{body}").as_bytes()),
                "{input:?}"
            );
        }
    }

    #[test]
    fn editing_a_compiler_input_line_changes_the_source_hash() {
        for (before, after) in [
            ("//! source: 8\n", "//! source: 9\n"),
            ("//! processors: lombok\n", "//! processors: other\n"),
            (
                "//! module-options: :app -nowarn\n",
                "//! module-options: :app -Werror\n",
            ),
        ] {
            assert_ne!(
                fixture_source_hash(format!("{before}class A {{}}\n").as_bytes()),
                fixture_source_hash(format!("{after}class A {{}}\n").as_bytes()),
                "{before:?}"
            );
        }
        assert_eq!(
            fixture_source_hash(b"//! from: A.java\nclass A {}\n"),
            fixture_source_hash(b"//! from: B.java\nclass A {}\n")
        );
    }

    /// The header parser trims a key, so every spelling it accepts is hashed.
    #[test]
    fn the_source_hash_reads_a_key_however_it_is_spaced() {
        for line in ["//!source: 8\n", "//!  source : 8\n"] {
            assert_ne!(
                fixture_source_hash(b"class A {}\n"),
                fixture_source_hash(format!("{line}class A {{}}\n").as_bytes()),
                "{line:?}"
            );
        }
    }

    #[test]
    fn split_unknown_extension_uses_default() {
        let src = "// ===== file: data.txt =====\nhello\n";
        let files = split_multi_file_fixture(src, Language::Kotlin);
        assert_eq!(files[0].language, Language::Kotlin);
    }
}
