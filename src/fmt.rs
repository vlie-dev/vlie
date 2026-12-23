// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie fmt` implementation (`SPC-0340`, `SPC-0750`, `REQ-3203`, `REQ-8202`,
//! `REQ-8216`, `REQ-8723`, `REQ-8851`, `REQ-8854`, `REQ-8861`).
//!
//! Discovers Java and Kotlin source files recursively (populating the Salsa
//! workspace for each owning project per `REQ-8723` and respecting
//! `.gitignore`), filters by `--changed-since <REF>` when requested, and runs
//! per-file formatting outside Salsa (`SPC-0110`) through `vlie-formatter`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use rustc_hash::FxHashSet;
use vlie_common::Language;
use vlie_formatter::FormatOptions;
use vlie_formatter::imports::ImportLayout;
use vlie_project::{ConfigError, FormatConfigs, FormatOverrides, FormatSection, FormatSettings};
use vlie_salsa::VlieDatabase;
use vlie_vfs::{FileLanguage, Vfs};

/// Options driving a `vlie fmt` invocation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FmtOptions {
    /// Files, directories, or glob patterns to format (defaults to `[.]` when empty).
    pub paths: Vec<PathBuf>,
    /// Exit `1` if any file would change, without modifying files on disk.
    pub check: bool,
    /// Print unified diffs of changes to stdout without modifying files on disk.
    pub diff: bool,
    /// Organize each file's imports before formatting it: remove the unused
    /// and duplicate imports and order the rest (`REQ-9931`).
    pub organize_imports: bool,
    /// Bypass the format cache (`REQ-8216`). `vlie fmt` keeps no cache, so
    /// every run formats every target and the flag changes nothing.
    pub no_cache: bool,
    /// Restrict formatting to files changed since `git merge-base HEAD <REF>`.
    pub changed_since: Option<String>,
    /// Read input from stdin and write formatted text (or diff) to stdout.
    pub stdin: bool,
    /// Explicit language for `--stdin` (`java` or `kotlin`).
    pub language: Option<String>,
    /// Logical path of the `--stdin` input. Settings resolve against it, it
    /// need not exist, and its extension names the language unless
    /// `language` is given.
    pub stdin_filepath: Option<PathBuf>,
}

/// Result of a `vlie fmt` run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FmtOutcome {
    /// Total files examined.
    pub files_checked: usize,
    /// Files whose formatted text differed from input.
    pub files_changed: Vec<PathBuf>,
    /// What the loaded project models lack, to emit on stderr (REQ-8661).
    pub warnings: Vec<String>,
    /// Text to emit on stdout (formatted stdin output or unified diffs).
    pub stdout: String,
    /// Process exit code (`0` = clean/formatted, `1` = `--check` unformatted).
    pub exit_code: i32,
}

/// Errors that cause `vlie fmt` to exit with status `2` (`REQ-3203`).
#[derive(Debug, thiserror::Error)]
pub enum FmtError {
    /// Invalid CLI flag combination or unsupported language name.
    #[error("{0}")]
    Usage(String),
    /// Filesystem or stdin read/write error.
    #[error("i/o error for {path}")]
    Io {
        /// Target path or `<stdin>`.
        path: String,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
    /// Error invoking `git` for `--changed-since`.
    #[error("git error: {0}")]
    Git(String),
    /// The nearest `.vlie.toml` of a file is malformed. The message already
    /// carries the parser's cause, so the error reports no separate source.
    #[error("{0}")]
    Config(ConfigError),
    /// Formatter rejected the file's language.
    #[error("formatting failed")]
    Format(#[from] vlie_formatter::FormatError),
}

/// Executes `vlie fmt` for `options`, reading from `stdin_reader` when
/// `options.stdin` is set.
///
/// # Errors
///
/// Returns [`FmtError`] for usage errors, missing paths, I/O errors, or `git`
/// failures (all of which map to CLI exit code `2`).
pub fn run_fmt<R: std::io::Read>(
    options: &FmtOptions,
    mut stdin_reader: R,
) -> Result<FmtOutcome, FmtError> {
    if options.stdin {
        return run_stdin(options, &mut stdin_reader);
    }
    if options.language.is_some() {
        return Err(FmtError::Usage(
            "--language can only be used together with --stdin".to_owned(),
        ));
    }
    if options.stdin_filepath.is_some() {
        return Err(FmtError::Usage(
            "--stdin-filepath can only be used together with --stdin".to_owned(),
        ));
    }

    let raw_paths = if options.paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        options.paths.clone()
    };

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let mut warnings = Vec::new();
    let mut roots = Vec::new();
    let mut targets = discover_targets(&raw_paths, &mut db, &mut vfs, &mut warnings, &mut roots)?;

    if let Some(git_ref) = &options.changed_since {
        let base_dir = first_directory(&raw_paths);
        let changed = git_changed_files(&base_dir, git_ref)?;
        targets.retain(|(path, _)| {
            let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
            changed.contains(&canon)
        });
    }

    if options.organize_imports {
        // Resolving imports needs the classpath and full semantics, which a
        // plain formatting run doesn't load.
        let scanned = vlie_workspace::bootstrap_classpath_roots(&mut db, &roots);
        for warning in &scanned {
            warnings.push(warning.to_string());
        }
        // The project's `[lint]` table decides what `vlie check` reports, not
        // what organizing removes, so the analysis runs with the defaults and
        // reports every severity, the unused imports among them.
        let diagnostics = vlie_workspace::diagnostics_config(
            &db,
            &vlie_project::Config::default(),
            Some(vlie_common::Severity::Hint),
        );
        db.set_diagnostics_config(diagnostics);
    }

    let configs = FormatConfigs::default();
    let mut outcome = FmtOutcome {
        files_checked: targets.len(),
        warnings,
        ..FmtOutcome::default()
    };
    let cwd = std::env::current_dir().ok();

    for (path, language) in targets {
        let io_error = |source| FmtError::Io {
            path: path.display().to_string(),
            source,
        };
        let content = vfs.read_for_edit(&path).map_err(io_error)?;
        let fmt_opts = options_for(&configs, &path, language)?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let organized = if options.organize_imports {
            organize_imports(&db, &vfs, &path, &content.text, &fmt_opts)
        } else {
            None
        };
        let source = organized.as_deref().unwrap_or(&content.text);
        let printed = vlie_formatter::format_source_at(file_name, source, language, &fmt_opts)?;
        if printed.code == content.text {
            continue;
        }
        let display_path = cwd
            .as_deref()
            .and_then(|dir| path.strip_prefix(dir).ok())
            .unwrap_or(&path);
        if options.diff {
            write_unified_diff(
                &mut outcome.stdout,
                &display_path.display().to_string(),
                &content.text,
                &printed.code,
            );
        } else if !options.check {
            let bytes = content.encode(&printed.code).map_err(io_error)?;
            std::fs::write(&path, bytes).map_err(io_error)?;
        }
        outcome.files_changed.push(path);
    }

    outcome.exit_code = if options.check && !outcome.files_changed.is_empty() {
        1
    } else {
        0
    };
    Ok(outcome)
}

/// `text` with the import block of the file at `path` organized, or `None`
/// when the block is organized already or the file isn't organized: a file
/// that doesn't parse is skipped, as formatting skips it, and one with an
/// unresolved name keeps its unused imports (`REQ-9931`).
fn organize_imports(
    db: &VlieDatabase,
    vfs: &Vfs,
    path: &Path,
    text: &str,
    options: &FormatOptions,
) -> Option<String> {
    let id = vfs.lookup(&Vfs::canonical_path(path))?;
    let file = db.lookup_file(id)?;
    if file.content(db).as_ref() != text
        || !vlie_parser::queries::parser_diagnostics(db, file).is_empty()
    {
        return None;
    }
    let shown = vlie_analysis::all_diagnostics(db, file);
    vlie_service::fixes::organized_text(db, file, &shown, options)
}

/// Resolves the formatter options of a file from its nearest `.vlie.toml`
/// and `.editorconfig`, as the language server does (`REQ-8872`).
pub(crate) fn options_for(
    configs: &FormatConfigs,
    path: &Path,
    language: Language,
) -> Result<FormatOptions, FmtError> {
    let settings = configs
        .resolve(language, path, FormatOverrides::default())
        .map_err(FmtError::Config)?;
    Ok(options_of(settings))
}

/// The formatter options of a file for output that isn't a formatting run,
/// such as the quick fixes of `vlie check`. A malformed `.vlie.toml` is
/// logged and its format settings are ignored for that file, as in the
/// language server, so a check still reports.
pub(crate) fn options_or_default(
    configs: &FormatConfigs,
    path: &Path,
    language: Language,
) -> FormatOptions {
    options_for(configs, path, language).unwrap_or_else(|error| {
        tracing::warn!(%error, "laying out fixes without the malformed .vlie.toml");
        let settings = FormatSection::default().resolve(language, path, FormatOverrides::default());
        options_of(settings)
    })
}

/// The formatter options a file's resolved settings give.
fn options_of(settings: FormatSettings) -> FormatOptions {
    FormatOptions::new(
        settings.indent_style,
        settings.indent_width,
        settings.line_width,
    )
    .with_imports(ImportLayout::new(
        settings.static_imports,
        settings.alias_imports,
    ))
}

fn run_stdin<R: std::io::Read>(
    options: &FmtOptions,
    reader: &mut R,
) -> Result<FmtOutcome, FmtError> {
    if !options.paths.is_empty() {
        return Err(FmtError::Usage(
            "--stdin cannot be combined with file or directory paths".to_owned(),
        ));
    }
    if options.changed_since.is_some() {
        return Err(FmtError::Usage(
            "--stdin cannot be combined with --changed-since".to_owned(),
        ));
    }
    let language = match (options.language.as_deref(), &options.stdin_filepath) {
        (Some(raw), _) => parse_language_flag(raw)?,
        (None, Some(path)) => language_from_file_language(FileLanguage::from_path(path))
            .ok_or_else(|| {
                FmtError::Usage(format!(
                    "cannot infer a language from --stdin-filepath {}; \
                     pass --language <java|kotlin>",
                    path.display()
                ))
            })?,
        (None, None) => {
            return Err(FmtError::Usage(
                "--stdin requires --language <java|kotlin> or --stdin-filepath <PATH>".to_owned(),
            ));
        }
    };
    if options.organize_imports {
        return Err(FmtError::Usage(
            "--organize-imports cannot be combined with --stdin".to_owned(),
        ));
    }
    let mut input = String::new();
    reader
        .read_to_string(&mut input)
        .map_err(|source| FmtError::Io {
            path: "<stdin>".to_owned(),
            source,
        })?;

    // Settings resolve against the logical path of the input. Without one,
    // standard input is a file of that language in the working directory, so
    // the nearest `.vlie.toml` and `.editorconfig` of that directory apply.
    let cwd = std::env::current_dir().unwrap_or_default();
    let notional = match &options.stdin_filepath {
        Some(path) => cwd.join(path),
        None => cwd.join(format!(
            "stdin.{}",
            match language {
                Language::Java => "java",
                Language::KotlinScript => "kts",
                _ => "kt",
            }
        )),
    };
    let fmt_opts = options_for(&FormatConfigs::default(), &notional, language)?;
    let printed = vlie_formatter::format_source(&input, language, &fmt_opts)?;
    let changed = printed.code != input;
    let mut stdout = String::new();
    if options.diff {
        if changed {
            write_unified_diff(&mut stdout, "<stdin>", &input, &printed.code);
        }
    } else if !options.check {
        stdout = printed.code;
    }

    Ok(FmtOutcome {
        files_checked: 1,
        files_changed: if changed {
            vec![PathBuf::from("<stdin>")]
        } else {
            Vec::new()
        },
        warnings: Vec::new(),
        stdout,
        exit_code: if options.check && changed { 1 } else { 0 },
    })
}

fn parse_language_flag(raw: &str) -> Result<Language, FmtError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "java" => Ok(Language::Java),
        "kotlin" | "kt" => Ok(Language::Kotlin),
        "kts" => Ok(Language::KotlinScript),
        other => Err(FmtError::Usage(format!(
            "unsupported --language value {other:?}; expected 'java' or 'kotlin'"
        ))),
    }
}

fn language_from_file_language(lang: FileLanguage) -> Option<Language> {
    match lang {
        FileLanguage::Java => Some(Language::Java),
        FileLanguage::Kotlin => Some(Language::Kotlin),
        FileLanguage::KotlinScript => Some(Language::KotlinScript),
        _ => None,
    }
}

fn discover_targets(
    raw_paths: &[PathBuf],
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    warnings: &mut Vec<String>,
    roots: &mut Vec<PathBuf>,
) -> Result<Vec<(PathBuf, Language)>, FmtError> {
    let mut seen = FxHashSet::default();
    let mut directories = FxHashSet::default();
    let mut projects = FxHashSet::default();
    let mut targets = Vec::new();

    for operand in raw_paths {
        let ExpandedOperand { base, files } = expand_operand(operand)?;
        let fallback = Vfs::canonical_path(&base);
        for (path, file_lang) in files {
            let Some(language) = language_from_file_language(file_lang) else {
                return Err(FmtError::Usage(format!(
                    "unsupported file extension for {}: expected .java, .kt, or .kts",
                    path.display()
                )));
            };
            let canonical = Vfs::canonical_path(&path);
            let dir = canonical.parent().unwrap_or(&fallback);
            if directories.insert(dir.to_path_buf()) {
                let root = owning_project(dir).unwrap_or(&fallback);
                if projects.insert(root.to_path_buf()) {
                    roots.push(root.to_path_buf());
                    let report = vlie_workspace::bootstrap_workspace(db, vfs, root);
                    tracing::debug!(files = report.files_indexed.len(), root = %root.display(),
                        "populated the workspace before formatting");
                    warnings.extend(report.model_warning);
                }
            }
            if seen.insert(canonical) {
                targets.push((path, language));
            }
        }
    }

    targets.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(targets)
}

// A synced model can describe multiple build modules, each with its own
// build file. Prefer the model over convention detection inside a module.
fn owning_project(dir: &Path) -> Option<&Path> {
    dir.ancestors()
        .find(|p| p.join(".vlie/project.json").is_file())
        .or_else(|| {
            dir.ancestors()
                .find(|p| vlie_project::detect_project(p).is_some())
        })
}

struct ExpandedOperand {
    base: PathBuf,
    files: Vec<(PathBuf, FileLanguage)>,
}

fn expand_operand(path: &Path) -> Result<ExpandedOperand, FmtError> {
    let io_error = |source| FmtError::Io {
        path: path.display().to_string(),
        source,
    };
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => {
            return Ok(ExpandedOperand {
                base: path
                    .parent()
                    .filter(|dir| !dir.as_os_str().is_empty())
                    .unwrap_or(Path::new("."))
                    .to_path_buf(),
                files: vec![(path.to_owned(), FileLanguage::from_path(path))],
            });
        }
        Ok(meta) if meta.is_dir() => {
            return Ok(ExpandedOperand {
                base: path.to_owned(),
                files: vlie_vfs::walk_unignored_sources(path).map_err(io_error)?,
            });
        }
        Ok(_) => {
            return Err(FmtError::Usage(format!(
                "path is neither a file nor a directory: {}",
                path.display()
            )));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && has_glob(path) => {}
        Err(err) => return Err(io_error(err)),
    }

    let prefix: PathBuf = path
        .components()
        .take_while(|part| !has_glob(part.as_ref()))
        .collect();
    let pattern = path
        .strip_prefix(&prefix)
        .unwrap_or(path)
        .to_str()
        .ok_or_else(|| FmtError::Usage("glob must be valid UTF-8".to_owned()))?;
    let matcher = globset::GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map_err(|err| FmtError::Usage(format!("invalid glob {}: {err}", path.display())))?
        .compile_matcher();
    let base = if prefix.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        prefix
    };
    let mut files = vlie_vfs::walk_unignored_sources(&base).map_err(io_error)?;
    files.retain(|(file, _)| {
        file.strip_prefix(&base)
            .is_ok_and(|rel| matcher.is_match(rel))
    });
    Ok(ExpandedOperand { base, files })
}

fn has_glob(path: &Path) -> bool {
    path.as_os_str()
        .as_encoded_bytes()
        .iter()
        .any(|b| matches!(b, b'*' | b'?' | b'[' | b'{'))
}

fn first_directory(paths: &[PathBuf]) -> PathBuf {
    paths
        .iter()
        .flat_map(|path| path.ancestors())
        .find(|dir| dir.is_dir())
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

/// Resolves canonical paths of files changed since `git merge-base HEAD <REF>`
/// (`REQ-8854`).
fn git_changed_files(dir: &Path, git_ref: &str) -> Result<FxHashSet<PathBuf>, FmtError> {
    let top_out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|e| FmtError::Git(format!("failed to execute git: {e}")))?;
    if !top_out.status.success() {
        return Err(FmtError::Git(
            String::from_utf8_lossy(&top_out.stderr).trim().to_owned(),
        ));
    }
    let repo_root = git_path(
        top_out
            .stdout
            .strip_suffix(b"\n")
            .unwrap_or(&top_out.stdout),
    )?;

    let base_out = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["merge-base", "--", "HEAD", git_ref])
        .output()
        .map_err(|e| FmtError::Git(format!("failed to execute git merge-base: {e}")))?;
    if !base_out.status.success() {
        return Err(FmtError::Git(format!(
            "cannot resolve git merge-base HEAD {git_ref}: {}",
            String::from_utf8_lossy(&base_out.stderr).trim()
        )));
    }
    let merge_base = String::from_utf8_lossy(&base_out.stdout).trim().to_owned();

    let diff_out = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args([
            "diff",
            "-z",
            "--name-only",
            "--diff-filter=ACMR",
            &merge_base,
            "--",
        ])
        .output()
        .map_err(|e| FmtError::Git(format!("failed to execute git diff: {e}")))?;
    if !diff_out.status.success() {
        return Err(FmtError::Git(
            String::from_utf8_lossy(&diff_out.stderr).trim().to_owned(),
        ));
    }

    let mut changed = FxHashSet::default();
    for name in diff_out.stdout.split(|&byte| byte == 0) {
        if name.is_empty() {
            continue;
        }
        let full = repo_root.join(git_path(name)?);
        changed.insert(full.canonicalize().unwrap_or(full));
    }
    Ok(changed)
}

/// Git emits unquoted native path bytes with `-z`, including embedded newlines.
fn git_path(bytes: &[u8]) -> Result<&Path, FmtError> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(Path::new(std::ffi::OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    std::str::from_utf8(bytes)
        .map(Path::new)
        .map_err(|e| FmtError::Git(format!("invalid path from git: {e}")))
}

/// Appends a unified diff with three lines of context comparing `old` and
/// `new` for `label`, writing nothing when they are equal (`REQ-8202`).
fn write_unified_diff(out: &mut String, label: &str, old: &str, new: &str) {
    if old == new {
        return;
    }
    let diff = similar::TextDiff::from_lines(old, new);
    let _ = write!(
        out,
        "{}",
        diff.unified_diff().context_radius(3).header(label, label)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_source_uses_its_projects_encoding_without_rewriting_siblings() {
        use vlie_salsa::Db;

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(
            root.join(".vlie/project.json"),
            r#"{"version":2,"modules":[{"id":"app",
                "source_roots":[{"path":"src","kind":"source","language":"java"}],
                "compiler":{"java_compiler_args":["-encoding","UTF-16LE"]}}]}"#,
        )
        .unwrap();
        let file = root.join("src/A.java");
        let sibling = root.join("src/B.kt");
        let utf16 = |s: &str| {
            s.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        std::fs::write(&file, utf16("class A{}")).unwrap();
        std::fs::write(&sibling, "class B{}").unwrap();
        let opts = FmtOptions {
            paths: vec![file.clone()],
            ..FmtOptions::default()
        };
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let targets = discover_targets(
            &opts.paths,
            &mut db,
            &mut vfs,
            &mut Vec::new(),
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(targets, [(file.clone(), Language::Java)]);
        let id = vfs.lookup(&sibling).unwrap();
        assert!(db.workspace().unwrap().files(&db).contains(&id));
        let outcome = run_fmt(&opts, std::io::empty()).unwrap();
        assert_eq!(outcome.files_checked, 1);
        assert_eq!(std::fs::read(&file).unwrap(), utf16("class A {}\n"));
        assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "class B{}");
        assert!(
            run_fmt(&opts, std::io::empty())
                .unwrap()
                .files_changed
                .is_empty()
        );
    }

    /// REQ-8661: formatting over an incomplete model says what it lacks.
    #[test]
    fn an_incomplete_model_is_returned_as_a_warning() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(
            root.join(".vlie/project.json"),
            r#"{"version":2,"modules":[],"failed_builds":[{"path":".",
                "error":"module :app: 1 unresolved","unresolved_only":true}]}"#,
        )
        .unwrap();
        let file = root.join("A.java");
        std::fs::write(&file, "class A {}\n").unwrap();
        let options = FmtOptions {
            paths: vec![file],
            ..FmtOptions::default()
        };
        let outcome = run_fmt(&options, std::io::empty()).unwrap();
        assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
        assert!(outcome.warnings[0].contains("module :app: 1 unresolved"));
    }

    #[test]
    fn binary_and_invalid_sources_are_rejected_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("A.java");
        let opts = FmtOptions {
            paths: vec![file.clone()],
            ..FmtOptions::default()
        };
        for bytes in [b"class\0A{}".as_slice(), b"class A{}\xff"] {
            std::fs::write(&file, bytes).unwrap();
            let result = run_fmt(&opts, std::io::empty());
            assert_eq!(std::fs::read(&file).unwrap(), bytes);
            assert!(matches!(result, Err(FmtError::Io { .. })), "{result:?}");
        }
    }

    #[test]
    fn quoted_globs_respect_ignores_and_deduplicate_explicit_targets() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::create_dir(root.join("build")).unwrap();
        std::fs::write(root.join(".gitignore"), "Ignored.java\n").unwrap();
        for name in [
            "A.java",
            "sub/B.java",
            "Ignored.java",
            "build/Out.java",
            "C.kt",
        ] {
            std::fs::write(root.join(name), "class T{}").unwrap();
        }
        let opts = FmtOptions {
            paths: vec![
                root.join("*.java"),
                root.join("**/*.java"),
                root.join("A.java"),
            ],
            check: true,
            ..FmtOptions::default()
        };
        let out = run_fmt(&opts, std::io::empty()).unwrap();
        assert_eq!(out.exit_code, 1);
        assert_eq!(out.files_checked, 2);
        assert_eq!(
            out.files_changed,
            [root.join("A.java"), root.join("sub/B.java")]
        );
    }

    #[test]
    fn stdin_read_failure_keeps_the_cause_out_of_the_context() {
        let options = FmtOptions {
            stdin: true,
            language: Some("java".to_owned()),
            ..FmtOptions::default()
        };
        let error = run_fmt(&options, &[0xff][..]).unwrap_err();
        let FmtError::Io { path, source } = &error else {
            panic!("expected an I/O failure, got {error:?}");
        };
        assert_eq!(path, "<stdin>");
        assert_eq!(source.kind(), std::io::ErrorKind::InvalidData);
        assert!(!error.to_string().contains(&source.to_string()), "{error}");
    }

    #[test]
    fn unified_diff_reports_only_changed_hunk() {
        let mut out = String::new();
        write_unified_diff(
            &mut out,
            "A.java",
            "class A {\n    int x=1;\n}\n",
            "class A {\n    int x = 1;\n}\n",
        );
        assert!(out.contains("--- A.java\n+++ A.java\n"), "{out}");
        assert!(out.contains("-    int x=1;\n+    int x = 1;\n"), "{out}");
    }

    #[test]
    fn stdin_formatting_supports_java_and_kotlin_and_rejects_bad_usage() {
        let opts = FmtOptions {
            stdin: true,
            language: Some("java".to_owned()),
            ..FmtOptions::default()
        };
        let out = run_fmt(&opts, "class A{int x=1;}\n".as_bytes()).unwrap();
        assert_eq!(out.exit_code, 0);
        assert_eq!(out.stdout, "class A {\n    int x = 1;\n}\n");

        let check_opts = FmtOptions {
            stdin: true,
            check: true,
            language: Some("kotlin".to_owned()),
            ..FmtOptions::default()
        };
        let unformatted = run_fmt(&check_opts, "class K{val x=1}\n".as_bytes()).unwrap();
        assert_eq!(unformatted.exit_code, 1);

        let missing_lang = FmtOptions {
            stdin: true,
            ..FmtOptions::default()
        };
        assert!(matches!(
            run_fmt(&missing_lang, &[][..]),
            Err(FmtError::Usage(_))
        ));
    }

    #[test]
    fn stdin_filepath_names_the_language_and_rejects_bad_usage() {
        let from_path = FmtOptions {
            stdin: true,
            stdin_filepath: Some(PathBuf::from("does/not/exist/K.kt")),
            ..FmtOptions::default()
        };
        let out = run_fmt(&from_path, "class K{val x=1}\n".as_bytes()).unwrap();
        assert_eq!(out.stdout, "class K {\n    val x = 1\n}\n");

        let unknown = FmtOptions {
            stdin_filepath: Some(PathBuf::from("notes.txt")),
            ..from_path
        };
        assert!(matches!(
            run_fmt(&unknown, &[][..]),
            Err(FmtError::Usage(_))
        ));
        let with_language = FmtOptions {
            language: Some("java".to_owned()),
            ..unknown
        };
        let out = run_fmt(&with_language, "class A{}\n".as_bytes()).unwrap();
        assert_eq!(out.stdout, "class A {}\n");

        let without_stdin = FmtOptions {
            stdin_filepath: Some(PathBuf::from("A.java")),
            ..FmtOptions::default()
        };
        assert!(matches!(
            run_fmt(&without_stdin, &[][..]),
            Err(FmtError::Usage(_))
        ));
    }

    #[test]
    fn stdin_language_flag_overrides_the_path_extension() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join("other")).unwrap();
        std::fs::write(
            dir.path().join("other/.vlie.toml"),
            "[format.java]\nindent_width = 2\n[format.kotlin]\nindent_width = 3\n",
        )
        .unwrap();
        let options = FmtOptions {
            stdin: true,
            language: Some("java".to_owned()),
            stdin_filepath: Some(dir.path().join("other/A.kt")),
            ..FmtOptions::default()
        };
        let out = run_fmt(&options, "class A{int x;}\n".as_bytes()).unwrap();
        assert_eq!(out.stdout, "class A {\n  int x;\n}\n");
    }
}
